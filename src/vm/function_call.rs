use std::rc::Rc;

use crate::diagnostics::NOT_A_FUNCTION;
use crate::runtime::RuntimeContext;
use crate::runtime::handler_frame::HandlerFrame;
use crate::runtime::value::format_value;
use crate::runtime::{closure::Closure, continuation::Continuation, frame::Frame, value::Value};

use super::VM;

// OpPerform instruction size: opcode (1) + const_idx (1) + arity (1) = 3 bytes.
// This constant is used during continuation resume to advance the captured frame's IP past OpPerform.
// We don't need it here since the IP is already advanced during capture, but kept for documentation.
const _OP_PERFORM_SIZE: usize = 3;

/// Where an invocation started, for unwinding it on an error.
#[derive(Clone, Copy)]
struct InvokeStart {
    sp: usize,
    frame_index: usize,
    handlers: usize,
}

impl VM {
    /// Capture a single frame's continuation piece as a freshly allocated
    /// `Value::Continuation`. Only the (effectively inert) `OpReturnCheck`
    /// opcode still uses this; `capture_to_boundary` goes through the pooled,
    /// `Rc`-free `capture_piece_pooled` instead.
    pub(super) fn capture_continuation_piece(
        &self,
        resume_slot: usize,
        advance_ip: usize,
    ) -> Value {
        let mut frame = self.frames[self.frame_index].clone();
        frame.ip += advance_ip;
        let entry_sp = frame.base_pointer;
        let stack: Vec<Value> =
            self.stack[entry_sp..resume_slot].iter().map(super::slot::from_slot_ref).collect();
        Value::Continuation(Rc::new(std::cell::RefCell::new(Continuation {
            frames: vec![frame],
            stack,
            sp: resume_slot,
            entry_sp,
            entry_frame_index: self.frame_index.saturating_sub(1),
            inner_handlers: vec![],
            state_marker: None,
            handler: None,
            evidence: None,
            in_place_marker: None,
            debug_serials: Vec::new(),
        })))
    }

    /// Capture the current frame's continuation piece into a `Continuation`
    /// shell pulled from the recycle pool (or a fresh one). No `Rc`/`RefCell`
    /// allocation — the piece is a transient consumed by `compose_pieces`.
    fn capture_piece_pooled(&mut self, resume_slot: usize, advance_ip: usize) -> Continuation {
        let frame_index = self.frame_index;
        let mut frame = self.frames[frame_index].clone();
        frame.ip += advance_ip;
        let entry_sp = frame.base_pointer;
        let mut shell = self.cont_pool.pop().unwrap_or_default();
        shell.frames.clear();
        shell.frames.push(frame);
        shell.stack.clear();
        // The caller drops these slots next, so their references move.
        shell.stack.extend(
            self.stack[entry_sp..resume_slot]
                .iter_mut()
                .map(|slot| super::slot::from_slot(std::mem::replace(slot, super::slot::uninit()))),
        );
        shell.sp = resume_slot;
        shell.entry_sp = entry_sp;
        shell.entry_frame_index = frame_index.saturating_sub(1);
        shell.inner_handlers.clear();
        shell.state_marker = None;
        shell.handler = None;
        shell.evidence = None;
        shell
    }

    /// Capture a delimited continuation from the current frame back to the
    /// boundary defined by `entry_frame_index` / `entry_sp`. Used by both
    /// `OpPerform` (handler boundary) and `FiberSleep`/`FiberSuspend`
    /// (proposal 0174 Phase 1b-vi-b₂.1: `Async.run_async` boundary).
    ///
    /// Mechanism: snapshot the current frame's post-perform IP via
    /// `capture_piece_pooled`, then unwind outer frames one-at-a-time,
    /// capturing one (pooled, `Rc`-free) piece per frame into `cont_pieces`,
    /// and finally compose them via `Continuation::compose_pieces` (single
    /// `Rc::new` for the result, recycling spent shells). The VM's stack
    /// pointer is reset to `entry_sp` on success so the caller can push a
    /// fresh result.
    pub(crate) fn capture_to_boundary(
        &mut self,
        entry_frame_index: usize,
        entry_sp: usize,
        top_ip_advance: usize,
        inner_handlers: Vec<HandlerFrame>,
        state_marker: Option<u32>,
    ) -> Result<Value, String> {
        self.cont_pieces.clear();
        let sp = self.sp;
        let piece = self.capture_piece_pooled(sp, top_ip_advance);
        self.cont_pieces.push(piece);
        while self.frame_index > entry_frame_index {
            let return_slot = self.pop_frame_return_slot();
            self.reset_sp(return_slot)?;
            if self.frame_index > entry_frame_index {
                let sp = self.sp;
                let piece = self.capture_piece_pooled(sp, 0);
                self.cont_pieces.push(piece);
            }
        }
        let composed = Continuation::compose_pieces(
            &mut self.cont_pieces,
            inner_handlers,
            state_marker,
            &mut self.cont_pool,
        )?;
        self.reset_sp(entry_sp)?;
        self.cont_pieces.clear();
        Ok(Value::Continuation(Rc::new(std::cell::RefCell::new(composed))))
    }

