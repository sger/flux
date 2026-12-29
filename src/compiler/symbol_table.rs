use std::collections::HashMap;

use crate::compiler::{binding::Binding, symbol_scope::SymbolScope};
use crate::diagnostics::position::Span;
use crate::syntax::symbol::Symbol;

#[derive(Debug, Clone)]
pub struct SymbolTable {
    pub outer: Option<Box<SymbolTable>>,
    store: HashMap<Symbol, Binding>,
    pub num_definitions: usize,
    pub free_symbols: Vec<Binding>,
    allow_free: bool,
    /// Under `-g`, the locals defined in this table that the compiler has
    /// not yet entered in the function's local-variable table.
    pub def_log: Option<Vec<Binding>>,
}

impl SymbolTable {
    pub fn new() -> Self {
        Self {
            outer: None,
            store: HashMap::new(),
            num_definitions: 0,
            free_symbols: Vec::new(),
            allow_free: true,
            def_log: None,
        }
    }

    pub fn new_enclosed(outer: SymbolTable) -> Self {
        Self {
            outer: Some(Box::new(outer)),
            store: HashMap::new(),
            num_definitions: 0,
            free_symbols: Vec::new(),
            allow_free: true,
            def_log: None,
        }
    }

    pub fn new_block(outer: SymbolTable) -> Self {
        Self {
            outer: Some(Box::new(outer)),
            store: HashMap::new(),
            num_definitions: 0,
            free_symbols: Vec::new(),
            allow_free: false,
            def_log: None,
        }
    }

    /// This scope's own part of the table, without the scopes around it.
    pub fn own_scope(&self) -> SymbolTable {
        SymbolTable {
            outer: None,
            store: self.store.clone(),
            num_definitions: self.num_definitions,
            free_symbols: self.free_symbols.clone(),
            allow_free: self.allow_free,
            def_log: self.def_log.clone(),
        }
    }

    /// Replaces this scope's own part, and returns what it was.
    pub fn replace_own_scope(&mut self, own: SymbolTable) -> SymbolTable {
        let outer = self.outer.take();
        let previous = std::mem::replace(self, own);
        self.outer = outer;
        previous
    }

    /// The table that holds the globals.
    pub fn globals_mut(&mut self) -> &mut SymbolTable {
        match self.outer {
            Some(ref mut outer) => outer.globals_mut(),
            None => self,
        }
    }

    pub fn define(&mut self, name: Symbol, span: Span) -> Binding {
        let scope = if self.outer.is_none() { SymbolScope::Global } else { SymbolScope::Local };

        if let Some(_existing) = self.store.get(&name) {
            // Variable already defined in this scope - this would be caught during compilation
            // The compiler will handle the error message
        }

        let symbol = Binding::new(name, scope, self.num_definitions, span);
        self.store.insert(name, symbol.clone());
        self.num_definitions += 1;
        self.log_definition(&symbol);
        symbol
    }

    fn log_definition(&mut self, binding: &Binding) {
        if binding.symbol_scope == SymbolScope::Local
            && let Some(log) = &mut self.def_log
        {
            log.push(binding.clone());
        }
    }

    pub fn exists_in_current_scope(&self, name: Symbol) -> bool {
        self.store.contains_key(&name)
    }

    /// Remove a binding from this scope's store (REPL redefinition, proposal
    /// 0176). `num_definitions` is deliberately left untouched so the next
    /// `define` of this name lands on a *fresh* global slot rather than colliding
    /// with the old one — whose value lingers, now unreachable, in the VM's
    /// globals. Returns whether a binding was present.
    pub fn forget(&mut self, name: Symbol) -> bool {
        self.store.remove(&name).is_some()
    }

    pub fn mark_assigned(&mut self, name: Symbol) -> Result<(), String> {
        if let Some(symbol) = self.store.get_mut(&name) {
            symbol.mark_assigned();
            Ok(())
        } else {
            Err(format!("Variable {} not found", name))
        }
    }

    pub fn define_function_name(&mut self, name: Symbol, span: Span) -> Binding {
        let symbol = Binding::new(name, SymbolScope::Function, 0, span);
        self.store.insert(name, symbol.clone());
        symbol
    }

    pub fn define_temp(&mut self) -> Binding {
        let scope = if self.outer.is_none() { SymbolScope::Global } else { SymbolScope::Local };
        let symbol =
            Binding::new(Symbol::new(u32::MAX), scope, self.num_definitions, Span::default());
        self.num_definitions += 1;
        self.log_definition(&symbol);
        symbol
    }

