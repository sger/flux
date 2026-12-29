use std::collections::{HashMap, HashSet};

use crate::ast::visit::{self, Visitor};
use crate::syntax::{
    block::Block,
    expression::{Expression, Pattern},
    program::Program,
    statement::Statement,
    symbol::Symbol,
};

/// Collects free variables — identifiers referenced but not bound in scope.
///
/// Uses a flat `HashMap<Symbol, usize>` where the value is the number of
/// active scopes that bind the symbol. This gives O(1) lookup instead of
/// O(depth) linear scan through a scope stack.
struct FreeVarCollector {
    bound: HashMap<Symbol, usize>,
    free: HashSet<Symbol>,
    /// Report every name that may come from outside, for
    /// [`collect_outside_names`].
    report_all_outside: bool,
}

impl FreeVarCollector {
    fn new() -> Self {
        Self { bound: HashMap::new(), free: HashSet::new(), report_all_outside: false }
    }

    fn reference(&mut self, name: Symbol) {
        if !self.is_bound(name) {
            self.free.insert(name);
        }
    }

    fn define(&mut self, name: Symbol) {
        *self.bound.entry(name).or_insert(0) += 1;
    }

    fn undefine(&mut self, name: Symbol) {
        if let Some(count) = self.bound.get_mut(&name) {
            *count -= 1;
            if *count == 0 {
                self.bound.remove(&name);
            }
        }
    }

    fn is_bound(&self, name: Symbol) -> bool {
        self.bound.contains_key(&name)
    }

    /// Execute `f` inside a scope where `names` are defined, then clean up.
    fn with_scope<F>(&mut self, names: &[Symbol], f: F)
    where
        F: FnOnce(&mut Self),
    {
        for &name in names {
            self.define(name);
        }
        f(self);
        for &name in names {
            self.undefine(name);
        }
    }

    fn define_pattern_bindings(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Identifier { name, .. } => {
                self.define(*name);
            }
            Pattern::Some { pattern, .. }
            | Pattern::Left { pattern, .. }
            | Pattern::Right { pattern, .. } => {
                self.define_pattern_bindings(pattern);
            }
            Pattern::Cons { head, tail, .. } => {
                self.define_pattern_bindings(head);
                self.define_pattern_bindings(tail);
            }
            Pattern::Tuple { elements, .. } => {
                for element in elements {
                    self.define_pattern_bindings(element);
                }
            }
            Pattern::Constructor { fields, .. } => {
                for field in fields {
                    self.define_pattern_bindings(field);
                }
            }
            Pattern::NamedConstructor { fields, .. } => {
                for field in fields {
                    match &field.pattern {
                        Some(sub) => self.define_pattern_bindings(sub),
                        None => self.define(field.name),
                    }
                }
            }
            Pattern::Wildcard { .. }
            | Pattern::Literal { .. }
            | Pattern::None { .. }
            | Pattern::EmptyList { .. } => {}
        }
    }

    /// Collect all symbol names bound by a pattern (for scope cleanup).
    fn collect_pattern_names(&self, pattern: &Pattern) -> Vec<Symbol> {
        let mut names = Vec::new();
        Self::collect_pattern_names_into(pattern, &mut names);
        names
    }

    fn collect_pattern_names_into(pattern: &Pattern, names: &mut Vec<Symbol>) {
        match pattern {
            Pattern::Identifier { name, .. } => names.push(*name),
            Pattern::Some { pattern, .. }
            | Pattern::Left { pattern, .. }
            | Pattern::Right { pattern, .. } => Self::collect_pattern_names_into(pattern, names),
            Pattern::Cons { head, tail, .. } => {
                Self::collect_pattern_names_into(head, names);
                Self::collect_pattern_names_into(tail, names);
            }
            Pattern::Tuple { elements, .. } | Pattern::Constructor { fields: elements, .. } => {
                for element in elements {
                    Self::collect_pattern_names_into(element, names);
                }
            }
            Pattern::NamedConstructor { fields, .. } => {
                for field in fields {
                    match &field.pattern {
                        Some(sub) => Self::collect_pattern_names_into(sub, names),
                        None => names.push(field.name),
                    }
                }
            }
            Pattern::Wildcard { .. }
            | Pattern::Literal { .. }
            | Pattern::None { .. }
            | Pattern::EmptyList { .. } => {}
        }
    }
}