    #[inline]
    fn check_closure_contract_stack_args(
        &self,
        closure: &Closure,
        num_args: usize,
    ) -> Result<(), String> {
        let Some(contract) = closure.function.contract.as_ref() else {
            return Ok(());
        };
        let args_start = self.sp - num_args;
        let hidden_args = closure.function.num_parameters.saturating_sub(contract.params.len());
        for (index, maybe_expected) in contract.params.iter().enumerate() {
            let Some(expected) = maybe_expected.as_ref() else {
                continue;
            };
            let argument_index = index + hidden_args;
            if argument_index >= num_args {
                break;
            }
            let actual = self.view(args_start + argument_index);
            if !expected.matches_value(&actual, self) {
                let expected_name = expected.type_name();
                let actual_type = actual.type_name();
                let actual_value = format_value(&actual);
                return Err(self.runtime_type_error_enhanced(
                    &expected_name,
                    actual_type,
                    Some(&actual_value),
                ));
            }
        }
        Ok(())
    }

    #[inline]
    fn check_closure_contract_value_args(
        &self,
        closure: &Closure,
        args: &[Value],
    ) -> Result<(), String> {
        let Some(contract) = closure.function.contract.as_ref() else {
            return Ok(());
        };
        let hidden_args = closure.function.num_parameters.saturating_sub(contract.params.len());
        for (index, maybe_expected) in contract.params.iter().enumerate() {
            let Some(expected) = maybe_expected.as_ref() else {
                continue;
            };
            let Some(actual) = args.get(index + hidden_args) else {
                break;
            };
            if !expected.matches_value(actual, self) {
                let expected_name = expected.type_name();
                let actual_type = actual.type_name();
                let actual_value = format_value(actual);
                return Err(self.runtime_type_error_enhanced(
                    &expected_name,
                    actual_type,
                    Some(&actual_value),
                ));
            }
        }
        Ok(())
    }

    /// Leaves the frames, stack and handlers an invocation added, as an
    /// error from it does: a `handle` it entered never reached the code
    /// that uninstalls it.
    fn unwind_invoke_error(&mut self, start: InvokeStart) {
        while self.frame_index > start.frame_index {
            let return_slot = self.pop_frame_return_slot();
            let _ = self.reset_sp(return_slot);
        }
        let _ = self.reset_sp(start.sp);
        // As `OpEndHandle` does for each: the evidence goes back to what the
        // outermost of them replaced.
        if let Some(outermost) = self.handler_stack.get(start.handlers) {
            self.context.evidence = outermost.saved_evv.clone();
            self.handler_stack.truncate(start.handlers);
        }
    }

    pub(super) fn execute_call(&mut self, num_args: usize) -> Result<(), String> {
        let callee_idx = self.sp - 1 - num_args;

        // The frame takes over the slot's reference.
        match self.stack_take(callee_idx) {
            Value::Closure(closure) => self.call_closure(closure, num_args),
            other => Err(self.runtime_error_enhanced(&NOT_A_FUNCTION, &[other.type_name()])),
        }
    }

    pub(super) fn execute_call_self(&mut self, num_args: usize) -> Result<(), String> {
        let closure = self.current_frame().closure.clone();
        let args_start = self.sp - num_args;
        self.call_closure_with_return_slot(closure, num_args, args_start, args_start)
    }

    fn call_closure(&mut self, closure: Rc<Closure>, num_args: usize) -> Result<(), String> {
        let args_start = self.sp - num_args;
        self.call_closure_at_args_start(closure, num_args, args_start)
    }

    fn call_closure_at_args_start(
        &mut self,
        closure: Rc<Closure>,
        num_args: usize,
        args_start: usize,
    ) -> Result<(), String> {
        self.call_closure_with_return_slot(closure, num_args, args_start, args_start - 1)
    }

    fn call_closure_with_return_slot(
        &mut self,
        closure: Rc<Closure>,
        num_args: usize,
        args_start: usize,
        return_slot: usize,
    ) -> Result<(), String> {
        let mut num_args = num_args;
        if num_args > closure.function.num_parameters
            && closure
                .function
                .debug_info
                .as_ref()
                .and_then(|info| info.name.as_deref())
                .is_some_and(crate::types::class_env::is_generated_instance_method)
        {
            let expected = closure.function.num_parameters;
            let extras = num_args - expected;
            if expected > 0 {
                for i in 1..expected {
                    self.stack[args_start + i] = self.copy_slot(args_start + extras + i);
                }
                self.reset_sp(self.sp - extras)?;
                num_args = expected;
            }
        }
        if num_args != closure.function.num_parameters {
            return Err(format!(
                "wrong number of arguments: want={}, got={}",
                closure.function.num_parameters, num_args
            ));
        }
        self.check_closure_contract_stack_args(&closure, num_args)?;
        let frame = Frame::new_with_return_slot(closure, args_start, return_slot);
        let num_locals = frame.closure.function.num_locals;
        let max_stack = frame.closure.function.max_stack;
        self.push_frame(frame);
        self.ensure_stack_capacity_with_headroom(
            self.sp + max_stack,
            super::STACK_PREGROW_HEADROOM,
        )?;
        self.sp += num_locals;
        Ok(())
    }

