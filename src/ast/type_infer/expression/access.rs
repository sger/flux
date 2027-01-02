use super::*;

impl<'a> InferCtx<'a> {
    /// The scheme of `module.member`, however the module was named.
    ///
    /// Schemes preloaded for an importing file are keyed by the import binding
    /// **as written** (`build_preloaded_hm_member_schemes`), while schemes
    /// captured from a module body are keyed by its declared name. Both spellings
    /// must be tried: resolving the alias *instead of* consulting the written
    /// name drops every preloaded entry, which is silent — the member degrades
    /// to a fallback variable and surfaces later as E430 at the call site, or,
    /// where the lookup is a guard rather than a source of types, as a check
    /// that simply stops firing.
    pub(super) fn module_member_scheme(
        &self,
        module_name: Identifier,
        member: Identifier,
    ) -> Option<&crate::types::scheme::Scheme> {
        self.module_member_schemes.get(&(module_name, member)).or_else(|| {
            self.module_aliases
                .get(&module_name)
                .and_then(|target| self.module_member_schemes.get(&(*target, member)))
        })
    }

    /// The scheme of `module.member` when the module declares a class with
    /// that method, for a method no member scheme types: a class declared in
    /// a module of the program being inferred, whose dispatch stub is not a
    /// public member of it. The same goes for the class's defaults, which the
    /// alias that forwards to one asks for. `module` must not be a value in
    /// scope.
    pub(super) fn declared_class_method_scheme(
        &self,
        module_name: Identifier,
        member: Identifier,
    ) -> Option<crate::types::scheme::Scheme> {
        if self.env.lookup(module_name).is_some() {
            return None;
        }
        let target = self.module_aliases.get(&module_name).copied().unwrap_or(module_name);
        let class_env = self.class_env.as_ref()?;
        if let Some((class, method)) = class_env.default_method(member, self.interner) {
            let mut scheme = class.default_method_scheme(method, self.interner);
            self.normalize_method_scheme(&mut scheme, class_env);
            return Some(scheme);
        }
        let class_id =
            class_env.resolve_qualified_method_class_id(target, member, self.interner)?;
        let class = class_env.lookup_class_by_id(class_id)?;
        let method = class.methods.iter().find(|method| method.name == member)?;
        Some(self.class_method_scheme(class_env, class, method))
    }

    /// Whether `module.member` resolves to a known member under either spelling.
    pub(super) fn knows_module_member(&self, module_name: Identifier, member: Identifier) -> bool {
        self.module_member_scheme(module_name, member).is_some()
    }

    /// Infer module/member access resolution.
    pub(super) fn infer_member_access_expression(
        &mut self,
        expr: &Expression,
        object: &Expression,
        member: Identifier,
    ) -> InferType {
        if let Expression::Identifier {
            name: module_name, ..
        } = object
            // Preloaded schemes are keyed by the import binding as written
            // (`build_preloaded_hm_member_schemes`), while schemes captured
            // from a module body are keyed by its declared name. Try the name
            // as written first, then the module the alias resolves to, so
            // neither form of key is missed — resolving the alias *instead of*
            // consulting the written name drops every preloaded entry and the
            // member degrades to a fallback variable, which surfaces as E430
            // at the call site rather than here.
            && let Some(scheme) = self
                .module_member_scheme(*module_name, member)
                .cloned()
                .or_else(|| self.declared_class_method_scheme(*module_name, member))
        {
            return self.instantiate_use(scheme, Some(expr.expr_id()), expr.span());
        }

        if let Expression::Identifier { name: module_name, .. } = object
            && *module_name == self.flow_module_symbol
            && self.known_flow_names.contains(&member)
        {
            self.emit_missing_flow_hm_signature(member, expr.span());
        }
        // Named-field dot access (Proposal 0152). If the object's inferred
        // type is an ADT with named-field variants, try resolving `member`
        // against those fields. Returns the field type when it is common to
        // all variants with the same type; otherwise lifts to Option<T>.
        let object_ty = self.infer_expression(object);
        if let Some(field_ty) = self.resolve_named_field_access(&object_ty, member, expr.span()) {
            return field_ty;
        }
        if self.report_private_field(&object_ty, member, expr.span()) {
            // Not a fallback variable: one of those would add an E430 for the
            // function that returns the field.
            return self.env.alloc_infer_type_var();
        }
        if !self.is_field_predicate_receiver(object, &object_ty) {
            return self.alloc_fallback_var();
        }
        self.emit_field_predicate(&object_ty, member, expr.span())
    }

