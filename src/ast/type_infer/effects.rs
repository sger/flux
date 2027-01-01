use crate::ast::type_infer::constraint::Constraint;

use super::*;

/// The effects a function or lambda body may have.
#[derive(Debug, Clone)]
pub(super) struct AmbientEffects {
    pub(super) row: InferEffectRow,
    /// Whether a call that needs more is reported where it is. A function
    /// without a `with` leaves its calls by name to the compiler's own check.
    pub(super) is_declared: bool,
}

impl AmbientEffects {
    /// The effects a `with` or an expected type gives a body.
    pub(super) fn declared(row: InferEffectRow) -> Self {
        Self { row, is_declared: true }
    }
}

/// A body being inferred.
struct AmbientFrame {
    effects: AmbientEffects,
    /// How many handlers were open around the body. Those run where the
    /// function was made, not where it is called.
    outer_handlers: usize,
    /// What the body's calls and performs need, less what the handlers inside
    /// it provide.
    needs: Vec<BodyNeed>,
}

pub(super) struct BodyNeed {
    row: InferEffectRow,
    handled: Vec<Identifier>,
    span: Span,
}

/// @KI-272: the effects of calls through function values, which no other
/// check sees: the compiler's looks a callee up by its name.
#[derive(Default)]
pub(super) struct EffectChecks {
    /// The bodies being inferred, innermost last.
    ambient: Vec<AmbientFrame>,
    pending: Vec<PendingEffectCheck>,
    /// The `|e`s of the signatures around the current body. Only a caller
    /// chooses what one stands for.
    signature_rows: Vec<(TypeVarId, Identifier)>,
    /// What the last body inferred needs, for [`InferCtx::inferred_row`].
    body_needs: Vec<BodyNeed>,
    /// Calls already reported: a body can be inferred more than once.
    reported: HashSet<Span>,
}

struct PendingEffectCheck {
    required: InferEffectRow,
    available: InferEffectRow,
    span: Span,
    /// Whether the callee is a function value. The compiler reports what a
    /// call by name lacks of the effects its callee lists, but it can't see all
    /// that a `|e` stands for: `apply(\() -> g())`.
    is_function_value: bool,
    /// Whether the call is in a class's or an instance's method.
    is_in_method: bool,
}

/// Where a function's own entries in [`EffectChecks`] start.
pub(super) struct EffectCheckWindow {
    pending: usize,
    signature_rows: usize,
    /// Whether the function is an `intrinsic fn`. Its signature is trusted:
    /// nothing else says what its primop does.
    is_intrinsic: bool,
    /// Whether it is an instance's method, or a class's default one.
    is_method: bool,
}

impl<'a> InferCtx<'a> {
    /// Infer an [`InferEffectRow`] from parsed effect annotations.
    ///
    /// This helper is the AST/type-inference entrypoint for converting a list
    /// of parsed [`EffectExpr`] nodes (for example from `fn ... with ...`) into
    /// the canonical row representation used by HM inference and row unification.
    ///
    /// Behavior:
    /// - Collects and normalizes all concrete effect names from `effects`.
    /// - Resolves symbolic row variables through `row_var_env` so the same
    ///   source-level row variable always maps to the same [`TypeVarId`] within
    ///   this inference context.
    /// - Allocates fresh row-variable ids using `row_var_counter` when a symbol
    ///   appears for the first time.
    /// - Produces a closed row when no row-variable is present, otherwise an open
    ///   row whose tail is the last row-variable encountered in `effects`.
    ///
    /// Parameters:
    /// - `effects`: parsed effect expressions for the current annotation site.
    /// - `row_var_env`: per-site/per-scope mapping from symbolic row variables
    ///   to canonical row-variable ids.
    /// - `row_var_counter`: monotonic allocator for fresh row-variable ids.
    ///
    /// This function intentionally delegates construction details to
    /// [`InferEffectRow::from_effect_exprs`] so row-shape policy stays
    /// centralized.
    ///
    /// # Examples
    ///
    /// ```text
    /// // In a function annotation like: fn f() with io, e
    /// // `effects` contains parsed nodes for `io` and row variable `e`.
    /// let mut row_var_env = HashMap::new();
    /// let mut row_var_counter = 100;
    /// let row = InferCtx::infer_effect_row(&effects, &mut row_var_env, &mut row_var_counter);
    ///
    /// assert!(row.concrete().contains(&io_symbol));
    /// assert!(row.tail().is_some()); // open row due to `e`
    /// ```
    pub(super) fn infer_effect_row(
        &mut self,
        effects: &[EffectExpr],
        row_var_env: &mut HashMap<Identifier, TypeVarId>,
    ) -> InferEffectRow {
        let mut row_var_counter = self.env.counter;
        let expanded_effects: Vec<EffectExpr> =
            effects.iter().map(|effect| effect.expand_aliases(&self.effect_row_aliases)).collect();
        let result =
            InferEffectRow::from_effect_exprs(&expanded_effects, row_var_env, &mut row_var_counter);
        self.env.counter = row_var_counter;
        match result {
            Ok(row) => row,
            Err(err) => {
                let span = effects.first().map(|e| e.span()).unwrap_or_default();
                let first = self.interner.resolve(err.first).to_string();
                let second = self.interner.resolve(err.second).to_string();
                let diag = Diagnostic::make_error(
                    &crate::diagnostics::compiler_errors::INVALID_EFFECT_ROW,
                    &[&first, &second],
                    self.file_path.clone(),
                    span,
                )
                .with_primary_label(span, "conflicting row variables in this effect row");
                self.errors.push(diag);
                InferEffectRow::closed_empty()
            }
        }
    }

