use std::{rc::Rc, sync::Arc};

use crate::{
    bytecode::{bytecode::Bytecode, op_code::OpCode},
    runtime::{
        r#async::context::EffectContext,
        closure::Closure,
        compiled_function::CompiledFunction,
        frame::Frame,
        hamt,
        handler_frame::HandlerFrame,
        leak_detector,
        nanbox::SlotView,
        value::{ArcValue, Value, demote_value},
    },
};

mod binary_ops;
mod channel;
mod comparison_ops;
mod core_dispatch;
pub mod debug;

/// Install the running program's arguments, read back by the `EnvArgs`
/// primop. Called once by the driver; see `Flow.Env.args`.
pub use core_dispatch::{program_args_snapshot, set_program_args};
mod dispatch;
mod event;
mod fiber_debug;
mod function_call;
mod index_ops;
mod primop;
pub mod profiling;
mod replay_codec;
mod replay_hook;
mod task;
pub mod test_runner;
mod trace;

const INITIAL_STACK_SIZE: usize = 2048;
const MAX_STACK_SIZE: usize = 1 << 20; // 1,048,576 slots
const GLOBALS_SIZE: usize = 65536;
const STACK_PREGROW_HEADROOM: usize = 256;
const STACK_GROW_MIN_CHUNK: usize = 4096;

static VMS_CREATED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static CLOCK_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// ── Slot-type abstraction ─────────────────────────────────────────────────────
//
// `Slot` is the element type of the VM's stack, globals and constants: a
// `NanBox`, eight bytes.
//
// @KI-276: an instruction that only moves a value copies or takes the slot
// (`copy_slot`, `take_slot`, `push_slot`), and one that only looks at a value
// reads the slot in place (`view`). The others take the value out with
// `slot::from_slot`, or a copy of it with `slot::from_slot_ref`.

mod slot {
    use crate::runtime::nanbox::NanBox;
    use crate::runtime::value::Value;

    pub type Slot = NanBox;

    #[inline(always)]
    pub fn uninit() -> Slot {
        NanBox::from_uninit()
    }

    #[inline(always)]
    pub fn to_slot(v: Value) -> Slot {
        NanBox::from_value(v)
    }

    #[inline(always)]
    pub fn from_slot(s: Slot) -> Value {
        s.to_value()
    }

    #[inline(always)]
    pub fn from_slot_ref(s: &Slot) -> Value {
        s.clone().to_value()
    }
}

use slot::Slot;

pub struct VM {
    constants: Vec<Slot>,
    shared_constants: Option<Arc<[ArcValue]>>,
    task_shared_constants: Option<Arc<[ArcValue]>>,
    stack: Vec<Slot>,
    sp: usize,
    last_popped: Slot,
    pub globals: Vec<Slot>,
    shared_globals: Option<Arc<[ArcValue]>>,
    global_overrides: Vec<bool>,
    global_dirty: Vec<usize>,
    frames: Vec<Frame>,
    frame_index: usize,
    trace: bool,
    /// Reused scratch buffer holding the per-frame pieces accumulated while a
    /// continuation capture unwinds toward its boundary (see
    /// `capture_to_boundary`). Cleared between captures, never shrunk — keeps
    /// the capture path off the allocator.
    cont_pieces: Vec<crate::runtime::continuation::Continuation>,
    /// Free-list of recycled `Continuation` shells (Vec capacities retained).
    /// One-shot continuation resume returns its shell here; the next capture
    /// pulls from it, so steady-state fiber park/resume allocates nothing.
    /// Bounded by `continuation::CONT_POOL_CAP`.
    cont_pool: Vec<crate::runtime::continuation::Continuation>,
    /// Active effect handlers pushed by OpHandle / popped by OpEndHandle.
    pub(crate) handler_stack: Vec<HandlerFrame>,
    /// Scheduler-owned effect/fiber context (proposal 0174 Phase 0).
    /// Holds the evidence vector, yield bookkeeping, and (Phase 1a/1b)
    /// scheduler-issued continuation/cancellation/worker fields.
    pub(crate) context: EffectContext,
    /// Profiling state — only active when `--prof` is passed.
    pub(crate) profiling: bool,
    pub(crate) cost_centres: Vec<profiling::CostCentre>,
    pub(crate) cc_stack: Vec<profiling::CostCentreStackEntry>,
    /// The debugger attached to this VM, if any (proposal 0188 S2).
    debugger: Option<Box<debug::DebugState>>,
    /// For each frame index, where its caller was when it called: the
    /// caller's frame has already moved past the call by the time anyone
    /// reads its `ip`, so stack traces name the call from here.
    call_ips: Vec<usize>,
    /// How many dispatch loops are running inside instructions of the
    /// top-level loop: callbacks run by `List.map`, resumed continuations.
    /// The debugger checkpoints only when there are none (0188 S3).
    nested_runs: u32,
    /// Instructions this VM has dispatched, for `--metrics` (0190 S11).
    instructions_executed: u64,
}

