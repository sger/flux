//! Dictionaries on the AST path, from the solver's evidence.
//!
//! Core lowering gives a call its dictionaries (`src/core/lower_ast/emit.rs`).
//! A function the VM compiles from the AST doesn't go through Core, so the same
//! is done here on the AST, from the same evidence:
//!
//! - a call of a class method becomes a call of the instance's method, or of
//!   the method in a dictionary parameter;
//! - an operator on a type with its own instance becomes the same;
//! - a call of a constrained function passes the dictionaries it needs;
//! - a constrained function or a class method passed as a value becomes a
//!   lambda that passes them, since what calls the value doesn't know of them.

use crate::{
    ast::type_infer::constraint::WantedClassConstraintOrigin,
    compiler::Compiler,
    diagnostics::position::Span,
    syntax::{
        Identifier,
        block::Block,
        effect_expr::EffectExpr,
        expression::{ExprId, Expression},
        statement::Statement,
    },
    types::{
        class_env::ResolvedDictionaryRef, class_id::ClassId, evidence::EvidenceSite,
        infer_type::InferType, translate::DictArg,
    },
};

impl Compiler {
    /// The call `call` of `function`, with the dictionaries its evidence names,
    /// or `None` when it needs none or the evidence has no answer.
    // @KI-326: they were worked out again from the callee's name and types,
    // which says nothing of a nested function.
    pub(super) fn call_with_evidence(
        &mut self,
        function: &Expression,
        arguments: &[Expression],
        call: ExprId,
        span: Span,
    ) -> Option<Expression> {
        let (callee, mut passed) = match self.method_from_evidence(function, call) {
            Some(method) => method,
            None => self.function_from_evidence(function)?,
        };
        passed.extend_from_slice(arguments);
        Some(Expression::Call {
            function: Box::new(callee),
            arguments: passed,
            span,
            id: ExprId::UNSET,
        })
    }

    /// The constrained function `name`, and the dictionaries it takes first.
    fn function_from_evidence(
        &mut self,
        name: &Expression,
    ) -> Option<(Expression, Vec<Expression>)> {
        let id = name.expr_id();
        let raised = self.evidence_map.predicate(&EvidenceSite::new(id, 0))?;
        if raised.origin == WantedClassConstraintOrigin::MethodCall {
            return None;
        }
        let dictionaries = self.evidence_map.dict_args_at(id).filter(|args| !args.is_empty())?;
        if let Expression::Identifier { name: function, span, .. } = name
            && let Some(copy) = self.copy_for_dictionaries(*function, &dictionaries)
        {
            return Some((variable(copy, *span), Vec::new()));
        }
        Some((without_evidence(name)?, self.dictionary_asts(&dictionaries, name.span())?))
    }

    /// The function that implements the class method `name` at the expression
    /// `site`, and the dictionaries it takes first. `None` when no method was
    /// used there.
    fn method_from_evidence(
        &mut self,
        name: &Expression,
        site: ExprId,
    ) -> Option<(Expression, Vec<Expression>)> {
        let span = name.span();
        let method = match name {
            Expression::Identifier { name, .. } => *name,
            Expression::MemberAccess { member, .. } => *member,
            _ => return None,
        };
        let class = self
            .evidence_map
            .predicate(&EvidenceSite::new(site, 0))
            .filter(|raised| raised.origin == WantedClassConstraintOrigin::MethodCall)?
            .class_id;
        let dictionaries = self.evidence_map.dict_args_at(site)?;
        let [dictionary] = dictionaries.as_slice() else {
            return None;
        };
        self.method_of_dictionary(class, method, dictionary, span)
    }

    /// The call the operator `infix` is, when it is one of a class method and
    /// not the built-in instruction.
    pub(super) fn operator_call(&mut self, infix: &Expression) -> Option<Expression> {
        let Expression::Infix { left, operator, right, span, id } = infix else {
            return None;
        };
        let found =
            self.evidence_map.operator_method(*id, operator, &self.class_env, &self.interner)?;
        let (function, mut arguments) =
            self.method_of_dictionary(found.class, found.name, &found.dictionary, *span)?;
        arguments.extend([left.as_ref().clone(), right.as_ref().clone()]);
        let function = Box::new(function);
        let call = Expression::Call { function, arguments, span: *span, id: ExprId::UNSET };
        Some(if found.negated {
            let (operator, right) = ("!".to_string(), Box::new(call));
            Expression::Prefix { operator, right, span: *span, id: ExprId::UNSET }
        } else {
            call
        })
    }

    /// The function `dictionary` has for `method` of `class`, and the
    /// dictionaries it takes first.
    fn method_of_dictionary(
        &mut self,
        class: ClassId,
        method: Identifier,
        dictionary: &DictArg,
        span: Span,
    ) -> Option<(Expression, Vec<Expression>)> {
        let (instance, context) = match dictionary {
            DictArg::Param { .. } => {
                let slot = self.class_env.method_slot(class, method)?;
                let object = Box::new(self.dictionary_ast(dictionary, span)?);
                let id = ExprId::UNSET;
                let callee = Expression::TupleFieldAccess { object, index: slot, span, id };
                return Some((callee, Vec::new()));
            }
            DictArg::Global { instance } => (instance, [].as_slice()),
            DictArg::Applied { instance, context } => (instance, context.as_slice()),
            DictArg::None => return None,
        };
        let mangled = crate::types::class_env::mangled_method_name(
            instance.class_id,
            &instance.dict_type_key,
            self.interner.resolve(method),
            &self.interner,
        );
        let mangled = self.interner.lookup(&mangled)?;
        Some((variable(mangled, span), self.dictionary_asts(context, span)?))
    }

