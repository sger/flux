use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use crate::bytecode::debug_info::FunctionDebugInfo;
use crate::bytecode::op_code::Instructions;
use crate::runtime::r#async::context::EffectContext;
use crate::runtime::r#async::fiber_trace::{self, FiberEvent};
use crate::runtime::r#async::task_scheduler::{TaskHandle, TaskJoinError, TaskScheduler};
use crate::runtime::frame::Frame;
use crate::runtime::replay::{self, EffectRequest, Outcome};
use crate::runtime::{
    closure::Closure,
    compiled_function::CompiledFunction,
    cons_cell::ConsCell,
    hamt,
    hamt::{HamtCollision, HamtEntry, HamtNode},
    hash_key::HashKey,
    value::{AdtFields, AdtValue, ArcValue, Value, demote_value, promote_value},
};

use super::{VM, slot};

pub(super) type TaskResult = Result<VmSendValue, String>;

#[derive(Clone)]
pub(super) enum VmSendValue {
    Uninit,
    Integer(i64),
    Float(f64),
    Boolean(bool),
    String(String),
    None,
    Unit,
    EmptyList,
    Some(Box<VmSendValue>),
    Left(Box<VmSendValue>),
    Right(Box<VmSendValue>),
    Function(Box<VmSendFunction>),
    Closure(Box<VmSendClosure>),
    Array(Vec<VmSendValue>),
    Tuple(Vec<VmSendValue>),
    Adt { constructor: String, fields: Vec<VmSendValue> },
    AdtUnit(String),
    Cons(Box<VmSendValue>, Box<VmSendValue>),
    HashMap(Vec<(HashKey, VmSendValue)>),
}

#[derive(Clone)]
pub(super) struct VmSendFunction {
    instructions: Instructions,
    num_locals: usize,
    num_parameters: usize,
    max_stack: usize,
    debug_info: Option<FunctionDebugInfo>,
    contract: Option<crate::runtime::function_contract::FunctionContract>,
}

#[derive(Clone)]
pub(super) struct VmSendClosure {
    function: VmSendFunction,
    free: Vec<VmSendValue>,
}

struct VmTaskPayload {
    action: VmTaskAction,
    constants: Arc<[ArcValue]>,
    globals: Vec<(usize, ArcValue)>,
}

enum VmTaskAction {
    Shared(ArcValue),
    Send(VmSendValue),
}

/// Arc-backed read-only VM state shared by Phase 4 OS fiber workers.
pub(super) struct WorkerSharedState {
    pub constants: Arc<[ArcValue]>,
    pub globals: Arc<[ArcValue]>,
}

struct VmTaskEntry {
    handle: Option<TaskHandle<TaskResult>>,
    /// The task's logical number on the effect tape; 0 with no tape.
    logical: u32,
}

struct CompletionQueue {
    tx: mpsc::Sender<(u64, TaskResult)>,
    rx: Mutex<mpsc::Receiver<(u64, TaskResult)>>,
}

static NEXT_TASK_ID: AtomicI64 = AtomicI64::new(1);
static TASKS: OnceLock<Mutex<HashMap<i64, VmTaskEntry>>> = OnceLock::new();
static CANCELLED: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();
/// Under a tape, the tasks whose end is on the tape, and whether they had
/// been cancelled by then: an await at a later turn finds them finished,
/// and a cancelled one gives no result, as native's task status does
/// (0188 S9d).
static ENDED: OnceLock<Mutex<HashMap<i64, bool>>> = OnceLock::new();
static SCHEDULER: OnceLock<TaskScheduler> = OnceLock::new();
static COMPLETIONS: OnceLock<CompletionQueue> = OnceLock::new();

thread_local! {
    static TASK_WORKER_VM: RefCell<Option<VM>> = const { RefCell::new(None) };
}

fn tasks() -> &'static Mutex<HashMap<i64, VmTaskEntry>> {
    TASKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cancelled() -> &'static Mutex<HashSet<i64>> {
    CANCELLED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn ended() -> &'static Mutex<HashMap<i64, bool>> {
    ENDED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// What awaiting task `id` gives under a tape: its result, or none when it
/// was cancelled before its end.
fn taped_result(id: i64, handle: TaskHandle<TaskResult>) -> TaskResult {
    let result = finished_result(handle);
    let cancelled = ended().lock().expect("VM task end set poisoned").remove(&id).unwrap_or(false);
    if cancelled { Err("TaskCancelled".to_string()) } else { result }
}

fn scheduler() -> &'static TaskScheduler {
    SCHEDULER.get_or_init(|| {
        TaskScheduler::new(default_worker_count()).expect("failed to start VM task scheduler")
    })
}

fn completion_queue() -> &'static CompletionQueue {
    COMPLETIONS.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        CompletionQueue { tx, rx: Mutex::new(rx) }
    })
}