    /// Emit diagnostic `E426` when a referenced Flow function has no HM metadata.
    ///
    /// This is raised when inference needs a Flow function scheme but cannot
    /// obtain one from the preloaded Flow signature registry. The diagnostic
    /// points at the use site (`span`) and includes a fix hint directing
    /// contributors to the Flow HM signature definitions.
    ///
    /// Parameters:
    /// - `flow_name`: interned symbol of the missing Flow function.
    /// - `span`: source location where the missing metadata was required.
    pub(super) fn emit_missing_flow_hm_signature(&mut self, flow_name: Identifier, span: Span) {
        self.errors.push(
            Diagnostic::make_error_dynamic(
                "E426",
                "FLOW HM SIGNATURE MISSING",
                crate::diagnostics::ErrorType::Compiler,
                format!(
                    "Flow function `{}` is missing HM metadata and cannot be typed.",
                    self.interner.resolve(flow_name)
                ),
                Some("Add an HM signature for this Flow function in the Flow library.".to_string()),
                self.file_path.clone(),
                span,
            )
            .with_primary_label(span, "missing Flow HM metadata"),
        );
    }

    /// Compute the currently active ambient effect row for the inference point.
    ///
    /// The base row comes from the innermost [`AmbientFrame`] (if any),
    /// otherwise it starts as a closed empty row. Effects currently marked as
    /// handled via [`Self::with_handle_effect`] are then merged into the
    /// concrete set so downstream checks treat them as available in scope.
    ///
    /// Returns a cloned row value; internal stacks are not mutated.
    ///
    /// # Examples
    ///
    /// ```text
    /// // If the ambient stack has {io | e} and `time` is currently handled,
    /// // the resulting row contains both `io` and `time` plus tail `e`.
    /// let row = ctx.current_ambient_effect_row();
    /// assert!(row.concrete().contains(&io_symbol));
    /// assert!(row.concrete().contains(&time_symbol));
    /// ```
    pub(super) fn current_ambient_effect_row(&self) -> InferEffectRow {
        let mut row = self
            .effect_checks
            .ambient
            .last()
            .map_or_else(InferEffectRow::closed_empty, |frame| frame.effects.row.clone());
        row.concrete_mut().extend(self.handled_effects.iter().copied());
        row
    }