    /// Whether `object` is a receiver a field predicate may be emitted for
    /// (Proposal 0184).
    ///
    /// The predicate replaces the hole for a receiver whose type is *not yet
    /// known*, which is the case 0184 is about. A receiver whose type is
    /// already settled and is still not a named-field ADT is a different
    /// situation, and keeps the behaviour it had.
    ///
    /// That distinction matters because `a.b` is also the syntax for reaching
    /// into a module, and an unresolved module member falls through to the
    /// field path — an import that is missing, private, or misspelled, already
    /// reported as E011/E012/E013. Such a receiver either has no type or has a
    /// settled non-record one (`Lock.lock(..)`, where `Lock` also names a
    /// constructor), and neither is a field access to report on.
    ///
    /// The two tests are not redundant. A name with no value binding is a
    /// module path, not a receiver: a module referred to from inside its own
    /// body (`Parse.here(..)` in `Flow.Toml.Parse`) has no binding and no type,
    /// so the type test alone would take it for an unknown record.
    fn is_field_predicate_receiver(&self, object: &Expression, object_ty: &InferType) -> bool {
        if !matches!(object_ty.apply_type_subst(&self.subst), InferType::Var(_)) {
            return false;
        }
        !self.is_unbound_name(object)
    }

    /// Whether `object` is a name with no value, which is already reported.
    pub(super) fn is_unbound_name(&self, object: &Expression) -> bool {
        matches!(object, Expression::Identifier { name, .. } if self.env.lookup(*name).is_none())
    }

    /// Record that `object` must have a field `member`, and return that
    /// field's type (Proposal 0184).
    ///
    /// Reached when the receiver's type is not yet a known named-field ADT.
    /// Before 0184 this allocated a *fallback* variable — one
    /// `resolve_binding_schemes` excludes from every scheme's `forall`, so it
    /// could never be quantified and could only be filled in by unifying the
    /// enclosing definition with a call site. That made field access depend on
    /// the definition staying monomorphic, and left the obligation with no
    /// terminal state.
    ///
    /// The predicate says the same thing in a form the solver can act on:
    /// `__field.member<Receiver, Field>`. Discharging it *determines* the field
    /// type, which is GHC's functional dependency `x r -> a` on
    /// `HasField x r a`, so the type propagates where the hole could not.
    ///
    /// The field type is an ordinary variable, not a fallback one: it is
    /// resolved by solving rather than by call-site unification.
    fn emit_field_predicate(
        &mut self,
        object_ty: &InferType,
        member: Identifier,
        span: Span,
    ) -> InferType {
        let Some(module) = self.field_predicate_module else {
            return self.alloc_fallback_var();
        };
        let field_ty = self.env.alloc_infer_type_var();
        self.emit_class_constraint_args_for_id(
            crate::types::class_id::ClassId::new(module, member),
            member,
            vec![object_ty.clone(), field_ty.clone()],
            span,
            constraint::WantedClassConstraintOrigin::FieldAccess,
        );
        field_ty
    }

