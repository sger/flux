use super::*;
use crate::syntax::expression::StringPart;

mod access;
mod calls;
mod checked;
mod collections;
mod control_flow;
mod effects_nodes;
mod index;
mod lambda;
pub(super) mod named_fields;
mod operators;
mod patterns;

impl<'a> InferCtx<'a> {
    /// Infer an identifier use, instantiating its scheme or reporting a strict-mode hole.
    ///
    /// A class method that isn't `called` has the type its class declares: its
    /// dispatch stub's also has the `Panic` of the stub's body.
    fn infer_identifier_expression(
        &mut self,
        expr: &Expression,
        name: Identifier,
        called: bool,
    ) -> InferType {
        let method = (!called && self.names_class_method(expr))
            .then(|| self.resolved_class_method_scheme(name))
            .flatten();
        if let Some(scheme) = method
            .or_else(|| self.env.lookup(name).cloned())
            .or_else(|| self.resolved_class_method_scheme(name))
        {
            self.record_group_use(&scheme, expr);
            return self.instantiate_use(scheme, Some(expr.expr_id()), expr.span());
        }

        // A `_` / `_name` with no binding in scope is a typed hole: record it (it
        // gets a fresh ordinary var so context fixes its type) and report it at
        // finalization, rather than treating it as a failed lookup.
        if super::holes::is_hole_name(self.interner.resolve(name)) {
            return self.record_hole(name, expr.span());
        }

        if self.known_flow_names.contains(&name) {
            self.emit_missing_flow_hm_signature(name, expr.span());
        }
        let ty = self.alloc_fallback_var();
        // A call of it knows the types of its arguments.
        if !called {
            self.mark_untyped(&ty);
        }
        ty
    }

    /// The scheme of the class method the name `name` resolves to.
    ///
    /// A call needs it when nothing binds the name. A method's dispatch stub
    /// normally binds it. When another class's stub already claims the name (a
    /// class of the unit sharing a method name with a preloaded one,
    /// `LocalEq.eq` beside `Eq.eq`), the unit's class still owns the bare name,
    /// and a call to it is a call to that method.
    fn resolved_class_method_scheme(&self, name: Identifier) -> Option<Scheme> {
        let class_env = self.class_env.as_ref()?;
        let class = class_env.lookup_class_by_id(self.lookup_class_method(name)?)?;
        let method = class.methods.iter().find(|method| method.name == name)?;
        Some(self.class_method_scheme(class_env, class, method))
    }

    /// Handle future or unsupported expression variants.
    fn infer_unsupported_expression(&mut self, _expr: &Expression) -> InferType {
        self.alloc_fallback_var()
    }