    pub(super) fn execute_tail_call(&mut self, num_args: usize) -> Result<(), String> {
        if self.profiling {
            self.exit_cost_centre();
        }
        let callee_idx = self.sp - 1 - num_args;
        match self.stack_take(callee_idx) {
            Value::Closure(closure) => self.tail_call_closure(closure, num_args),
            other => Err(self.runtime_error_enhanced(&NOT_A_FUNCTION, &[other.type_name()])),
        }
    }

    fn tail_call_closure(&mut self, closure: Rc<Closure>, num_args: usize) -> Result<(), String> {
        if num_args != closure.function.num_parameters {
            return Err(format!(
                "wrong number of arguments: want={}, got={}",
                closure.function.num_parameters, num_args
            ));
        }
        self.check_closure_contract_stack_args(&closure, num_args)?;
        if self.debugger.is_some() {
            self.debug_note_tail_call();
        }

        self.restart_frame(num_args, closure.function.max_stack, closure.function.num_locals)?;
        self.current_frame_mut().closure = closure;
        Ok(())
    }

    /// A tail call from the running function to itself.
    ///
    /// @KI-278: it doesn't check the arguments against the function's
    /// contract. The first call did that, and a turn passes what the typed
    /// program computed from checked values. The check takes time on every
    /// turn, and for a list it takes as long as the list.
    pub(super) fn execute_tail_call_self(&mut self, num_args: usize) -> Result<(), String> {
        if self.profiling {
            self.exit_cost_centre();
        }
        let function = &self.current_frame().closure.function;
        let (parameters, max_stack, num_locals) =
            (function.num_parameters, function.max_stack, function.num_locals);
        if num_args != parameters {
            return Err(format!("wrong number of arguments: want={parameters}, got={num_args}"));
        }
        if self.debugger.is_some() {
            self.debug_note_tail_call();
        }
        self.restart_frame(num_args, max_stack, num_locals)
    }

    /// Moves the arguments on top of the stack into the current frame's first
    /// slots, and goes to its first instruction.
    fn restart_frame(
        &mut self,
        num_args: usize,
        max_stack: usize,
        num_locals: usize,
    ) -> Result<(), String> {
        let base_pointer = self.current_frame().base_pointer;
        let first_arg = self.sp - num_args;
        // An argument is never below its parameter's slot, so writing the
        // parameters in order can't lose one that is still to be moved.
        debug_assert!(base_pointer <= first_arg);
        for i in 0..num_args {
            self.stack.swap(base_pointer + i, first_arg + i);
        }
        self.ensure_stack_capacity_with_headroom(
            base_pointer + max_stack,
            super::STACK_PREGROW_HEADROOM,
        )?;
        self.reset_sp(base_pointer + num_locals)?;
        self.current_frame_mut().ip = 0;
        Ok(())
    }

    pub(super) fn push_closure(
        &mut self,
        const_index: usize,
        num_free: usize,
    ) -> Result<(), String> {
        let const_val = self.const_get(const_index);
        match &const_val {
            Value::Function(func) => {
                let func = func.clone();
                let mut free = Vec::with_capacity(num_free);
                for i in 0..num_free {
                    free.push(self.stack_take(self.sp - num_free + i));
                }
                self.reset_sp(self.sp - num_free)?;
                let closure = Closure::new(func, free);
                self.push(Value::Closure(Rc::new(closure)))
            }
            _ => Err("not a function".to_string()),
        }
    }

