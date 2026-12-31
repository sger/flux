use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::{
    aether::borrow_infer::BorrowSignature,
    runtime::function_contract::FunctionContract,
    syntax::{
        Identifier,
        effect_expr::EffectExpr,
        symbol::Symbol,
        type_class::{AssociatedTypeDecl, AssociatedTypeEquation, ClassConstraint},
        type_expr::TypeExpr,
    },
    types::kind::Kind,
    types::scheme::Scheme,
};

pub const MODULE_INTERFACE_FORMAT_VERSION: u16 = crate::shared::cache_paths::CACHE_FORMAT;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyFingerprint {
    pub module_name: String,
    pub source_path: String,
    pub interface_fingerprint: String,
    /// The dependency's [`ModuleInterface::types_fingerprint`].
    #[serde(default)]
    pub types_fingerprint: String,
}

/// Proposal 0151, Phase 2: a `public class` entry recorded in a module
/// interface so downstream modules can resolve constraints against it.
///
/// `class_module` is the dotted path of the module that declared the
/// class (i.e. the `ModulePath` half of the canonical `ClassId`). The
/// pair `(class_module, name)` is globally unique. `superclasses` lists the
/// declared superclass constraints, with `superclass_class_modules` giving the
/// owning module of each so the canonical `ClassId`s can be rebuilt on reload.
/// The two must stay the same length: the superclass count determines how many
/// evidence slots a dictionary leads with, so a consumer that reconstructed a
/// short list would read every method slot at the wrong index.
///
/// `pinned_row_placeholder` is reserved for Phase 4 (effects on instance
/// methods) and is currently always `None`. The field exists in the
/// schema now so that pre-Phase-4 interfaces can be reloaded post-Phase-4
/// without a cache format bump for this single field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicClassMethodEntry {
    pub name: Identifier,
    pub type_params: Vec<Identifier>,
    pub param_types: Vec<TypeExpr>,
    pub return_type: TypeExpr,
    #[serde(default)]
    pub effects: Vec<EffectExpr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicInstanceMethodEntry {
    pub name: Identifier,
    #[serde(default)]
    pub effects: Vec<EffectExpr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicClassEntry {
    pub class_module: String,
    pub name: String,
    pub type_param_arity: usize,
    /// Kinds inferred for the class parameters, in declaration order.
    #[serde(default)]
    pub parameter_kinds: Vec<Kind>,
    #[serde(default)]
    pub type_params: Vec<Identifier>,
    #[serde(default)]
    pub superclasses: Vec<ClassConstraint>,
    /// Owning module for each superclass, parallel to `superclasses`.
    #[serde(default)]
    pub superclass_class_modules: Vec<String>,
    #[serde(default)]
    pub methods: Vec<PublicClassMethodEntry>,
    #[serde(default)]
    pub default_methods: Vec<Identifier>,
    #[serde(default)]
    pub method_names: Vec<String>,
    /// Associated types the class declares (Proposal 0179 Stage 6).
    ///
    /// Every instance of the class must carry one equation per declaration;
    /// see `PublicInstanceEntry::associated_types`.
    #[serde(default)]
    pub associated_types: Vec<AssociatedTypeDecl>,
    #[serde(default)]
    pub pinned_row_placeholder: Option<String>,
}

/// Proposal 0151, Phase 2: a `public instance` entry recorded in a
/// module interface. Like `PublicClassEntry`, this is a denormalized
/// snapshot of the relevant fields from the `ClassEnv` `InstanceDef`.
///
/// `class_module` and `class_name` together identify the implemented
/// class. `instance_module` is the module where the instance block
/// itself lives — possibly different from `class_module` if the
/// instance is allowed by the orphan rule via the head type.
/// `head_type_repr` is a textual rendering of the head type (sufficient
/// for cache invalidation; full structural matching uses the in-memory
/// `ClassEnv`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicInstanceEntry {
    pub class_module: String,
    pub class_name: String,
    pub instance_module: String,
    pub head_type_repr: String,
    /// Kinds of the instance head arguments, in declaration order.
    #[serde(default)]
    pub head_kinds: Vec<Kind>,
    #[serde(default)]
    pub type_args: Vec<TypeExpr>,
    /// The module defining each head type, parallel to `type_args`; empty for
    /// a built-in, structural or unplaced head. Part of the head's identity,
    /// and of the `__dict_*` / `__tc_*` names derived from it.
    #[serde(default)]
    pub head_modules: Vec<String>,
    #[serde(default)]
    pub context: Vec<ClassConstraint>,
    /// Owning module for each contextual class, parallel to `context`.
    #[serde(default)]
    pub context_class_modules: Vec<String>,
    #[serde(default)]
    pub methods: Vec<PublicInstanceMethodEntry>,
    /// Whether its methods may give another answer than the built-in
    /// comparison, which decides how an importer compiles `==`.
    #[serde(default)]
    pub own_comparison: bool,
    /// This instance's definition of each associated type the class declares
    /// (Proposal 0179 Stage 6), one per `PublicClassEntry::associated_types`.
    ///
    /// A consumer that reloaded fewer equations than the class declares would
    /// leave applications stuck that the defining module reduced, so the two
    /// counts are checked against each other on reload rather than trusted.
    #[serde(default)]
    pub associated_types: Vec<AssociatedTypeEquation>,
    #[serde(default)]
    pub pinned_row_placeholder: Option<String>,
}