    /// Infer an expression and record its resolved HM type under a stable node id.
    ///
    /// Uses a single flat match over all expression variants — each variant is
    /// dispatched exactly once with no intermediate Option layers.
    pub(super) fn infer_expression(&mut self, expr: &Expression) -> InferType {
        let expr_id = expr.expr_id();
        let enclosing_expr = self.current_expr.replace(expr_id);
        let called = self.callee.take() == Some(expr_id);

        let inferred = match expr {
            // Literals
            Expression::Integer { .. } => InferType::Con(TypeConstructor::Int),
            Expression::Float { .. } => InferType::Con(TypeConstructor::Float),
            Expression::Boolean { .. } => InferType::Con(TypeConstructor::Bool),
            Expression::String { .. } => InferType::Con(TypeConstructor::String),
            // @KI-302: a part may have any type, but it is an expression like
            // any other: its own type errors, and its calls' predicates.
            Expression::InterpolatedString { parts, .. } => {
                for part in parts {
                    if let StringPart::Interpolation(value) = part {
                        self.infer_expression(value);
                    }
                }
                InferType::Con(TypeConstructor::String)
            }
            Expression::None { .. } => {
                InferType::App(TypeConstructor::Option, vec![self.env.alloc_infer_type_var()])
            }
            // Wrappers
            Expression::Some { value, .. } => {
                let inner = self.infer_expression(value);
                InferType::App(TypeConstructor::Option, vec![inner])
            }
            Expression::Left { value, .. } => {
                let inner = self.infer_expression(value);
                let right = self.env.alloc_infer_type_var();
                InferType::App(TypeConstructor::Either, vec![inner, right])
            }
            Expression::Right { value, .. } => {
                let inner = self.infer_expression(value);
                let left = self.env.alloc_infer_type_var();
                InferType::App(TypeConstructor::Either, vec![left, inner])
            }
            // Identifiers
            Expression::Identifier { name, .. } => {
                self.infer_identifier_expression(expr, *name, called)
            }
            // Operators
            Expression::Prefix { operator, right, .. } => {
                self.infer_prefix_expression(operator, right)
            }
            Expression::Infix { left, operator, right, span, .. } => {
                self.infer_infix_expression(left, operator, right, *span)
            }
            // Control flow
            Expression::If { condition, consequence, alternative, span, .. } => {
                self.infer_if_expression(condition, consequence, alternative, *span)
            }
            Expression::DoBlock { block, .. } => self.infer_block(block),
            Expression::Match { scrutinee, arms, span, .. } => {
                self.infer_match_expression(MatchInferInput { scrutinee, arms, span: *span })
            }
            // Functions
            Expression::Function {
                parameters,
                parameter_types,
                return_type,
                effects,
                body,
                ..
            } => self.infer_lambda_expression(LambdaInferInput {
                parameters,
                parameter_types,
                return_type,
                effects,
                body,
            }),
            Expression::Call { function, arguments, span, .. } => {
                self.infer_call_expression(CallInferInput { function, arguments, span: *span })
            }
            // Collections
            Expression::TupleLiteral { elements, .. } => {
                self.infer_tuple_literal_expression(elements)
            }
            Expression::ListLiteral { elements, span, .. } => {
                self.infer_list_literal_expression(elements, *span)
            }
            Expression::ArrayLiteral { elements, .. } => {
                self.infer_array_literal_expression(elements)
            }
            Expression::EmptyList { .. } => {
                InferType::App(TypeConstructor::List, vec![self.env.alloc_infer_type_var()])
            }
            Expression::Hash { pairs, .. } => self.infer_hash_literal_expression(pairs),
            Expression::Cons { head, tail, span, .. } => {
                self.infer_cons_expression(head, tail, *span)
            }
            // Access
            Expression::Index { left, index, span, .. } => {
                self.infer_index_expression(left, index, *span)
            }
            Expression::MemberAccess { object, member, .. } => {
                self.infer_member_access_expression(expr, object, *member)
            }
            Expression::TupleFieldAccess { object, index, span, .. } => {
                self.infer_tuple_field_access_expression(object, *index, *span)
            }
            // Effects
            Expression::Perform { effect, operation, args, span, .. } => {
                self.infer_perform_expression(*effect, *operation, args, *span)
            }
            Expression::Handle { expr: handled, effect, parameter, arms, .. } => {
                self.infer_handle_expression(handled, *effect, parameter.as_deref(), arms)
            }
            Expression::Sealing { expr, .. } => self.infer_expression(expr),
            // Named-field construction & spread (Proposal 0152)
            Expression::NamedConstructor { name, fields, span, .. } => {
                self.infer_named_constructor_call(*name, fields, *span)
            }
            Expression::Spread { base, overrides, span, .. } => {
                self.infer_spread_expression(base, overrides, *span)
            }
            // Fallback guards against future Expression variants
            #[allow(unreachable_patterns)]
            _ => self.infer_unsupported_expression(expr),
        };
        self.emit_method_value_constraint(expr, &inferred, called);

        self.current_expr = enclosing_expr;
        let resolved = inferred.apply_type_subst(&self.subst);
        // @KI-315: a type recorded for no expression in particular was read
        // back for every other expression without an id.
        if expr_id.is_set() {
            self.expr_types.insert(expr_id, resolved.clone());
        }
        resolved
    }
}
