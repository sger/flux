use std::borrow::Cow;

use crate::{
    diagnostics::position::Span,
    syntax::expression::{ExprId, Expression, HandleArm, MatchArm, Pattern},
};

use crate::core::{
    CoreAlt, CoreDef, CoreExpr, CoreHandler, CoreLit, CorePat, CoreTag, CoreType, FluxRep,
};

impl<'a> super::AstLowerer<'a> {
    // ── Pattern lowering ─────────────────────────────────────────────────────

    /// Lower a match arm with an optional scrutinee type for typed pattern binders.
    pub(super) fn lower_match_arm_typed(
        &mut self,
        arm: &MatchArm,
        scrutinee_ty: Option<&CoreType>,
    ) -> CoreAlt {
        CoreAlt {
            pat: self.lower_pattern_typed(&arm.pattern, scrutinee_ty),
            guard: arm.guard.as_ref().map(|g| self.lower_expr(g)),
            rhs: self.lower_expr(&arm.body),
            span: arm.span,
        }
    }

    /// Lower an effect handler arm. The state has the handler parameter's
    /// type, `parameter_ty`.
    pub(super) fn lower_handle_arm(
        &mut self,
        arm: &HandleArm,
        parameter_ty: Option<crate::core::CoreType>,
    ) -> CoreHandler {
        let has_state = parameter_ty.is_some() && !arm.params.is_empty();
        let source_op_param_count = arm.params.len().saturating_sub(usize::from(has_state));
        // The types inference gave this arm's operation parameters and
        // `resume` (proposal 0213).
        let arm_types =
            self.records.and_then(|records| records.handle_arms.get(&arm.body.expr_id()));
        let param_types: Vec<Option<CoreType>> = match arm_types {
            Some(types) if types.params.len() == source_op_param_count => types
                .params
                .iter()
                .map(|ty| Some(CoreType::from_infer(&self.under_active_subst(ty))))
                .collect(),
            _ => vec![None; source_op_param_count],
        };
        let resume_ty =
            arm_types.map(|types| CoreType::from_infer(&self.under_active_subst(&types.resume)));
        let state = has_state.then(|| {
            self.bind_name_of_type(arm.params[source_op_param_count], parameter_ty.clone())
        });
        let params = arm
            .params
            .iter()
            .zip(param_types)
            .map(|(&p, ty)| self.bind_name_of_type(p, ty))
            .collect();
        // `resume` is a closure: without a recorded type it is still boxed.
        let resume = match resume_ty {
            Some(ty) => self.bind_name_of_type(arm.resume_param, Some(ty)),
            None => {
                let binder = self.bind_name(arm.resume_param);
                crate::core::CoreBinder { rep: FluxRep::BoxedRep, ..binder }
            }
        };

        CoreHandler {
            operation: arm.operation_name,
            params,
            param_types: Vec::new(),
            state,
            state_ty: parameter_ty,
            resume,
            resume_ty: None,
            body: self.lower_expr(&arm.body),
            span: arm.span,
        }
    }

    // ── Destructuring at top level ───────────────────────────────────────────

    /// Expand a top-level `LetDestructure` into individual `CoreDef`s.
    ///
    /// For simple tuple patterns `(x, y) = expr` this emits:
    ///   `x = TupleField(expr, 0)`,  `y = TupleField(expr, 1)`
    ///
    /// For more complex patterns we emit a single `$destructure` def and
    /// subsequent field projections.
    pub(super) fn expand_destructure_top_level(
        &mut self,
        pat: CorePat,
        rhs: CoreExpr,
        value: ExprId,
        span: Span,
        out: &mut Vec<CoreDef>,
    ) {
        match pat {
            CorePat::Tuple(fields) => {
                // Bind to a tmp first so rhs is evaluated once.
                let tmp = crate::syntax::symbol::Symbol::new(5_000_000 + self.fresh);
                self.fresh += 1;
                let tmp_binder = self.bind_name_with_expr_type(tmp, value);
                out.push(CoreDef::new(tmp_binder, rhs, false, span));
                for (i, field_pat) in fields.into_iter().enumerate() {
                    if let CorePat::Var(binder) = field_pat {
                        out.push(CoreDef::new(
                            binder,
                            CoreExpr::TupleField {
                                object: Box::new(CoreExpr::bound_var(&tmp_binder, span)),
                                index: i,
                                span,
                            },
                            false,
                            span,
                        ));
                    }
                    // Nested non-variable patterns are skipped for now.
                }
            }
            CorePat::Var(binder) => {
                out.push(CoreDef::new(binder, rhs, false, span));
            }
            _ => {
                // General case: bind to a tmp.
                let tmp = crate::syntax::symbol::Symbol::new(5_000_000 + self.fresh);
                self.fresh += 1;
                let tmp_binder = self.bind_name_with_expr_type(tmp, value);
                out.push(CoreDef::new(tmp_binder, rhs, false, span));
            }
        }
    }