    /// Resume a captured continuation.
    ///
    /// Called from the OpCall dispatch when the callee is `Value::Continuation`.
    /// `num_args` must be 1 (the resume value) or 2 for parameterized
    /// handlers (`resume_value`, `next_state`).
    ///
    /// A tail-position resume whose handler is still installed transfers
    /// control to the continuation where it was captured. Any other resume
    /// runs the continuation on top of the frame that called it
    /// (`resume_on_top`), as a call does.
    pub(super) fn execute_resume(
        &mut self,
        num_args: usize,
        caller_ip_advance: Option<usize>,
    ) -> Result<(), String> {
        if num_args != 1 && num_args != 2 {
            return Err(format!("resume expects 1 or 2 arguments, got {}", num_args));
        }
        let return_slot =
            self.sp.checked_sub(1 + num_args).ok_or_else(|| "stack underflow".to_string())?;
        let next_state = if num_args == 2 { Some(self.pop_untracked()?) } else { None };
        let resume_val = self.pop_untracked()?;
        let cont_val = self.pop_untracked()?; // the callee (Continuation)

        let cont_rc = match cont_val {
            Value::Continuation(rc) => rc,
            _ => unreachable!("execute_resume called with non-Continuation callee"),
        };
        // @KI-243: a parameterized clause run in place resumes by setting its
        // handler's state and returning `v`, the perform's value.
        let in_place_marker = cont_rc.borrow().in_place_marker;
        if let Some(marker) = in_place_marker {
            let next_state = next_state.ok_or_else(|| {
                "parameterized handler resume expects next state argument".to_string()
            })?;
            let handler =
                self.handler_stack.iter_mut().rfind(|h| h.marker == marker).ok_or_else(|| {
                    "parameterized handler resume could not find handler frame".to_string()
                })?;
            handler.state = Some(next_state);
            let slot = match caller_ip_advance {
                Some(advance) => {
                    self.frames[self.frame_index].ip += advance;
                    return_slot
                }
                None => {
                    let slot = self.pop_frame_return_slot();
                    self.leave_resume_boundaries();
                    slot
                }
            };
            self.reset_sp(slot)?;
            return self.push(resume_val);
        }

        // Sole-owner fast path: move the `Continuation` out of its `Rc` and
        // reuse its buffers. Only a multi-shot resume (the captured value is
        // still aliased elsewhere) needs the deep clone. The emptied shell is
        // recycled into `cont_pool` below.
        let mut cont_shell = match Rc::try_unwrap(cont_rc) {
            Ok(cell) => cell.into_inner(),
            Err(rc) => rc.borrow().clone(),
        };
        let evidence = cont_shell.evidence.take();
        let handler = cont_shell.handler.take();
        let captured_at = handler
            .as_ref()
            .map(|h| (h.marker, h.entry_frame_index, h.entry_sp, h.entry_handler_stack_len));
        // @KI-237: a non-tail resume runs its frames on top of the caller's,
        // not in a loop of its own over the frames it was captured above: a
        // perform there to a handler further out captures through the caller
        // like through any frame. @KI-225: so does a resume whose handler is
        // gone, its clause having returned.
        if let Some(handler) = handler {
            let installed = self.handler_stack.iter().any(|h| h.marker == handler.marker);
            if caller_ip_advance.is_some() || !installed {
                let ran = self.resume_on_top(
                    &mut cont_shell,
                    handler,
                    evidence.unwrap_or_default(),
                    resume_val,
                    next_state,
                    return_slot,
                    caller_ip_advance,
                );
                if self.cont_pool.len() < crate::runtime::continuation::CONT_POOL_CAP {
                    self.cont_pool.push(cont_shell);
                }
                return ran;
            }
        } else if caller_ip_advance.is_some() {
            return Err("non-tail resume of a continuation without its handler".to_string());
        }
        // @KI-227: the frames run under the evidence they were captured
        // with. An inner `handle` that ended during an earlier resume of the
        // same continuation took its entry out of the current evidence, and
        // its frame goes back on `handler_stack` below. A fiber's
        // continuation carries none.
        if let Some(captured) = evidence {
            self.context.evidence = captured;
        }
        let mut entry_frame_index = cont_shell.entry_frame_index;
        let mut entry_sp = cont_shell.entry_sp;
        let mut captured_sp = cont_shell.sp;
        let state_marker = cont_shell.state_marker;
        let mut frames = std::mem::take(&mut cont_shell.frames);
        let mut stack = std::mem::take(&mut cont_shell.stack);
        let mut inner_handlers = std::mem::take(&mut cont_shell.inner_handlers);
        let debug_serials = std::mem::take(&mut cont_shell.debug_serials);

        // @KI-248: a resume that ran this handler's frames on top of another
        // frame moved the handler, but not this continuation, captured
        // before, which still holds the positions it had. The frames go
        // where the handler is now, or they land on the frames below it.
        if let Some((marker, frame, sp, handlers)) = captured_at
            && let Some(installed) = self.handler_stack.iter().rfind(|h| h.marker == marker)
            && (installed.entry_frame_index, installed.entry_sp, installed.entry_handler_stack_len)
                != (frame, sp, handlers)
        {
            let (to_frame, to_sp, to_handlers) = (
                installed.entry_frame_index,
                installed.entry_sp,
                installed.entry_handler_stack_len,
            );
            entry_frame_index = moved(entry_frame_index, frame, to_frame)?;
            entry_sp = moved(entry_sp, sp, to_sp)?;
            captured_sp = moved(captured_sp, sp, to_sp)?;
            for f in &mut frames {
                f.base_pointer = moved(f.base_pointer, sp, to_sp)?;
                f.return_slot = moved(f.return_slot, sp, to_sp)?;
            }
            for inner in &mut inner_handlers {
                inner.entry_frame_index = moved(inner.entry_frame_index, frame, to_frame)?;
                inner.entry_sp = moved(inner.entry_sp, sp, to_sp)?;
                inner.entry_handler_stack_len =
                    moved(inner.entry_handler_stack_len, handlers, to_handlers)?;
            }
        }

        // Unwind all frames above the handler boundary.
        // On background worker VMs the `frames` vec starts with a single
        // placeholder entry (index 0).  If the continuation was captured on a
        // different thread whose call stack was deeper, `entry_frame_index`
        // may exceed `frames.len() - 1`.  Pad with clones of the root frame
        // so that `self.frames[entry_frame_index]` is a valid slot before the
        // `push_frame` loop below increments past it.
        while self.frames.len() <= entry_frame_index {
            let pad = self.frames[0].clone();
            self.frames.push(pad);
        }
        self.frame_index = entry_frame_index;

        // Reset stack to handler boundary.
        self.reset_sp(entry_sp)?;

        // Restore inner handlers that were nested inside the captured region.
        for h in inner_handlers.drain(..) {
            self.handler_stack.push(h);
        }

        if let Some(state_marker) = state_marker {
            let next_state = next_state.ok_or_else(|| {
                "parameterized handler resume expects next state argument".to_string()
            })?;
            let handler =
                self.handler_stack.iter_mut().rfind(|h| h.marker == state_marker).ok_or_else(
                    || "parameterized handler resume could not find handler frame".to_string(),
                )?;
            handler.state = Some(next_state);
        } else if next_state.is_some() {
            return Err("non-parameterized resume received next state argument".to_string());
        }

        // Restore the captured stack slice.
        let stack_len = stack.len();
        self.ensure_stack_capacity(entry_sp + stack_len + 1)?;
        for (i, v) in stack.drain(..).enumerate() {
            self.stack_set(entry_sp + i, v);
        }

        // Place the resume value at the position corresponding to the result
        // of the perform expression (= captured_sp, right after the saved stack).
        self.stack_set(captured_sp, resume_val);
        self.sp = captured_sp + 1;

        // Restore captured frames above the handler boundary. Each caller
        // was captured past its call instruction; its call is the
        // instruction before that.
        for frame in frames.drain(..) {
            self.push_frame(frame);
            let below = self.frame_index - 1;
            if below > entry_frame_index {
                self.call_ips[self.frame_index] = self.frames[below].ip.saturating_sub(1);
            }
        }

        // Recycle the now-empty continuation shell (capacities retained) for
        // the next capture, so steady-state park/resume stays allocation-free.
        cont_shell.frames = frames;
        cont_shell.stack = stack;
        cont_shell.inner_handlers = inner_handlers;
        if self.cont_pool.len() < crate::runtime::continuation::CONT_POOL_CAP {
            self.cont_pool.push(cont_shell);
        }

        if self.debugger.is_some() {
            self.debug_note_resumed(entry_frame_index, &debug_serials)?;
        }
        Ok(())
    }

