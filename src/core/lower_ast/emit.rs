//! Dictionary arguments at call sites, from evidence (0.0.8 plan, step 1e).
//!
//! A call takes its dictionaries from the solver's answer at the occurrence
//! that raised them, and nothing else:
//!
//! - a class-method call raised its predicate at the call. A dictionary
//!   parameter is projected for the method's slot; an instance's dictionary
//!   becomes a direct call to the instance's method, applied to the
//!   dictionaries the instance's context needs;
//! - a call to a constrained function raised its predicates at the callee,
//!   and passes their dictionaries ahead of its own arguments.
//!
//! A constrained function or a class method passed as a value raised its
//! predicates at the name. It becomes a function of its own parameters that
//! calls it.
//!
//! A site with no usable evidence is an internal error naming it.
//!
//! An operator raised its class's predicate at its own expression. It is the
//! built-in `PrimOp` on the types that has, and a call of the class's method
//! everywhere else ([`EvidenceMap::operator_method`]).
//!
//! [`EvidenceMap::operator_method`]: crate::types::evidence::EvidenceMap::operator_method

use crate::{
    ast::type_infer::constraint::WantedClassConstraintOrigin,
    core::{CoreBinder, CoreEffectRow, CoreExpr, CorePrimOp, CoreType},
    diagnostics::{Diagnostic, DiagnosticBuilder},
    source::position::Span,
    syntax::{
        Identifier,
        expression::{ExprId, Expression},
        symbol::Symbol,
    },
    types::{class_id::ClassId, evidence::EvidenceSite, translate::DictArg},
};

use super::{AstLowerer, typing::with_dictionaries};