/// Serializable compiled interface for a Flux module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInterface {
    /// Module name (for example `Base.List`).
    pub module_name: String,
    /// SHA-256 of the source file used to build this interface.
    pub source_hash: String,
    /// Compiler version used to produce this interface.
    pub compiler_version: String,
    /// Version of the on-disk module interface format.
    pub cache_format_version: u16,
    /// Hash of compiler settings that affect semantic output.
    pub semantic_config_hash: String,
    /// Hash of the exported semantic interface.
    pub interface_fingerprint: String,
    /// Hash of every type an importer can reach through this module: its own
    /// and those of its imports, however deep. An importer may read a field
    /// of any of them (KI-344), so this is part of `interface_fingerprint`.
    #[serde(default)]
    pub types_fingerprint: String,
    /// Exported type schemes keyed by unqualified function name.
    #[serde(serialize_with = "in_key_order")]
    pub schemes: HashMap<String, Scheme>,
    /// Exported borrow signatures keyed by unqualified function name.
    #[serde(serialize_with = "in_key_order")]
    pub borrow_signatures: HashMap<String, BorrowSignature>,
    /// Exported runtime contracts keyed by unqualified function name.
    ///
    /// Note: the unqualified-name key follows the same convention as `schemes`
    /// and `borrow_signatures` above. This is sound today because Flux module
    /// re-exports surface a single canonical binding per name within a module.
    /// If re-export semantics ever broaden to allow two imports with the same
    /// leaf name to coexist in one module's public surface, switch to a
    /// qualified key (e.g. `(origin_module, name)`) here and in the sibling
    /// maps above.
    #[serde(default)]
    #[serde(serialize_with = "in_key_order")]
    pub runtime_contracts: HashMap<String, FunctionContract>,
    /// Exported member kind keyed by unqualified member name.
    ///
    /// `true` means the member is a value binding (`public let`), `false`
    /// means it is a function. This lets the native backend distinguish
    /// imported zero-arg functions from imported exported values.
    #[serde(default)]
    #[serde(serialize_with = "in_key_order")]
    pub member_is_value: HashMap<String, bool>,
    /// The primitive an exported function only passes its parameters to, for
    /// the ones native code does in place ([`CorePrimOp::is_inline_read`]),
    /// keyed by function name: `get_or` is `array_get_or`.
    ///
    /// [`CorePrimOp::is_inline_read`]: crate::core::CorePrimOp::is_inline_read
    #[serde(default)]
    pub inline_reads: BTreeMap<String, String>,
    /// Fingerprints of direct imported module interfaces used to compile this module.
    pub dependency_fingerprints: Vec<DependencyFingerprint>,
    /// Portable symbol table: maps serialized Symbol u32 IDs to their string names.
    ///
    /// Symbols are interner indices that are session-specific. This table records
    /// the mapping so that consumers can re-intern the strings and remap Symbol IDs
    /// when loading the interface in a different compilation session.
    #[serde(default)]
    #[serde(serialize_with = "in_key_order")]
    pub symbol_table: HashMap<u32, String>,
    /// Proposal 0151, Phase 2: `public class` entries owned by this module.
    ///
    /// Each entry corresponds to a `public class` declaration whose
    /// owning module matches this interface's `module_name`. Sorted by
    /// `(class_module, name)` for deterministic fingerprinting.
    #[serde(default)]
    pub public_classes: Vec<PublicClassEntry>,
    /// Proposal 0151, Phase 2: `public instance` entries owned by this module.
    ///
    /// Each entry corresponds to a `public instance` declaration whose
    /// `instance_module` matches this interface's `module_name`. Sorted
    /// by `(class_module, class_name, head_type_repr)`.
    #[serde(default)]
    pub public_instances: Vec<PublicInstanceEntry>,
    /// Field names for this module's record-style constructors, e.g.
    /// `IoError -> ["kind", "message", "path"]`.
    ///
    /// Named-field syntax is desugared to positional form using the declared
    /// field order. That lookup only sees the current program's AST, so an
    /// importing module needs the order from here.
    ///
    /// Sorted by constructor name for stable fingerprinting. The field vectors
    /// are never sorted — their order is the positional layout.
    #[serde(default)]
    pub ctor_field_names: BTreeMap<String, Vec<String>>,
    /// Field types for this module's public constructors, keyed by constructor
    /// name. `ctor_field_names` above carries names only; importers need the
    /// types to infer a constructor application.
    ///
    /// Sorted by constructor name for stable fingerprinting; `fields` keeps
    /// positional order.
    #[serde(default)]
    pub public_ctor_types: BTreeMap<String, PublicCtorTypeEntry>,
    /// This module's `public alias` declarations, keyed by alias name.
    ///
    /// Recorded for the fingerprint rather than read back: exported types are
    /// expanded through these aliases, so changing an alias body must
    /// invalidate importers even when no other exported type changes shape.
    ///
    /// Sorted by alias name for stable fingerprinting.
    #[serde(default)]
    pub public_type_aliases: BTreeMap<String, PublicTypeAliasEntry>,
    /// The modules this one imports, prelude included, so that a cached module
    /// needn't be parsed to find them.
    ///
    /// Not part of the fingerprint: importers don't depend on it.
    #[serde(default)]
    pub imports: Vec<String>,
}