    /// Runs a continuation on top of the frame that called `resume`, as a
    /// call does (KI-237), and as a deep handler's resume does, with its
    /// handler put back around it (KI-225).
    ///
    /// A copy of the handler goes on the handler stack, marked
    /// `resume_boundary` and entered at the calling frame, with the
    /// caller's evidence to restore. The handlers installed inside the
    /// continuation go above it, then the evidence at the perform, the
    /// stack slice and the frames, every position moved by the same amount.
    /// The dispatch loop carries on in the top frame. When a frame returns
    /// into the caller (`leave_resume_boundaries`), the copy comes off and
    /// the returned value is what `resume` gives. A perform in the frames to
    /// the resumed handler finds the copy; one to a handler further out
    /// captures through the caller's frame like through any other. A
    /// `resume` in tail position first returns from the caller's frame, so
    /// the continuation's value goes where the caller's would.
    #[allow(clippy::too_many_arguments)]
    fn resume_on_top(
        &mut self,
        cont: &mut Continuation,
        mut handler: HandlerFrame,
        evidence: crate::runtime::evidence::EvidenceVector,
        resume_val: Value,
        next_state: Option<Value>,
        return_slot: usize,
        caller_ip_advance: Option<usize>,
    ) -> Result<(), String> {
        // The `resume` call, where the caller shows while the frames run.
        let call_ip = self.frames[self.frame_index].ip;
        let base_sp = match caller_ip_advance {
            Some(advance) => {
                self.frames[self.frame_index].ip += advance;
                return_slot
            }
            None => self.pop_frame_return_slot(),
        };
        let base_frame = self.frame_index;
        // Positions move with the handler's entry: the captured stack starts
        // at the outermost frame's base, above the slot that frame returns to.
        let (entry_frame, entry_sp) = (cont.entry_frame_index, handler.entry_sp);
        let saved_handlers = self.handler_stack.len();

        let handlers_from = handler.entry_handler_stack_len;
        handler.entry_frame_index = base_frame;
        handler.entry_sp = base_sp;
        handler.entry_handler_stack_len = saved_handlers;
        let installed_over = std::mem::replace(
            &mut handler.saved_evv,
            std::mem::replace(&mut self.context.evidence, evidence),
        );
        handler.resume_boundary = true;
        if cont.state_marker == Some(handler.marker) {
            handler.state = Some(next_state.ok_or_else(|| {
                "parameterized handler resume expects next state argument".to_string()
            })?);
        } else if next_state.is_some() {
            return Err("non-parameterized resume received next state argument".to_string());
        }
        // @KI-238: the handles in the continuation run in the context of
        // this resume, as native re-entries rebuild them: the resumed
        // handler over the caller's evidence, and each one inside it over
        // the one outside, so an arm that runs in place reaches the handlers
        // around the resume, not those around the capture. A bare in-place
        // boundary doesn't say which arm it serves, so with one the captured
        // evidence stays. Resumed over the evidence the handle was installed
        // over, the captured evidence is what a rebuild would make, as
        // Koka's `evv-eq` finds, so it stays too.
        let rebuild = !handler.saved_evv.is_same(&installed_over)
            && cont.inner_handlers.iter().all(|inner| inner.marker != 0);
        let mut running = rebuild.then(|| {
            handler.saved_evv.insert(handler.effect, handler.marker, handler.arms.clone())
        });
        self.handler_stack.push(handler);
        for mut inner in cont.inner_handlers.drain(..) {
            inner.entry_frame_index = moved(inner.entry_frame_index, entry_frame, base_frame)?;
            inner.entry_sp = moved(inner.entry_sp, entry_sp, base_sp)?;
            inner.entry_handler_stack_len =
                moved(inner.entry_handler_stack_len, handlers_from, saved_handlers)?;
            if let Some(outside) = running.take() {
                running = Some(outside.insert(inner.effect, inner.marker, inner.arms.clone()));
                inner.saved_evv = outside;
            }
            self.handler_stack.push(inner);
        }
        if let Some(running) = running {
            self.context.evidence = running;
        }

        let captured_sp = moved(cont.sp, entry_sp, base_sp)?;
        let stack_base = moved(cont.entry_sp, entry_sp, base_sp)?;
        self.reset_sp(base_sp)?;
        self.ensure_stack_capacity(captured_sp + 1)?;
        for slot in base_sp..stack_base {
            self.stack_set(slot, Value::None);
        }
        for (i, v) in cont.stack.drain(..).enumerate() {
            self.stack_set(stack_base + i, v);
        }
        self.stack_set(captured_sp, resume_val);
        self.sp = captured_sp + 1;

        for mut frame in cont.frames.drain(..) {
            frame.base_pointer = moved(frame.base_pointer, entry_sp, base_sp)?;
            frame.return_slot = moved(frame.return_slot, entry_sp, base_sp)?;
            self.push_frame(frame);
            let below = self.frame_index - 1;
            if below > base_frame {
                self.call_ips[self.frame_index] = self.frames[below].ip.saturating_sub(1);
            } else if caller_ip_advance.is_some() {
                self.call_ips[self.frame_index] = call_ip;
            }
        }
        let debug_serials = std::mem::take(&mut cont.debug_serials);
        if self.debugger.is_some() {
            self.debug_cover_suspension(base_frame, &debug_serials);
            self.debug_note_resumed(base_frame, &debug_serials)?;
        }
        Ok(())
    }