impl AstLowerer<'_> {
    /// Lower the call `call_id` at `span` with its dictionaries from
    /// evidence.
    pub(super) fn lower_call_from_evidence(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        call_id: ExprId,
        span: Span,
    ) -> CoreExpr {
        let (func, mut args) = if self.raised_method_call(call_id) {
            self.method_call_from_evidence(function, call_id, span)
        } else {
            if let Some(method) = self.unraised_method_call(function, call_id) {
                let method = self
                    .interner
                    .and_then(|interner| interner.try_resolve(method))
                    .unwrap_or("<unnamed>");
                self.site_error(
                    span,
                    &format!("the call to the class method `{method}` raised no predicate"),
                );
            }
            self.constrained_call_from_evidence(function, arguments)
        };
        args.extend(arguments.iter().map(|argument| self.lower_expr(argument)));
        CoreExpr::App { func: Box::new(func), args, span }
    }

    /// The method a call inference classified as a class-method call names,
    /// when the call raised no predicate for it.
    pub(super) fn unraised_method_call(
        &self,
        function: &Expression,
        call_id: ExprId,
    ) -> Option<Identifier> {
        let evidence = self.evidence?;
        if !evidence.is_method_call(call_id) || self.raised_method_call(call_id) {
            return None;
        }
        match function {
            Expression::Identifier { name, .. } => Some(*name),
            Expression::MemberAccess { member, .. } => Some(*member),
            _ => None,
        }
    }

    /// Whether the call `call_id` raised its method's predicate.
    pub(super) fn raised_method_call(&self, call_id: ExprId) -> bool {
        self.evidence
            .and_then(|evidence| evidence.predicate(&EvidenceSite::new(call_id, 0)))
            .is_some_and(|predicate| predicate.origin == WantedClassConstraintOrigin::MethodCall)
    }

    /// The function a class-method call applies, and the dictionaries it
    /// passes ahead of the call's own arguments.
    fn method_call_from_evidence(
        &mut self,
        function: &Expression,
        call_id: ExprId,
        span: Span,
    ) -> (CoreExpr, Vec<CoreExpr>) {
        let fallback = |this: &mut Self| (this.lower_callee(function, 0), Vec::new());
        // The callee's own type is the method's at this call, without the
        // dictionaries the instance's method takes.
        let method_ty =
            self.writes_types.then(|| self.expr_core_type(function.expr_id())).flatten();
        let method = match function {
            Expression::Identifier { name, .. } => *name,
            Expression::MemberAccess { member, .. } => *member,
            _ => {
                self.site_error(span, "a method call whose callee is not a name");
                return fallback(self);
            }
        };
        let Some(dictionaries) = self.site_dict_args(call_id, span) else {
            return fallback(self);
        };
        let predicate =
            self.evidence.and_then(|evidence| evidence.predicate(&EvidenceSite::new(call_id, 0)));
        let Some(predicate) = predicate else {
            return fallback(self);
        };
        let class = predicate.class_id;
        match dictionaries.as_slice() {
            // A marker class: no dictionary to read the method from.
            [] => fallback(self),
            [dictionary] => self
                .method_of_dictionary(class, method, dictionary, method_ty, span)
                .unwrap_or_else(|| fallback(self)),
            _ => {
                self.site_error(span, "a method call answered with more than one dictionary");
                fallback(self)
            }
        }
    }

    /// The function `dictionary` has for `method` of `class`, whose type at the
    /// site at `span` is `method_ty`, and the dictionaries it takes first.
    fn method_of_dictionary(
        &mut self,
        class: ClassId,
        method: Identifier,
        dictionary: &DictArg,
        method_ty: Option<CoreType>,
        span: Span,
    ) -> Option<(CoreExpr, Vec<CoreExpr>)> {
        let (class_env, interner) = (self.class_env?, self.interner?);
        let (instance, context) = match dictionary {
            DictArg::Param { .. } => {
                let Some(slot) = class_env.method_slot(class, method) else {
                    self.site_error(span, "the method has no slot in its class's dictionary");
                    return None;
                };
                let Some(object) = self.render_dict_arg(dictionary, span) else {
                    self.site_error(span, "the dictionary parameter it names has no binder");
                    return None;
                };
                let func = CoreExpr::TupleField { object: Box::new(object), index: slot, span };
                return Some((self.typed(func, method_ty), Vec::new()));
            }
            DictArg::Global { instance } => (instance, [].as_slice()),
            DictArg::Applied { instance, context } => (instance, context.as_slice()),
            DictArg::None => return None,
        };
        let mangled = crate::types::class_env::mangled_method_name(
            instance.class_id,
            &instance.dict_type_key,
            interner.resolve(method),
            interner,
        );
        let Some(mangled) = interner.lookup(&mangled) else {
            self.site_error(span, &format!("no instance method `{mangled}` was generated"));
            return None;
        };
        let context_types: Option<Vec<_>> =
            context.iter().map(|arg| self.dict_arg_type(arg)).collect();
        let Some(context) =
            context.iter().map(|arg| self.render_dict_arg(arg, span)).collect::<Option<Vec<_>>>()
        else {
            self.site_error(span, "a dictionary its instance's context needs is unbuildable");
            return None;
        };
        let ty =
            method_ty.zip(context_types).map(|(ty, context)| with_dictionaries(context, 0, ty));
        Some((self.typed(CoreExpr::external_var(mangled, span), ty), context))
    }

    /// The call `left operator right` is, when it is one of a class method and
    /// not the built-in instruction.
    pub(super) fn operator_from_evidence(
        &mut self,
        left: &Expression,
        operator: &str,
        right: &Expression,
        span: Span,
        id: ExprId,
    ) -> Option<CoreExpr> {
        let found =
            self.evidence?.operator_method(id, operator, self.class_env?, self.interner?)?;
        let operands =
            [left, right].into_iter().map(|operand| self.expr_core_type(operand.expr_id()));
        let method_ty = operands.collect::<Option<Vec<_>>>().zip(self.expr_core_type(id)).map(
            |(params, result)| CoreType::Function(params, CoreEffectRow::pure(), Box::new(result)),
        );
        let (func, mut args) =
            self.method_of_dictionary(found.class, found.name, &found.dictionary, method_ty, span)?;
        args.push(self.lower_expr(left));
        args.push(self.lower_expr(right));
        let call = CoreExpr::App { func: Box::new(func), args, span };
        Some(if found.negated {
            CoreExpr::PrimOp { op: CorePrimOp::Not, args: vec![call], span }
        } else {
            call
        })
    }

    /// The callee of a call that is not a method call, and the dictionaries
    /// its predicates ask for.
    ///
    /// A call that already passes `__dict_*` variables first is a forwarder:
    /// generated code handing on its own dictionaries. Its predicates must be
    /// answered by exactly those, and nothing is added.
    fn constrained_call_from_evidence(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
    ) -> (CoreExpr, Vec<CoreExpr>) {
        let callee = function.expr_id();
        let callee_span = function.span();
        let raised = self.evidence.map_or(0, |evidence| evidence.raised(callee));
        let forwarded = self.forwarded_dictionaries(arguments);
        let func = self.lower_callee(function, forwarded.len());
        if raised == 0 {
            // A call to an enclosing definition that takes dictionaries: its
            // own recursive call, with no declared signature to raise them.
            if let Expression::Identifier { name: callee_name, .. } = function
                && self.constrained_bodies.contains(callee_name)
            {
                let callee_name = *callee_name;
                let callee_name = self
                    .interner
                    .and_then(|interner| interner.try_resolve(callee_name))
                    .unwrap_or("<unnamed>");
                self.site_error(
                    callee_span,
                    &format!(
                        "it calls `{callee_name}`, which takes dictionaries, but raised no \
                         predicate there (KI-101)"
                    ),
                );
            }
            return (func, Vec::new());
        }
        let Some(dictionaries) = self.site_dict_args(callee, callee_span) else {
            return (func, Vec::new());
        };
        let Some(rendered) = dictionaries
            .iter()
            .map(|arg| self.render_dict_arg(arg, callee_span))
            .collect::<Option<Vec<_>>>()
        else {
            self.site_error(callee_span, "a dictionary its evidence names is unbuildable");
            return (func, Vec::new());
        };

        if forwarded.is_empty() {
            return (func, rendered);
        }
        let rendered_names = rendered
            .iter()
            .map(|dictionary| match dictionary {
                CoreExpr::Var { var, .. } => Some(var.name),
                CoreExpr::Typed { expr, .. } => match expr.as_ref() {
                    CoreExpr::Var { var, .. } => Some(var.name),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        if rendered_names != forwarded.iter().copied().map(Some).collect::<Vec<_>>() {
            self.site_error(
                callee_span,
                "a forwarder passes dictionaries other than the ones evidence names",
            );
        }
        (func, Vec::new())
    }

    /// Lower `name`, used other than as the function of a call.
    ///
    /// @KI-090: a constrained function takes its dictionaries first, and what
    /// calls the value doesn't know of them. So the value is
    /// `\(x) -> dbl(dictionary, x)`. A class method is a value the same way,
    /// and the instance's own method when that takes no dictionaries.
    pub(super) fn lower_name_as_value(&mut self, name: &Expression) -> CoreExpr {
        let (id, span) = (name.expr_id(), name.span());
        if self.evidence.is_none_or(|evidence| evidence.raised(id) == 0) {
            return self.lower_callee(name, 0);
        }
        let ty = self.expr_core_type(id);
        let (func, mut args) = if self.raised_method_call(id) {
            self.method_call_from_evidence(name, id, span)
        } else {
            self.constrained_call_from_evidence(name, &[])
        };
        let Some(CoreType::Function(param_types, _, result)) = ty.filter(|_| !args.is_empty())
        else {
            return func;
        };
        let params: Vec<_> =
            param_types.iter().map(|ty| self.fresh_lambda_param(ty.clone())).collect();
        args.extend(params.iter().map(|param| CoreExpr::bound_var(param, span)));
        CoreExpr::Lam {
            params,
            param_types: param_types.into_iter().map(Some).collect(),
            result_ty: Some(*result),
            body: Box::new(CoreExpr::App { func: Box::new(func), args, span }),
            span,
        }
    }

    /// A parameter of type `ty` for a function the source doesn't write.
    fn fresh_lambda_param(&mut self, ty: CoreType) -> CoreBinder {
        let name = Symbol::new(6_000_000 + self.fresh);
        self.fresh += 1;
        self.bind_name_of_type(name, Some(ty))
    }

    /// The leading arguments that are dictionary variables.
    fn forwarded_dictionaries(&self, arguments: &[Expression]) -> Vec<Identifier> {
        let Some(interner) = self.interner else {
            return Vec::new();
        };
        arguments
            .iter()
            .map_while(|argument| match argument {
                Expression::Identifier { name, .. }
                    if crate::types::class_env::is_dictionary_name(interner.resolve(*name)) =>
                {
                    Some(*name)
                }
                _ => None,
            })
            .collect()
    }

    /// The dictionaries the occurrence `id` at `span` passes, or `None` after
    /// reporting why it has none: its predicates were raised by another
    /// expression, or one has no answer that can be built.
    fn site_dict_args(&mut self, id: ExprId, span: Span) -> Option<Vec<DictArg>> {
        let evidence = self.evidence?;
        if let Some(predicate) = evidence.predicate(&EvidenceSite::new(id, 0))
            && predicate.span.start != span.start
        {
            let raised_at = predicate.span.start;
            self.site_error(
                span,
                &format!(
                    "its evidence was raised at {}:{}, by another expression",
                    raised_at.line, raised_at.column
                ),
            );
            return None;
        }
        let args = evidence.dict_args_at(id);
        if args.is_none() {
            let classes = (0..evidence.raised(id))
                .filter_map(|index| evidence.predicate(&EvidenceSite::new(id, index)))
                .filter_map(|predicate| {
                    self.interner.and_then(|interner| interner.try_resolve(predicate.class_name))
                })
                .collect::<Vec<_>>()
                .join(", ");
            self.site_error(
                span,
                &format!("a predicate it raised ({classes}) has no answer that can be built"),
            );
        }
        args
    }

    /// Record that the site at `span` cannot be lowered from its evidence.
    pub(super) fn site_error(&mut self, span: Span, problem: &str) {
        let error: Diagnostic = crate::ice!(format!(
            "lowering the site at {}:{} from its evidence: {problem}",
            span.start.line, span.start.column
        ))
        .with_span(span);
        self.errors.push(error);
    }
}