    /// Execute `f` with `effects` pushed as the ambient effect context.
    ///
    /// This provides scoped ambient-effect tracking: the row is pushed before
    /// executing `f` and always popped afterward, then `f`'s result is returned.
    /// A row left open, as a lambda's is, then gains what the body needs.
    ///
    /// Parameters:
    /// - `effects`: the effects available for the duration of `f`.
    /// - `f`: closure executed under them.
    ///
    /// # Examples
    ///
    /// ```text
    /// let row = InferEffectRow::closed_from_symbols([io_symbol]);
    /// ctx.with_ambient_effect_row(AmbientEffects::declared(row), |ctx| {
    ///     let active = ctx.current_ambient_effect_row();
    ///     assert!(active.concrete().contains(&io_symbol));
    /// });
    /// ```
    pub(super) fn with_ambient_effect_row<F, R>(&mut self, effects: AmbientEffects, f: F) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        self.effect_checks.ambient.push(AmbientFrame {
            effects,
            outer_handlers: self.handled_effects.len(),
            needs: Vec::new(),
        });
        let result = f(self);
        if let Some(frame) = self.effect_checks.ambient.pop() {
            if frame.effects.is_declared {
                self.absorb_body_effects(&frame);
            }
            self.effect_checks.body_needs = frame.needs;
        }
        result
    }

    /// Execute `f` while marking one effect as handled in the current scope.
    ///
    /// The effect symbol is pushed to `handled_effects` before running `f` and
    /// removed immediately afterward, giving nested handle scopes stack-like
    /// behavior. [`Self::current_ambient_effect_row`] incorporates these handled
    /// effects into the concrete ambient row used by compatibility checks.
    ///
    /// Parameters:
    /// - `effect`: effect symbol treated as handled during `f`.
    /// - `f`: closure executed with that temporary handled-effect binding.
    ///
    /// # Examples
    ///
    /// ```text
    /// ctx.with_handle_effect(io_symbol, |ctx| {
    ///     // `io` is considered available while inside this closure.
    ///     let active = ctx.current_ambient_effect_row();
    ///     assert!(active.concrete().contains(&io_symbol));
    /// });
    /// ```
    pub(super) fn with_handle_effect<F, R>(&mut self, effect: Identifier, f: F) -> R
    where
        F: FnOnce(&mut Self) -> R,
    {
        self.handled_effects.push(effect);
        let result = f(self);
        self.handled_effects.pop();
        result
    }

    /// Resolve an effect operation signature and instantiate it to inference types.
    ///
    /// Looks up `(effect, operation)` in `effect_op_signatures`, instantiates
    /// the stored [`Scheme`], and returns the function parameter and return
    /// types from that fresh monotype.
    ///
    /// Returns:
    /// - `Some((params, ret))` when a well-formed function signature is found
    ///   and fully lowered.
    /// - `None` when the operation is missing, the stored expression is not a
    ///   function type, or any component cannot be lowered.
    ///
    /// Parameters:
    /// - `effect`: effect symbol containing the operation.
    /// - `operation`: operation symbol to resolve within that effect.
    /// - `use_id`: the `perform` to record the use under. A handler arm has
    ///   none, as its types are in [`HandleArmTypes`](super::HandleArmTypes).
    ///
    /// # Examples
    ///
    /// ```text
    /// // For signature: effect IO { readLine : () -> String }
    /// let sig = ctx.effect_op_signature_types(io_symbol, read_line_symbol, None, span);
    /// let (params, ret) = sig.expect("operation exists");
    /// assert!(params.is_empty());
    /// assert_eq!(ctx.display_type(&ret), "String");
    /// ```
    pub(super) fn effect_op_signature_types(
        &mut self,
        effect: Identifier,
        operation: Identifier,
        use_id: Option<ExprId>,
        span: Span,
    ) -> Option<(Vec<InferType>, InferType)> {
        let scheme = self.effect_op_signatures.get(&(effect, operation))?.clone();
        // Recorded even when it is monomorphic: Core has no other place to
        // read an operation's type from.
        if let Some(use_id) = use_id.filter(|_| scheme.forall.is_empty()) {
            let used = super::SchemeUse { scheme: scheme.clone(), args: Vec::new() };
            self.records.uses.insert(use_id, used);
        }
        let InferType::Fun(params, ret, _effects) = self.instantiate_use(scheme, use_id, span)
        else {
            return None;
        };
        Some((params, *ret))
    }

    /// Constrain callee effects against currently ambient effects at a call-site.
    ///
    /// An effect missing from a closed ambient row is reported, unless the
    /// function around the call declares nothing (see [`AmbientEffects`]). An
    /// open one gains it once the body is done.
    ///
    /// # Examples
    ///
    /// ```text
    /// // Callee requires {io, time}, ambient allows only {io} (closed).
    /// // This emits a type/effect mismatch diagnostic at the call span.
    /// let callee = InferEffectRow::closed_from_symbols([io_symbol, time_symbol]);
    /// let ambient = InferEffectRow::closed_from_symbols([io_symbol]);
    /// ctx.constrain_call_effects(&callee, &ambient, call_span);
    /// assert!(!ctx.errors.is_empty());
    /// ```
    pub(super) fn constrain_call_effects(
        &mut self,
        callee_effects: &InferEffectRow,
        ambient_effects: &InferEffectRow,
        span: Span,
    ) {
        self.record_constraint(Constraint::EffectSubset {
            required: callee_effects.clone(),
            available: ambient_effects.clone(),
            span,
        });
        self.collect_body_need(callee_effects.clone(), span);
        if self.effect_checks.ambient.last().is_some_and(|frame| !frame.effects.is_declared) {
            return;
        }
        let ambient = self.resolved_effect_row(ambient_effects);
        if ambient.tail().is_some() {
            return;
        }
        let callee = self.resolved_effect_row(callee_effects);
        if let Some(&effect) = self.missing_effects(&callee, &ambient).first() {
            let name = self.interner.resolve(effect).to_string();
            self.report_missing_effect(&name, &ambient, span, false);
        }
    }

    /// Note that the body being inferred performs `effect`.
    pub(super) fn collect_performed_effect(&mut self, effect: Identifier, span: Span) {
        self.collect_body_need(InferEffectRow::closed_from_symbols([effect]), span);
    }

    /// Note that the body being inferred needs `row` at `span`, and which of its own
    /// handlers are open there.
    pub(super) fn collect_body_need(&mut self, row: InferEffectRow, span: Span) {
        if let Some(frame) = self.effect_checks.ambient.last_mut() {
            let handled = self.handled_effects[frame.outer_handlers..].to_vec();
            frame.needs.push(BodyNeed { row, handled, span });
        }
    }

    /// Add what a body needs to its row, when the row is open.
    ///
    /// @KI-272: the needs were dropped, so a lambda that performs had the type
    /// of one that doesn't.
    ///
    /// Done after the body, because a callee's own row may be known only once
    /// its arguments are: `map(xs, noisy)`.
    fn absorb_body_effects(&mut self, frame: &AmbientFrame) {
        let row = self.resolved_effect_row(&frame.effects.row);
        let Some(own_tail) = row.tail().filter(|tail| self.signature_row(*tail).is_none()) else {
            return;
        };
        let mut missing: HashSet<Identifier> = HashSet::new();
        let mut tails: Vec<TypeVarId> = Vec::new();
        for need in &frame.needs {
            let needed = self.resolved_effect_row(&need.row);
            let mut available = row.clone();
            available.concrete_mut().extend(need.handled.iter().copied());
            missing.extend(self.missing_effects(&needed, &available));
            tails.extend(needed.tail().filter(|tail| *tail != own_tail && !tails.contains(tail)));
        }
        let signature_tail = tails.iter().copied().find(|tail| self.signature_row(*tail).is_some());
        if missing.is_empty() && tails.is_empty() {
            return;
        }
        let new_tail = signature_tail
            .or_else(|| tails.first().copied())
            .unwrap_or_else(|| self.env.alloc_type_var_id());
        let mut subst = TypeSubst::empty();
        subst.insert_row(own_tail, InferEffectRow::open_from_symbols(missing, new_tail));
        // A signature's `|e` is the caller's to choose, so no other row is
        // made equal to it.
        if signature_tail.is_none() {
            for tail in tails.into_iter().skip(1) {
                subst.insert_row(tail, InferEffectRow::open_from_symbols([], new_tail));
            }
        }
        self.subst = std::mem::take(&mut self.subst).compose(&subst);
    }

    /// Take what the body just inferred needs.
    pub(super) fn take_body_needs(&mut self) -> Vec<BodyNeed> {
        std::mem::take(&mut self.effect_checks.body_needs)
    }

    /// The effects in the type of the function `name`: those its `with` lists,
    /// or what its body `needs`. Called once the function's own scope is left.
    pub(super) fn function_row(
        &mut self,
        name: Identifier,
        ambient: &AmbientEffects,
        needs: &[BodyNeed],
    ) -> InferEffectRow {
        if ambient.is_declared {
            return ambient.row.apply_row_subst(&self.subst);
        }
        self.inferred_row(name, needs)
    }

    /// The row variable in `fn_ty` for what other functions of its group do,
    /// which isn't for a caller to choose.
    pub(super) fn group_tail(
        &self,
        ambient: &AmbientEffects,
        fn_ty: &InferType,
    ) -> Option<TypeVarId> {
        match fn_ty {
            InferType::Fun(_, _, row) if !ambient.is_declared => {
                row.apply_row_subst(&self.subst).tail()
            }
            _ => None,
        }
    }

    /// The effects `needs` names that no handler around them handles.
    pub(super) fn needed_effects(&self, needs: &[BodyNeed]) -> HashSet<Identifier> {
        let mut labels = HashSet::new();
        for need in needs {
            let needed = self.resolved_effect_row(&need.row);
            let handled = InferEffectRow::closed_from_symbols(need.handled.iter().copied());
            labels.extend(self.missing_effects(&needed, &handled));
        }
        labels
    }

    /// The effects of a function that has no `with`: what its body needs.
    ///
    /// @KI-409: its type said it does nothing, which `let f = log_line` then
    /// hid from the caller. The compiler finds these effects as well, but only
    /// for a call by name.
    fn inferred_row(&mut self, name: Identifier, needs: &[BodyNeed]) -> InferEffectRow {
        let labels = self.needed_effects(needs);
        let mut tails: Vec<TypeVarId> = Vec::new();
        for need in needs {
            let tail = self.resolved_effect_row(&need.row).tail();
            tails.extend(tail.filter(|tail| !tails.contains(tail)));
        }
        // The rest is what a function of the same group does, whose body comes
        // later. Calling itself adds nothing.
        let own = self.predeclared_tail(name);
        tails.retain(|tail| Some(*tail) != own && self.signature_row(*tail).is_none());
        if !tails.is_empty() {
            let group = self.env.free_vars_through(&self.subst);
            tails.retain(|tail| group.contains(tail));
        }
        let Some((&shared, others)) = tails.split_first() else {
            return InferEffectRow::closed_from_symbols(labels);
        };
        let mut subst = TypeSubst::empty();
        for tail in others {
            subst.insert_row(*tail, InferEffectRow::open_from_symbols([], shared));
        }
        self.subst = std::mem::take(&mut self.subst).compose(&subst);
        InferEffectRow::open_from_symbols(labels, shared)
    }

    /// Give the calls of `name` before its definition the effects of `fn_ty`,
    /// its type.
    pub(super) fn solve_group_row(&mut self, name: Identifier, fn_ty: &InferType) {
        let InferType::Fun(_, _, row) = fn_ty else { return };
        let row = self.resolved_effect_row(row);
        if let Some(tail) = self.predeclared_tail(name)
            && row.tail() != Some(tail)
            && self.signature_row(tail).is_none()
        {
            let mut subst = TypeSubst::empty();
            subst.insert_row(tail, row);
            self.subst = std::mem::take(&mut self.subst).compose(&subst);
        }
    }

    /// The row variable that the calls of `name` before its definition gave it.
    fn predeclared_tail(&self, name: Identifier) -> Option<TypeVarId> {
        if !self.env.is_bound_in_current_scope(name) {
            return None;
        }
        match self.env.lookup(name)?.infer_type.apply_type_subst(&self.subst) {
            InferType::Fun(_, _, row) => self.resolved_effect_row(&row).tail(),
            _ => None,
        }
    }

    /// The effects to give a callee whose type isn't known yet.
    pub(super) fn unresolved_callee_effects(
        &mut self,
        ambient: InferEffectRow,
        is_function_value: bool,
    ) -> InferEffectRow {
        if is_function_value {
            return ambient;
        }
        // A function whose body comes later, or one only the compiler knows:
        // its own signature says what it needs, not this call.
        self.unknown_effects()
    }

    /// The effects of a function whose body hasn't been inferred yet.
    pub(super) fn unknown_effects(&mut self) -> InferEffectRow {
        InferEffectRow::open_from_symbols([], self.env.alloc_type_var_id())
    }

    /// Whether a function's body is being inferred.
    pub(super) fn is_in_a_function(&self) -> bool {
        !self.effect_checks.ambient.is_empty()
    }

    /// Whether a call of `function` calls a function value rather than a
    /// function by its name.
    pub(super) fn is_function_value(&self, function: &Expression) -> bool {
        match function {
            Expression::Identifier { name, .. } => self.env.is_value(*name),
            Expression::MemberAccess { object, .. } => match object.as_ref() {
                // A module's member: its `let`s can't hold a function.
                Expression::Identifier { name, .. } if self.env.lookup(*name).is_none() => false,
                object => self.is_function_value(object),
            },
            _ => true,
        }
    }

    /// Check the call at `span` once its callee's row is known.
    pub(super) fn defer_effect_check(
        &mut self,
        required: &InferEffectRow,
        available: &InferEffectRow,
        span: Span,
        is_function_value: bool,
    ) {
        self.effect_checks.pending.push(PendingEffectCheck {
            required: required.clone(),
            available: available.clone(),
            span,
            is_function_value,
            is_in_method: false,
        });
    }

    /// The effects of a named function's body: those its `with` lists, or none.
    pub(super) fn function_effects(
        &mut self,
        effects: &[EffectExpr],
        row_var_env: &mut HashMap<Identifier, TypeVarId>,
    ) -> AmbientEffects {
        if effects.is_empty() {
            return AmbientEffects { row: InferEffectRow::closed_empty(), is_declared: false };
        }
        AmbientEffects::declared(self.infer_effect_row(effects, row_var_env))
    }

    /// Enter a named function whose signature names the rows in `row_vars`.
    pub(super) fn open_effect_checks(
        &mut self,
        row_vars: &HashMap<Identifier, TypeVarId>,
        input: FnInferInput<'_>,
    ) -> EffectCheckWindow {
        let name = self.interner.resolve(input.name);
        let window = EffectCheckWindow {
            pending: self.effect_checks.pending.len(),
            signature_rows: self.effect_checks.signature_rows.len(),
            is_intrinsic: input.is_intrinsic,
            is_method: crate::types::class_env::is_generated_instance_method(name),
        };
        let mut rows: Vec<_> = row_vars.iter().map(|(name, var)| (*var, *name)).collect();
        // Two rows can turn out equal, and a message names the first.
        rows.sort_unstable_by_key(|(var, _)| *var);
        self.effect_checks.signature_rows.extend(rows);
        window
    }

    /// Leave a named function: check its calls while its `|e`s are still its
    /// caller's to choose.
    ///
    /// A call whose row isn't known yet is kept for the function around this
    /// one, whose parameters may fix it. Around no other function it is
    /// dropped: such a row belongs to another definition that is bound at a
    /// monotype, and a later caller of that one says nothing about this call.
    ///
    /// A method's row may be fixed later, by a function that has yet to be
    /// inferred, so its calls are kept too.
    pub(super) fn close_effect_checks(
        &mut self,
        window: EffectCheckWindow,
        params: &[InferType],
        ambient: &AmbientEffects,
        needs: &[BodyNeed],
    ) {
        if window.is_method {
            self.defer_method_checks(ambient, needs);
        }
        let calls = self.effect_checks.pending.split_off(window.pending);
        for call in calls.into_iter().filter(|_| !window.is_intrinsic) {
            self.limit_parameter_row(&call, params);
            let is_kept = call.is_in_method || !self.effect_checks.ambient.is_empty();
            if !self.check_pending_effects(&call) && is_kept {
                self.effect_checks.pending.push(call);
            }
        }
        self.effect_checks.signature_rows.truncate(window.signature_rows);
    }

    /// Check all that a method's body `needs` against what the class, or the
    /// instance's own `with`, lets it do.
    ///
    /// @KI-372: the compiler checks calls by name, but not a method's, so one
    /// could print although its class says it does nothing.
    fn defer_method_checks(&mut self, ambient: &AmbientEffects, needs: &[BodyNeed]) {
        let checks = needs.iter().map(|need| {
            let mut available = self.resolved_effect_row(&ambient.row);
            available.concrete_mut().extend(need.handled.iter().copied());
            PendingEffectCheck {
                required: need.row.clone(),
                available,
                span: need.span,
                is_function_value: true,
                is_in_method: true,
            }
        });
        let checks: Vec<_> = checks.collect();
        self.effect_checks.pending.extend(checks);
    }

    /// Check the calls left once every type is known.
    pub(super) fn finish_effect_checks(&mut self) {
        for call in std::mem::take(&mut self.effect_checks.pending) {
            self.check_pending_effects(&call);
        }
    }

    /// Check one call, and return whether that settles it.
    fn check_pending_effects(&mut self, call: &PendingEffectCheck) -> bool {
        let required = self.resolved_effect_row(&call.required);
        let available = self.resolved_effect_row(&call.available);
        let required_row = required.tail().and_then(|tail| self.signature_row(tail));
        // An open row that isn't a signature's is a lambda's, which gains
        // what its body needs.
        if available.tail().is_some_and(|tail| self.signature_row(tail).is_none()) {
            return false;
        }
        let listed = self.expand_effect_row_aliases(call.required.clone());
        let missing_effect = self
            .missing_effects(&required, &available)
            .into_iter()
            .find(|effect| call.is_function_value || !listed.concrete().contains(effect));
        let missing = match missing_effect {
            Some(effect) => Some(self.interner.resolve(effect).to_string()),
            None => required_row
                .filter(|_| required.tail() != available.tail())
                .map(|row| format!("|{}", self.interner.resolve(row))),
        };
        if let Some(missing) = &missing
            && !self.effect_checks.reported.contains(&call.span)
        {
            self.report_missing_effect(missing, &available, call.span, call.is_in_method);
        }
        missing.is_some() || required.tail().is_none() || required_row.is_some()
    }

    /// Bind the open row of a call to what the function around it may do,
    /// when the row is that of one of the function's `params`.
    ///
    /// That is a parameter without a type which is handed on, as in
    /// `fn f(g) { apply(g) }`. Left open, `f` would take a `g` that performs
    /// anything. A parameter that is called gets the same row.
    fn limit_parameter_row(&mut self, call: &PendingEffectCheck, params: &[InferType]) {
        let required = self.resolved_effect_row(&call.required);
        let mut available = self.resolved_effect_row(&call.available);
        let Some(tail) = required.tail().filter(|tail| self.signature_row(*tail).is_none()) else {
            return;
        };
        let is_parameters =
            params.iter().any(|ty| ty.apply_type_subst(&self.subst).free_vars().contains(&tail));
        if !is_parameters || available.tail().is_some() {
            return;
        }
        available.concrete_mut().retain(|effect| !required.concrete().contains(effect));
        let mut subst = TypeSubst::empty();
        subst.insert_row(tail, available);
        self.subst = std::mem::take(&mut self.subst).compose(&subst);
    }

    /// The row variables an annotation here may name: the `|e`s of the
    /// functions around it, except those that `own_params` redeclares.
    ///
    /// @KI-272: a nested function's `|e` was a new variable, so calling it
    /// said nothing about the `|e` it was written for.
    pub(super) fn row_vars_in_scope(
        &self,
        own_params: &[crate::syntax::statement::FunctionTypeParam],
    ) -> HashMap<Identifier, TypeVarId> {
        let is_own = |name: &Identifier| own_params.iter().any(|param| param.name == *name);
        let rows = self.effect_checks.signature_rows.iter();
        rows.filter(|(_, name)| !is_own(name)).map(|(var, name)| (*name, *var)).collect()
    }

    /// The variables of `fn_ty` that stand for a `|e` its own signature
    /// introduces, once the function has been left.
    pub(super) fn own_open_rows(
        &self,
        row_var_env: &HashMap<Identifier, TypeVarId>,
        fn_ty: &InferType,
    ) -> Vec<TypeVarId> {
        let free = fn_ty.free_vars();
        let mut own: Vec<TypeVarId> = row_var_env
            .values()
            .filter_map(|var| {
                InferEffectRow::open_from_symbols([], *var).apply_row_subst(&self.subst).tail()
            })
            .filter(|tail| free.contains(tail) && self.signature_row(*tail).is_none())
            .collect();
        own.sort_unstable();
        own.dedup();
        own
    }

    /// The name of the signature's row variable that `tail` stands for.
    fn signature_row(&self, tail: TypeVarId) -> Option<Identifier> {
        self.effect_checks
            .signature_rows
            .iter()
            .find(|(var, _)| {
                *var == tail
                    || InferEffectRow::open_from_symbols([], *var)
                        .apply_row_subst(&self.subst)
                        .tail()
                        == Some(tail)
            })
            .map(|(_, name)| *name)
    }

    /// `row` as far as it is known, with its effect aliases expanded.
    pub(super) fn resolved_effect_row(&self, row: &InferEffectRow) -> InferEffectRow {
        self.expand_effect_row_aliases(row.apply_row_subst(&self.subst))
    }

    /// The effects `required` names and `available` doesn't, in a fixed order.
    /// `Panic` needs no declaration.
    pub(super) fn missing_effects(
        &self,
        required: &InferEffectRow,
        available: &InferEffectRow,
    ) -> Vec<Identifier> {
        let mut missing: Vec<Identifier> = required
            .concrete()
            .difference(available.concrete())
            .filter(|effect| {
                self.interner.resolve(**effect) != crate::syntax::builtin_effects::PANIC
            })
            .copied()
            .collect();
        missing.sort_by_key(|effect| effect.as_u32());
        missing
    }

    /// `ty` with the effect aliases in its functions' rows expanded.
    pub(super) fn expand_type_effect_aliases(&self, ty: &InferType) -> InferType {
        expand_type_effect_aliases(ty, &self.effect_row_aliases)
    }

    /// Expand any concrete effect aliases in an inferred row before subset checks.
    fn expand_effect_row_aliases(&self, row: InferEffectRow) -> InferEffectRow {
        expand_effect_row_aliases(&row, &self.effect_row_aliases)
    }

    /// Report (E400) that the call at `span` needs `missing`, an effect's name
    /// or a row variable's (`|e`), which `ambient` doesn't have.
    fn report_missing_effect(
        &mut self,
        missing: &str,
        ambient: &InferEffectRow,
        span: Span,
        is_in_method: bool,
    ) {
        self.effect_checks.reported.insert(span);
        let hint = if is_in_method {
            format!("declare `with {missing}` on the method in its class, or handle it here")
        } else if ambient.tail().is_none() {
            format!("annotate the enclosing function with `with {missing}`")
        } else {
            format!("the row variable in the ambient context must include `{missing}`")
        };

        self.errors.push(
            Diagnostic::make_error_dynamic(
                "E400",
                "MISSING EFFECT",
                crate::diagnostics::ErrorType::Compiler,
                format!(
                    "requires effect `{missing}` but the enclosing context does not provide it"
                ),
                Some(hint),
                self.file_path.clone(),
                span,
            )
            .with_primary_label(span, format!("requires `{missing}`")),
        );
    }
}

