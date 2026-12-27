use crate::ast::fold::{self, Folder};
use crate::shared::opt_bisect;
use crate::syntax::{expression::Expression, program::Program};

/// AST desugaring pass.
///
/// Rewrites syntactic sugar into simpler core constructs. Its one rule is
/// double negation elimination: `!!x` → `x`, only when `x` is syntactically a
/// Bool (see [`is_syntactically_bool`]). The pass runs before type inference,
/// and `!!5` is `true`, not `5`.
///
/// This module is designed to be extended as new syntax sugar is added
/// (e.g., cons syntax from proposal 017, async/await from proposal 026).
struct DesugarPass;

impl Folder for DesugarPass {
    fn fold_expr(&mut self, expr: Expression) -> Expression {
        // Fold children first (bottom-up)
        let expr = fold::fold_expr(self, expr);

        // Only act on `!inner` expressions.
        let is_not = matches!(&expr, Expression::Prefix { operator, .. } if operator == "!");
        if !is_not {
            return expr;
        }

        // Destructure owned expression to avoid cloning sub-trees.
        let Expression::Prefix { right, span, id, .. } = expr else { unreachable!() };

        match *right {
            // !!x → x
            Expression::Prefix { ref operator, right: ref inner, .. }
                if operator == "!"
                    && is_syntactically_bool(inner)
                    && opt_bisect::allow("desugar", || "drop a double `!`".to_string()) =>
            {
                let Expression::Prefix { right: inner, .. } = *right else { unreachable!() };
                *inner
            }

            // No simplification; reconstruct the `!inner` expression.
            inner => {
                Expression::Prefix { operator: "!".to_string(), right: Box::new(inner), span, id }
            }
        }
    }
}

/// Whether `expr` is a Bool whatever its operands' types are: a Bool literal,
/// a negation, or a comparison or logical operator.
fn is_syntactically_bool(expr: &Expression) -> bool {
    match expr {
        Expression::Boolean { .. } => true,
        Expression::Prefix { operator, .. } => operator == "!",
        Expression::Infix { operator, .. } => {
            matches!(operator.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||")
        }
        _ => false,
    }
}

/// Apply desugaring rules to a program.
pub fn desugar(program: Program) -> Program {
    // Its rewrites belong to no Core definition (0190 §13).
    opt_bisect::set_def(String::new);
    let mut pass = DesugarPass;
    pass.fold_program(program)
}