    /// Takes off the handler copies a `resume` put back above the frame
    /// being returned into, as `OpEndHandle` does for a `handle`: the
    /// continuation they covered has returned (KI-237).
    #[inline(always)]
    pub(super) fn leave_resume_boundaries(&mut self) {
        while let Some(top) = self.handler_stack.last()
            && top.resume_boundary
            && top.entry_frame_index == self.frame_index
        {
            if let Some(handler) = self.handler_stack.pop() {
                self.context.evidence = handler.saved_evv;
            }
            if self.debugger.is_some() {
                self.debug_uncover_suspensions(self.frame_index);
            }
        }
    }

    /// Runs `body`, a dispatch loop nested inside an instruction of the
    /// top-level loop, counted so the debugger knows not to checkpoint in it.
    #[inline]
    fn nested<T>(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        self.nested_runs += 1;
        let result = body(self);
        self.nested_runs -= 1;
        result
    }

    /// Invokes a callable Value (closure or Flow function) with the given arguments
    /// and returns the result synchronously.
    ///
    /// Used by higher-order Flow functions (map, filter, fold) to call user-provided
    /// functions from within the Flow function implementation.
    pub fn invoke_value(&mut self, callee: Value, args: Vec<Value>) -> Result<Value, String> {
        match callee {
            Value::Closure(closure) => {
                let start = InvokeStart {
                    sp: self.sp,
                    frame_index: self.frame_index,
                    handlers: self.handler_stack.len(),
                };
                let num_args = args.len();
                if num_args != closure.function.num_parameters {
                    return Err(format!(
                        "wrong number of arguments: want={}, got={}",
                        closure.function.num_parameters, num_args
                    ));
                }
                self.check_closure_contract_value_args(&closure, &args)?;

                // Push the closure onto the stack (callee slot)
                self.push(Value::Closure(closure.clone()))?;

                // Push arguments onto the stack
                for arg in args {
                    self.push(arg)?;
                }

                // Push a new frame
                let frame = Frame::new(closure, self.sp - num_args);
                let num_locals = frame.closure.function.num_locals;
                let max_stack = frame.closure.function.max_stack;
                self.push_frame(frame);
                self.ensure_stack_capacity_with_headroom(
                    self.sp + max_stack,
                    super::STACK_PREGROW_HEADROOM,
                )?;
                self.sp += num_locals;

                // Track frame index so we know when the closure returns
                let target_frame_index = self.frame_index;

                // Run the dispatch loop until this frame returns
                self.nested(|vm| {
                    while vm.frame_index >= target_frame_index {
                        if vm.frame_index == target_frame_index
                            && vm.current_frame().ip >= vm.current_frame().instructions().len()
                        {
                            vm.unwind_invoke_error(start);
                            return Err("callable exited without return".to_string());
                        }
                        if let Err(err) = vm.execute_current_instruction(Some(target_frame_index)) {
                            vm.unwind_invoke_error(start);
                            return Err(err);
                        }
                    }
                    Ok(())
                })?;

                // The return value is on the stack (pushed by OpReturnValue/OpReturn)
                self.pop()
            }
            _ => Err(format!("not callable: {}", callee.type_name())),
        }
    }

