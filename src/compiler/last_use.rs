//! Which reads that hand a local on are its last.
//!
//! The VM copies a local onto the stack and leaves the original in its slot,
//! so a value handed to a function keeps a second reference and an array
//! update behind it copies the whole array (KI-261). A read found here is
//! moved out of its slot instead.
//!
//! Handed on means a call argument, a field of a new value, the value of a
//! `let`, or the result of a branch. An operand is only looked at, so it isn't
//! reported, and the peephole pass can still fuse it.
//!
//! The walk goes backwards through one function body, carrying the names that
//! are still read later. Two choices keep it simple and safe:
//! - Names, not bindings, are tracked, and binding a name never ends it. An
//!   inner binding of the same name can only keep a local from moving.
//! - Anything evaluated in an order this pass doesn't follow counts the reads
//!   of its siblings as later ones.
//!
//! A closure reads every name in its body where it is built, and nothing
//! inside it is moved: its body is a function of its own, walked when that
//! function is compiled.

use std::collections::HashSet;

use crate::{
    ast::visit::{Visitor, walk_expr},
    syntax::{
        block::Block,
        expression::{ExprId, Expression, StringPart},
        statement::Statement,
        symbol::Symbol,
    },
};

type Names = HashSet<Symbol>;

/// The reads in `body` that hand a name on for the last time. The caller still
/// has to check that the name is a local no closure captures.
pub(super) fn last_uses(body: &Block) -> HashSet<ExprId> {
    let mut uses = LastUses::default();
    uses.block(body, &Names::new());
    // A pass may copy a node along with its id, so an id has to be a last read
    // everywhere it appears.
    for id in &uses.keeps {
        uses.moves.remove(id);
    }
    uses.moves.remove(&ExprId::UNSET);
    uses.moves
}

/// Collects every name and id read in a subtree, closures included.
#[derive(Default)]
struct Reads {
    names: Names,
    ids: HashSet<ExprId>,
}

impl<'ast> Visitor<'ast> for Reads {
    fn visit_expr(&mut self, expr: &'ast Expression) {
        if let Expression::Identifier { name, id, .. } = expr {
            self.names.insert(*name);
            self.ids.insert(*id);
        }
        walk_expr(self, expr);
    }
}

fn reads_of_expr(expr: &Expression) -> Reads {
    let mut reads = Reads::default();
    reads.visit_expr(expr);
    reads
}

fn reads_of_statement(statement: &Statement) -> Reads {
    let mut reads = Reads::default();
    reads.visit_stmt(statement);
    reads
}

fn reads_of_block(block: &Block) -> Names {
    block.statements.iter().flat_map(|statement| reads_of_statement(statement).names).collect()
}

fn union(names: &Names, more: &Names) -> Names {
    names.union(more).copied().collect()
}

#[derive(Default)]
struct LastUses {
    moves: HashSet<ExprId>,
    keeps: HashSet<ExprId>,
}

impl LastUses {
    fn block(&mut self, block: &Block, after: &Names) {
        let mut live = after.clone();
        // `binding_groups::plan_block` may build a nested function's closure
        // later than its place in the source, so what it captures is read
        // throughout the block.
        for statement in &block.statements {
            if matches!(statement, Statement::Function { .. }) {
                let reads = reads_of_statement(statement);
                live.extend(reads.names);
                self.keeps.extend(reads.ids);
            }
        }
        for statement in block.statements.iter().rev() {
            match statement {
                Statement::Function { .. } => {}
                Statement::Let { value, .. }
                | Statement::LetDestructure { value, .. }
                | Statement::Assign { value, .. }
                | Statement::Return { value: Some(value), .. }
                | Statement::Expression { expression: value, .. } => {
                    self.hand_on(value, &live);
                    live.extend(reads_of_expr(value).names);
                }
                _ => {
                    let reads = reads_of_statement(statement);
                    live.extend(reads.names);
                    self.keeps.extend(reads.ids);
                }
            }
        }
    }

    /// Walks an expression whose value is passed on, after which the names in
    /// `after` are still read.
    fn hand_on(&mut self, expr: &Expression, after: &Names) {
        if let Expression::Identifier { name, id, .. } = expr {
            let uses = if after.contains(name) { &mut self.keeps } else { &mut self.moves };
            uses.insert(*id);
        } else {
            self.expr(expr, after);
        }
    }

