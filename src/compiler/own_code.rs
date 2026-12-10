//! Searches the code a function runs itself, for the checks that choose
//! between the CFG path and the AST compiler.
//!
//! @KI-271: each of those checks used to walk the body by hand and stop at
//! the expressions it didn't name, so an error inside an operand was never
//! found and the CFG path, which reports almost none, compiled the function.
//! The walk is now the AST's own visitor, which reaches every expression.

use crate::{
    ast::visit::{Visitor, walk_block, walk_expr, walk_stmt},
    syntax::{block::Block, expression::Expression, statement::Statement, symbol::Symbol},
};

/// Whether `is_match` accepts an expression that `body` evaluates when it
/// runs. The body of a lambda or of a nested `fn` runs later, under effects
/// and parameters of its own, so it isn't searched.
pub(super) fn any_expr(body: &Block, is_match: impl FnMut(&Expression) -> bool) -> bool {
    struct Search<F> {
        is_match: F,
        found: bool,
    }
    impl<'ast, F: FnMut(&Expression) -> bool> Visitor<'ast> for Search<F> {
        fn visit_stmt(&mut self, stmt: &'ast Statement) {
            if !self.found && !matches!(stmt, Statement::Function { .. }) {
                walk_stmt(self, stmt);
            }
        }

        fn visit_expr(&mut self, expr: &'ast Expression) {
            self.found = self.found || (self.is_match)(expr);
            if !self.found && !matches!(expr, Expression::Function { .. }) {
                walk_expr(self, expr);
            }
        }
    }
    let mut search = Search { is_match, found: false };
    walk_block(&mut search, body);
    search.found
}

/// Whether `is_match` accepts `body` or a block inside it. A lambda's body is
/// a block of this function, passed with the lambda's parameters; a nested
/// `fn` is checked when it is compiled.
pub(super) fn any_block(
    body: &Block,
    parameters: &[Symbol],
    is_match: impl FnMut(&Block, &[Symbol]) -> bool,
) -> bool {
    struct Search<F> {
        is_match: F,
        found: bool,
    }
    impl<F: FnMut(&Block, &[Symbol]) -> bool> Search<F> {
        fn block(&mut self, block: &Block, parameters: &[Symbol]) {
            self.found = self.found || (self.is_match)(block, parameters);
            if !self.found {
                walk_block(self, block);
            }
        }
    }
    impl<'ast, F: FnMut(&Block, &[Symbol]) -> bool> Visitor<'ast> for Search<F> {
        fn visit_block(&mut self, block: &'ast Block) {
            self.block(block, &[]);
        }

        fn visit_stmt(&mut self, stmt: &'ast Statement) {
            if !self.found && !matches!(stmt, Statement::Function { .. }) {
                walk_stmt(self, stmt);
            }
        }

        fn visit_expr(&mut self, expr: &'ast Expression) {
            match expr {
                _ if self.found => {}
                Expression::Function { parameters, body, .. } => self.block(body, parameters),
                _ => walk_expr(self, expr),
            }
        }
    }
    let mut search = Search { is_match, found: false };
    search.block(body, parameters);
    search.found
}
