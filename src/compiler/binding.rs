use crate::compiler::symbol_scope::SymbolScope;
use crate::diagnostics::position::Span;
use crate::runtime::value::Value;
use crate::syntax::symbol::Symbol;

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub name: Symbol,
    pub symbol_scope: SymbolScope,
    pub index: usize,
    pub is_assigned: bool,
    pub span: Span,
}

impl Binding {
    pub fn new(name: Symbol, symbol_scope: SymbolScope, index: usize, span: Span) -> Self {
        Self { name, symbol_scope, index, is_assigned: false, span }
    }

    pub fn mark_assigned(&mut self) {
        self.is_assigned = true;
    }
}

/// What a module-qualified name refers to.
#[derive(Debug, Clone)]
pub(super) enum ModuleMember {
    /// A module constant, whose value the code holds itself.
    Constant(Value),
    Binding(Binding),
}