    /// Whether `name` is bound in this scope or any enclosing one.
    ///
    /// Read-only counterpart to [`SymbolTable::resolve`], which may *define* a
    /// free-variable binding as a side effect and so cannot be called from a
    /// `&self` context.
    pub fn is_bound(&self, name: Symbol) -> bool {
        self.store.contains_key(&name)
            || self.outer.as_ref().is_some_and(|outer| outer.is_bound(name))
    }

    /// Whether `name` is bound in a scope *inner* to the outermost one.
    ///
    /// The outermost table holds the unit's own top-level definitions, so a hit
    /// there is the definition a contract describes. A hit anywhere inner is
    /// something shadowing it, and the contract does not apply — see
    /// KI-088.
    pub fn is_bound_in_inner_scope(&self, name: Symbol) -> bool {
        match &self.outer {
            None => false,
            Some(outer) => self.store.contains_key(&name) || outer.is_bound_in_inner_scope(name),
        }
    }

    pub fn resolve(&mut self, name: Symbol) -> Option<Binding> {
        match self.store.get(&name) {
            Some(symbol) => Some(symbol.clone()),
            None => {
                if let Some(outer) = &mut self.outer {
                    let obj = outer.resolve(name)?;
                    if obj.symbol_scope == SymbolScope::Global {
                        return Some(obj);
                    }
                    if self.allow_free { Some(self.define_free(obj)) } else { Some(obj) }
                } else {
                    None
                }
            }
        }
    }

    /// Look a name up without capturing it.
    ///
    /// [`SymbolTable::resolve`] takes `&mut self` for a reason: on a miss it
    /// walks outward and, for any binding that is not `Global`, calls
    /// `define_free`, which records a capture *and inserts a `Free` entry into
    /// this scope*. That is what compilation wants — reading an outer local
    /// from a closure has to go through the capture list.
    ///
    /// An *analysis* wants none of it. A pass that only inspects bindings and
    /// emits nothing must not leave a capture behind, and must not make
    /// `exists_in_current_scope` start answering true for a name this scope
    /// never bound. `collect_consumable_param_uses` did exactly that and cost
    /// a spurious `E001` on every `let` shadowing an enclosing function's name
    /// (KI-088).
    pub fn lookup(&self, name: Symbol) -> Option<Binding> {
        match self.store.get(&name) {
            Some(symbol) => Some(symbol.clone()),
            None => self.outer.as_ref()?.lookup(name),
        }
    }

    /// Get all symbol names visible from this scope
    ///
    /// Returns all symbols from the current scope and outer scopes,
    /// filtering out temporary symbols (those starting with '<').
    /// Used for generating "did you mean?" suggestions.
    pub fn all_symbol_names(&self) -> Vec<Symbol> {
        let mut names = Vec::new();
        let mut seen = std::collections::HashSet::new();

        // Add symbols from current scope
        for name in self.store.keys() {
            // Filter out temporary symbols
            if name.as_u32() != u32::MAX && seen.insert(*name) {
                names.push(*name);
            }
        }

        // Add symbols from outer scopes (deduplicated: inner scope shadows outer)
        if let Some(outer) = &self.outer {
            for name in outer.all_symbol_names() {
                if seen.insert(name) {
                    names.push(name);
                }
            }
        }

        names
    }

    /// Returns all Global-scoped bindings as (Symbol, global_index) pairs.
    /// Used by the test runner to discover `test_*` functions after compilation.
    pub fn global_definitions(&self) -> Vec<(Symbol, usize)> {
        self.store
            .iter()
            .filter(|(_, b)| b.symbol_scope == crate::compiler::symbol_scope::SymbolScope::Global)
            .map(|(sym, b)| (*sym, b.index))
            .collect()
    }

    pub fn global_bindings(&self) -> Vec<Binding> {
        let mut bindings: Vec<_> = self
            .store
            .values()
            .filter(|binding| binding.symbol_scope == SymbolScope::Global)
            .cloned()
            .collect();
        bindings.sort_by_key(|binding| binding.index);
        bindings
    }

    pub fn define_global_with_index(
        &mut self,
        name: Symbol,
        index: usize,
        span: Span,
        is_assigned: bool,
    ) -> Binding {
        let mut binding = Binding::new(name, SymbolScope::Global, index, span);
        if is_assigned {
            binding.mark_assigned();
        }
        self.store.insert(name, binding.clone());
        self.num_definitions = self.num_definitions.max(index + 1);
        binding
    }

    pub fn define_free(&mut self, original: Binding) -> Binding {
        self.free_symbols.push(original.clone());
        let symbol = Binding::new(
            original.name,
            SymbolScope::Free,
            self.free_symbols.len() - 1,
            original.span,
        );
        self.store.insert(symbol.name, symbol.clone());
        symbol
    }
}

impl Default for SymbolTable {
    fn default() -> Self {
        Self::new()
    }
}
