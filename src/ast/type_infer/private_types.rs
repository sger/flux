//! Reads of a private type's fields from outside its module.

use std::collections::BTreeSet;

use crate::{
    diagnostics::compiler_errors::PRIVATE_MEMBER,
    syntax::{
        expression::{NamedFieldPattern, Pattern},
        program::Program,
    },
};

use super::{expression::named_fields::adt_name_of, *};

/// The types that other modules declare without `public`.
///
/// A module's interface leaves them out, so inference knows neither their
/// fields nor why it doesn't. This is what lets it say so.
#[derive(Debug, Clone, Default)]
pub struct PrivateTypes {
    /// The modules that declare a private type of each name. A set, because
    /// inference tells types apart by name alone.
    modules: HashMap<Identifier, BTreeSet<String>>,
    /// The type of each private constructor.
    constructors: HashMap<Identifier, Identifier>,
}

impl PrivateTypes {
    /// Add the private types of every module `program` declares.
    pub fn record(&mut self, program: &Program, interner: &Interner) {
        for statement in &program.statements {
            self.record_statement(statement, None, interner);
        }
    }

    /// Add `statement`'s private types, where `module` is the one it is in.
    fn record_statement(
        &mut self,
        statement: &Statement,
        module: Option<Identifier>,
        interner: &Interner,
    ) {
        match statement {
            Statement::Data { name, is_public: false, variants, .. } => {
                let Some(module) = module else { return };
                self.modules.entry(*name).or_default().insert(interner.resolve(module).to_string());
                for variant in variants {
                    let ty = self.constructors.entry(variant.name).or_insert(*name);
                    // The same choice whatever order the modules come in.
                    if interner.resolve(*name) < interner.resolve(*ty) {
                        *ty = *name;
                    }
                }
            }
            Statement::Module { name, body, .. } => {
                for nested in &body.statements {
                    self.record_statement(nested, Some(*name), interner);
                }
            }
            _ => {}
        }
    }
}

impl InferCtx<'_> {
    /// Whether `adt_name` is another module's private type. A type this
    /// program declares or imports comes first, as it does everywhere else.
    fn is_private_elsewhere(&self, adt_name: Identifier) -> bool {
        !self.adt_type_params.contains_key(&adt_name)
            && self.private_types.modules.contains_key(&adt_name)
    }

    /// Report `outcome` if `adt_name` is another module's private type, and
    /// return whether it is.
    ///
    /// @KI-342: a read of such a type's field was left untyped, and the check
    /// of Core's types then stopped the compile.
    pub(super) fn report_private_type(
        &mut self,
        adt_name: Identifier,
        span: Span,
        outcome: &str,
    ) -> bool {
        if !self.is_private_elsewhere(adt_name) {
            return false;
        }
        let modules: Vec<String> = self.private_types.modules[&adt_name]
            .iter()
            .map(|module| format!("`{module}`"))
            .collect();
        let modules = modules.join(" or ");
        self.errors.push(
            diagnostic_for(&PRIVATE_MEMBER)
                .with_file(self.file_path.clone())
                .with_span(span)
                .with_message(format!(
                    "`{}` is private to {modules}, so {outcome}.",
                    self.interner.resolve(adt_name)
                ))
                .with_hint_text(format!(
                    "Declare it `public data` in {modules}, or use a public function of that module."
                )),
        );
        true
    }

    /// Report the read of `member` if `receiver` is a value of another
    /// module's private type, and return whether it is.
    pub(super) fn report_private_field(
        &mut self,
        receiver: &InferType,
        member: Identifier,
        span: Span,
    ) -> bool {
        let Some(adt_name) = adt_name_of(&receiver.apply_type_subst(&self.subst)) else {
            return false;
        };
        let outcome = format!("`{}` can't be read from it here", self.interner.resolve(member));
        self.report_private_type(adt_name, span, &outcome)
    }

    /// Report a constructor pattern that reads a field of another module's
    /// private type. One that reads none, such as `Pair(_, _)`, is allowed.
    pub(super) fn report_private_constructor_pattern(
        &mut self,
        constructor: Identifier,
        reads_a_field: bool,
        span: Span,
    ) {
        if reads_a_field
            && let Some(adt_name) = self.private_types.constructors.get(&constructor).copied()
        {
            self.report_private_type(adt_name, span, "this pattern can't read its fields here");
        }
    }
}

/// Whether any of a constructor pattern's positional fields is looked at.
pub(super) fn positional_pattern_reads(fields: &[Pattern]) -> bool {
    fields.iter().any(|field| !matches!(field, Pattern::Wildcard { .. }))
}

/// Whether any field a named constructor pattern lists is looked at.
pub(super) fn named_pattern_reads(fields: &[NamedFieldPattern]) -> bool {
    fields.iter().any(|field| !matches!(field.pattern, Some(Pattern::Wildcard { .. })))
}