fn default_worker_count() -> usize {
    std::env::var("FLUX_WORKERS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .or_else(|| std::thread::available_parallelism().ok().map(|n| n.get()))
        .unwrap_or(2)
}

impl VM {
    pub(super) fn spawn_vm_task(&mut self, action: Value) -> Result<i64, String> {
        let name_from = super::fiber_debug::on().then(|| action.clone());
        let payload = self.task_payload(action, false)?;
        self.spawn_task_payload(payload, name_from)
    }

    pub(super) fn spawn_vm_task_move(&mut self, action: Value) -> Result<i64, String> {
        let name_from = super::fiber_debug::on().then(|| action.clone());
        let payload = self.task_payload(action, true)?;
        self.spawn_task_payload(payload, name_from)
    }

    fn spawn_task_payload(
        &mut self,
        payload: VmTaskPayload,
        name_from: Option<Value>,
    ) -> Result<i64, String> {
        let id = NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed);
        let start = |logical: u32| {
            let handle = if replay::is_active() {
                scheduler().spawn(move || run_taped_task(id, logical, payload))
            } else {
                scheduler().spawn(move || run_task_payload(payload))
            };
            if let Some(action) = &name_from {
                super::fiber_debug::note_task(id, action, handle.finished_check());
            }
            tasks()
                .lock()
                .expect("VM task table poisoned")
                .insert(id, VmTaskEntry { handle: Some(handle), logical });
        };
        if replay::is_active() {
            replay::spawn_task(start).unwrap_or_else(|err| replay::async_tape::fail(err));
        } else {
            start(0);
        }
        Ok(id)
    }

    pub(super) fn worker_shared_state(&self) -> Result<Arc<WorkerSharedState>, String> {
        let constants = match &self.shared_constants {
            Some(shared) => shared.iter().cloned().collect(),
            None => self
                .constants
                .iter()
                .map(|slot| promote_value(&slot::from_slot_ref(slot)))
                .collect::<Result<Vec<_>, _>>()?,
        };
        let globals = match &self.shared_globals {
            Some(shared) => self
                .globals
                .iter()
                .enumerate()
                .map(|(idx, slot)| {
                    if self.global_overrides.get(idx).copied().unwrap_or(false) {
                        promote_value(&slot::from_slot_ref(slot))
                    } else if let Some(value) = shared.get(idx) {
                        Ok(value.clone())
                    } else {
                        promote_value(&slot::from_slot_ref(slot))
                    }
                })
                .collect::<Result<Vec<_>, _>>()?,
            None => self
                .globals
                .iter()
                .map(|slot| promote_value(&slot::from_slot_ref(slot)))
                .collect::<Result<Vec<_>, _>>()?,
        };
        Ok(Arc::new(WorkerSharedState {
            constants: Arc::from(constants),
            globals: Arc::from(globals),
        }))
    }

    fn task_payload(&mut self, action: Value, move_action: bool) -> Result<VmTaskPayload, String> {
        Ok(VmTaskPayload {
            action: if move_action {
                VmTaskAction::Send(VmSendValue::try_transfer_from_value(action)?)
            } else {
                VmTaskAction::Shared(promote_task_value(&action)?)
            },
            constants: self.task_shared_constants()?,
            globals: self.task_sparse_globals()?,
        })
    }

    fn task_shared_constants(&mut self) -> Result<Arc<[ArcValue]>, String> {
        if let Some(constants) = &self.shared_constants {
            return Ok(Arc::clone(constants));
        }
        if let Some(constants) = &self.task_shared_constants {
            return Ok(Arc::clone(constants));
        }
        let constants: Arc<[ArcValue]> = Arc::from(
            self.constants
                .iter()
                .map(|slot| promote_task_constant(&slot::from_slot_ref(slot)))
                .collect::<Result<Vec<_>, _>>()?,
        );
        self.task_shared_constants = Some(Arc::clone(&constants));
        Ok(constants)
    }

    fn task_sparse_globals(&self) -> Result<Vec<(usize, ArcValue)>, String> {
        match &self.shared_globals {
            Some(shared) => self
                .globals
                .iter()
                .enumerate()
                .filter_map(|(idx, slot)| {
                    let promoted = if self.global_overrides.get(idx).copied().unwrap_or(false) {
                        let value = slot::from_slot_ref(slot);
                        if matches!(value, Value::None | Value::Uninit) {
                            return None;
                        }
                        promote_task_value(&value)
                    } else if let Some(value) = shared.get(idx) {
                        if arc_value_is_none_or_uninit(value) {
                            return None;
                        }
                        Ok(value.clone())
                    } else {
                        let value = slot::from_slot_ref(slot);
                        if matches!(value, Value::None | Value::Uninit) {
                            return None;
                        }
                        promote_task_value(&value)
                    };
                    Some(promoted.map(|v| (idx, v)))
                })
                .collect(),
            None => self
                .globals
                .iter()
                .enumerate()
                .filter_map(|(idx, slot)| {
                    let value = slot::from_slot_ref(slot);
                    if matches!(value, Value::None | Value::Uninit) {
                        None
                    } else {
                        Some(promote_task_value(&value).map(|v| (idx, v)))
                    }
                })
                .collect(),
        }
    }

    fn prepare_for_task(&mut self, constants: Arc<[ArcValue]>, globals: &[(usize, ArcValue)]) {
        self.cleanup_after_task();
        self.shared_constants = Some(constants);
        for (idx, value) in globals {
            if *idx < self.globals.len() {
                self.mark_global_dirty(*idx);
                self.globals[*idx] = slot::to_slot(demote_value(value.clone()));
            }
        }
    }

    fn cleanup_after_task(&mut self) {
        for i in 0..self.sp.min(self.stack.len()) {
            let _ = std::mem::replace(&mut self.stack[i], slot::uninit());
        }
        self.sp = 0;
        self.last_popped = slot::to_slot(Value::None);
        self.frames.truncate(1);
        if self.frames.is_empty() {
            self.frames.push(empty_root_frame());
        } else {
            self.frames[0] = empty_root_frame();
        }
        self.frame_index = 0;
        self.shared_constants = None;
        self.shared_globals = None;
        for idx in self.global_dirty.drain(..) {
            if idx < self.globals.len() {
                self.globals[idx] = slot::to_slot(Value::None);
                self.global_overrides[idx] = false;
            }
        }
        self.tail_arg_scratch.clear();
        self.cont_pieces.clear();
        self.cont_pool.clear();
        self.handler_stack.clear();
        self.context = EffectContext::new();
        self.cc_stack.clear();
    }
}

