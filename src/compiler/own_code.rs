//! Searches the code a function runs itself, for the checks that choose
//! between the CFG path and the AST compiler.
//!
//! @KI-271: each of those checks used to walk the body by hand and stop at
//! the expressions it didn't name, so an error inside an operand was never
//! found and the CFG path, which reports almost none, compiled the function.
//! The walk is now the AST's own visitor, which reaches every expression.

use crate::{
    ast::{
        free_vars::collect_pattern_bindings,
        visit::{Visitor, walk_block, walk_expr, walk_pat, walk_stmt},
    },
    syntax::{
        block::Block,
        expression::{Expression, Pattern},
        statement::Statement,
        symbol::Symbol,
    },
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

/// Whether `is_match` accepts a pattern in `body`, or one inside it. Like
/// [`any_expr`], it skips lambdas and nested `fn`s.
pub(super) fn any_pattern(body: &Block, is_match: impl FnMut(&Pattern) -> bool) -> bool {
    struct Search<F> {
        is_match: F,
        found: bool,
    }
    impl<'ast, F: FnMut(&Pattern) -> bool> Visitor<'ast> for Search<F> {
        fn visit_stmt(&mut self, stmt: &'ast Statement) {
            if !self.found && !matches!(stmt, Statement::Function { .. }) {
                walk_stmt(self, stmt);
            }
        }

        fn visit_expr(&mut self, expr: &'ast Expression) {
            if !self.found && !matches!(expr, Expression::Function { .. }) {
                walk_expr(self, expr);
            }
        }

        fn visit_pat(&mut self, pattern: &'ast Pattern) {
            self.found = self.found || (self.is_match)(pattern);
            if !self.found {
                walk_pat(self, pattern);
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

/// Whether `body` uses a name that nothing in it binds at that point and
/// `is_known` doesn't know. Lambdas, handlers and nested `fn`s aren't searched:
/// the AST compiler compiles a function that has one.
// @KI-250: an arm's names are bound in its guard and body, and a block's in the
// statements after them. Without those, a correct function looked like it had
// an undefined name and lost the CFG path.
pub(super) fn uses_unknown_name(
    body: &Block,
    parameters: &[Symbol],
    is_known: impl FnMut(Symbol) -> bool,
) -> bool {
    struct Search<F> {
        is_known: F,
        bound: Vec<Symbol>,
        found: bool,
    }
    impl<'ast, F: FnMut(Symbol) -> bool> Visitor<'ast> for Search<F> {
        fn visit_block(&mut self, block: &'ast Block) {
            let outer = self.bound.len();
            // A block's functions can call each other, whatever their order.
            self.bound.extend(block.statements.iter().filter_map(|stmt| match stmt {
                Statement::Function { name, .. } => Some(*name),
                _ => None,
            }));
            walk_block(self, block);
            self.bound.truncate(outer);
        }

        fn visit_stmt(&mut self, stmt: &'ast Statement) {
            match stmt {
                // @KI-274: the value is searched without the name it is bound
                // to.
                Statement::Let { name, value, .. } => {
                    self.visit_expr(value);
                    self.bound.push(*name);
                }
                Statement::LetDestructure { pattern, value, .. } => {
                    self.visit_expr(value);
                    self.bound.extend(collect_pattern_bindings(pattern));
                }
                Statement::Function { .. } => {}
                _ => walk_stmt(self, stmt),
            }
        }

        fn visit_expr(&mut self, expr: &'ast Expression) {
            match expr {
                _ if self.found => {}
                Expression::Identifier { name, .. } => {
                    self.found = !self.bound.contains(name) && !(self.is_known)(*name);
                }
                Expression::Match { scrutinee, arms, .. } => {
                    self.visit_expr(scrutinee);
                    for arm in arms {
                        let outer = self.bound.len();
                        self.bound.extend(collect_pattern_bindings(&arm.pattern));
                        if let Some(guard) = &arm.guard {
                            self.visit_expr(guard);
                        }
                        self.visit_expr(&arm.body);
                        self.bound.truncate(outer);
                    }
                }
                Expression::Function { .. } | Expression::Handle { .. } => {}
                // The object may be a module.
                Expression::MemberAccess { object, .. }
                    if matches!(**object, Expression::Identifier { .. }) => {}
                _ => walk_expr(self, expr),
            }
        }
    }
    let mut search = Search { is_known, bound: parameters.to_vec(), found: false };
    search.visit_block(body);
    search.found
}