    /// Walks `expr`, after which the names in `after` are still read.
    fn expr(&mut self, expr: &Expression, after: &Names) {
        match expr {
            Expression::Call { function, arguments, .. } => {
                // The callee is compiled first, but `OpGetLocalCall1` reads a
                // local callee after its argument, so its names stay live
                // through the arguments.
                let mut live = union(after, &reads_of_expr(function).names);
                for argument in arguments.iter().rev() {
                    self.hand_on(argument, &live);
                    live.extend(reads_of_expr(argument).names);
                }
                self.expr(function, &live);
            }
            Expression::If { condition, consequence, alternative, .. } => {
                let mut live = union(after, &reads_of_block(consequence));
                self.block(consequence, after);
                if let Some(alternative) = alternative {
                    live.extend(reads_of_block(alternative));
                    self.block(alternative, after);
                }
                self.expr(condition, &live);
            }
            Expression::DoBlock { block, .. } => self.block(block, after),
            Expression::Match { scrutinee, arms, .. } => {
                // A failed guard goes on to the later arms, which may test the
                // scrutinee again.
                let whole = union(after, &reads_of_expr(expr).names);
                for arm in arms {
                    self.hand_on(&arm.body, after);
                    if let Some(guard) = &arm.guard {
                        self.expr(guard, &whole);
                    }
                }
                let mut live = after.clone();
                for arm in arms {
                    live.extend(reads_of_expr(&arm.body).names);
                    if let Some(guard) = &arm.guard {
                        live.extend(reads_of_expr(guard).names);
                    }
                }
                self.expr(scrutinee, &live);
            }
            Expression::Some { value, .. }
            | Expression::Left { value, .. }
            | Expression::Right { value, .. } => self.hand_on(value, after),
            Expression::Prefix { right: value, .. }
            | Expression::MemberAccess { object: value, .. }
            | Expression::TupleFieldAccess { object: value, .. }
            | Expression::Sealing { expr: value, .. } => self.expr(value, after),
            Expression::Infix { left, right, .. }
            | Expression::Index { left, index: right, .. } => {
                self.siblings(&[left, right], after, Self::expr)
            }
            Expression::Cons { head, tail, .. } => {
                self.siblings(&[head, tail], after, Self::hand_on)
            }
            Expression::ListLiteral { elements, .. }
            | Expression::ArrayLiteral { elements, .. }
            | Expression::TupleLiteral { elements, .. }
            | Expression::Perform { args: elements, .. } => {
                self.siblings(&elements.iter().collect::<Vec<_>>(), after, Self::hand_on)
            }
            Expression::Hash { pairs, .. } => {
                let parts: Vec<_> = pairs.iter().flat_map(|(key, value)| [key, value]).collect();
                self.siblings(&parts, after, Self::hand_on)
            }
            Expression::InterpolatedString { parts, .. } => {
                let parts: Vec<_> = parts
                    .iter()
                    .filter_map(|part| match part {
                        StringPart::Interpolation(expr) => Some(expr.as_ref()),
                        StringPart::Literal(_) => None,
                    })
                    .collect();
                self.siblings(&parts, after, Self::expr)
            }
            // A handler's body and clauses are compiled as closures. The named
            // forms are gone by now, and the rest hold no call.
            Expression::Identifier { .. }
            | Expression::Function { .. }
            | Expression::Handle { .. }
            | Expression::NamedConstructor { .. }
            | Expression::Spread { .. }
            | Expression::Integer { .. }
            | Expression::Float { .. }
            | Expression::String { .. }
            | Expression::Boolean { .. }
            | Expression::EmptyList { .. }
            | Expression::None { .. } => self.keeps.extend(reads_of_expr(expr).ids),
        }
    }

    /// Walks expressions whose order this pass doesn't rely on: `<` is compiled
    /// as `>` with its sides swapped, `OpGetLocalIndex` reads a local after its
    /// subscript, and a map's entries are sorted.
    fn siblings(
        &mut self,
        parts: &[&Expression],
        after: &Names,
        walk: fn(&mut Self, &Expression, &Names),
    ) {
        let reads: Vec<Names> = parts.iter().map(|part| reads_of_expr(part).names).collect();
        // What the parts before this one read, then what the later ones do.
        let mut before = vec![after.clone()];
        for names in &reads {
            let next = union(before.last().unwrap_or(after), names);
            before.push(next);
        }
        let mut later = Names::new();
        for (index, part) in parts.iter().enumerate().rev() {
            walk(self, part, &union(&before[index], &later));
            later.extend(&reads[index]);
        }
    }
}