pub(super) fn blocking_join(id: i64) -> Result<Value, String> {
    if replay::is_active() {
        // Recorded once the join returns: it waits for the task, whose own
        // turns come first (0188 S8c).
        let logical = logical_of(id);
        let mut result = None;
        replay::ordered_after(EffectRequest::TaskJoin { id: logical }, || {
            result = Some(join_now(id));
        })
        .unwrap_or_else(|err| replay::async_tape::fail(err));
        return result.expect("ordered_after runs the join");
    }
    join_now(id)
}

fn join_now(id: i64) -> Result<Value, String> {
    ended().lock().expect("VM task end set poisoned").remove(&id);
    if cancelled().lock().expect("VM task cancel set poisoned").remove(&id) {
        let _ = take_handle(id);
        return Err("TaskCancelled".to_string());
    }
    match take_handle(id)? {
        JoinTarget::Join(handle) => join_handle(handle),
        JoinTarget::Consumed => Err(format!("task {id} not found (already joined or awaited)")),
    }
}

pub(super) fn cancel(id: i64) -> Result<(), String> {
    if replay::is_active() {
        // The task looks at the cancel set itself, at its turn, rather
        // than the pool looking at the handle whenever a worker is free
        // (0188 S8c).
        let logical = logical_of(id);
        replay::ordered(EffectRequest::TaskCancel { id: logical }, || {
            cancelled().lock().expect("VM task cancel set poisoned").insert(id);
            // A task that has already ended loses its result, as on native
            // (0188 S9d).
            if let Some(dropped) = ended().lock().expect("VM task end set poisoned").get_mut(&id) {
                *dropped = true;
            }
            None
        })
        .unwrap_or_else(|err| replay::async_tape::fail(err));
        return Ok(());
    }
    cancelled().lock().expect("VM task cancel set poisoned").insert(id);
    let map = tasks().lock().expect("VM task table poisoned");
    if let Some(entry) = map.get(&id)
        && let Some(handle) = entry.handle.as_ref()
    {
        handle.cancel();
    }
    Ok(())
}

pub(super) fn start_await(id: i64, request_id: u64) -> Result<(), String> {
    if cancelled().lock().expect("VM task cancel set poisoned").remove(&id) {
        let _ = take_handle(id);
        return Err("TaskCancelled".to_string());
    }
    match take_handle(id)? {
        JoinTarget::Join(handle) => {
            let tx = completion_queue().tx.clone();
            std::thread::Builder::new()
                .name(format!("flux-vm-task-await-{id}"))
                .spawn(move || {
                    let result = finished_result(handle);
                    fiber_trace::emit(FiberEvent::TaskDone { tid: id });
                    let _ = tx.send((request_id, result));
                })
                .map_err(|e| format!("failed to spawn VM task await waiter: {e}"))?;
            Ok(())
        }
        JoinTarget::Consumed => Err(format!("task {id} not found (already joined or awaited)")),
    }
}

fn finished_result(handle: TaskHandle<TaskResult>) -> TaskResult {
    match scheduler().blocking_join(handle) {
        Ok(result) => result,
        Err(err) => Err(join_error(err)),
    }
}

/// Awaiting task `id` under a tape, as native does (0188 S9d): whether the
/// task has finished is decided at the await's turn. A finished task's
/// result is returned to complete the await at once; otherwise the result
/// comes from a waiter thread as a hand-over the tape orders, even for a
/// cancelled task, which still ends at its own turn.
pub(super) fn taped_await(id: i64, request_id: u64) -> Result<Option<TaskResult>, String> {
    let logical = logical_of(id);
    let mut finished = false;
    replay::ordered(EffectRequest::TaskAwait { id: logical }, || {
        finished = ended().lock().expect("VM task end set poisoned").contains_key(&id);
        Some(Outcome::Bool(finished))
    })
    .unwrap_or_else(|err| replay::async_tape::fail(err));
    let handle = match take_handle(id)? {
        JoinTarget::Join(handle) => handle,
        JoinTarget::Consumed => {
            return Err(format!("task {id} not found (already joined or awaited)"));
        }
    };
    if finished {
        // Its end was at an earlier turn: the thread is returning.
        return Ok(Some(taped_result(id, handle)));
    }
    let tx = completion_queue().tx.clone();
    std::thread::Builder::new()
        .name(format!("flux-vm-task-await-{id}"))
        .spawn(move || {
            let result = taped_result(id, handle);
            fiber_trace::emit(FiberEvent::TaskDone { tid: id });
            let _ = tx.send((request_id, result));
        })
        .map_err(|e| format!("failed to spawn VM task await waiter: {e}"))?;
    Ok(None)
}