/// The part of a [`ModuleInterface`] that says whether a cached module is still
/// valid and what it imports. Reading it skips the exports, which are most of
/// the file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InterfaceHeader {
    pub module_name: String,
    pub source_hash: String,
    pub compiler_version: String,
    pub cache_format_version: u16,
    pub semantic_config_hash: String,
    pub interface_fingerprint: String,
    pub dependency_fingerprints: Vec<DependencyFingerprint>,
    pub imports: Vec<String>,
}

/// One public transparent type alias, as recorded in a module interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicTypeAliasEntry {
    /// Alias parameters, in order (`alias Pair<a> = (a, a)`).
    pub params: Vec<Identifier>,
    /// The type the alias stands for.
    pub body: TypeExpr,
}

/// Type metadata for one public ADT constructor.
///
/// Mirrors the inference-side `AdtConstructorTypeInfo`. Symbols are remapped
/// through the interface's `symbol_table` on load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicCtorTypeEntry {
    /// The ADT this constructor belongs to.
    pub adt_name: Identifier,
    /// The ADT's declared type parameters, in order.
    pub type_params: Vec<Identifier>,
    /// Field types in positional order.
    pub fields: Vec<TypeExpr>,
    /// Field names for named-field variants; `None` for positional ones.
    #[serde(default)]
    pub field_names: Option<Vec<Identifier>>,
}

/// Sub-reason for a dependency fingerprint cache miss.
///
/// When a cached module is invalidated because one of its dependencies
/// changed, this enum tells you *which field* of that dependency was
/// the mismatch trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependencyMissReason {
    /// The dependency's cached interface could not be loaded at all.
    InterfaceMissing,
    /// The dependency was compiled with a different compiler version.
    CompilerVersionChanged,
    /// The dependency's cache format version doesn't match the current one.
    FormatVersionChanged,
    /// The dependency's exported interface fingerprint changed (i.e. its
    /// public API or borrow signatures differ from what was recorded).
    InterfaceFingerprintChanged,
}

impl DependencyMissReason {
    pub fn label(&self) -> &'static str {
        match self {
            Self::InterfaceMissing => "interface missing",
            Self::CompilerVersionChanged => "compiler version changed",
            Self::FormatVersionChanged => "format version changed",
            Self::InterfaceFingerprintChanged => "interface fingerprint changed",
        }
    }
}

impl ModuleInterface {
    /// Build a remapping from serialized Symbol IDs to freshly interned ones.
    ///
    /// Call this after loading an interface from disk. The returned map translates
    /// old (session-specific) Symbol u32 values to new ones valid in `interner`.
    pub fn build_symbol_remap(
        &self,
        interner: &mut crate::syntax::interner::Interner,
    ) -> HashMap<Symbol, Symbol> {
        let mut remap = HashMap::new();
        // In id order: a name new to the session gets the next free id, so a
        // hash order would number the same program differently on each run.
        let mut table: Vec<(&u32, &String)> = self.symbol_table.iter().collect();
        table.sort_unstable_by_key(|&(id, _)| *id);
        for (&old_id, name) in table {
            let old_sym = Symbol::new(old_id);
            let new_sym = interner.intern(name);
            if old_sym != new_sym {
                remap.insert(old_sym, new_sym);
            }
        }
        remap
    }

