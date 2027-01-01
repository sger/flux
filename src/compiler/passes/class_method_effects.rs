//! Checks that an instance's method declares no more effects than its class.
//!
//! A class's method says what a call of it may do. Through a bound, as in
//! `fn f<a: Greet>(x: a) -> Int { greet(x) }`, the caller can't know which
//! instance it gets, so no instance may do more than the class says: **E452**
//! is reported for each effect it adds. An instance may declare fewer effects,
//! and one with no `with` has its class's.
//!
//! This compares declarations only. Type inference holds each method's body
//! to them. Row variables (`|e`) are not compared here: the caller chooses
//! what one stands for.

use std::collections::HashSet;

use crate::diagnostics::{
    DiagnosticBuilder, compiler_errors::INSTANCE_METHOD_EFFECT, diagnostic_for,
};
use crate::syntax::{
    Identifier,
    builtin_effects::PANIC,
    effect_expr::EffectExpr,
    program::Program,
    statement::Statement,
    type_class::{ClassMethod, InstanceMethod},
};
use crate::types::class_id::{ClassId, ModulePath};

use super::super::Compiler;

impl Compiler {
    /// Report (E452) each effect that an instance's method declares and its
    /// class's doesn't.
    pub(in crate::compiler) fn validate_instance_method_effects(&mut self, program: &Program) {
        self.check_instance_method_effects(&program.statements, ModulePath::EMPTY);
    }

    fn check_instance_method_effects(
        &mut self,
        statements: &[Statement],
        current_module: ModulePath,
    ) {
        // Collect class methods by canonical class identity. The source
        // declaration is textual, but module scope resolves it before this
        // pass compares class and instance method rows.
        let mut class_methods: std::collections::HashMap<
            ClassId,
            std::collections::HashMap<Identifier, ClassMethod>,
        > = std::collections::HashMap::new();

        for stmt in statements {
            if let Statement::Class { name, methods, .. } = stmt {
                let Some(class_id) = self.class_env.resolve_class_id(current_module, *name) else {
                    continue;
                };
                let entry = class_methods.entry(class_id).or_default();
                for m in methods {
                    entry.insert(m.name, m.clone());
                }
            }
        }

        // Check each instance's methods.
        for stmt in statements {
            if let Statement::Instance { class_name, methods, .. } = stmt {
                let class_id = self.class_env.resolve_class_id(current_module, *class_name);
                let local = class_id.and_then(|id| class_methods.get(&id));
                for instance_method in methods {
                    let class_method_local = local.and_then(|m| m.get(&instance_method.name));
                    if let Some(class_method) = class_method_local {
                        self.check_method_effects(&class_method.effects, instance_method);
                        continue;
                    }
                    // Fallback: look up via class_env for cross-module classes.
                    let cloned_effects = class_id
                        .and_then(|id| self.class_env.lookup_class_by_id(id))
                        .and_then(|class_def| {
                            class_def
                                .methods
                                .iter()
                                .find(|s| s.name == instance_method.name)
                                .map(|s| s.effects.clone())
                        });
                    if let Some(effects) = cloned_effects {
                        self.check_method_effects(&effects, instance_method);
                    }
                }
            }
        }

        // Recurse into module bodies.
        for stmt in statements {
            if let Statement::Module { name, body, .. } = stmt {
                self.check_instance_method_effects(
                    &body.statements,
                    ModulePath::from_identifier(*name),
                );
            }
        }
    }

    fn check_method_effects(&mut self, class_effects: &[EffectExpr], method: &InstanceMethod) {
        let declared = self.expanded_effect_names(class_effects);
        // As in a function's `with`, `Panic` is no promise to a caller.
        let mut added: Vec<Identifier> = self
            .expanded_effect_names(&method.effects)
            .into_iter()
            .filter(|effect| !declared.contains(effect) && self.sym(*effect) != PANIC)
            .collect();
        if added.is_empty() {
            return;
        }
        // One error for them all: `with IO` alone stands for several.
        added.sort_by_key(|effect| effect.as_u32());
        let name = self.sym(method.name).to_string();
        let quoted: Vec<_> =
            added.iter().map(|effect| format!("`{}`", self.sym(*effect))).collect();
        let quoted = quoted.join(", ");
        let noun = if added.len() == 1 { "effect" } else { "effects" };
        let diag = diagnostic_for(&INSTANCE_METHOD_EFFECT)
            .with_span(method.span)
            .with_message(format!(
                "Instance method `{name}` has the {noun} {quoted}, which its class doesn't declare."
            ))
            .with_hint_text(format!(
                "Declare the {noun} on `{name}` in the class, or handle the {noun} in the \
                 instance method."
            ));
        self.errors.push(diag);
    }

    fn expanded_effect_names(&self, effects: &[EffectExpr]) -> HashSet<Identifier> {
        let expand = |effect: &EffectExpr| effect.expand_aliases(&self.effect_row_aliases);
        effects.iter().flat_map(|effect| expand(effect).normalized_concrete_names()).collect()
    }
}