/// The id the next task gets: a debugger's checkpoint keeps it.
pub(crate) fn next_id() -> i64 {
    NEXT_TASK_ID.load(Ordering::Relaxed)
}

/// A debugger restored a checkpoint taken when `next` was the next id
/// (0188 S9a): the re-run gives its tasks the same ids.
pub(crate) fn rewind_ids(next: i64) {
    NEXT_TASK_ID.store(next, Ordering::Relaxed);
}

/// Whether the program has a task it has not joined or awaited: a debugger
/// takes no checkpoint then, since restoring one would not bring the task
/// back (0188 S9a).
pub(crate) fn any_live() -> bool {
    !tasks().lock().expect("VM task table poisoned").is_empty()
}

/// A debugger going back abandoned the run (0188 S9a): its tasks are
/// cancelled and forgotten. A thread still running one finishes on its own,
/// without touching the tape (`replay::pause` moved the generation on).
pub(crate) fn abandon_all() {
    let entries: Vec<VmTaskEntry> =
        tasks().lock().expect("VM task table poisoned").drain().map(|(_, entry)| entry).collect();
    for entry in entries {
        if let Some(handle) = entry.handle {
            handle.cancel();
        }
    }
    cancelled().lock().expect("VM task cancel set poisoned").clear();
    ended().lock().expect("VM task end set poisoned").clear();
    while try_recv_completion().is_some() {}
}

pub(super) fn try_recv_completion() -> Option<(u64, Result<Value, String>)> {
    let queue = completion_queue();
    let rx = queue.rx.lock().expect("VM task completion queue poisoned");
    match rx.try_recv() {
        Ok((request_id, result)) => Some((request_id, result.and_then(|v| v.into_value()))),
        Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => None,
    }
}

/// Task `id`'s logical number on the tape.
fn logical_of(id: i64) -> u32 {
    tasks().lock().expect("VM task table poisoned").get(&id).map_or(0, |entry| entry.logical)
}

enum JoinTarget {
    Join(TaskHandle<TaskResult>),
    Consumed,
}

fn take_handle(id: i64) -> Result<JoinTarget, String> {
    let mut map = tasks().lock().expect("VM task table poisoned");
    let Some(mut entry) = map.remove(&id) else {
        return Err(format!("task {id} not found (already joined or never spawned)"));
    };
    Ok(match entry.handle.take() {
        Some(handle) => JoinTarget::Join(handle),
        None => JoinTarget::Consumed,
    })
}

fn join_handle(handle: TaskHandle<TaskResult>) -> Result<Value, String> {
    let result = scheduler().blocking_join(handle).map_err(join_error)??;
    result.into_value()
}

pub(super) fn vm_from_worker_shared(shared: Arc<WorkerSharedState>) -> VM {
    let mut vm = VM::new(crate::bytecode::bytecode::Bytecode {
        instructions: vec![],
        constants: vec![],
        debug_info: None,
    });
    vm.shared_constants = Some(Arc::clone(&shared.constants));
    vm.shared_globals = Some(Arc::clone(&shared.globals));
    vm
}

fn empty_root_frame() -> Frame {
    let func = Arc::new(CompiledFunction::new(vec![], 0, 0, None));
    Frame::new(Rc::new(Closure::new(func, vec![])), 0)
}

fn join_error(err: TaskJoinError) -> String {
    match err {
        TaskJoinError::Cancelled => "TaskCancelled".to_string(),
        TaskJoinError::Panicked(s) => format!("task panicked: {s}"),
    }
}

fn run_task_payload(payload: VmTaskPayload) -> TaskResult {
    let VmTaskPayload { action, constants, globals } = payload;
    let action = match action {
        VmTaskAction::Shared(value) => demote_value(value),
        VmTaskAction::Send(value) => value.into_value()?,
    };

    let mut vm =
        TASK_WORKER_VM.with(|pool| pool.borrow_mut().take()).unwrap_or_else(task_worker_vm);
    vm.prepare_for_task(constants, &globals);
    let result =
        vm.invoke_value(action, vec![]).and_then(|value| VmSendValue::try_from_value(&value));
    vm.cleanup_after_task();
    TASK_WORKER_VM.with(|pool| {
        *pool.borrow_mut() = Some(vm);
    });
    result
}

/// Runs task `id`, logical task `logical` on the tape, on its worker
/// thread: its start and its end are ordered there, and what it does in
/// between is recorded as its own (0188 S8c).
fn run_taped_task(id: i64, logical: u32, payload: VmTaskPayload) -> TaskResult {
    replay::async_tape::enter_task(logical);
    let taped = |request, op: &mut dyn FnMut() -> Option<Outcome>| {
        if let Err(err) = replay::ordered(request, op) {
            replay::async_tape::fail(err);
        }
    };
    let mut ran = false;
    taped(EffectRequest::TaskStart { id: logical }, &mut || {
        ran = !cancelled().lock().expect("VM task cancel set poisoned").contains(&id);
        Some(Outcome::Bool(ran))
    });
    let result = if ran { run_task_payload(payload) } else { Err("TaskCancelled".to_string()) };
    // A task cancelled before it ran did not fail, as on native.
    let failed = ran && result.is_err();
    taped(EffectRequest::TaskEnd { id: logical, failed }, &mut || {
        let cancelled = cancelled().lock().expect("VM task cancel set poisoned").contains(&id);
        ended().lock().expect("VM task end set poisoned").insert(id, cancelled);
        None
    });
    replay::async_tape::enter_task(0);
    result
}