    #[inline]
    fn invoke_closure_arity1(&mut self, closure: Rc<Closure>, arg: Value) -> Result<Value, String> {
        if closure.function.num_parameters != 1 {
            return Err(format!(
                "wrong number of arguments: want={}, got=1",
                closure.function.num_parameters
            ));
        }
        self.check_closure_contract_value_args(&closure, std::slice::from_ref(&arg))?;

        self.push(Value::Closure(closure.clone()))?;
        self.push(arg)?;

        let frame = Frame::new(closure, self.sp - 1);
        let num_locals = frame.closure.function.num_locals;
        let max_stack = frame.closure.function.max_stack;
        self.push_frame(frame);
        self.ensure_stack_capacity_with_headroom(
            self.sp + max_stack,
            super::STACK_PREGROW_HEADROOM,
        )?;
        self.sp += num_locals;

        let target_frame_index = self.frame_index;
        self.nested(|vm| {
            while vm.frame_index >= target_frame_index {
                if vm.frame_index == target_frame_index
                    && vm.current_frame().ip >= vm.current_frame().instructions().len()
                {
                    return Err("callable exited without return".to_string());
                }
                vm.execute_current_instruction(Some(target_frame_index))?;
            }
            Ok(())
        })?;

        self.pop()
    }

    #[inline]
    fn invoke_closure_arity2(
        &mut self,
        closure: Rc<Closure>,
        left: Value,
        right: Value,
    ) -> Result<Value, String> {
        if closure.function.num_parameters != 2 {
            return Err(format!(
                "wrong number of arguments: want={}, got=2",
                closure.function.num_parameters
            ));
        }
        let args = [left.clone(), right.clone()];
        self.check_closure_contract_value_args(&closure, &args)?;

        self.push(Value::Closure(closure.clone()))?;
        self.push(left)?;
        self.push(right)?;

        let frame = Frame::new(closure, self.sp - 2);
        let num_locals = frame.closure.function.num_locals;
        let max_stack = frame.closure.function.max_stack;
        self.push_frame(frame);
        self.ensure_stack_capacity_with_headroom(
            self.sp + max_stack,
            super::STACK_PREGROW_HEADROOM,
        )?;
        self.sp += num_locals;

        let target_frame_index = self.frame_index;
        self.nested(|vm| {
            while vm.frame_index >= target_frame_index {
                if vm.frame_index == target_frame_index
                    && vm.current_frame().ip >= vm.current_frame().instructions().len()
                {
                    return Err("callable exited without return".to_string());
                }
                vm.execute_current_instruction(Some(target_frame_index))?;
            }
            Ok(())
        })?;

        self.pop()
    }
}

impl RuntimeContext for VM {
    fn invoke_value(&mut self, callee: Value, args: Vec<Value>) -> Result<Value, String> {
        VM::invoke_value(self, callee, args)
    }