    pub fn new(
        module_name: impl Into<String>,
        source_hash: impl Into<String>,
        semantic_config_hash: impl Into<String>,
    ) -> Self {
        Self {
            module_name: module_name.into(),
            source_hash: source_hash.into(),
            compiler_version: crate::shared::cache_paths::compiler_build_id().to_string(),
            cache_format_version: MODULE_INTERFACE_FORMAT_VERSION,
            semantic_config_hash: semantic_config_hash.into(),
            interface_fingerprint: String::new(),
            types_fingerprint: String::new(),
            schemes: HashMap::new(),
            borrow_signatures: HashMap::new(),
            runtime_contracts: HashMap::new(),
            member_is_value: HashMap::new(),
            inline_reads: BTreeMap::new(),
            dependency_fingerprints: Vec::new(),
            symbol_table: HashMap::new(),
            public_classes: Vec::new(),
            public_instances: Vec::new(),
            ctor_field_names: BTreeMap::new(),
            public_ctor_types: BTreeMap::new(),
            public_type_aliases: BTreeMap::new(),
            imports: Vec::new(),
        }
    }
}

/// Writes `map` in key order: a `HashMap`'s own order differs from one
/// instance to the next, and the cache must write the same interface as the
/// same bytes.
fn in_key_order<K, V, S>(map: &HashMap<K, V>, serializer: S) -> Result<S::Ok, S::Error>
where
    K: Ord + serde::Serialize,
    V: serde::Serialize,
    S: serde::Serializer,
{
    serializer.collect_map(map.iter().collect::<BTreeMap<_, _>>())
}

#[cfg(test)]
mod tests {
    use super::{DependencyFingerprint, MODULE_INTERFACE_FORMAT_VERSION, ModuleInterface};
    use crate::{
        aether::borrow_infer::{BorrowMode, BorrowProvenance, BorrowSignature},
        types::{
            infer_effect_row::InferEffectRow, infer_type::InferType, scheme::Scheme,
            type_constructor::TypeConstructor,
        },
    };

    #[test]
    fn the_same_interface_serializes_to_the_same_bytes() {
        // Its maps once serialized in each HashMap's own hash order, so two
        // compilations of one module wrote different cache files (0190 S6).
        let build = || {
            let mut interface = ModuleInterface::new("Test", "hash", "cfg");
            for n in 0..32 {
                interface.symbol_table.insert(n, format!("name{n}"));
                interface.member_is_value.insert(format!("member{n}"), n % 2 == 0);
            }
            serde_json::to_string(&interface).expect("serialize")
        };
        let first = build();
        for _ in 0..8 {
            assert_eq!(build(), first);
        }
    }

    #[test]
    fn loading_an_interface_interns_its_new_names_in_one_order() {
        // Names new to the session once got their ids in the symbol table's
        // hash order, so the same program numbered its symbols differently
        // from one run to the next (0190 S6).
        use crate::syntax::interner::Interner;
        let load = || {
            let mut interface = ModuleInterface::new("Test", "hash", "cfg");
            for n in 0..32 {
                interface.symbol_table.insert(1000 + n, format!("fresh{n}"));
            }
            let mut interner = Interner::new();
            interface.build_symbol_remap(&mut interner);
            (0..32).map(|n| interner.lookup(&format!("fresh{n}"))).collect::<Vec<_>>()
        };
        let first = load();
        for _ in 0..8 {
            assert_eq!(load(), first);
        }
    }

    #[test]
    fn build_symbol_remap_translates_stale_ids() {
        use crate::syntax::{interner::Interner, symbol::Symbol};

        let mut interface = ModuleInterface::new("Test", "hash", "cfg");
        // Simulate an interface written with Symbol(5) = "IO"
        interface.symbol_table.insert(5, "IO".to_string());
        interface.symbol_table.insert(10, "MyAdt".to_string());

        let mut interner = Interner::new();
        // In the new session, "IO" gets a different index
        let io_sym = crate::syntax::builtin_effects::io_effect_symbol(&mut interner);
        let adt_sym = interner.intern("MyAdt");

        let remap = interface.build_symbol_remap(&mut interner);

        // Old Symbol(5) should map to the new IO symbol
        if io_sym != Symbol::new(5) {
            assert_eq!(remap.get(&Symbol::new(5)), Some(&io_sym));
        }
        if adt_sym != Symbol::new(10) {
            assert_eq!(remap.get(&Symbol::new(10)), Some(&adt_sym));
        }
    }