fn task_worker_vm() -> VM {
    VM::new(crate::bytecode::bytecode::Bytecode {
        instructions: vec![],
        constants: vec![],
        debug_info: None,
    })
}

fn arc_value_is_none_or_uninit(value: &ArcValue) -> bool {
    matches!(value, ArcValue::None | ArcValue::Uninit)
}

fn promote_task_constant(value: &Value) -> Result<ArcValue, String> {
    // @KI-188: the task runs the program's own code, which installs its
    // handlers and performs from these constants. The check below is for
    // values sent to a task, which may not carry descriptors.
    if let Value::HandlerDescriptor(_) | Value::PerformDescriptor(_) = value {
        return promote_value(value);
    }
    match validate_task_value(value).and_then(|_| promote_value(value)) {
        Ok(value) => Ok(value),
        Err(_) => Ok(ArcValue::None),
    }
}

fn promote_task_value(value: &Value) -> Result<ArcValue, String> {
    validate_task_value(value)?;
    promote_value(value)
}

fn validate_task_value(value: &Value) -> Result<(), String> {
    match value {
        Value::ReturnValue(_) => {
            Err("Task.spawn cannot transfer internal return values".to_string())
        }
        Value::Continuation(_) => Err("Task.spawn cannot transfer VM continuations".to_string()),
        Value::HandlerDescriptor(_) | Value::PerformDescriptor(_) => {
            Err("Task.spawn cannot transfer VM effect descriptors".to_string())
        }
        Value::Some(v) | Value::Left(v) | Value::Right(v) => validate_task_value(v),
        Value::Closure(c) => c.free.iter().try_for_each(validate_task_value),
        Value::Array(v) | Value::Tuple(v) => v.iter().try_for_each(validate_task_value),
        Value::Adt(adt) => adt.fields.iter().try_for_each(validate_task_value),
        Value::Cons(cell) => {
            validate_task_value(&cell.head)?;
            validate_task_value(&cell.tail)
        }
        Value::HashMap(root) => {
            hamt::hamt_iter(root).into_iter().try_for_each(|(_, v)| validate_task_value(&v))
        }
        _ => Ok(()),
    }
}