impl<'ast> Visitor<'ast> for FreeVarCollector {
    fn visit_block(&mut self, block: &'ast Block) {
        if self.report_all_outside {
            // A `let` in one branch of an `if` isn't bound in the other.
            let outer = self.bound.clone();
            visit::walk_block(self, block);
            self.bound = outer;
        } else {
            visit::walk_block(self, block);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Statement) {
        match stmt {
            Statement::Let { name, value, .. } => {
                // Visit value before defining the binding (value can't reference itself).
                self.visit_expr(value);
                self.define(*name);
            }
            Statement::LetDestructure { pattern, value, .. } => {
                self.visit_expr(value);
                self.define_pattern_bindings(pattern);
            }
            Statement::Function { name, parameters, body, .. } => {
                // Define function in outer scope first to support recursion.
                self.define(*name);
                let params: Vec<Symbol> = parameters.to_vec();
                self.with_scope(&params, |this| {
                    this.visit_block(body);
                });
            }
            Statement::Assign { name, value, span: _ } => {
                self.reference(*name);
                self.visit_expr(value);
            }
            _ => visit::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expression) {
        match expr {
            Expression::Identifier { name, .. } => self.reference(*name),
            // `Point { x }` reads the variable `x`.
            Expression::NamedConstructor { fields, .. }
            | Expression::Spread { overrides: fields, .. }
                if self.report_all_outside =>
            {
                for field in fields.iter().filter(|field| field.value.is_none()) {
                    self.reference(field.name);
                }
                visit::walk_expr(self, expr);
            }
            Expression::Function { parameters, body, .. } => {
                let params: Vec<Symbol> = parameters.to_vec();
                self.with_scope(&params, |this| {
                    this.visit_block(body);
                });
            }
            Expression::Match { scrutinee, arms, .. } => {
                self.visit_expr(scrutinee);
                for arm in arms {
                    let names = self.collect_pattern_names(&arm.pattern);
                    self.define_pattern_bindings(&arm.pattern);
                    if let Some(guard) = &arm.guard {
                        self.visit_expr(guard);
                    }
                    self.visit_expr(&arm.body);
                    for name in &names {
                        self.undefine(*name);
                    }
                }
            }
            _ => visit::walk_expr(self, expr),
        }
    }
}

/// Collect free variables in an expression.
pub fn collect_free_vars(expr: &Expression) -> HashSet<Symbol> {
    let mut collector = FreeVarCollector::new();
    collector.visit_expr(expr);
    collector.free
}

/// Every name `expr` may take from outside itself, for a caller that moves
/// `expr` somewhere else.
///
/// Unlike [`collect_free_vars`], it never misses one: a block's bindings end
/// with the block, and a field written without a value counts as a use of the
/// variable it names. It may report a name `expr` does bind.
pub fn collect_outside_names(expr: &Expression) -> HashSet<Symbol> {
    let mut collector = FreeVarCollector { report_all_outside: true, ..FreeVarCollector::new() };
    collector.visit_expr(expr);
    collector.free
}

/// Collect free variables in a function body with `parameters` treated as bound.
pub fn collect_free_vars_in_function_body(parameters: &[Symbol], body: &Block) -> HashSet<Symbol> {
    let mut collector = FreeVarCollector::new();
    collector.with_scope(parameters, |this| this.visit_block(body));
    collector.free
}

/// Collect the free variables of a single statement.
///
/// Complements [`collect_free_vars_in_function_body`], which answers the same
/// question for a function. Binding-group planning needs both: a function's
/// references decide which group it belongs to, and a *non*-function
/// statement's references decide whether a group may be emitted after it.
pub fn collect_free_vars_in_statement(stmt: &Statement) -> HashSet<Symbol> {
    let mut collector = FreeVarCollector::new();
    collector.visit_stmt(stmt);
    collector.free
}

/// Collect the names a pattern binds.
///
/// `let (a, b) = pair` binds two names, and a planner that only understands
/// `Statement::Let` cannot see either of them.
pub fn collect_pattern_bindings(pattern: &Pattern) -> HashSet<Symbol> {
    let mut collector = FreeVarCollector::new();
    collector.define_pattern_bindings(pattern);
    collector.bound.into_keys().collect()
}

/// Collect free variables across an entire program.
pub fn collect_free_vars_in_program(program: &Program) -> HashSet<Symbol> {
    let mut collector = FreeVarCollector::new();
    collector.visit_program(program);
    collector.free
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::ast::free_vars::{collect_free_vars_in_function_body, collect_free_vars_in_program};
    use crate::syntax::{block::Block, lexer::Lexer, parser::Parser, statement::Statement};

    fn free_var_names(source: &str) -> HashSet<String> {
        let lexer = Lexer::new(source);
        let mut parser = Parser::new(lexer);
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
        let interner = parser.take_interner();

        collect_free_vars_in_program(&program)
            .into_iter()
            .map(|sym| interner.resolve(sym).to_string())
            .collect()
    }

    fn parse_function_body(
        source: &str,
    ) -> (Vec<crate::syntax::symbol::Symbol>, Block, crate::syntax::interner::Interner) {
        let lexer = Lexer::new(source);
        let mut parser = Parser::new(lexer);
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
        let interner = parser.take_interner();
        let Statement::Function { parameters, body, .. } = &program.statements[0] else {
            panic!("expected function statement");
        };
        (parameters.clone(), body.clone(), interner)
    }

    #[test]
    fn collects_unbound_names_but_not_outer_bound_names() {
        let free = free_var_names(
            r#"
let x = 1;
let f = fn() { x + y; };
"#,
        );
        assert!(free.contains("y"));
        assert!(!free.contains("x"));
    }

    #[test]
    fn recursive_function_name_is_not_free() {
        let free = free_var_names(
            r#"
fn fact(n) {
    if n == 0 { 1; } else { fact(n - 1); }
}
"#,
        );
        assert!(free.is_empty(), "expected no free vars, got {free:?}");
    }

    #[test]
    fn match_pattern_bindings_are_not_free() {
        let free = free_var_names(
            r#"
let value = Some(1);
match value {
    Some(v) -> v,
    _ -> missing
};
"#,
        );
        assert!(free.contains("missing"));
        assert!(!free.contains("value"));
        assert!(!free.contains("v"));
    }

    #[test]
    fn function_body_free_vars_exclude_params_and_inner_bindings() {
        let (parameters, body, interner) = parse_function_body(
            r#"
fn outer(parsed) {
    let keep = 1;
    filter(\u -> parsed.0 + keep + u)
}
"#,
        );

        let free = collect_free_vars_in_function_body(&parameters, &body)
            .into_iter()
            .map(|sym| interner.resolve(sym).to_string())
            .collect::<HashSet<_>>();

        assert!(free.contains("filter"));
        assert!(!free.contains("parsed"));
        assert!(!free.contains("keep"));
        assert!(!free.contains("u"));
    }
}