    #[test]
    fn build_symbol_remap_empty_when_ids_match() {
        use crate::syntax::interner::Interner;

        let mut interner = Interner::new();
        let sym = crate::syntax::builtin_effects::io_effect_symbol(&mut interner);

        let mut interface = ModuleInterface::new("Test", "hash", "cfg");
        interface.symbol_table.insert(sym.as_u32(), "IO".to_string());

        let remap = interface.build_symbol_remap(&mut interner);
        assert!(remap.is_empty());
    }

    #[test]
    fn symbol_table_roundtrips_through_json() {
        use crate::syntax::symbol::Symbol;

        let mut interface = ModuleInterface::new("Test", "hash", "cfg");
        interface.symbol_table.insert(5, "IO".to_string());
        interface.symbol_table.insert(10, "MyAdt".to_string());
        interface.schemes.insert(
            "run".to_string(),
            Scheme::mono(InferType::Fun(
                vec![InferType::Con(TypeConstructor::Adt(Symbol::new(10)))],
                Box::new(InferType::Con(TypeConstructor::Unit)),
                InferEffectRow::closed_from_symbols([Symbol::new(5)]),
            )),
        );

        let json = serde_json::to_string(&interface).expect("serialize");
        let decoded: ModuleInterface = serde_json::from_str(&json).expect("deserialize");

        assert_eq!(decoded.symbol_table.len(), 2);
        assert_eq!(decoded.symbol_table.get(&5), Some(&"IO".to_string()));
        assert_eq!(decoded.symbol_table.get(&10), Some(&"MyAdt".to_string()));
        assert_eq!(decoded.schemes, interface.schemes);
    }

    #[test]
    fn symbol_table_defaults_empty_for_old_format() {
        // Simulates loading an old .flxi without the symbol_table/member_is_value fields
        let json = r#"{
            "module_name": "Old",
            "source_hash": "abc",
            "compiler_version": "0.0.1",
            "cache_format_version": 1,
            "semantic_config_hash": "cfg",
            "interface_fingerprint": "fp",
            "schemes": {},
            "borrow_signatures": {},
            "dependency_fingerprints": []
        }"#;
        let decoded: ModuleInterface = serde_json::from_str(json).expect("deserialize old format");
        assert!(decoded.symbol_table.is_empty());
        assert!(decoded.member_is_value.is_empty());
        assert!(decoded.inline_reads.is_empty());
    }

    #[test]
    fn module_interface_roundtrips_with_scheme_and_borrow_metadata() {
        let mut interface = ModuleInterface::new("Base.List", "deadbeef", "config");
        interface.schemes.insert(
            "map".to_string(),
            Scheme {
                forall: vec![0, 1],
                constraints: vec![],
                infer_type: InferType::Fun(
                    vec![
                        InferType::App(TypeConstructor::List, vec![InferType::Var(0)]),
                        InferType::Fun(
                            vec![InferType::Var(0)],
                            Box::new(InferType::Var(1)),
                            InferEffectRow::closed_empty(),
                        ),
                    ],
                    Box::new(InferType::App(TypeConstructor::List, vec![InferType::Var(1)])),
                    InferEffectRow::closed_empty(),
                ),
            },
        );
        interface.borrow_signatures.insert(
            "map".to_string(),
            BorrowSignature::new(
                vec![BorrowMode::Borrowed, BorrowMode::Borrowed],
                BorrowProvenance::Imported,
            ),
        );
        interface.member_is_value.insert("map".to_string(), false);
        interface.member_is_value.insert("answer".to_string(), true);
        interface.interface_fingerprint = "f00d".to_string();
        interface.dependency_fingerprints.push(DependencyFingerprint {
            module_name: "Flow.List".to_string(),
            source_path: "lib/Flow/List.flx".to_string(),
            interface_fingerprint: "beef".to_string(),
            types_fingerprint: "cafe".to_string(),
        });

        let json = serde_json::to_string(&interface).expect("module interface should serialize");
        let decoded: ModuleInterface =
            serde_json::from_str(&json).expect("module interface should deserialize");

        assert_eq!(decoded, interface);
        assert_eq!(decoded.cache_format_version, MODULE_INTERFACE_FORMAT_VERSION);
    }
}