impl VmSendValue {
    pub(super) fn try_from_value(value: &Value) -> Result<Self, String> {
        Ok(match value {
            Value::Uninit => Self::Uninit,
            Value::Integer(v) => Self::Integer(*v),
            Value::Float(v) => Self::Float(*v),
            Value::Boolean(v) => Self::Boolean(*v),
            Value::String(v) => Self::String((**v).clone()),
            Value::None => Self::None,
            Value::Unit => Self::Unit,
            Value::EmptyList => Self::EmptyList,
            Value::Some(v) => Self::Some(Box::new(Self::try_from_value(v)?)),
            Value::Left(v) => Self::Left(Box::new(Self::try_from_value(v)?)),
            Value::Right(v) => Self::Right(Box::new(Self::try_from_value(v)?)),
            Value::ReturnValue(_) => {
                return Err("Task.spawn cannot transfer internal return values".to_string());
            }
            Value::Function(f) => Self::Function(Box::new(VmSendFunction::from_function(f))),
            Value::Closure(c) => Self::Closure(Box::new(VmSendClosure::try_from_closure(c)?)),
            Value::Array(v) => {
                Self::Array(v.iter().map(Self::try_from_value).collect::<Result<Vec<_>, _>>()?)
            }
            Value::Tuple(v) => {
                Self::Tuple(v.iter().map(Self::try_from_value).collect::<Result<Vec<_>, _>>()?)
            }
            Value::Adt(adt) => Self::Adt {
                constructor: (*adt.constructor).clone(),
                fields: adt
                    .fields
                    .iter()
                    .map(Self::try_from_value)
                    .collect::<Result<Vec<_>, _>>()?,
            },
            Value::AdtUnit(name) => Self::AdtUnit((**name).clone()),
            Value::Continuation(_) => {
                return Err("Task.spawn cannot transfer VM continuations".to_string());
            }
            Value::HandlerDescriptor(_) | Value::PerformDescriptor(_) => {
                return Err("Task.spawn cannot transfer VM effect descriptors".to_string());
            }
            Value::Cons(cell) => Self::Cons(
                Box::new(Self::try_from_value(&cell.head)?),
                Box::new(Self::try_from_value(&cell.tail)?),
            ),
            Value::HashMap(root) => Self::HashMap(
                hamt::hamt_iter(root)
                    .into_iter()
                    .map(|(k, v)| Self::try_from_value(&v).map(|sv| (k, sv)))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
        })
    }

    pub(super) fn try_transfer_from_value(value: Value) -> Result<Self, String> {
        match Self::try_move_owned(value) {
            Ok(value) => Ok(value),
            Err(MoveValueError::Shared(value)) => Self::try_from_value(&value),
            Err(MoveValueError::Unsupported(err)) => Err(err),
        }
    }

    fn try_move_owned(value: Value) -> Result<Self, MoveValueError> {
        Ok(match value {
            Value::Uninit => Self::Uninit,
            Value::Integer(v) => Self::Integer(v),
            Value::Float(v) => Self::Float(v),
            Value::Boolean(v) => Self::Boolean(v),
            Value::String(v) => match Rc::try_unwrap(v) {
                Ok(s) => Self::String(s),
                Err(v) => return Err(MoveValueError::Shared(Value::String(v))),
            },
            Value::None => Self::None,
            Value::Unit => Self::Unit,
            Value::EmptyList => Self::EmptyList,
            Value::Some(v) => match Rc::try_unwrap(v) {
                Ok(v) => Self::Some(Box::new(Self::try_move_owned(v)?)),
                Err(v) => return Err(MoveValueError::Shared(Value::Some(v))),
            },
            Value::Left(v) => match Rc::try_unwrap(v) {
                Ok(v) => Self::Left(Box::new(Self::try_move_owned(v)?)),
                Err(v) => return Err(MoveValueError::Shared(Value::Left(v))),
            },
            Value::Right(v) => match Rc::try_unwrap(v) {
                Ok(v) => Self::Right(Box::new(Self::try_move_owned(v)?)),
                Err(v) => return Err(MoveValueError::Shared(Value::Right(v))),
            },
            Value::ReturnValue(_) => {
                return Err(MoveValueError::Unsupported(
                    "Task.spawn cannot transfer internal return values".to_string(),
                ));
            }
            Value::Function(f) => match Arc::try_unwrap(f) {
                Ok(f) => Self::Function(Box::new(VmSendFunction::from_owned_function(f))),
                Err(f) => Self::Function(Box::new(VmSendFunction::from_function(&f))),
            },
            Value::Closure(c) => match Rc::try_unwrap(c) {
                Ok(c) => Self::Closure(Box::new(VmSendClosure::try_move_from_closure(c)?)),
                Err(c) => return Err(MoveValueError::Shared(Value::Closure(c))),
            },
            Value::Array(v) => match Rc::try_unwrap(v) {
                Ok(v) => Self::Array(
                    v.into_iter().map(Self::try_move_owned).collect::<Result<Vec<_>, _>>()?,
                ),
                Err(v) => return Err(MoveValueError::Shared(Value::Array(v))),
            },
            Value::Tuple(v) => match Rc::try_unwrap(v) {
                Ok(v) => Self::Tuple(
                    v.into_iter().map(Self::try_move_owned).collect::<Result<Vec<_>, _>>()?,
                ),
                Err(v) => return Err(MoveValueError::Shared(Value::Tuple(v))),
            },
            Value::Adt(adt) => match Rc::try_unwrap(adt) {
                Ok(adt) => Self::Adt {
                    constructor: match Rc::try_unwrap(adt.constructor) {
                        Ok(name) => name,
                        Err(name) => (*name).clone(),
                    },
                    fields: adt
                        .fields
                        .into_iter()
                        .map(Self::try_move_owned)
                        .collect::<Result<Vec<_>, _>>()?,
                },
                Err(adt) => return Err(MoveValueError::Shared(Value::Adt(adt))),
            },
            Value::AdtUnit(name) => match Rc::try_unwrap(name) {
                Ok(name) => Self::AdtUnit(name),
                Err(name) => Self::AdtUnit((*name).clone()),
            },
            Value::Continuation(_) => {
                return Err(MoveValueError::Unsupported(
                    "Task.spawn cannot transfer VM continuations".to_string(),
                ));
            }
            Value::HandlerDescriptor(_) | Value::PerformDescriptor(_) => {
                return Err(MoveValueError::Unsupported(
                    "Task.spawn cannot transfer VM effect descriptors".to_string(),
                ));
            }
            Value::Cons(cell) => match Rc::try_unwrap(cell) {
                Ok(mut cell) => {
                    let head = std::mem::replace(&mut cell.head, Value::None);
                    let tail = std::mem::replace(&mut cell.tail, Value::EmptyList);
                    Self::Cons(
                        Box::new(Self::try_move_owned(head)?),
                        Box::new(Self::try_move_owned(tail)?),
                    )
                }
                Err(cell) => return Err(MoveValueError::Shared(Value::Cons(cell))),
            },
            Value::HashMap(root) => Self::HashMap(move_hamt_entries(root)?),
        })
    }

    pub(super) fn into_value(self) -> Result<Value, String> {
        Ok(match self {
            Self::Uninit => Value::Uninit,
            Self::Integer(v) => Value::Integer(v),
            Self::Float(v) => Value::Float(v),
            Self::Boolean(v) => Value::Boolean(v),
            Self::String(v) => Value::String(Rc::new(v)),
            Self::None => Value::None,
            Self::Unit => Value::Unit,
            Self::EmptyList => Value::EmptyList,
            Self::Some(v) => Value::Some(Rc::new(v.into_value()?)),
            Self::Left(v) => Value::Left(Rc::new(v.into_value()?)),
            Self::Right(v) => Value::Right(Rc::new(v.into_value()?)),
            Self::Function(f) => Value::Function(Arc::new(f.into_function())),
            Self::Closure(c) => Value::Closure(Rc::new(c.into_closure()?)),
            Self::Array(v) => Value::Array(Rc::new(
                v.into_iter().map(Self::into_value).collect::<Result<Vec<_>, _>>()?,
            )),
            Self::Tuple(v) => Value::Tuple(Rc::new(
                v.into_iter().map(Self::into_value).collect::<Result<Vec<_>, _>>()?,
            )),
            Self::Adt { constructor, fields } => Value::Adt(Rc::new(AdtValue {
                constructor: Rc::new(constructor),
                fields: AdtFields::from_vec(
                    fields.into_iter().map(Self::into_value).collect::<Result<Vec<_>, _>>()?,
                ),
            })),
            Self::AdtUnit(name) => Value::AdtUnit(Rc::new(name)),
            Self::Cons(head, tail) => {
                Value::Cons(Rc::new(ConsCell::new(head.into_value()?, tail.into_value()?)))
            }
            Self::HashMap(entries) => {
                let mut root = hamt::hamt_empty();
                for (key, value) in entries {
                    root = hamt::hamt_insert(&root, key, value.into_value()?);
                }
                Value::HashMap(root)
            }
        })
    }
}

impl VmSendFunction {
    fn from_function(function: &CompiledFunction) -> Self {
        Self::from_owned_function(function.clone())
    }