impl VM {
    pub fn new(bytecode: Bytecode) -> Self {
        VMS_CREATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let main_fn = CompiledFunction::new(bytecode.instructions, 0, 0, bytecode.debug_info);
        let main_closure = Closure::new(Arc::new(main_fn), vec![]);
        let main_frame = Frame::new(Rc::new(main_closure), 0);

        Self {
            constants: bytecode.constants.into_iter().map(slot::to_slot).collect(),
            shared_constants: None,
            task_shared_constants: None,
            stack: vec![slot::uninit(); INITIAL_STACK_SIZE],
            sp: 0,
            last_popped: slot::to_slot(Value::None),
            globals: vec![slot::to_slot(Value::None); GLOBALS_SIZE],
            shared_globals: None,
            global_overrides: vec![false; GLOBALS_SIZE],
            global_dirty: Vec::new(),
            frames: vec![main_frame],
            frame_index: 0,
            trace: false,
            cont_pieces: Vec::new(),
            cont_pool: Vec::new(),
            handler_stack: Vec::new(),
            context: EffectContext::new(),
            profiling: false,
            cost_centres: Vec::new(),
            cc_stack: Vec::new(),
            debugger: None,
            call_ips: Vec::new(),
            nested_runs: 0,
            instructions_executed: 0,
        }
    }

    /// Instructions this VM has dispatched. Worker VMs keep their own counts.
    pub fn instructions_executed(&self) -> u64 {
        self.instructions_executed
    }