    /// Infer tuple field projection by static index.
    pub(super) fn infer_tuple_field_access_expression(
        &mut self,
        object: &Expression,
        index: usize,
        span: Span,
    ) -> InferType {
        let object_ty = self.infer_expression(object);
        match self.settled_type(&object_ty) {
            InferType::Tuple(elements) => {
                if let Some(element) = elements.get(index) {
                    return element.clone();
                }
                // @KI-323: no later constraint reports it, since the type is
                // already known.
                self.report_tuple_index_out_of_range(elements.len(), index, span);
                self.alloc_fallback_var()
            }
            // A name that isn't bound has already been reported as `E004`, and
            // its type is a fallback variable rather than something a call
            // site will determine. Raising a predicate on it adds a second
            // error saying the projection cannot be resolved, which the reader
            // already knows.
            InferType::Var(_) if self.is_unbound_name(object) => self.alloc_fallback_var(),
            InferType::Var(_) | InferType::HktApp(..) | InferType::Assoc(..) => {
                self.emit_tuple_predicate(&object_ty, index, span)
            }
            // @KI-322: this compiled, and native read the value as a tuple.
            other => {
                self.report_not_a_tuple(&other, index, span);
                self.env.alloc_infer_type_var()
            }
        }
    }

    /// `ty` as far as it is known by now, with the associated types in it that
    /// an instance answers replaced by their answers.
    pub(in crate::ast::type_infer) fn settled_type(&self, ty: &InferType) -> InferType {
        let ty = ty.apply_type_subst(&self.subst);
        match self.class_env.as_ref() {
            Some(env) if crate::types::assoc_type::contains_unreduced(&ty) => {
                crate::types::assoc_type::normalize_associated_types(&ty, env, self.interner)
            }
            _ => ty,
        }
    }

    /// Report a projection `.index` of a value of the known type `ty`, which
    /// is no tuple.
    pub(in crate::ast::type_infer) fn report_not_a_tuple(
        &mut self,
        ty: &InferType,
        index: usize,
        span: Span,
    ) {
        let ty = self.display_type(ty);
        self.errors.push(
            diagnostic_for(&crate::diagnostics::compiler_errors::NOT_A_TUPLE)
                .with_file(self.file_path.clone())
                .with_span(span)
                .with_message(format!(
                    "`.{index}` reads an element of a tuple, but this value is of type `{ty}`."
                ))
                .with_hint_text(
                    "Read an element of an array or a list with `value[0]`, and a field of a \
                     record by its name.",
                ),
        );
    }

    /// Report a projection `.index` of a tuple with only `arity` elements.
    pub(in crate::ast::type_infer) fn report_tuple_index_out_of_range(
        &mut self,
        arity: usize,
        index: usize,
        span: Span,
    ) {
        self.errors.push(
            diagnostic_for(&crate::diagnostics::compiler_errors::TUPLE_INDEX_OUT_OF_RANGE)
                .with_file(self.file_path.clone())
                .with_span(span)
                .with_message(format!(
                    "This tuple has {arity} elements, so there is no `.{index}` to \
                     project. Valid indices are 0 to {}.",
                    arity.saturating_sub(1)
                )),
        );
    }

    /// Record that `object` must be a tuple with an element at `index`, and
    /// return that element's type (Proposal 0185 stage 5).
    ///
    /// Before this, an unresolved receiver was unified with a *guessed* tuple
    /// shape of `max(index + 1, 2)` fresh variables. The guess is not a
    /// property of the program: `t.0` claimed a pair, so a receiver that a call
    /// site later revealed to be a triple only worked because the unification
    /// was silent and its failure discarded. What the access actually knows is
    /// that the receiver has *an* element at `index`, which is what the
    /// predicate says.
    ///
    /// It is the field predicate with an index in place of a name, so it takes
    /// that machinery unchanged: the same reserved module, so
    /// `take_field_predicates` collects it and no user module can collide; and
    /// an origin that `decide_quantification` pins, so the receiver is not
    /// quantified away before anything can determine it.
    fn emit_tuple_predicate(
        &mut self,
        object_ty: &InferType,
        index: usize,
        span: Span,
    ) -> InferType {
        let (Some(module), Some(name)) = (self.field_predicate_module, self.tuple_predicate_name)
        else {
            return self.alloc_fallback_var();
        };
        let element_ty = self.env.alloc_infer_type_var();
        self.emit_class_constraint_args_for_id(
            crate::types::class_id::ClassId::new(module, name),
            name,
            vec![object_ty.clone(), element_ty.clone()],
            span,
            constraint::WantedClassConstraintOrigin::TupleProjection { index },
        );
        element_ty
    }
}