    fn vm_task_spawn(&mut self, action: Value) -> Result<i64, String> {
        self.spawn_vm_task(action)
    }

    fn vm_task_spawn_move(&mut self, action: Value) -> Result<i64, String> {
        self.spawn_vm_task_move(action)
    }

    fn vm_task_blocking_join(&mut self, id: i64) -> Result<Value, String> {
        super::task::blocking_join(id)
    }

    fn vm_task_cancel(&mut self, id: i64) -> Result<(), String> {
        super::task::cancel(id)
    }

    fn invoke_base_function_borrowed(
        &mut self,
        _base_fn_index: usize,
        _args: &[&Value],
    ) -> Result<Value, String> {
        Err("invoke_base_function_borrowed is deprecated; base functions are now compiled from lib/Flow/".to_string())
    }

    #[inline]
    fn invoke_unary_value(&mut self, callee: &Value, arg: Value) -> Result<Value, String> {
        match callee {
            Value::Closure(closure) => self.invoke_closure_arity1(closure.clone(), arg),
            other => Err(format!("not callable: {}", other.type_name())),
        }
    }

    #[inline]
    fn invoke_binary_value(
        &mut self,
        callee: &Value,
        left: Value,
        right: Value,
    ) -> Result<Value, String> {
        match callee {
            Value::Closure(closure) => self.invoke_closure_arity2(closure.clone(), left, right),
            other => Err(format!("not callable: {}", other.type_name())),
        }
    }

    fn callable_contract<'a>(
        &'a self,
        callee: &'a Value,
    ) -> Option<&'a crate::runtime::function_contract::FunctionContract> {
        match callee {
            Value::Closure(closure) => closure.function.contract.as_ref(),
            _ => None,
        }
    }

    // ── Fiber-suspend hooks (proposal 0174 Phase 1b-vi-b₂.1) ────────────

    fn current_frame_index(&self) -> usize {
        self.frame_index
    }

    fn current_sp(&self) -> usize {
        self.sp
    }

    fn capture_to_fiber_boundary(
        &mut self,
        entry_frame_index: usize,
        entry_sp: usize,
    ) -> Result<Value, String> {
        // No inner handlers between the FiberSleep site and the
        // FiberRunAsync boundary — we don't track them on the fiber path.
        // No state marker — fibers don't run a parameterized handler.
        // top_ip_advance = 3: skip past the `OpPrimOp` instruction (opcode
        // + primop_id + arity = 3 bytes). The arm is called from inside
        // `execute_primop_opcode` which has not yet returned, so the
        // frame's IP still points at the OpPrimOp; on resume we want to
        // continue at the next instruction, not re-execute the primop.
        let serials = if self.debugger.is_some() {
            self.debug_call_serials(entry_frame_index)
        } else {
            Vec::new()
        };
        let cont = self.capture_to_boundary(entry_frame_index, entry_sp, 3, vec![], None)?;
        if !serials.is_empty()
            && let Value::Continuation(continuation) = &cont
        {
            continuation.borrow_mut().debug_serials = serials;
        }
        Ok(cont)
    }

    fn debug_idle(&mut self) -> Result<(), String> {
        if self.debugger.is_none() {
            return Ok(());
        }
        self.debug_pause_idle()
    }

    fn vm_worker_shared_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        self.worker_shared_state()
            .ok()
            .map(|shared| Box::new(shared) as Box<dyn std::any::Any + Send>)
    }

    fn resume_from_dispatch(&mut self, cont: Value, resume_val: Value) -> Result<Value, String> {
        let entry_frame_index = self.frame_index;
        // execute_resume pops [cont, resume_val] off the stack and splices
        // the captured frames back on top.
        self.push(cont)?;
        self.push(resume_val)?;
        if let Some(state) = self.debugger.as_mut() {
            state.control.resuming_fiber = true;
        }
        self.execute_resume(1, None)?;
        // Drive the interpreter loop until the captured frames return.
        // Mirrors invoke_value's tail (lines 564–571) so we get a final
        // result on the stack top.
        self.nested(|vm| {
            while vm.frame_index > entry_frame_index {
                if vm.current_frame().ip >= vm.current_frame().instructions().len() {
                    return Err("resumed continuation exited without return".to_string());
                }
                vm.execute_current_instruction(Some(entry_frame_index + 1))?;
            }
            Ok(())
        })?;
        self.pop()
    }
}

/// A position of a continuation's, captured above `from`, moved to lie as
/// far above `to`. A resume that runs the continuation somewhere else moves
/// every position it holds this way.
fn moved(value: usize, from: usize, to: usize) -> Result<usize, String> {
    value
        .checked_sub(from)
        .map(|offset| offset + to)
        .ok_or_else(|| "resumed continuation holds a position below its boundary".into())
}
