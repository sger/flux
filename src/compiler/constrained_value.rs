//! A constrained function passed as a value, on the AST path (KI-090).
//!
//! Such a function takes its dictionaries first, and what calls the value
//! doesn't know of them. Core lowering makes the value a lambda that passes
//! them (`AstLowerer::lower_name_as_value`). A function the VM compiles from
//! the AST doesn't go through Core, so the same lambda is made here, from the
//! same evidence.

use crate::{
    compiler::Compiler,
    diagnostics::position::Span,
    syntax::{
        Identifier,
        block::Block,
        effect_expr::EffectExpr,
        expression::{ExprId, Expression},
        statement::Statement,
    },
    types::{class_env::ResolvedDictionaryRef, infer_type::InferType, translate::DictArg},
};

impl Compiler {
    /// `\(x) -> dbl(dictionary, x)` when `name` is a constrained function used
    /// as a value, or `None` when it is anything else.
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
        let dictionaries = self.evidence_map.dict_args_at(id).filter(|args| !args.is_empty())?;
        let InferType::Fun(param_types, _, row) = self.hm_expr_types.get(&id)? else {
            return None;
        };
        let arity = param_types.len();
        let mut effects: Vec<Identifier> = row.concrete().iter().copied().collect();
        effects.sort_unstable_by_key(|effect| effect.as_u32());

        let mut arguments = dictionaries
            .iter()
            .map(|dictionary| self.dictionary_ast(dictionary, span))
            .collect::<Option<Vec<_>>>()?;
        let parameters: Vec<_> =
            (0..arity).map(|index| self.interner.intern(&format!("$arg{index}"))).collect();
        arguments.extend(parameters.iter().map(|&parameter| variable(parameter, span)));
        let call = Expression::Call {
            function: Box::new(name.clone()),
            arguments,
            span,
            id: ExprId::UNSET,
        };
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
                    arguments: context
                        .iter()
                        .map(|argument| self.dictionary_ast(argument, span))
                        .collect::<Option<_>>()?,
                    span,
                    id: ExprId::UNSET,
                })
            }
            DictArg::Param { owner, index, path } => {
                let params = self.evidence_map.definition(*owner)?.params.clone();
                let name = *self.runtime_dictionary_parameter_names(&params).get(*index)?;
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

fn variable(name: Identifier, span: Span) -> Expression {
    Expression::Identifier { name, span, id: ExprId::UNSET }
}