    // ── Pure pattern lowering (no side effects) ─────────────────────────────

    /// The types of constructor `ctor`'s fields in a value of type `ty`, or
    /// nothing for each of its `arity` fields when they aren't known. Where
    /// two declarations disagree on them, each is a new type variable.
    pub(super) fn ctor_field_types_at(
        &mut self,
        ctor: crate::syntax::Identifier,
        ty: Option<&CoreType>,
        arity: usize,
    ) -> Vec<Option<CoreType>> {
        match ty.and_then(|ty| self.ctors.fields_at(ctor, ty)) {
            Some(fields) if fields.len() == arity => fields.into_iter().map(Some).collect(),
            _ if ty.is_some_and(|ty| self.ctors.is_ambiguous(ctor, ty)) => {
                (0..arity).map(|_| Some(self.fresh_type_var())).collect()
            }
            _ => vec![None; arity],
        }
    }

    /// The type to give the parts of `pat` when it matches a value of type
    /// `ty`.
    ///
    /// Inference accepts some patterns no value of `ty` can match, such as
    /// `[h | t]` on an array. Such a pattern takes the type it would match,
    /// over new type variables, as nothing else is known of its parts.
    fn pattern_type<'t>(&mut self, pat: &Pattern, ty: &'t CoreType) -> Cow<'t, CoreType> {
        let matched = match (pat, ty) {
            (Pattern::Some { .. }, CoreType::Option(_))
            | (Pattern::Left { .. } | Pattern::Right { .. }, CoreType::Either(..))
            | (Pattern::Cons { .. }, CoreType::List(_)) => return Cow::Borrowed(ty),
            (Pattern::Tuple { elements, .. }, CoreType::Tuple(types))
                if elements.len() == types.len() =>
            {
                return Cow::Borrowed(ty);
            }
            (Pattern::Some { .. }, _) => CoreType::Option(Box::new(self.fresh_type_var())),
            (Pattern::Left { .. } | Pattern::Right { .. }, _) => {
                CoreType::Either(Box::new(self.fresh_type_var()), Box::new(self.fresh_type_var()))
            }
            (Pattern::Cons { .. }, _) => CoreType::List(Box::new(self.fresh_type_var())),
            (Pattern::Tuple { elements, .. }, _) if elements.is_empty() => CoreType::Unit,
            (Pattern::Tuple { elements, .. }, _) => {
                CoreType::Tuple(elements.iter().map(|_| self.fresh_type_var()).collect())
            }
            _ => return Cow::Borrowed(ty),
        };
        Cow::Owned(matched)
    }

    /// Lower a pattern that matches a value of type `ty`, when it is known.
    /// Each variable takes the type of the part of the value it binds.
    pub(super) fn lower_pattern_typed(&mut self, pat: &Pattern, ty: Option<&CoreType>) -> CorePat {
        let ty = ty.map(|ty| self.pattern_type(pat, ty));
        let ty = ty.as_deref();
        match pat {
            Pattern::Wildcard { .. } => CorePat::Wildcard,
            Pattern::Identifier { name, .. } => {
                CorePat::Var(self.bind_name_of_type(*name, ty.cloned()))
            }
            Pattern::Literal { expression, .. } => match expression {
                Expression::Integer { value, .. } => CorePat::Lit(CoreLit::Int(*value)),
                Expression::Float { value, .. } => CorePat::Lit(CoreLit::Float(*value)),
                Expression::String { value, .. } => CorePat::Lit(CoreLit::String(value.clone())),
                Expression::Boolean { value, .. } => CorePat::Lit(CoreLit::Bool(*value)),
                _ => CorePat::Wildcard,
            },
            Pattern::None { .. } => CorePat::Con { tag: CoreTag::None, fields: Vec::new() },
            Pattern::Some { pattern, .. } => {
                let inner_ty = match ty {
                    Some(CoreType::Option(inner)) => Some(inner.as_ref()),
                    _ => None,
                };
                CorePat::Con {
                    tag: CoreTag::Some,
                    fields: vec![self.lower_pattern_typed(pattern, inner_ty)],
                }
            }
            Pattern::Left { pattern, .. } => {
                let left_ty = match ty {
                    Some(CoreType::Either(left, _)) => Some(left.as_ref()),
                    _ => None,
                };
                CorePat::Con {
                    tag: CoreTag::Left,
                    fields: vec![self.lower_pattern_typed(pattern, left_ty)],
                }
            }
            Pattern::Right { pattern, .. } => {
                let right_ty = match ty {
                    Some(CoreType::Either(_, right)) => Some(right.as_ref()),
                    _ => None,
                };
                CorePat::Con {
                    tag: CoreTag::Right,
                    fields: vec![self.lower_pattern_typed(pattern, right_ty)],
                }
            }
            Pattern::Cons { head, tail, .. } => {
                let (elem_ty, tail_ty) = match ty {
                    Some(CoreType::List(elem)) => (Some(elem.as_ref()), ty),
                    _ => (None, None),
                };
                CorePat::Con {
                    tag: CoreTag::Cons,
                    fields: vec![
                        self.lower_pattern_typed(head, elem_ty),
                        self.lower_pattern_typed(tail, tail_ty),
                    ],
                }
            }
            Pattern::EmptyList { .. } => CorePat::EmptyList,
            // @KI-229: `()` is the unit pattern, which unit always matches.
            Pattern::Tuple { elements, .. } if elements.is_empty() => CorePat::Wildcard,
            Pattern::Tuple { elements, .. } => {
                let elem_types: Vec<Option<&CoreType>> = match ty {
                    Some(CoreType::Tuple(elems)) if elems.len() == elements.len() => {
                        elems.iter().map(Some).collect()
                    }
                    _ => vec![None; elements.len()],
                };
                CorePat::Tuple(
                    elements
                        .iter()
                        .zip(elem_types)
                        .map(|(p, t)| self.lower_pattern_typed(p, t))
                        .collect(),
                )
            }
            Pattern::Constructor { name, fields, .. } => {
                let field_types = self.ctor_field_types_at(*name, ty, fields.len());
                CorePat::Con {
                    tag: CoreTag::Named(*name),
                    fields: fields
                        .iter()
                        .zip(&field_types)
                        .map(|(p, t)| self.lower_pattern_typed(p, t.as_ref()))
                        .collect(),
                }
            }
            Pattern::NamedConstructor { name, fields, .. } => {
                // Proposal 0152: reorder named fields into declaration order
                // and emit as a positional constructor pattern. Unknown or
                // duplicate fields have already been diagnosed in HM; we
                // recover with wildcards for any missing slot.
                let declared = self.ctor_field_names.get(name).cloned().unwrap_or_default();
                let field_types = self.ctor_field_types_at(*name, ty, declared.len());
                let mut positional: Vec<CorePat> =
                    (0..declared.len()).map(|_| CorePat::Wildcard).collect();
                for field in fields {
                    if let Some(index) = declared.iter().position(|n| *n == field.name) {
                        let field_ty = field_types[index].as_ref();
                        positional[index] = match &field.pattern {
                            Some(p) => self.lower_pattern_typed(p, field_ty),
                            None => {
                                CorePat::Var(self.bind_name_of_type(field.name, field_ty.cloned()))
                            }
                        };
                    }
                }
                CorePat::Con { tag: CoreTag::Named(*name), fields: positional }
            }
        }
    }
}