    fn from_owned_function(function: CompiledFunction) -> Self {
        Self {
            instructions: function.instructions,
            num_locals: function.num_locals,
            num_parameters: function.num_parameters,
            max_stack: function.max_stack,
            debug_info: function.debug_info,
            contract: function.contract,
        }
    }

    fn into_function(self) -> CompiledFunction {
        CompiledFunction {
            instructions: self.instructions,
            num_locals: self.num_locals,
            num_parameters: self.num_parameters,
            max_stack: self.max_stack,
            debug_info: self.debug_info,
            contract: self.contract,
        }
    }
}

impl VmSendClosure {
    fn try_from_closure(closure: &Closure) -> Result<Self, String> {
        Ok(Self {
            function: VmSendFunction::from_function(&closure.function),
            free: closure
                .free
                .iter()
                .map(VmSendValue::try_from_value)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }

    fn try_move_from_closure(closure: Closure) -> Result<Self, MoveValueError> {
        Ok(Self {
            function: match Arc::try_unwrap(closure.function) {
                Ok(function) => VmSendFunction::from_owned_function(function),
                Err(function) => VmSendFunction::from_function(&function),
            },
            free: closure
                .free
                .into_iter()
                .map(VmSendValue::try_move_owned)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }

    fn into_closure(self) -> Result<Closure, String> {
        Ok(Closure::new(
            Arc::new(self.function.into_function()),
            self.free.into_iter().map(VmSendValue::into_value).collect::<Result<Vec<_>, _>>()?,
        ))
    }
}

enum MoveValueError {
    Shared(Value),
    Unsupported(String),
}

fn move_hamt_entries(root: Rc<HamtNode>) -> Result<Vec<(HashKey, VmSendValue)>, MoveValueError> {
    if !hamt_tree_is_unique(&root) {
        return Err(MoveValueError::Shared(Value::HashMap(root)));
    }
    let root = match Rc::try_unwrap(root) {
        Ok(root) => root,
        Err(root) => return Err(MoveValueError::Shared(Value::HashMap(root))),
    };
    let mut out = Vec::new();
    move_hamt_node(root, &mut out)?;
    Ok(out)
}

fn move_hamt_node(
    node: HamtNode,
    out: &mut Vec<(HashKey, VmSendValue)>,
) -> Result<(), MoveValueError> {
    for entry in node.children {
        match entry {
            HamtEntry::Leaf(key, value) => out.push((key, transfer_hamt_value(value)?)),
            HamtEntry::Node(child) => match Rc::try_unwrap(child) {
                Ok(child) => move_hamt_node(child, out)?,
                Err(_) => {
                    return Err(MoveValueError::Unsupported(
                        "ownership-transfer send HAMT preflight missed a shared node".to_string(),
                    ));
                }
            },
            HamtEntry::Collision(collision) => {
                let collision = match Rc::try_unwrap(collision) {
                    Ok(collision) => collision,
                    Err(_) => {
                        return Err(MoveValueError::Unsupported(
                            "ownership-transfer send HAMT preflight missed a shared collision"
                                .to_string(),
                        ));
                    }
                };
                move_hamt_collision(collision, out)?;
            }
        }
    }
    Ok(())
}

fn move_hamt_collision(
    collision: HamtCollision,
    out: &mut Vec<(HashKey, VmSendValue)>,
) -> Result<(), MoveValueError> {
    for (key, value) in collision.entries {
        out.push((key, transfer_hamt_value(value)?));
    }
    Ok(())
}

fn hamt_tree_is_unique(root: &Rc<HamtNode>) -> bool {
    Rc::strong_count(root) == 1
        && root.children.iter().all(|entry| match entry {
            HamtEntry::Leaf(_, _) => true,
            HamtEntry::Node(child) => hamt_tree_is_unique(child),
            HamtEntry::Collision(collision) => Rc::strong_count(collision) == 1,
        })
}

fn transfer_hamt_value(value: Value) -> Result<VmSendValue, MoveValueError> {
    match VmSendValue::try_move_owned(value) {
        Ok(value) => Ok(value),
        Err(MoveValueError::Shared(value)) => {
            VmSendValue::try_from_value(&value).map_err(MoveValueError::Unsupported)
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::bytecode::Bytecode;
    use crate::bytecode::op_code::OpCode;
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    #[test]
    fn scheduler_runs_vm_task_jobs_in_parallel() {
        let n = 2;
        let barrier = Arc::new(Barrier::new(n));
        let sched = scheduler();
        let mut handles = Vec::new();
        for i in 0..n {
            let barrier = Arc::clone(&barrier);
            handles.push(sched.spawn(move || {
                barrier.wait();
                std::thread::sleep(Duration::from_millis(25));
                Ok::<VmSendValue, String>(VmSendValue::Integer(i as i64))
            }));
        }

        let mut values = handles
            .into_iter()
            .map(|h| sched.blocking_join(h).expect("join").expect("task result"))
            .map(|v| match v {
                VmSendValue::Integer(i) => i,
                _ => panic!("unexpected task result"),
            })
            .collect::<Vec<_>>();
        values.sort();
        assert_eq!(values, vec![0, 1]);
    }

    #[test]
    fn task_shared_constants_are_cached_and_preserve_function_arc() {
        let function =
            Arc::new(CompiledFunction::new(vec![OpCode::OpReturnValue as u8], 0, 0, None));
        let mut vm = VM::new(Bytecode {
            instructions: vec![],
            constants: vec![Value::Function(Arc::clone(&function))],
            debug_info: None,
        });

        let first = vm.task_shared_constants().expect("first constants");
        let second = vm.task_shared_constants().expect("second constants");

        assert!(Arc::ptr_eq(&first, &second));
        match &first[0] {
            ArcValue::Function(shared) => assert!(Arc::ptr_eq(&function, shared)),
            _ => panic!("expected function constant"),
        }
    }

    #[test]
    fn task_constants_keep_effect_descriptors_ki188() {
        use crate::runtime::handler_descriptor::HandlerDescriptor;
        use crate::runtime::perform_descriptor::PerformDescriptor;
        use crate::syntax::Identifier;

        let handler_descriptor = Value::HandlerDescriptor(Rc::new(HandlerDescriptor {
            effect: Identifier::new(10),
            effect_name: "Eff".into(),
            ops: vec![Identifier::new(11)],
            op_names: vec!["op".into()],
            has_state: false,
            is_discard: false,
            kind: crate::aether::tail_resumptive::HandleKind::Captured,
        }));

        let perform_descriptor = Value::PerformDescriptor(Rc::new(PerformDescriptor {
            effect: Identifier::new(10),
            op: Identifier::new(11),
            effect_name: "Eff".into(),
            op_name: "op".into(),
        }));

        let mut vm = VM::new(Bytecode {
            instructions: vec![],
            constants: vec![handler_descriptor, perform_descriptor],
            debug_info: None,
        });

        let constants = vm.task_shared_constants().expect("task constants");
        let kind = |v: &ArcValue| {
            if matches!(v, ArcValue::None) { "None" } else { "another value" }
        };

        match &constants[0] {
            ArcValue::HandlerDescriptor(desc) => {
                assert_eq!(desc.effect, Identifier::new(10));
                assert_eq!(desc.ops, vec![Identifier::new(11)]);
            }
            other => panic!("expected the handler descriptor, got {}", kind(other)),
        }
        match &constants[1] {
            ArcValue::PerformDescriptor(desc) => assert_eq!(desc.op, Identifier::new(11)),
            other => panic!("expected the perform descriptor, got {}", kind(other)),
        }
    }

    #[test]
    fn pooled_vm_cleanup_clears_stack_context_and_touched_globals() {
        let mut vm = task_worker_vm();
        let constants: Arc<[ArcValue]> = Arc::from(Vec::new());
        let globals = vec![(7, ArcValue::Integer(41))];

        vm.prepare_for_task(Arc::clone(&constants), &globals);
        vm.push(Value::Integer(99)).expect("push");
        vm.global_set(9, Value::Integer(100));
        vm.handler_stack.push(crate::runtime::handler_frame::HandlerFrame {
            effect: crate::syntax::symbol::Symbol::SENTINEL,
            arms: Rc::new(vec![]),
            marker: 1,
            saved_evv: crate::runtime::evidence::EvidenceVector::new(),
            state: None,
            entry_frame_index: 0,
            entry_sp: 0,
            entry_handler_stack_len: 0,
            is_direct: false,
            is_discard: false,
            resume_boundary: false,
            kind: crate::aether::tail_resumptive::HandleKind::Captured,
        });
        vm.context.cancel_scope = crate::runtime::r#async::context::CancelScope::Cancelled;

        vm.cleanup_after_task();

        assert_eq!(vm.sp, 0);
        assert_eq!(vm.frame_index, 0);
        assert!(vm.handler_stack.is_empty());
        assert!(!vm.context.is_cancelled());
        assert!(vm.shared_constants.is_none());
        assert!(vm.global_dirty.is_empty());
        assert!(!vm.global_overrides[7]);
        assert!(!vm.global_overrides[9]);
        assert!(matches!(slot::from_slot_ref(&vm.globals[7]), Value::None));
        assert!(matches!(slot::from_slot_ref(&vm.globals[9]), Value::None));
    }
}