    fn dictionary_asts(&mut self, arguments: &[DictArg], span: Span) -> Option<Vec<Expression>> {
        arguments.iter().map(|argument| self.dictionary_ast(argument, span)).collect()
    }

    /// The names of the dictionary parameters of the nested function `id`.
    ///
    /// @KI-326: each function's are its own, so that a function inside another
    /// one constrained on the same class can still read the outer one's.
    pub(super) fn nested_dictionary_names(&mut self, id: ExprId) -> Vec<Identifier> {
        let Some(params) = self.evidence_map.definition(id).map(|found| found.params.clone())
        else {
            return Vec::new();
        };
        let names: Vec<_> = self
            .runtime_dictionary_parameter_names(&params)
            .into_iter()
            .map(|name| {
                let own = format!("{}${}", self.interner.resolve(name), id.0);
                self.interner.intern(&own)
            })
            .collect();
        self.nested_dictionaries.insert(id, names.clone());
        names
    }

    /// `\(x) -> dbl(dictionary, x)` when `name` is a constrained function used
    /// as a value, the instance's method when it is a class method, or `None`
    /// when it is anything else.
    // @KI-090: it was compiled as the function itself, which takes more
    // arguments than its type says.
    pub(super) fn constrained_fn_as_value(&mut self, name: &Expression) -> Option<Expression> {
        if !matches!(name, Expression::Identifier { .. } | Expression::MemberAccess { .. }) {
            return None;
        }
        let (id, span) = (name.expr_id(), name.span());
        if self.evidence_map.raised(id) == 0 || self.compiling_callee == Some(id) {
            return None;
        }
        let (callee, mut arguments) = match self.method_from_evidence(name, id) {
            Some((method, dictionaries)) if dictionaries.is_empty() => return Some(method),
            Some(method) => method,
            None => self.function_from_evidence(name)?,
        };
        let InferType::Fun(param_types, _, row) = self.hm_expr_types.get(&id)? else {
            return None;
        };
        let arity = param_types.len();
        let mut effects: Vec<Identifier> = row.concrete().iter().copied().collect();
        effects.sort_unstable_by_key(|effect| effect.as_u32());

        let parameters: Vec<_> =
            (0..arity).map(|index| self.interner.intern(&format!("$arg{index}"))).collect();
        arguments.extend(parameters.iter().map(|&parameter| variable(parameter, span)));
        let call =
            Expression::Call { function: Box::new(callee), arguments, span, id: ExprId::UNSET };
        Some(Expression::Function {
            parameter_types: vec![None; arity],
            parameters,
            return_type: None,
            effects: effects.into_iter().map(|name| EffectExpr::Named { name, span }).collect(),
            body: Block {
                statements: vec![Statement::Expression {
                    expression: call,
                    has_semicolon: false,
                    span,
                }],
                span,
            },
            span,
            id: ExprId::UNSET,
        })
    }

    /// The dictionary `argument` names, or `None` when it has no name here.
    fn dictionary_ast(&mut self, argument: &DictArg, span: Span) -> Option<Expression> {
        match argument {
            DictArg::Global { instance } => {
                let dict_name = instance.dict_name(&self.interner)?;
                let dictionary = ResolvedDictionaryRef { dict_name, context_args: Vec::new() };
                Some(self.lower_dictionary_ref_ast(&dictionary, span))
            }
            DictArg::Applied { instance, context } => {
                let build = instance.dict_name(&self.interner)?;
                Some(Expression::Call {
                    function: Box::new(variable(build, span)),
                    arguments: self.dictionary_asts(context, span)?,
                    span,
                    id: ExprId::UNSET,
                })
            }
            DictArg::Param { owner, index, path } => {
                let name = match self.nested_dictionaries.get(owner) {
                    Some(names) => *names.get(*index)?,
                    None => {
                        let params = self.evidence_map.definition(*owner)?.params.clone();
                        *self.runtime_dictionary_parameter_names(&params).get(*index)?
                    }
                };
                Some(path.iter().fold(variable(name, span), |object, &index| {
                    Expression::TupleFieldAccess {
                        object: Box::new(object),
                        index,
                        span,
                        id: ExprId::UNSET,
                    }
                }))
            }
            DictArg::None => None,
        }
    }
}

/// The name `function` with no id, so that a call already given its
/// dictionaries isn't given them again.
fn without_evidence(function: &Expression) -> Option<Expression> {
    let mut function = function.clone();
    match &mut function {
        Expression::Identifier { id, .. } | Expression::MemberAccess { id, .. } => {
            *id = ExprId::UNSET;
        }
        _ => return None,
    }
    Some(function)
}

fn variable(name: Identifier, span: Span) -> Expression {
    Expression::Identifier { name, span, id: ExprId::UNSET }
}