/// `ty` with the effect aliases in its functions' rows expanded.
pub fn expand_type_effect_aliases(
    ty: &InferType,
    aliases: &HashMap<Identifier, EffectExpr>,
) -> InferType {
    let expand = |ty: &InferType| expand_type_effect_aliases(ty, aliases);
    match ty {
        InferType::Var(_) | InferType::Con(_) => ty.clone(),
        InferType::App(constructor, args) => {
            InferType::App(constructor.clone(), args.iter().map(expand).collect())
        }
        InferType::Assoc(class, name, args) => {
            InferType::Assoc(*class, *name, args.iter().map(expand).collect())
        }
        InferType::HktApp(head, args) => {
            InferType::HktApp(Box::new(expand(head)), args.iter().map(expand).collect())
        }
        InferType::Tuple(elements) => InferType::Tuple(elements.iter().map(expand).collect()),
        InferType::Fun(params, result, row) => InferType::Fun(
            params.iter().map(expand).collect(),
            Box::new(expand(result)),
            expand_effect_row_aliases(row, aliases),
        ),
    }
}

/// `row` with each effect alias in it replaced by the effects it stands for.
fn expand_effect_row_aliases(
    row: &InferEffectRow,
    aliases: &HashMap<Identifier, EffectExpr>,
) -> InferEffectRow {
    let mut concrete = HashSet::new();
    for effect in row.concrete() {
        match aliases.get(effect) {
            Some(expansion) => {
                concrete.extend(expansion.expand_aliases(aliases).normalized_concrete_names());
            }
            None => {
                concrete.insert(*effect);
            }
        }
    }
    match row.tail() {
        Some(tail) => InferEffectRow::open_from_symbols(concrete, tail),
        None => InferEffectRow::closed_from_symbols(concrete),
    }
}