    /// VMs created so far in this process, worker VMs included. `--metrics`
    /// compares it before and after a run to tell whether work left the main
    /// VM, where its counts would depend on scheduling.
    pub fn vms_created() -> usize {
        VMS_CREATED.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Times a program has read the wall clock so far in this process: an
    /// `after` deadline, a sleep, `clock_now` or `time`. `--metrics` compares
    /// it before and after a run, since what such a run executes depends on
    /// the machine's load.
    pub fn clock_reads() -> usize {
        CLOCK_READS.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn note_clock_read() {
        CLOCK_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Run the **full** top-level instruction buffer on this live VM, but start
    /// execution at `start_ip` so only the newly-appended tail (the latest REPL
    /// line's delta) executes — the persistent-REPL primitive (proposal 0176).
    ///
    /// `bytecode` is the compiler's *complete* current bytecode (all constants +
    /// the whole top-level instruction stream). Passing the whole stream — rather
    /// than just the delta — is what makes top-level control flow correct: the
    /// compiler emits jump operands as **absolute** offsets into this stream, so a
    /// top-level `if` / `match` entered at the prompt only resolves its jumps when
    /// the full stream is present. Starting at `start_ip` (the buffer length
    /// captured before the line compiled) means earlier instructions — the prelude
    /// and prior lines — are *not* re-executed, so their side effects never
    /// re-fire. `globals` persist across calls, so a later line's `OpGetGlobal`
    /// reads what an earlier line stored.
    ///
    /// The stack, frames, and handler stack are reset to a clean single top-level
    /// frame each call; `globals` are kept. On a runtime error the caller is
    /// expected to roll its compiler back and re-issue the next line's full
    /// bytecode, which restores the constants pool and makes any half-written
    /// global slots unreachable.
    pub fn run_top_level(&mut self, bytecode: Bytecode, start_ip: usize) -> Result<(), String> {
        self.constants = bytecode.constants.into_iter().map(slot::to_slot).collect();

        let main_fn = CompiledFunction::new(bytecode.instructions, 0, 0, bytecode.debug_info);
        let main_closure = Closure::new(Arc::new(main_fn), vec![]);
        let mut main_frame = Frame::new(Rc::new(main_closure), 0);
        main_frame.ip = start_ip;

        // Reset transient execution state to a clean start; KEEP globals.
        self.sp = 0;
        self.frames.clear();
        self.frames.push(main_frame);
        self.frame_index = 0;
        self.handler_stack.clear();

        self.run()
    }

    /// Create a worker VM backed by Arc-shared read-only constants/globals.
    ///
    /// Used by Phase 4 OS-worker threads to get an execution context without
    /// repeating full bytecode compilation. Constants and initial globals are
    /// promoted to the `ArcValue` mirror; reads demote into local `Value`s and
    /// worker global writes stay local.
    ///
    /// The worker VM starts with an empty frame stack — the caller must push a
    /// closure via `invoke_value` or `resume_from_dispatch` before running.
    ///
    pub fn new_for_worker(parent: &VM) -> Self {
        let shared = parent
            .worker_shared_state()
            .expect("VM::new_for_worker failed to build shared worker state");
        let mut vm = task::vm_from_worker_shared(shared);
        vm.trace = parent.trace;
        vm
    }

    pub fn set_trace(&mut self, enabled: bool) {
        self.trace = enabled;
    }

    pub fn set_profiling(&mut self, enabled: bool, infos: Vec<profiling::CostCentreInfo>) {
        self.profiling = enabled;
        self.cost_centres = infos
            .into_iter()
            .map(|info| profiling::CostCentre {
                name: info.name,
                module: info.module,
                ..Default::default()
            })
            .collect();
    }

    #[inline(always)]
    fn enter_cost_centre(&mut self, idx: u16) {
        let i = idx as usize;
        if i < self.cost_centres.len() {
            self.cost_centres[i].entries += 1;
            self.cc_stack.push(profiling::CostCentreStackEntry {
                cc_index: idx,
                enter_time: std::time::Instant::now(),
                child_time_ns: 0,
            });
        }
    }

    #[inline(always)]
    fn exit_cost_centre(&mut self) {
        if let Some(entry) = self.cc_stack.pop() {
            let elapsed = entry.enter_time.elapsed().as_nanos() as u64;
            let self_time = elapsed.saturating_sub(entry.child_time_ns);
            let i = entry.cc_index as usize;
            if i < self.cost_centres.len() {
                self.cost_centres[i].time_ns += elapsed;
                self.cost_centres[i].inner_time_ns += entry.child_time_ns;
            }
            // Attribute this function's total time as child time of the parent.
            if let Some(parent) = self.cc_stack.last_mut() {
                parent.child_time_ns += elapsed;
            }
            let _ = self_time; // used for individual time in the report
        }
    }

    pub fn print_profile_report(&self, execute_ns: u64) {
        profiling::print_profile_report(&self.cost_centres, execute_ns);
    }

    /// A closure that acts as the identity function: `fn(x) -> x`.
    /// Used as the `resume` parameter for tail-resumptive `OpPerform` /
    /// `OpPerformDirect`, so that `resume(v)` simply returns `v`.
    ///
    /// Proposal 0162 Phase 1: the identity closure is a thread-local
    /// singleton — every TR perform in a hot loop previously allocated a
    /// fresh `Arc<CompiledFunction>` + `Rc<Closure>` per invocation. The
    /// shared `Rc` is cloned (bumping only the refcount) instead of
    /// rebuilding the bytecode. Safe because the identity closure has no
    /// upvalues and no mutable state. Measured ~15% speedup on a 500k
    /// perform microbench.
    pub(crate) fn make_identity_closure(&self) -> Value {
        thread_local! {
            static IDENTITY: Rc<Closure> = {
                let instructions = vec![OpCode::OpReturnLocal as u8, 0];
                let func = Arc::new(CompiledFunction::new(instructions, 1, 1, None));
                Rc::new(Closure::new(func, vec![]))
            };
        }
        IDENTITY.with(|c| Value::Closure(Rc::clone(c)))
    }

    pub fn run(&mut self) -> Result<(), String> {
        let result = if self.debugger.is_some() { self.run_debugged() } else { self.run_inner() };
        match result {
            Ok(()) => Ok(()),
            Err(err) => {
                let normalized = trace::strip_ansi(&err);
                // Check if error is already formatted (from runtime_error_enhanced / aggregator)
                // Formatted errors may start with a rendered severity header and include an error code.
                let has_code = normalized.contains("[E") || normalized.contains("[e");
                let looks_formatted = has_code
                    && (normalized.starts_with("Error[")
                        || normalized.starts_with("error[")
                        || normalized.starts_with("Warning[")
                        || normalized.starts_with("Note[")
                        || normalized.starts_with("Help[")
                        || normalized.contains("\nError[")
                        || normalized.contains("\nerror[")
                        || normalized.contains("\nWarning[")
                        || normalized.contains("\nNote[")
                        || normalized.contains("\nHelp["));
                if looks_formatted {
                    Err(err)
                } else {
                    // Format unmigrated errors through Diagnostic system
                    Err(self.runtime_error_from_string(&err))
                }
            }
        }
    }

    fn run_inner(&mut self) -> Result<(), String> {
        let mut closure = self.frames[self.frame_index].closure.clone();
        let mut instructions: &[u8] = &closure.function.instructions;

        loop {
            let ip = self.frames[self.frame_index].ip;
            if ip >= instructions.len() {
                if self.frame_index > 0 {
                    let fn_name = "<function>";
                    return Err(format!(
                        "VM bug: IP {} overran instruction boundary ({} bytes) in function '{}' at frame depth {}",
                        ip,
                        instructions.len(),
                        fn_name,
                        self.frame_index,
                    ));
                }
                break;
            }

            let op = OpCode::from(instructions[ip]);
            if self.trace {
                self.trace_instruction(ip, op);
            }

            let frame_before = self.frame_index;
            // Track closure identity so continuation resume which leaves
            // frame_index unchanged numerically but swaps in a different frame
            // triggers an instruction-pointer refresh.
            let closure_ptr_before = Rc::as_ptr(&closure);
            let ip_delta = match self.dispatch_instruction(instructions, ip, op) {
                Ok(delta) => delta,
                Err(error) if self.debugger.is_some() => return Err(self.debug_on_error(error)),
                Err(error) => return Err(error),
            };
            self.apply_ip_delta(frame_before, ip_delta, None);

            let closure_changed =
                Rc::as_ptr(&self.frames[self.frame_index].closure) != closure_ptr_before;
            if self.frame_index != frame_before
                || matches!(op, OpCode::OpTailCall | OpCode::OpTailCallLong)
                || closure_changed
            {
                closure = self.frames[self.frame_index].closure.clone();
                instructions = &closure.function.instructions;
            }
        }
        Ok(())
    }

    fn execute_current_instruction(
        &mut self,
        invoke_target_frame: Option<usize>,
    ) -> Result<(), String> {
        let frame_index = self.frame_index;
        let ip = self.frames[frame_index].ip;
        let closure = self.frames[frame_index].closure.clone();
        let instructions: &[u8] = &closure.function.instructions;
        let op = OpCode::from(instructions[ip]);
        if self.trace {
            self.trace_instruction(ip, op);
        }

        let frame_before = self.frame_index;
        let ip_delta = match self.dispatch_instruction(instructions, ip, op) {
            Ok(delta) => delta,
            Err(error) if self.debugger.is_some() => return Err(self.debug_on_error(error)),
            Err(error) => return Err(error),
        };
        self.apply_ip_delta(frame_before, ip_delta, invoke_target_frame);
        Ok(())
    }

    #[inline(always)]
    fn apply_ip_delta(
        &mut self,
        frame_before: usize,
        ip_delta: usize,
        invoke_target_frame: Option<usize>,
    ) {
        if ip_delta == 0 {
            return;
        }

        match invoke_target_frame {
            None => {
                if self.frame_index > frame_before {
                    // New frame was pushed; advance caller frame IP.
                    self.frames[frame_before].ip += ip_delta;
                } else {
                    self.frames[self.frame_index].ip += ip_delta;
                }
            }
            Some(target) => {
                if self.frame_index > frame_before {
                    // New frame was pushed; advance caller frame IP.
                    self.frames[frame_before].ip += ip_delta;
                } else if self.frame_index == frame_before {
                    self.frames[self.frame_index].ip += ip_delta;
                } else if self.frame_index >= target {
                    // Deeper frame returned; advance resumed frame IP.
                    self.frames[self.frame_index].ip += ip_delta;
                }
                // If frame_index < target, target frame returned; do not advance caller IP.
            }
        }
    }

    fn build_array(&mut self, start: usize, end: usize) -> Value {
        // Move values out of stack to avoid Rc refcount overhead
        let mut elements = Vec::with_capacity(end - start);
        for cell in &mut self.stack[start..end] {
            let s = std::mem::replace(cell, slot::uninit());
            elements.push(slot::from_slot(s));
        }
        leak_detector::record_array();
        Value::Array(Rc::new(elements))
    }

    fn build_tuple(&mut self, start: usize, end: usize) -> Value {
        let mut elements = Vec::with_capacity(end - start);
        for cell in &mut self.stack[start..end] {
            let s = std::mem::replace(cell, slot::uninit());
            elements.push(slot::from_slot(s));
        }
        leak_detector::record_tuple();
        Value::Tuple(Rc::new(elements))
    }

    fn build_hash(&mut self, start: usize, end: usize) -> Result<Value, String> {
        let mut root = hamt::hamt_empty();
        let mut i = start;
        while i < end {
            let key = slot::from_slot(std::mem::replace(&mut self.stack[i], slot::uninit()));
            let value = slot::from_slot(std::mem::replace(&mut self.stack[i + 1], slot::uninit()));

            let hash_key = key
                .to_hash_key()
                .ok_or_else(|| format!("unusable as hash key: {}", key.type_name()))?;

            root = hamt::hamt_insert(&root, hash_key, value);
            i += 2;
        }
        leak_detector::record_hash();
        Ok(Value::HashMap(root))
    }

    fn current_frame(&self) -> &Frame {
        &self.frames[self.frame_index]
    }

    fn current_frame_mut(&mut self) -> &mut Frame {
        &mut self.frames[self.frame_index]
    }

    fn ensure_stack_capacity(&mut self, needed_top: usize) -> Result<(), String> {
        self.ensure_stack_capacity_with_headroom(needed_top, 0)
    }

    fn ensure_stack_capacity_with_headroom(
        &mut self,
        needed_top: usize,
        extra_headroom: usize,
    ) -> Result<(), String> {
        if needed_top <= self.stack.len() {
            return Ok(());
        }
        if needed_top > MAX_STACK_SIZE {
            return Err("stack overflow".to_string());
        }

        let target_top = needed_top.saturating_add(extra_headroom).min(MAX_STACK_SIZE);
        let mut new_len = self.stack.len().max(1);
        while new_len < target_top {
            let grow_15 = new_len + (new_len / 2);
            let grow_chunk = new_len.saturating_add(STACK_GROW_MIN_CHUNK);
            new_len = grow_15.max(grow_chunk).min(MAX_STACK_SIZE);
        }
        if new_len < needed_top {
            return Err("stack overflow".to_string());
        }

        self.stack.resize_with(new_len, slot::uninit);
        Ok(())
    }

    #[inline(always)]
    fn clear_stack_range(&mut self, new_sp: usize, old_sp: usize) {
        debug_assert!(new_sp <= old_sp);
        debug_assert!(old_sp <= self.stack.len());
        for cell in &mut self.stack[new_sp..old_sp] {
            let _ = std::mem::replace(cell, slot::uninit());
        }
        #[cfg(debug_assertions)]
        self.debug_assert_stack_invariant();
    }

    #[inline(always)]
    fn reset_sp(&mut self, new_sp: usize) -> Result<(), String> {
        if new_sp > MAX_STACK_SIZE {
            return Err("stack overflow".to_string());
        }
        if new_sp > self.stack.len() {
            self.ensure_stack_capacity(new_sp)?;
        }
        let old_sp = self.sp;
        if new_sp < old_sp {
            self.clear_stack_range(new_sp, old_sp);
        }
        self.sp = new_sp;
        #[cfg(debug_assertions)]
        self.debug_assert_stack_invariant();
        Ok(())
    }

    #[cfg(debug_assertions)]
    #[inline(always)]
    fn debug_assert_stack_invariant(&self) {
        // Dead stack slots may contain stale values until they are reused.
        // In debug mode, only enforce structural bounds to keep checks O(1).
        debug_assert!(self.sp <= self.stack.len());
    }

    #[inline(always)]
    fn push(&mut self, obj: Value) -> Result<(), String> {
        self.push_slot(slot::to_slot(obj))
    }

    #[inline(always)]
    fn push_slot(&mut self, slot: Slot) -> Result<(), String> {
        #[cfg(debug_assertions)]
        {
            debug_assert!(self.sp <= self.stack.len());
        }
        if self.sp < self.stack.len() {
            self.stack[self.sp] = slot;
            self.sp += 1;
            #[cfg(debug_assertions)]
            self.debug_assert_stack_invariant();
            return Ok(());
        }
        self.push_slow(slot)
    }

    #[cold]
    #[inline(never)]
    fn push_slow(&mut self, slot: Slot) -> Result<(), String> {
        self.ensure_stack_capacity(self.sp + 1)?;
        self.stack[self.sp] = slot;
        self.sp += 1;
        #[cfg(debug_assertions)]
        self.debug_assert_stack_invariant();
        Ok(())
    }

    fn push_frame(&mut self, frame: Frame) {
        // The caller is still at its call instruction here: the dispatch loop
        // moves it past the call only after this returns.
        let call_ip = self.frames[self.frame_index].ip;
        self.frame_index += 1;
        if self.frame_index >= self.frames.len() {
            self.frames.push(frame);
        } else {
            self.frames[self.frame_index] = frame;
        }
        if self.frame_index >= self.call_ips.len() {
            self.call_ips.resize(self.frame_index + 1, 0);
        }
        self.call_ips[self.frame_index] = call_ip;
        if self.debugger.is_some() {
            self.debug_note_push();
        }
    }

    fn pop_frame_return_slot(&mut self) -> usize {
        let return_slot = self.frames[self.frame_index].return_slot;
        self.frame_index -= 1;
        return_slot
    }

    #[inline(always)]
    fn pop(&mut self) -> Result<Value, String> {
        Ok(slot::from_slot(self.pop_slot()?))
    }

    #[inline(always)]
    fn pop_slot(&mut self) -> Result<Slot, String> {
        if self.sp == 0 {
            return Err("stack underflow".to_string());
        }
        self.sp -= 1;
        let slot = self.take_slot(self.sp);
        #[cfg(debug_assertions)]
        self.debug_assert_stack_invariant();
        Ok(slot)
    }

    /// Whether the value on top counts as true.
    #[inline(always)]
    fn top_is_truthy(&self) -> Result<bool, String> {
        if self.sp == 0 {
            return Err("stack underflow".to_string());
        }
        let top = &self.stack[self.sp - 1];
        if top.is_uninit() {
            return Err("read from uninitialized stack slot".to_string());
        }
        Ok(top.view().is_truthy())
    }

    fn pop_untracked(&mut self) -> Result<Value, String> {
        let value = self.pop()?;
        self.last_popped = slot::to_slot(Value::None);
        Ok(value)
    }

    #[inline(always)]
    fn discard_top(&mut self) -> Result<(), String> {
        if self.sp == 0 {
            return Err("stack underflow".to_string());
        }
        self.sp -= 1;
        // Drop the value in-place without the clear_stack_range loop overhead.
        // SAFETY: sp was > 0, so self.sp is now a valid index holding a live Slot.
        unsafe {
            let slot_ptr = self.stack.as_mut_ptr().add(self.sp);
            let _old = std::ptr::read(slot_ptr);
            std::ptr::write(slot_ptr, slot::uninit());
        }
        self.last_popped = slot::to_slot(Value::None);
        #[cfg(debug_assertions)]
        self.debug_assert_stack_invariant();
        Ok(())
    }

    fn pop_pair_untracked(&mut self) -> Result<(Value, Value), String> {
        if self.sp < 2 {
            return Err("stack underflow".to_string());
        }
        let new_sp = self.sp - 2;
        self.sp = new_sp;
        // Move both values out in one pass and overwrite dead slots with uninit.
        // SAFETY: old sp >= 2 guarantees both slots are initialized and in-bounds.
        let (left, right) = unsafe {
            let base = self.stack.as_mut_ptr().add(new_sp);
            let left = std::ptr::read(base);
            let right = std::ptr::read(base.add(1));
            std::ptr::write(base, slot::uninit());
            std::ptr::write(base.add(1), slot::uninit());
            (slot::from_slot(left), slot::from_slot(right))
        };
        self.last_popped = slot::to_slot(Value::None);
        #[cfg(debug_assertions)]
        self.debug_assert_stack_invariant();
        Ok((left, right))
    }

    // ── Stack/globals/constants accessor helpers ──────────────────────────────
    //
    // Use these in dispatch.rs and function_call.rs instead of direct indexing
    // to keep NanBox conversions in one place.

    /// Clone the Value at stack index `idx`.
    #[inline(always)]
    fn stack_get(&self, idx: usize) -> Value {
        slot::from_slot_ref(&self.stack[idx])
    }

    /// Store `v` at stack index `idx`.
    #[inline(always)]
    fn stack_set(&mut self, idx: usize, v: Value) {
        self.stack[idx] = slot::to_slot(v);
    }

    /// Take the Value at stack index `idx`, leaving `Uninit` in its place.
    #[inline(always)]
    fn stack_take(&mut self, idx: usize) -> Value {
        slot::from_slot(std::mem::replace(&mut self.stack[idx], slot::uninit()))
    }

    /// Take the slot at stack index `idx`, leaving `Uninit` in its place.
    #[inline(always)]
    fn take_slot(&mut self, idx: usize) -> Slot {
        std::mem::replace(&mut self.stack[idx], slot::uninit())
    }

    /// Copy the slot at stack index `idx`.
    #[inline(always)]
    fn copy_slot(&self, idx: usize) -> Slot {
        self.stack[idx].clone()
    }

    /// Look at the value at stack index `idx` without adding a reference.
    #[inline(always)]
    fn view(&self, idx: usize) -> SlotView<'_> {
        self.stack[idx].view()
    }

    /// The two inline integers at stack indices `left` and `right`, if both
    /// are.
    #[inline(always)]
    fn inline_ints(&self, left: usize, right: usize) -> Option<(i64, i64)> {
        Some((self.stack[left].as_inline_int()?, self.stack[right].as_inline_int()?))
    }

    /// Clone the Value at constants index `idx`.
    #[inline(always)]
    fn const_get(&self, idx: usize) -> Value {
        slot::from_slot(self.const_slot(idx))
    }

    #[inline(always)]
    fn const_slot(&self, idx: usize) -> Slot {
        if let Some(constants) = &self.shared_constants
            && let Some(value) = constants.get(idx)
        {
            return slot::to_slot(demote_value(value.clone()));
        }
        self.constants[idx].clone()
    }

    /// Read the `Value` currently stored at globals slot `idx` (the persistent
    /// session state, for a live REPL or tests). Returns `Value::None` for a slot
    /// that has never been written.
    pub fn read_global(&self, idx: usize) -> Value {
        self.global_get(idx)
    }

    /// Clone the Value at globals index `idx`.
    #[inline(always)]
    fn global_get(&self, idx: usize) -> Value {
        slot::from_slot(self.global_slot(idx))
    }

    #[inline(always)]
    fn global_slot(&self, idx: usize) -> Slot {
        if !self.global_overrides.get(idx).copied().unwrap_or(false)
            && let Some(globals) = &self.shared_globals
            && let Some(value) = globals.get(idx)
        {
            return slot::to_slot(demote_value(value.clone()));
        }
        self.globals[idx].clone()
    }

    /// Store `slot` at globals index `idx`.
    #[inline(always)]
    fn global_set(&mut self, idx: usize, slot: Slot) {
        self.mark_global_dirty(idx);
        self.globals[idx] = slot;
    }

    #[inline(always)]
    fn mark_global_dirty(&mut self, idx: usize) {
        if let Some(overridden) = self.global_overrides.get_mut(idx) {
            if !*overridden {
                self.global_dirty.push(idx);
            }
            *overridden = true;
        }
    }

    /// Returns the last popped value from the stack.
    ///
    /// After a program completes execution, this returns the final result.
    pub fn last_popped_stack_elem(&self) -> Value {
        slot::from_slot_ref(&self.last_popped)
    }

    /// Export this VM's constants pool as a `Vec<Value>`.
    ///
    /// Used by the LIR execution path to transfer CFG-compiled constants
    /// (prelude function closures) into the LIR VM.
    pub fn export_constants(&self) -> Vec<Value> {
        if let Some(constants) = &self.shared_constants {
            return constants.iter().cloned().map(demote_value).collect();
        }
        self.constants.iter().map(slot::from_slot_ref).collect()
    }

    /// Swap the VM's globals with an external `Vec<Value>` buffer.
    ///
    /// Used by incremental VM-driven workflows to persist globals across iterations without exposing
    /// the internal `Slot` type.
    pub fn swap_globals_values(&mut self, external: &mut [Value]) {
        // Convert VM slots -> Values into external, and external Values -> slots into VM.
        let vm_len = self.globals.len();
        let ext_len = external.len();
        // Ensure both have the same length (they should; both are GLOBALS_SIZE).
        debug_assert_eq!(vm_len, ext_len);

        // Swap element-by-element.
        for (g, e) in self.globals[..vm_len.min(ext_len)].iter_mut().zip(external.iter_mut()) {
            let vm_val = slot::from_slot(std::mem::replace(g, slot::uninit()));
            let ext_val = std::mem::replace(e, Value::None);
            *g = slot::to_slot(ext_val);
            *e = vm_val;
        }
        self.global_overrides.fill(true);
        self.global_dirty.clear();
    }
}

#[cfg(test)]
mod binary_ops_test;
#[cfg(test)]
mod comparison_ops_test;
#[cfg(test)]
mod dispatch_test;
#[cfg(test)]
mod function_call_test;
#[cfg(test)]
mod index_ops_test;
#[cfg(test)]
mod repl_chunk_test;
#[cfg(test)]
mod trace_test;
