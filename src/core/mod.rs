//! Flux Core IR — the canonical semantic intermediate representation.
//!
//! `crate::core` is the stable architectural name for Flux's semantic IR layer.
//!
//! Long-term architecture:
//! - `crate::core` is the only semantic IR boundary used by production code.
//! - backends lower from Core, not directly from AST.
//! - backend IR remains a distinct lower layer below Core.

use crate::{
    diagnostics::position::Span,
    syntax::{
        Identifier, data_variant::DataVariant, effect_expr::EffectExpr, effect_ops::EffectOp,
        type_expr::TypeExpr,
    },
};

pub mod display;
pub mod lower_ast;
pub mod passes;
pub mod to_ir;

// ── Binder identity ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CoreBinderId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CoreBinder {
    /// Stable semantic identity used by Core passes and lowering.
    pub id: CoreBinderId,
    /// Source/debug name retained as metadata.
    pub name: Identifier,
    /// Runtime representation (Proposal 0119).
    /// Determined by HM type inference during AST→Core lowering.
    /// Defaults to `TaggedRep` (a tagged word) when type is unknown.
    pub rep: FluxRep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CoreVarRef {
    /// Source/debug name retained for dumps and external-name lowering.
    pub name: Identifier,
    /// `None` means the reference is intentionally external/non-lexical.
    pub binder: Option<CoreBinderId>,
}

impl CoreBinder {
    pub fn new(id: CoreBinderId, name: Identifier) -> Self {
        Self { id, name, rep: FluxRep::TaggedRep }
    }

    /// Create a binder with a known runtime representation.
    pub fn with_rep(id: CoreBinderId, name: Identifier, rep: FluxRep) -> Self {
        Self { id, name, rep }
    }
}

impl CoreVarRef {
    pub fn resolved(binder: &CoreBinder) -> Self {
        Self { name: binder.name, binder: Some(binder.id) }
    }

    pub fn unresolved(name: Identifier) -> Self {
        Self { name, binder: None }
    }
}

// ── Core types ───────────────────────────────────────────────────────────────

/// Core-level type representation.
///
/// Simplified from `InferType`, but capable of preserving semantic residue that
/// reaches Core instead of erasing it to a fake dynamic type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoreAbstractType {
    ConstructorHead(crate::types::type_constructor::TypeConstructor),
    HigherKindedApp,
    UnsupportedApp(crate::types::type_constructor::TypeConstructor),
    Named(Identifier, Vec<CoreType>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoreType {
    Int,
    Float,
    Bool,
    String,
    Unit,
    Never,
    List(Box<CoreType>),
    Array(Box<CoreType>),
    Tuple(Vec<CoreType>),
    Function(Vec<CoreType>, Box<CoreType>),
    Option(Box<CoreType>),
    Either(Box<CoreType>, Box<CoreType>),
    Map(Box<CoreType>, Box<CoreType>),
    Adt(Identifier, Vec<CoreType>),
    Var(crate::types::TypeVarId),
    Forall(Vec<crate::types::TypeVarId>, Box<CoreType>),
    Abstract(CoreAbstractType),
}

impl CoreType {
    /// Convert an HM-inferred `InferType` into a `CoreType` without
    /// manufacturing a semantic fallback.
    pub fn try_from_infer(ty: &crate::types::infer_type::InferType) -> Option<Self> {
        use crate::types::{infer_type::InferType, type_constructor::TypeConstructor};
        Some(match ty {
            // An unreduced associated type must never reach Core: by this
            // point it has either reduced or been reported. Refusing it keeps
            // a stuck type from being lowered as though it were a real one.
            InferType::Assoc(_, _, _) => return None,
            InferType::Var(var) => CoreType::Var(*var),
            InferType::Con(tc) => match tc {
                TypeConstructor::Int => CoreType::Int,
                TypeConstructor::Float => CoreType::Float,
                TypeConstructor::Bool => CoreType::Bool,
                TypeConstructor::String => CoreType::String,
                TypeConstructor::Unit => CoreType::Unit,
                TypeConstructor::Never => CoreType::Never,
                TypeConstructor::List
                | TypeConstructor::Array
                | TypeConstructor::Option
                | TypeConstructor::Either
                | TypeConstructor::Map => {
                    CoreType::Abstract(CoreAbstractType::ConstructorHead(tc.clone()))
                }
                TypeConstructor::Adt(sym) => CoreType::Adt(*sym, Vec::new()),
            },
            InferType::App(tc, args) => {
                let core_args: Vec<CoreType> =
                    args.iter().map(CoreType::try_from_infer).collect::<Option<_>>()?;
                match tc {
                    TypeConstructor::List if core_args.len() == 1 => {
                        CoreType::List(Box::new(core_args.into_iter().next().unwrap()))
                    }
                    TypeConstructor::Array if core_args.len() == 1 => {
                        CoreType::Array(Box::new(core_args.into_iter().next().unwrap()))
                    }
                    TypeConstructor::Option if core_args.len() == 1 => {
                        CoreType::Option(Box::new(core_args.into_iter().next().unwrap()))
                    }
                    TypeConstructor::Either if core_args.len() == 2 => {
                        let mut it = core_args.into_iter();
                        CoreType::Either(Box::new(it.next().unwrap()), Box::new(it.next().unwrap()))
                    }
                    TypeConstructor::Map if core_args.len() == 2 => {
                        let mut it = core_args.into_iter();
                        CoreType::Map(Box::new(it.next().unwrap()), Box::new(it.next().unwrap()))
                    }
                    TypeConstructor::Adt(sym) => CoreType::Adt(*sym, core_args),
                    _ => CoreType::Abstract(CoreAbstractType::UnsupportedApp(tc.clone())),
                }
            }
            InferType::Fun(params, ret, _effects) => {
                let param_tys: Vec<CoreType> =
                    params.iter().map(CoreType::try_from_infer).collect::<Option<_>>()?;
                let ret_ty = CoreType::try_from_infer(ret)?;
                let free_vars: std::collections::BTreeSet<_> = param_tys
                    .iter()
                    .chain(std::iter::once(&ret_ty))
                    .flat_map(CoreType::free_type_vars)
                    .collect();
                let body = CoreType::Function(param_tys, Box::new(ret_ty));
                if free_vars.is_empty() {
                    body
                } else {
                    CoreType::Forall(free_vars.into_iter().collect(), Box::new(body))
                }
            }
            InferType::Tuple(elems) => {
                CoreType::Tuple(elems.iter().map(CoreType::try_from_infer).collect::<Option<_>>()?)
            }
            InferType::HktApp(_, _) => CoreType::Abstract(CoreAbstractType::HigherKindedApp),
        })
    }

    /// Convert an HM-inferred `InferType` into a `CoreType`.
    pub fn from_infer(ty: &crate::types::infer_type::InferType) -> Self {
        Self::try_from_infer(ty).expect("CoreType::try_from_infer is total")
    }

    pub fn free_type_vars(&self) -> Vec<crate::types::TypeVarId> {
        let mut vars = std::collections::BTreeSet::new();
        self.collect_free_type_vars(&mut vars);
        vars.into_iter().collect()
    }

    fn collect_free_type_vars(
        &self,
        out: &mut std::collections::BTreeSet<crate::types::TypeVarId>,
    ) {
        match self {
            CoreType::Var(var) => {
                out.insert(*var);
            }
            CoreType::Forall(bound, body) => {
                let mut nested = std::collections::BTreeSet::new();
                body.collect_free_type_vars(&mut nested);
                for var in nested {
                    if !bound.contains(&var) {
                        out.insert(var);
                    }
                }
            }
            CoreType::List(elem) | CoreType::Array(elem) | CoreType::Option(elem) => {
                elem.collect_free_type_vars(out)
            }
            CoreType::Either(left, right) | CoreType::Map(left, right) => {
                left.collect_free_type_vars(out);
                right.collect_free_type_vars(out);
            }
            CoreType::Tuple(elems) => {
                for elem in elems {
                    elem.collect_free_type_vars(out);
                }
            }
            CoreType::Function(params, ret) => {
                for param in params {
                    param.collect_free_type_vars(out);
                }
                ret.collect_free_type_vars(out);
            }
            CoreType::Adt(_, args) => {
                for arg in args {
                    arg.collect_free_type_vars(out);
                }
            }
            CoreType::Int
            | CoreType::Float
            | CoreType::Bool
            | CoreType::String
            | CoreType::Unit
            | CoreType::Never => {}
            CoreType::Abstract(CoreAbstractType::Named(_, args)) => {
                for arg in args {
                    arg.collect_free_type_vars(out);
                }
            }
            CoreType::Abstract(_) => {}
        }
    }
}

// ── Runtime representation ───────────────────────────────────────────────────

/// Runtime representation of a Flux value (Proposal 0119).
///
/// Determined by HM type inference and carried through Core IR on binders.
/// The `llvm` backend uses this to choose between boxed (tagged)
/// and unboxed (raw register) code generation.
///
/// Analogous to GHC's `PrimRep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FluxRep {
    /// Raw signed 64-bit integer. Not tagged.
    IntRep,
    /// Raw IEEE 754 double. Not boxed.
    FloatRep,
    /// Raw boolean (i1). Not tagged.
    BoolRep,
    /// Heap-allocated boxed value (a pointer word).
    /// Used for: String, Array, Closure, ADT, Cons, HashMap.
    BoxedRep,
    /// Tagged value with unknown or polymorphic type.
    /// Fallback when the type is not statically known.
    TaggedRep,
    /// Unit `()`. Minimal runtime representation (tagged None).
    UnitRep,
}

/// What a raw word holds: explicit boxing keeps an Int (KI-039) or a Float
/// (proposal 0210) unboxed, and boxes it where a uniform word is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RawKind {
    Int,
    Float,
}

impl RawKind {
    /// The rep of a binder holding the raw word.
    pub fn rep(self) -> FluxRep {
        match self {
            RawKind::Int => FluxRep::IntRep,
            RawKind::Float => FluxRep::FloatRep,
        }
    }

    /// The rep of a binder holding the value as a uniform word: an Int may be
    /// inline, a Float is always a box.
    pub fn uniform_rep(self) -> FluxRep {
        match self {
            RawKind::Int => FluxRep::TaggedRep,
            RawKind::Float => FluxRep::BoxedRep,
        }
    }

    /// The primop that makes a uniform word of the raw word.
    pub fn box_op(self) -> CorePrimOp {
        match self {
            RawKind::Int => CorePrimOp::BoxInt,
            RawKind::Float => CorePrimOp::BoxFloat,
        }
    }

    /// The primop that reads the raw word out of a uniform one, consuming the
    /// uniform word when `consume` says so.
    pub fn unbox_op(self, consume: bool) -> CorePrimOp {
        match (self, consume) {
            (RawKind::Int, false) => CorePrimOp::UnboxInt,
            (RawKind::Int, true) => CorePrimOp::UnboxIntMove,
            (RawKind::Float, false) => CorePrimOp::UnboxFloat,
            (RawKind::Float, true) => CorePrimOp::UnboxFloatMove,
        }
    }
}

/// The runtime representation of a value of type `ty`: the one map from a
/// Core type to a representation (proposal 0213), as GHC's `typePrimRep` is.
///
/// Before explicit boxing a binder's `rep` must equal `rep_of` of its type,
/// which Core lint checks. Explicit boxing then changes reps by position (raw
/// workers, uniform slots), so after it Aether keeps its own.
pub fn rep_of(ty: &CoreType) -> FluxRep {
    match ty {
        CoreType::Int => FluxRep::IntRep,
        CoreType::Float => FluxRep::FloatRep,
        CoreType::Bool => FluxRep::BoolRep,
        CoreType::Unit | CoreType::Never => FluxRep::UnitRep,
        CoreType::String
        | CoreType::List(_)
        | CoreType::Array(_)
        | CoreType::Tuple(_)
        | CoreType::Function(_, _)
        | CoreType::Option(_)
        | CoreType::Either(_, _)
        | CoreType::Map(_, _)
        | CoreType::Adt(_, _) => FluxRep::BoxedRep,
        CoreType::Var(_) | CoreType::Forall(_, _) | CoreType::Abstract(_) => FluxRep::TaggedRep,
    }
}

impl FluxRep {
    /// Whether this rep is unboxed (no tagging or boxing overhead).
    pub fn is_unboxed(self) -> bool {
        matches!(self, FluxRep::IntRep | FluxRep::FloatRep | FluxRep::BoolRep)
    }

    /// Whether this rep needs reference counting (Aether dup/drop). A
    /// `FloatRep` binder is a raw double after explicit boxing, which retags
    /// every Float it keeps boxed `BoxedRep` (proposal 0210).
    pub fn needs_rc(self) -> bool {
        matches!(self, FluxRep::BoxedRep | FluxRep::TaggedRep)
    }

    /// The raw word a binder of this rep holds after explicit boxing, if it
    /// holds one.
    pub fn raw_kind(self) -> Option<RawKind> {
        match self {
            FluxRep::IntRep => Some(RawKind::Int),
            FluxRep::FloatRep => Some(RawKind::Float),
            _ => None,
        }
    }

    /// Derive the runtime representation from a syntactic `TypeExpr`.
    ///
    /// Requires an interner to resolve named types (e.g. `Int`, `Float`).
    /// Type variables and unknown types default to `TaggedRep`.
    pub fn from_type_expr(
        ty: &crate::syntax::type_expr::TypeExpr,
        interner: &crate::syntax::interner::Interner,
    ) -> Self {
        use crate::syntax::type_expr::TypeExpr;
        match ty {
            TypeExpr::Named { name, args, .. } => {
                let resolved = interner.resolve(*name);
                match resolved {
                    "Int" => FluxRep::IntRep,
                    "Float" => FluxRep::FloatRep,
                    "Bool" => FluxRep::BoolRep,
                    "Unit" | "Never" => FluxRep::UnitRep,
                    "String" | "Array" | "List" | "Map" | "Option" | "Either" => FluxRep::BoxedRep,
                    _ => {
                        // Named type with no args could be an ADT (boxed) or a
                        // type variable (tagged). Single-char names are likely
                        // type params; anything else is an ADT.
                        if args.is_empty()
                            && resolved.len() == 1
                            && resolved.chars().next().is_some_and(|c| c.is_lowercase())
                        {
                            FluxRep::TaggedRep
                        } else {
                            FluxRep::BoxedRep
                        }
                    }
                }
            }
            TypeExpr::Tuple { .. } => FluxRep::BoxedRep,
            TypeExpr::Function { .. } => FluxRep::BoxedRep,
        }
    }
}

// ── Raw Float fields ─────────────────────────────────────────────────────────

/// How many of a constructor's fields a native cell stores as raw f64 bits
/// (proposal 0210 S2): the longest run of trailing fields declared `Float`.
///
/// The declared type decides, not the instance: a field typed by a parameter
/// holds whatever the instance holds, so `Some(1.5)` keeps its box. An alias
/// of `Float` is not resolved, so it gives no raw field in every module.
pub fn raw_float_fields(
    fields: &[TypeExpr],
    type_params: &[Identifier],
    interner: &crate::syntax::interner::Interner,
) -> u8 {
    let is_float = |field: &TypeExpr| {
        matches!(field, TypeExpr::Named { name, args, .. }
            if args.is_empty()
                && !type_params.contains(name)
                && interner.try_resolve(*name) == Some("Float"))
    };
    let run = fields.iter().rev().take_while(|field| is_float(field)).count();
    u8::try_from(run).unwrap_or(u8::MAX)
}

/// Records `raw` for the constructor `name`. Constructors are keyed by name,
/// as their tags are, so two declarations that disagree get no raw field:
/// a cell built by one must read the same in the other.
pub fn record_raw_float_fields(
    table: &mut std::collections::HashMap<Identifier, u8>,
    name: Identifier,
    raw: u8,
) {
    table
        .entry(name)
        .and_modify(|known| {
            if *known != raw {
                *known = 0;
            }
        })
        .or_insert(raw);
}

/// The raw Float fields of the constructors `items` declare, for a build
/// that has no table for the whole program.
pub fn raw_float_fields_of_items(
    items: &[CoreTopLevelItem],
    interner: &crate::syntax::interner::Interner,
) -> std::collections::HashMap<Identifier, u8> {
    fn walk(
        items: &[CoreTopLevelItem],
        interner: &crate::syntax::interner::Interner,
        table: &mut std::collections::HashMap<Identifier, u8>,
    ) {
        for item in items {
            match item {
                CoreTopLevelItem::Data { type_params, variants, .. } => {
                    for variant in variants {
                        let raw = raw_float_fields(&variant.fields, type_params, interner);
                        record_raw_float_fields(table, variant.name, raw);
                    }
                }
                CoreTopLevelItem::Module { body, .. } => walk(body, interner, table),
                _ => {}
            }
        }
    }
    let mut table = std::collections::HashMap::new();
    walk(items, interner, &mut table);
    table
}

// ── Literals ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum CoreLit {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
    Unit,
}

// ── Constructor tags ──────────────────────────────────────────────────────────

/// Tag for a constructor in a `Con` node or `CorePat::Con`.
///
/// Built-in constructors (None, Some, Left, Right, Nil, Cons) are
/// represented explicitly to avoid needing an interner at this layer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoreTag {
    /// User-defined ADT constructor (e.g. `Ok`, `Err`, `Node`)
    Named(Identifier),
    None,
    Some,
    Left,
    Right,
    /// Empty list `[]`
    Nil,
    /// List cons cell
    Cons,
}

// ── Effect classification ─────────────────────────────────────────────────────
//
// The old coarse `PrimEffect { Pure, Io, Time, Control }` enum was retired as
// part of Proposal 0161. The single source of truth for primop effect labels
// is now `crate::syntax::builtin_effects::primop_fine_effect_label`, which
// returns the decomposed label (`Console`, `FileSystem`, `Stdin`, `Clock`,
// `Panic`) or `None` for pure primops. The `Pure`/`CanFail`/`HasEffect`
// classification used by optimizer passes lives in
// `crate::core::passes::helpers::PrimOpEffectClass` (Proposal 0161 Phase 3).

/// Whether a primop is part of the long-term internal compiler/runtime
/// contract or only kept temporarily while public stdlib ownership is
/// migrating.
///
/// After Proposal 0164 Phase 7, no primop is currently `TransitionalStdlib`
/// — the variant is retained so future migrations can reuse the classifier
/// without reintroducing the type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimSurfaceKind {
    CoreContract,
    #[allow(dead_code)]
    TransitionalStdlib,
}

// ── Primitive operations ──────────────────────────────────────────────────────

/// All operators and built-in operations lower to `CorePrimOp`.
///
/// Generic variants (`Add`, `Mul`, …) are used when the operand type is not
/// known at Core IR construction time (e.g. polymorphic or unresolved).
/// Typed variants (`IAdd`, `FMul`, …) are emitted by `lower_ast` when the
/// HM-inferred result type is concretely `Int` or `Float`, enabling backends
/// to skip the runtime type-dispatch path entirely.
///
/// Discriminants are stable across compiler versions for bytecode cache
/// compatibility. New variants must be appended with the next free ID.
/// Never reuse or renumber existing discriminants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CorePrimOp {
    // ── Generic arithmetic (polymorphic, may fail on type mismatch) ───
    Add = 0,
    Sub = 1,
    Mul = 2,
    Div = 3,
    Mod = 4,

    // ── Typed integer arithmetic ──────────────────────────────────────
    IAdd = 5,
    ISub = 6,
    IMul = 7,
    IDiv = 8,
    IMod = 9,

    // ── Typed float arithmetic ────────────────────────────────────────
    FAdd = 10,
    FSub = 11,
    FMul = 12,
    FDiv = 13,

    // ── Numeric helpers ───────────────────────────────────────────────
    Abs = 14,
    Min = 15,
    Max = 16,
    Neg = 17,

    // ── Logic ─────────────────────────────────────────────────────────
    Not = 18,
    And = 19,
    Or = 20,

    // ── Generic comparisons (polymorphic) ─────────────────────────────
    Eq = 21,
    NEq = 22,
    Lt = 23,
    Le = 24,
    Gt = 25,
    Ge = 26,

    // ── Typed integer comparisons ─────────────────────────────────────
    ICmpEq = 27,
    ICmpNe = 28,
    ICmpLt = 29,
    ICmpLe = 30,
    ICmpGt = 31,
    ICmpGe = 32,

    // ── Typed float comparisons ───────────────────────────────────────
    FCmpEq = 33,
    FCmpNe = 34,
    FCmpLt = 35,
    FCmpLe = 36,
    FCmpGt = 37,
    FCmpGe = 38,

    // ── Deep structural comparison ────────────────────────────────────
    CmpEq = 39,
    CmpNe = 40,

    // ── String / collection constructors ──────────────────────────────
    Concat = 41,
    Interpolate = 42,
    MakeList = 43,
    MakeArray = 44,
    MakeTuple = 45,
    MakeHash = 46,
    Index = 47,

    // ── I/O ───────────────────────────────────────────────────────────
    Print = 48,
    Println = 49,
    DebugTrace = 154,
    ReadFile = 50,
    WriteFile = 51,
    ReadStdin = 52,
    ReadLines = 53,

    // ── String operations ─────────────────────────────────────────────
    StringLength = 54,
    StringConcat = 55,
    StringSlice = 56,
    ToString = 57,
    Split = 58,
    // Join (59) removed — see Flow.String.join.
    Trim = 60,
    Upper = 61,
    Lower = 62,
    // StartsWith (63), EndsWith (64) removed — see
    // Flow.String.starts_with / ends_with.
    Replace = 65,
    Substring = 66,
    // Chars (67), StrContains (68) removed — see
    // Flow.String.chars / str_contains.

    // ── Array operations ──────────────────────────────────────────────
    ArrayLen = 69,
    ArrayGet = 70,
    ArraySet = 71,
    ArrayPush = 72,
    ArrayConcat = 73,
    ArraySlice = 74,

    // ── HAMT operations ───────────────────────────────────────────────
    HamtGet = 75,
    HamtSet = 76,
    HamtDelete = 77,
    HamtKeys = 78,
    HamtValues = 79,
    HamtMerge = 80,
    HamtSize = 81,
    HamtContains = 82,

    // ── Type tag inspection ───────────────────────────────────────────
    TypeOf = 83,
    IsInt = 84,
    IsFloat = 85,
    IsString = 86,
    IsBool = 87,
    IsArray = 88,
    IsNone = 89,
    IsSome = 90,
    IsList = 91,
    IsMap = 92,

    // ── Control ───────────────────────────────────────────────────────
    Panic = 93,
    ClockNow = 94,
    Try = 95,
    AssertThrows = 96,
    Time = 97,

    // ── Parsing ───────────────────────────────────────────────────────
    ParseInt = 98,

    // ── List / cons cell operations ───────────────────────────────────
    // ToList (101), ToArray (102) removed — see
    // Flow.Array.to_list / Flow.Array.to_array.

    // ── Polymorphic length (dispatches on type tag) ───────────────────
    Len = 103,

    // ── Collection helpers (promoted for native compilation) ─────────
    // First (104), Rest (105), Last (112), ArrayReverse (106),
    // ArrayContains (107), Sort (108), SortBy (109), HoMap (110),
    // HoFilter (111), HoFold (112), HoAny (113), HoAll (114),
    // HoEach (115), HoFind (116), HoCount (117), Zip (118),
    // Flatten (119), HoFlatMap (120) removed — stdlib is source of truth.

    // ── Effect handlers (Koka-style yield model, Proposal 0134) ───────
    EvvGet = 121,
    EvvSet = 122,
    FreshMarker = 123,
    EvvInsert = 124,
    YieldTo = 125,
    YieldExtend = 126,
    YieldPrompt = 127,
    IsYielding = 128,
    /// Direct (tail-resumptive) perform: calls handler inline, no yield.
    PerformDirect = 129,

    // ── Option operations ────────────────────────────────────────────
    /// Unwrap a Some value — panics if None.
    Unwrap = 130,

    // ── Safe arithmetic (Proposal 0135) ──────────────────────────────
    /// Total division: returns `Some(a / b)` or `None` when `b == 0`.
    SafeDiv = 131,
    /// Total modulo:   returns `Some(a % b)` or `None` when `b == 0`.
    SafeMod = 132,

    // ── Float math helpers (Phase 2) ─────────────────────────────────
    FSqrt = 133,
    FSin = 134,
    FCos = 135,
    FExp = 136,
    FLog = 137,
    FFloor = 138,
    FCeil = 139,
    FRound = 140,

    // ── Bitwise integer helpers (Phase 2) ────────────────────────────
    BitAnd = 141,
    BitOr = 142,
    BitXor = 143,
    BitShl = 144,
    BitShr = 145,

    // ── Float math helpers extension (trig + hyperbolic + truncate) ──
    FTan = 146,
    FAsin = 147,
    FAcos = 148,
    FAtan = 149,
    FSinh = 150,
    FCosh = 151,
    FTanh = 152,
    FTruncate = 153,

    // ── Concurrency (proposal 0174 D5-a) ──────────────────────────────
    // Discriminants 154 reserved for DebugTrace above; the next slot is
    // 155.
    TaskSpawn = 155,
    TaskBlockingJoin = 156,
    TaskCancel = 157,

    // ── Fiber / structured concurrency (proposal 0174 Phase 1b) ──────
    /// Suspend the calling fiber at a `perform Suspend` point and register
    /// a backend completion. Wired to the scheduler in Slice 1b-vi.
    FiberSuspend = 158,
    /// Fork a child fiber on the same worker (no-migration invariant).
    FiberFork = 159,
    /// Retrieve the current fiber's `EffectContext` handle.
    FiberGetContext = 160,
    /// Raise an `AsyncError` inside the current fiber.
    FiberFail = 161,
    /// Fiber-suspending join — suspends instead of blocking the OS thread.
    TaskAwait = 162,
    /// Entry point for the fiber scheduler: runs `action` on the scheduler.
    /// VM: runs synchronously. Native: installs effect handler + dispatch loop.
    FiberRunAsync = 163,
    /// Yield the current fiber to the scheduler. VM: no-op. Native: real yield.
    FiberYieldNow = 164,
    /// Suspend for at least `ms` milliseconds. VM: thread::sleep. Native: timer.
    FiberSleep = 165,
    // ── TCP primops (proposal 0174 Phase 1b-vii) ──────────────────────
    /// Open a TCP connection. Args: (host: String, port: Int) → handle: Int.
    /// VM: blocking POSIX connect. Native: fiber-suspending via mio reactor.
    TcpConnect = 166,
    /// Read up to `max` bytes from a connection. Args: (handle: Int, max: Int) → String.
    /// VM: blocking recv. Native: fiber-suspending.
    TcpRead = 167,
    /// Write all bytes to a connection. Args: (handle: Int, data: String) → Unit.
    /// VM: blocking send loop. Native: fiber-suspending.
    TcpWriteAll = 168,
    /// Close a TCP connection. Args: (handle: Int) → Unit.
    TcpClose = 169,
    /// Listen for TCP connections. Args: (host: String, port: Int) → listener: Int.
    TcpListen = 170,
    /// Accept one incoming TCP connection. Args: (listener: Int) → handle: Int.
    /// VM: blocking accept. Native: fiber-suspending.
    TcpAccept = 171,
    /// Run two fibers concurrently and return their results as a tuple
    /// (proposal 0174 Phase 1b-vi-b₂.2). Args: (f, g) → (a, b). VM: both
    /// children dispatched via the fiber scheduler; parent parks until
    /// both finish. Native: 1b-vi-d.
    FiberBoth = 172,
    /// Run two fibers concurrently and return whichever result arrives
    /// first (proposal 0174 Phase 1b-vi-b₂.2). Args: (f, g) → a. Loser
    /// keeps running; cancellation lands in 1b-vi-c.
    FiberRace = 173,
    /// Bound `f` by `ms` milliseconds; returns `Some(result)` if `f`
    /// finishes in time, `None` otherwise (proposal 0174 Phase 1b-vi
    /// follow-up). Args: (ms, f). VM: spawns body fiber, parks parent on
    /// either-completes await. Native: 1b-vi-d.
    FiberTimeout = 174,
    /// Allocate a new cancellation scope handle (proposal 0174 1b-vi-c).
    /// Returns a `Scope(id)` ADT value.
    FiberNewScope = 175,
    /// Fork a child fiber attached to a scope (proposal 0174 1b-vi-c).
    /// Args: (scope, body). Spawns child, registers it under the scope.
    FiberForkScoped = 176,
    /// Cancel all fibers registered under a scope (proposal 0174 1b-vi-c).
    /// Args: (scope). Cancels backend requests + marks fibers Cancelled.
    FiberCancelScope = 177,
    /// Poll whether the current fiber's enclosing scope has been cancelled
    /// (proposal 0174 Phase 2 slice 2-iv). Returns `Bool`. No suspend, no
    /// backend round-trip — a scheduler flag read. Composes with `Async.fail`
    /// when the caller wants to raise; slice 2-vi makes that raise
    /// catchable.
    FiberCheckCancelled = 178,
    /// Run an async action with explicit `RuntimeConfig` knobs (proposal 0174
    /// Phase 2 slice 2-vii). Args: (worker_count: Int, fs_pool_size: Int,
    /// dns_pool_size: Int, action: () -> a with Async). Any zero argument
    /// means "use the default for that knob"; the implementation chooses
    /// `available_parallelism()` for `worker_count`, `min(4, parallelism)`
    /// for `fs_pool_size`, and `4` for `dns_pool_size`. `fs_pool_size` and
    /// `dns_pool_size` are accepted today but only consulted once slice
    /// 2-viii lands the blocking pool.
    FiberRunAsyncWith = 179,
    /// N-way race over a non-empty list of async thunks (proposal 0174 Phase
    /// 2 slice 2-ii). Args: (List<() -> a with Async>) → (Int, a), where
    /// Int is the zero-based winning index. Empty-list checking lives in
    /// `Flow.Async.first_of`; the primop is the scheduler primitive.
    FiberFirstOf = 180,
    /// Run an async action under a catch boundary, returning Result.
    /// Args: (() -> a with Async) → Result<a, AsyncError>.
    FiberTry = 181,
    // ── HTTP/1.1 server foundation (proposal 0174 Phase 3a) ───────────
    /// Reserved server-manager entry point for Flow.Http. Args:
    /// (addr, port, ServerConfig, handler) -> ServerHandle id.
    HttpServeConfig = 182,
    /// Graceful HTTP server shutdown. Args: (ServerHandle id) -> Unit.
    HttpShutdown = 183,
    /// Immediate HTTP server shutdown. Args: (ServerHandle id) -> Unit.
    HttpShutdownNow = 184,
    /// Parse one HTTP request from a buffered string. Args:
    /// (raw, max_header_bytes, max_body_bytes) -> HttpParseResult.
    HttpParseRequest = 185,
    /// Serialize an HTTP response. Args: (Response, keep_alive) -> String.
    HttpWriteResponse = 186,
    /// Track an active server connection. Args: (server_id, conn_id) -> Unit.
    HttpRegisterConnection = 187,
    /// Stop tracking an active server connection. Args: (server_id, conn_id) -> Unit.
    HttpUnregisterConnection = 188,
    /// Return active connection count. Args: (server_id) -> Int.
    HttpActiveConnectionCount = 189,
    /// True once graceful or forced shutdown has been requested. Args: (server_id) -> Bool.
    HttpIsShuttingDown = 190,
    /// Mark the detached source-level HTTP accept loop as stopped. Args: (server_id) -> Unit.
    HttpServerStopped = 191,
    /// True once the detached source-level HTTP accept loop has stopped. Args: (server_id) -> Bool.
    HttpIsServerStopped = 192,
    /// Parse a client URL. Args: (url) -> HttpUrlResult.
    HttpParseUrl = 193,
    /// Serialize a client request. Args: (Method, host, target, headers, body) -> String.
    HttpWriteRequest = 194,
    /// Parse one HTTP response from a buffered string. Args: (raw) -> HttpResponseParseResult.
    HttpParseResponse = 195,
    /// Parse JSON text into Flow.Json.JsonResult<Json>. Args: (raw) -> JsonResult<Json>.
    JsonParse = 196,
    /// Serialize Flow.Json.Json into compact JSON text. Args: (Json) -> String.
    JsonStringify = 197,
    /// Serialize an HTTP chunked response head. Args: (StreamResponse) -> String.
    HttpWriteChunkedHead = 198,
    /// Serialize one HTTP chunk. Args: (String) -> String.
    HttpWriteChunk = 199,
    /// Serialize the terminating HTTP chunk. Args: () -> String.
    HttpWriteChunkedEnd = 200,
    /// Report the worker count of the currently active `run_async`
    /// scheduler (proposal 0174 slice 2-vii follow-up). Returns 0 outside
    /// `run_async`. Args: () -> Int.
    FiberCurrentWorkerCount = 201,
    /// Create a bounded cross-fiber channel. Args: (capacity: Int) -> channel id.
    ChanMake = 202,
    /// Send on a channel, suspending the current fiber if full.
    ChanSend = 203,
    /// Receive from a channel, suspending the current fiber if empty.
    ChanRecv = 204,
    /// Non-blocking send. Args: (channel id, value) -> Bool.
    ChanTrySend = 205,
    /// Non-blocking receive. Args: (channel id) -> Option<a>.
    ChanTryRecv = 206,
    /// Close a channel and wake parked senders/receivers.
    ChanClose = 207,
    /// Return the current buffered length.
    ChanLen = 208,
    /// Return the channel capacity.
    ChanCap = 209,
    /// Spawn a task and register it under a fiber scope. When `cancel(scope)`
    /// is called, the task is cancelled automatically alongside any forked
    /// fibers. Requires `with Async` — only valid inside a `run_async` boundary.
    TaskSpawnScoped = 210,
    /// True iff a channel has been closed.
    ChanIsClosed = 211,
    /// Create an event that receives from a channel.
    EventRecv = 212,
    /// Create an event that sends to a channel.
    EventSend = 213,
    /// Create a timer event.
    EventAfter = 214,
    /// Create an event that is immediately ready with a value.
    EventAlways = 215,
    /// Create an event that is never ready.
    EventNever = 216,
    /// Create a source-ordered choice event from event IDs.
    EventChoose = 217,
    /// Create a mapped event.
    EventWrap = 218,
    /// Synchronize on an event.
    EventSync = 219,
    /// Poll an event once, committing if ready.
    EventPoll = 220,
    /// Suspend until an event may be ready. Readiness is a hint; poll commits.
    EventWait = 221,
    /// Spawn a task by ownership transfer.
    TaskSpawnMove = 222,
    /// Spawn a scoped task by ownership transfer.
    TaskSpawnScopedMove = 223,
    /// Send on a channel by ownership transfer.
    ChanSendMove = 224,
    /// Non-blocking ownership-transfer send.
    ChanTrySendMove = 225,
    /// Create a channel-send event by ownership transfer.
    EventSendMove = 226,

    // ── Recoverable filesystem operations (proposal 0178) ─────────────
    /// Read a file, reporting failure instead of aborting.
    /// Args: (path) -> Result<String, IoError>.
    ///
    /// `ReadFile` panics on failure and is kept for existing code.
    TryReadFile = 227,
    /// True when the path exists. Args: (path) -> Bool.
    ///
    /// Predicates answer `false` for any failure; they do not distinguish
    /// "absent" from "unreadable".
    FsExists = 228,
    /// True when the path exists and is a directory. Args: (path) -> Bool.
    FsIsDir = 229,
    /// True when the path exists and is a regular file. Args: (path) -> Bool.
    FsIsFile = 230,
    /// Write text to a file, replacing it. Args: (path, contents) -> Result<Unit, IoError>.
    FsWriteFile = 231,
    /// Create a directory and any missing parents, like `mkdir -p`.
    /// Args: (path) -> Result<Unit, IoError>.
    FsCreateDirAll = 232,
    /// Remove a single file. Args: (path) -> Result<Unit, IoError>.
    FsRemoveFile = 233,
    /// Remove a directory and everything under it. Args: (path) -> Result<Unit, IoError>.
    FsRemoveDirAll = 234,
    /// Rename a path, atomically where the platform allows.
    /// Args: (from, to) -> Result<Unit, IoError>.
    ///
    /// Must map to the platform primitive, not copy-then-delete — callers rely
    /// on the atomicity.
    FsRename = 235,
    /// List a directory's entries. Args: (path) -> Result<Array<String>, IoError>.
    ///
    /// Entries are bare file names, not full paths, and exclude `.` and `..`.
    /// Order is whatever the platform reports; callers that need determinism
    /// sort it themselves.
    FsListDir = 236,
    /// Stat a path. Args: (path) -> Result<FileMeta, IoError>.
    ///
    /// Follows symlinks, like the predicates.
    FsMetadata = 237,
    // ── Hashing (proposal 0178) ───────────────────────────────────────
    /// SHA-256 of a string, as lowercase hex. Args: (data) -> String.
    ///
    /// Pure: same input, same output, no effect. Hashing observes nothing
    /// outside its argument.
    Sha256 = 238,
    /// SHA-256 of a file's contents, as lowercase hex.
    /// Args: (path) -> Result<String, IoError>.
    ///
    /// Separate from `Sha256` so large files stream rather than being read
    /// fully into memory.
    Sha256File = 239,
    // ── Process environment (proposal 0178) ───────────────────────────
    /// Read an environment variable. Args: (name) -> Option<String>.
    ///
    /// An unset variable is an ordinary condition, not an error, so this is
    /// `Option` rather than `Result`.
    EnvVar = 240,
    /// The process's own arguments. Args: () -> Array<String>.
    ///
    /// The first element is the script path, matching argv[0] elsewhere.
    EnvArgs = 241,
    /// The current working directory. Args: () -> Result<String, IoError>.
    ///
    /// Fallible: the directory can be deleted out from under the process.
    EnvCwd = 242,
    /// The user's home directory. Args: () -> Option<String>.
    EnvHomeDir = 243,
    /// Run a subprocess to completion and capture its output.
    /// Args: (cmd: String, args: Array<String>) -> Result<ProcOutput, IoError>.
    ///
    /// The argument vector is passed to `execvp` directly — there is no shell,
    /// so quoting is not a concern and injection is not possible.
    ProcRun = 244,

    // ── Int boxing (native raw Ints, KI-039) ──────────────────────────
    // Compiler-only: the native backend's explicit boxing pass makes them,
    // and no source name reaches them. Each takes one Int.
    /// A raw Int as a uniform word. The result is fresh.
    BoxInt = 245,
    /// A uniform word's Int, raw. Borrows its argument.
    UnboxInt = 246,
    /// A uniform word's Int, raw. Consumes its argument.
    UnboxIntMove = 247,
    /// `resume(v, s)` in a clause that runs in place, with `v` given back
    /// where the call was: writes `s` as the state of the handler whose
    /// clause is running. Args: (s). Only the LIR lowerer emits it
    /// (@KI-247).
    InPlaceSetState = 248,

    // ── Float boxing (native raw Floats, proposal 0210) ───────────────
    // Compiler-only, as the Int boxes are. Each takes one Float.
    /// A raw Float as a uniform word. The result is fresh.
    BoxFloat = 249,
    /// A uniform word's Float, raw. Borrows its argument.
    UnboxFloat = 250,
    /// A uniform word's Float, raw. Consumes its argument.
    UnboxFloatMove = 251,
    /// Negates a Float: explicit boxing's name for `Neg` on a raw Float.
    FNeg = 252,

    /// The element at an index, or a default when the index is outside the
    /// array. Args: (array, index, default). Lends all three; the result
    /// has a reference of its own (@KI-261).
    ArrayGetOr = 253,
    // ── Next free ID: 254 ─────────────────────────────────────────────
}

impl CorePrimOp {
    /// Resolve a primop name used in an `intrinsic fn ... = primop ...`
    /// declaration. Accepts exact enum-style names like `ArrayLen` and a
    /// fallback snake_case form like `array_len`.
    pub fn from_intrinsic_name(name: &str) -> Option<Self> {
        match name {
            "HamtGet" => return Some(Self::HamtGet),
            "HamtSet" => return Some(Self::HamtSet),
            "HamtDelete" => return Some(Self::HamtDelete),
            "HamtMerge" => return Some(Self::HamtMerge),
            "HamtKeys" => return Some(Self::HamtKeys),
            "HamtValues" => return Some(Self::HamtValues),
            "HamtSize" => return Some(Self::HamtSize),
            "HamtContains" => return Some(Self::HamtContains),
            "IDiv" => return Some(Self::IDiv),
            "IMod" => return Some(Self::IMod),
            "Index" => return Some(Self::Index),
            "FSqrt" => return Some(Self::FSqrt),
            "FSin" => return Some(Self::FSin),
            "FCos" => return Some(Self::FCos),
            "FExp" => return Some(Self::FExp),
            "FLog" => return Some(Self::FLog),
            "FFloor" => return Some(Self::FFloor),
            "FCeil" => return Some(Self::FCeil),
            "FRound" => return Some(Self::FRound),
            "BitAnd" => return Some(Self::BitAnd),
            "BitOr" => return Some(Self::BitOr),
            "BitXor" => return Some(Self::BitXor),
            "BitShl" => return Some(Self::BitShl),
            "BitShr" => return Some(Self::BitShr),
            "FTan" => return Some(Self::FTan),
            "FAsin" => return Some(Self::FAsin),
            "FAcos" => return Some(Self::FAcos),
            "FAtan" => return Some(Self::FAtan),
            "FSinh" => return Some(Self::FSinh),
            "FCosh" => return Some(Self::FCosh),
            "FTanh" => return Some(Self::FTanh),
            "FTruncate" => return Some(Self::FTruncate),
            "DebugTrace" => return Some(Self::DebugTrace),
            "TaskSpawn" => return Some(Self::TaskSpawn),
            "TaskBlockingJoin" => return Some(Self::TaskBlockingJoin),
            "TaskCancel" => return Some(Self::TaskCancel),
            "FiberSuspend" => return Some(Self::FiberSuspend),
            "FiberFork" => return Some(Self::FiberFork),
            "FiberGetContext" => return Some(Self::FiberGetContext),
            "FiberFail" => return Some(Self::FiberFail),
            "TaskAwait" => return Some(Self::TaskAwait),
            "FiberRunAsync" => return Some(Self::FiberRunAsync),
            "FiberYieldNow" => return Some(Self::FiberYieldNow),
            "FiberSleep" => return Some(Self::FiberSleep),
            "TcpConnect" => return Some(Self::TcpConnect),
            "TcpRead" => return Some(Self::TcpRead),
            "TcpWriteAll" => return Some(Self::TcpWriteAll),
            "TcpClose" => return Some(Self::TcpClose),
            "TcpListen" => return Some(Self::TcpListen),
            "TcpAccept" => return Some(Self::TcpAccept),
            "FiberBoth" => return Some(Self::FiberBoth),
            "FiberRace" => return Some(Self::FiberRace),
            "FiberTimeout" => return Some(Self::FiberTimeout),
            "FiberNewScope" => return Some(Self::FiberNewScope),
            "FiberForkScoped" => return Some(Self::FiberForkScoped),
            "FiberCancelScope" => return Some(Self::FiberCancelScope),
            "FiberCheckCancelled" => return Some(Self::FiberCheckCancelled),
            "FiberRunAsyncWith" => return Some(Self::FiberRunAsyncWith),
            "FiberFirstOf" => return Some(Self::FiberFirstOf),
            "FiberTry" => return Some(Self::FiberTry),
            "FiberCurrentWorkerCount" => return Some(Self::FiberCurrentWorkerCount),
            "ChanMake" => return Some(Self::ChanMake),
            "ChanSend" => return Some(Self::ChanSend),
            "ChanRecv" => return Some(Self::ChanRecv),
            "ChanTrySend" => return Some(Self::ChanTrySend),
            "ChanTryRecv" => return Some(Self::ChanTryRecv),
            "ChanClose" => return Some(Self::ChanClose),
            "ChanLen" => return Some(Self::ChanLen),
            "ChanCap" => return Some(Self::ChanCap),
            "ChanIsClosed" => return Some(Self::ChanIsClosed),
            "EventRecv" => return Some(Self::EventRecv),
            "EventSend" => return Some(Self::EventSend),
            "EventAfter" => return Some(Self::EventAfter),
            "EventAlways" => return Some(Self::EventAlways),
            "EventNever" => return Some(Self::EventNever),
            "EventChoose" => return Some(Self::EventChoose),
            "EventWrap" => return Some(Self::EventWrap),
            "EventSync" => return Some(Self::EventSync),
            "EventPoll" => return Some(Self::EventPoll),
            "EventWait" => return Some(Self::EventWait),
            "TaskSpawnMove" => return Some(Self::TaskSpawnMove),
            "TaskSpawnScopedMove" => return Some(Self::TaskSpawnScopedMove),
            "ChanSendMove" => return Some(Self::ChanSendMove),
            "ChanTrySendMove" => return Some(Self::ChanTrySendMove),
            "EventSendMove" => return Some(Self::EventSendMove),
            "TaskSpawnScoped" => return Some(Self::TaskSpawnScoped),
            "HttpServeConfig" => return Some(Self::HttpServeConfig),
            "HttpShutdown" => return Some(Self::HttpShutdown),
            "HttpShutdownNow" => return Some(Self::HttpShutdownNow),
            "HttpParseRequest" => return Some(Self::HttpParseRequest),
            "HttpWriteResponse" => return Some(Self::HttpWriteResponse),
            "HttpRegisterConnection" => return Some(Self::HttpRegisterConnection),
            "HttpUnregisterConnection" => return Some(Self::HttpUnregisterConnection),
            "HttpActiveConnectionCount" => return Some(Self::HttpActiveConnectionCount),
            "HttpIsShuttingDown" => return Some(Self::HttpIsShuttingDown),
            "HttpServerStopped" => return Some(Self::HttpServerStopped),
            "HttpIsServerStopped" => return Some(Self::HttpIsServerStopped),
            "HttpParseUrl" => return Some(Self::HttpParseUrl),
            "HttpWriteRequest" => return Some(Self::HttpWriteRequest),
            "HttpParseResponse" => return Some(Self::HttpParseResponse),
            "JsonParse" => return Some(Self::JsonParse),
            "TryReadFile" => return Some(Self::TryReadFile),
            "FsExists" => return Some(Self::FsExists),
            "FsIsDir" => return Some(Self::FsIsDir),
            "FsIsFile" => return Some(Self::FsIsFile),
            "FsWriteFile" => return Some(Self::FsWriteFile),
            "FsCreateDirAll" => return Some(Self::FsCreateDirAll),
            "FsRemoveFile" => return Some(Self::FsRemoveFile),
            "FsRemoveDirAll" => return Some(Self::FsRemoveDirAll),
            "FsRename" => return Some(Self::FsRename),
            "FsListDir" => return Some(Self::FsListDir),
            "FsMetadata" => return Some(Self::FsMetadata),
            "Sha256" => return Some(Self::Sha256),
            "Sha256File" => return Some(Self::Sha256File),
            "EnvVar" => return Some(Self::EnvVar),
            "EnvArgs" => return Some(Self::EnvArgs),
            "EnvCwd" => return Some(Self::EnvCwd),
            "EnvHomeDir" => return Some(Self::EnvHomeDir),
            "ProcRun" => return Some(Self::ProcRun),
            "JsonStringify" => return Some(Self::JsonStringify),
            "HttpWriteChunkedHead" => return Some(Self::HttpWriteChunkedHead),
            "HttpWriteChunk" => return Some(Self::HttpWriteChunk),
            "HttpWriteChunkedEnd" => return Some(Self::HttpWriteChunkedEnd),
            _ => {}
        }
        let snake = camel_to_snake(name);
        (0..=5)
            .find_map(|arity| Self::from_name(&snake, arity))
            .or_else(|| (0..=5).find_map(|arity| Self::from_name(name, arity)))
    }

    /// Preferred function-style helper spelling to use when desugaring an
    /// intrinsic declaration into an ordinary function body.
    pub fn intrinsic_helper_name(self) -> Option<&'static str> {
        match self {
            Self::ArrayLen => Some("array_len"),
            Self::ArrayGet => Some("array_get"),
            Self::ArrayGetOr => Some("array_get_or"),
            Self::ArraySet => Some("array_set"),
            Self::ArrayPush => Some("array_push"),
            Self::ArrayConcat => Some("array_concat"),
            Self::ArraySlice => Some("array_slice"),
            Self::HamtGet => Some("map_get"),
            Self::HamtSet => Some("map_set"),
            Self::HamtDelete => Some("map_delete"),
            Self::HamtMerge => Some("map_merge"),
            Self::HamtKeys => Some("map_keys"),
            Self::HamtValues => Some("map_values"),
            Self::HamtSize => Some("map_size"),
            Self::HamtContains => Some("map_has"),
            Self::StringLength => Some("string_length"),
            // Helper names used by `public intrinsic fn … = primop …` desugaring.
            // These must differ from the declared intrinsic names in
            // `lib/Flow/String.flx` (`string_concat`, `string_slice`); otherwise
            // the synthesized body is a recursive self-call rather than a
            // builtin-helper call and the primop is never invoked at runtime.
            Self::StringConcat => Some("string_concat_builtin"),
            Self::StringSlice => Some("string_slice_builtin"),
            Self::Len => Some("len"),
            Self::IDiv => Some("idiv"),
            Self::IMod => Some("imod"),
            Self::Index => Some("index"),
            Self::ParseInt => Some("parse_int"),
            Self::ToString => Some("to_string"),
            Self::Print => Some("print"),
            Self::Println => Some("println"),
            Self::DebugTrace => Some("__primop_debug_trace"),
            Self::ReadFile => Some("read_file"),
            Self::TryReadFile => Some("try_read_file"),
            Self::FsExists => Some("fs_exists"),
            Self::FsIsDir => Some("fs_is_dir"),
            Self::FsIsFile => Some("fs_is_file"),
            Self::FsWriteFile => Some("fs_write_file"),
            Self::FsCreateDirAll => Some("fs_create_dir_all"),
            Self::FsRemoveFile => Some("fs_remove_file"),
            Self::FsRemoveDirAll => Some("fs_remove_dir_all"),
            Self::FsRename => Some("fs_rename"),
            Self::FsListDir => Some("fs_list_dir"),
            Self::FsMetadata => Some("fs_metadata"),
            Self::Sha256 => Some("sha256"),
            Self::Sha256File => Some("sha256_file"),
            Self::EnvVar => Some("env_var"),
            Self::EnvArgs => Some("env_args"),
            Self::EnvCwd => Some("env_cwd"),
            Self::EnvHomeDir => Some("env_home_dir"),
            Self::ProcRun => Some("proc_run"),
            Self::WriteFile => Some("write_file"),
            Self::ReadStdin => Some("read_stdin"),
            Self::ReadLines => Some("read_lines"),
            Self::ClockNow => Some("clock_now"),
            Self::Panic => Some("panic"),
            Self::Time => Some("time"),
            Self::Try => Some("try"),
            Self::AssertThrows => Some("assert_throws"),
            Self::TypeOf => Some("type_of"),
            Self::FSqrt => Some("fsqrt"),
            Self::FSin => Some("fsin"),
            Self::FCos => Some("fcos"),
            Self::FExp => Some("fexp"),
            Self::FLog => Some("flog"),
            Self::FFloor => Some("ffloor"),
            Self::FCeil => Some("fceil"),
            Self::FRound => Some("fround"),
            Self::BitAnd => Some("bit_and"),
            Self::BitOr => Some("bit_or"),
            Self::BitXor => Some("bit_xor"),
            Self::BitShl => Some("bit_shl"),
            Self::BitShr => Some("bit_shr"),
            Self::FTan => Some("ftan"),
            Self::FAsin => Some("fasin"),
            Self::FAcos => Some("facos"),
            Self::FAtan => Some("fatan"),
            Self::FSinh => Some("fsinh"),
            Self::FCosh => Some("fcosh"),
            Self::FTanh => Some("ftanh"),
            Self::FTruncate => Some("ftruncate"),
            Self::TaskSpawn => Some("task_spawn"),
            Self::TaskSpawnMove => Some("task_spawn_move"),
            Self::TaskBlockingJoin => Some("task_blocking_join"),
            Self::TaskCancel => Some("task_cancel"),
            Self::FiberSuspend => Some("fiber_suspend"),
            Self::FiberFork => Some("fiber_fork"),
            Self::FiberGetContext => Some("fiber_get_context"),
            Self::FiberFail => Some("fiber_fail"),
            Self::TaskAwait => Some("task_await"),
            Self::FiberRunAsync => Some("fiber_run_async"),
            Self::FiberYieldNow => Some("fiber_yield_now"),
            Self::FiberSleep => Some("fiber_sleep"),
            Self::TcpConnect => Some("tcp_connect"),
            Self::TcpRead => Some("tcp_read"),
            Self::TcpWriteAll => Some("tcp_write_all"),
            Self::TcpClose => Some("tcp_close"),
            Self::TcpListen => Some("tcp_listen"),
            Self::TcpAccept => Some("tcp_accept"),
            Self::FiberBoth => Some("fiber_both"),
            Self::FiberRace => Some("fiber_race"),
            Self::FiberFirstOf => Some("fiber_first_of"),
            Self::FiberTimeout => Some("fiber_timeout"),
            Self::FiberNewScope => Some("fiber_new_scope"),
            Self::FiberForkScoped => Some("fiber_fork_scoped"),
            Self::FiberCancelScope => Some("fiber_cancel_scope"),
            Self::FiberCheckCancelled => Some("fiber_check_cancelled"),
            Self::FiberRunAsyncWith => Some("fiber_run_async_with"),
            Self::FiberTry => Some("fiber_try"),
            Self::FiberCurrentWorkerCount => Some("fiber_current_worker_count"),
            Self::ChanMake => Some("chan_make"),
            Self::ChanSend => Some("chan_send"),
            Self::ChanSendMove => Some("chan_send_move"),
            Self::ChanRecv => Some("chan_recv"),
            Self::ChanTrySend => Some("chan_try_send"),
            Self::ChanTrySendMove => Some("chan_try_send_move"),
            Self::ChanTryRecv => Some("chan_try_recv"),
            Self::ChanClose => Some("chan_close"),
            Self::ChanLen => Some("chan_len"),
            Self::ChanCap => Some("chan_cap"),
            Self::ChanIsClosed => Some("chan_is_closed"),
            Self::EventRecv => Some("event_recv"),
            Self::EventSend => Some("event_send"),
            Self::EventSendMove => Some("event_send_move"),
            Self::EventAfter => Some("event_after"),
            Self::EventAlways => Some("event_always"),
            Self::EventNever => Some("event_never"),
            Self::EventChoose => Some("event_choose"),
            Self::EventWrap => Some("event_wrap"),
            Self::EventSync => Some("event_sync"),
            Self::EventPoll => Some("event_poll"),
            Self::EventWait => Some("event_wait"),
            Self::TaskSpawnScoped => Some("task_spawn_scoped"),
            Self::TaskSpawnScopedMove => Some("task_spawn_scoped_move"),
            Self::HttpServeConfig => Some("http_serve_config"),
            Self::HttpShutdown => Some("http_shutdown"),
            Self::HttpShutdownNow => Some("http_shutdown_now"),
            Self::HttpParseRequest => Some("http_parse_request"),
            Self::HttpWriteResponse => Some("http_write_response"),
            Self::HttpRegisterConnection => Some("http_register_connection"),
            Self::HttpUnregisterConnection => Some("http_unregister_connection"),
            Self::HttpActiveConnectionCount => Some("http_active_connection_count"),
            Self::HttpIsShuttingDown => Some("http_is_shutting_down"),
            Self::HttpServerStopped => Some("http_server_stopped"),
            Self::HttpIsServerStopped => Some("http_is_server_stopped"),
            Self::HttpParseUrl => Some("http_parse_url"),
            Self::HttpWriteRequest => Some("http_write_request"),
            Self::HttpParseResponse => Some("http_parse_response"),
            Self::JsonParse => Some("json_parse"),
            Self::JsonStringify => Some("json_stringify"),
            Self::HttpWriteChunkedHead => Some("http_write_chunked_head"),
            Self::HttpWriteChunk => Some("http_write_chunk"),
            Self::HttpWriteChunkedEnd => Some("http_write_chunked_end"),
            _ => None,
        }
    }

    /// Discriminant as a `u8`, for bytecode encoding.
    pub fn id(self) -> u8 {
        self as u8
    }

    /// Reconstruct from a `u8` discriminant.  Returns `None` for invalid IDs.
    ///
    /// Phase 7 of Proposal 0164 left gaps in the discriminant space
    /// (e.g. 59, 63–64, 67–68, 99–102, 104–120). A plain `transmute` for
    /// values in those gaps would be undefined behavior, so this function
    /// explicitly matches each retained variant. Mappings are kept in sync
    /// with the `CorePrimOp` enum declaration — verify any new variant is
    /// added to both.
    pub fn from_id(id: u8) -> Option<Self> {
        use CorePrimOp::*;
        let op = match id {
            0 => Add,
            1 => Sub,
            2 => Mul,
            3 => Div,
            4 => Mod,
            5 => IAdd,
            6 => ISub,
            7 => IMul,
            8 => IDiv,
            9 => IMod,
            10 => FAdd,
            11 => FSub,
            12 => FMul,
            13 => FDiv,
            14 => Abs,
            15 => Min,
            16 => Max,
            17 => Neg,
            18 => Not,
            19 => And,
            20 => Or,
            21 => Eq,
            22 => NEq,
            23 => Lt,
            24 => Le,
            25 => Gt,
            26 => Ge,
            27 => ICmpEq,
            28 => ICmpNe,
            29 => ICmpLt,
            30 => ICmpLe,
            31 => ICmpGt,
            32 => ICmpGe,
            33 => FCmpEq,
            34 => FCmpNe,
            35 => FCmpLt,
            36 => FCmpLe,
            37 => FCmpGt,
            38 => FCmpGe,
            39 => CmpEq,
            40 => CmpNe,
            41 => Concat,
            42 => Interpolate,
            43 => MakeList,
            44 => MakeArray,
            45 => MakeTuple,
            46 => MakeHash,
            47 => Index,
            48 => Print,
            49 => Println,
            50 => ReadFile,
            227 => TryReadFile,
            228 => FsExists,
            229 => FsIsDir,
            230 => FsIsFile,
            231 => FsWriteFile,
            232 => FsCreateDirAll,
            233 => FsRemoveFile,
            234 => FsRemoveDirAll,
            235 => FsRename,
            236 => FsListDir,
            237 => FsMetadata,
            238 => Sha256,
            239 => Sha256File,
            240 => EnvVar,
            241 => EnvArgs,
            242 => EnvCwd,
            243 => EnvHomeDir,
            244 => ProcRun,
            245 => BoxInt,
            246 => UnboxInt,
            247 => UnboxIntMove,
            248 => InPlaceSetState,
            249 => BoxFloat,
            250 => UnboxFloat,
            251 => UnboxFloatMove,
            252 => FNeg,
            253 => ArrayGetOr,
            51 => WriteFile,
            52 => ReadStdin,
            53 => ReadLines,
            54 => StringLength,
            55 => StringConcat,
            56 => StringSlice,
            57 => ToString,
            58 => Split,
            60 => Trim,
            61 => Upper,
            62 => Lower,
            65 => Replace,
            66 => Substring,
            69 => ArrayLen,
            70 => ArrayGet,
            71 => ArraySet,
            72 => ArrayPush,
            73 => ArrayConcat,
            74 => ArraySlice,
            75 => HamtGet,
            76 => HamtSet,
            77 => HamtDelete,
            78 => HamtKeys,
            79 => HamtValues,
            80 => HamtMerge,
            81 => HamtSize,
            82 => HamtContains,
            83 => TypeOf,
            84 => IsInt,
            85 => IsFloat,
            86 => IsString,
            87 => IsBool,
            88 => IsArray,
            89 => IsNone,
            90 => IsSome,
            91 => IsList,
            92 => IsMap,
            93 => Panic,
            94 => ClockNow,
            95 => Try,
            96 => AssertThrows,
            97 => Time,
            98 => ParseInt,
            103 => Len,
            121 => EvvGet,
            122 => EvvSet,
            123 => FreshMarker,
            124 => EvvInsert,
            125 => YieldTo,
            126 => YieldExtend,
            127 => YieldPrompt,
            128 => IsYielding,
            129 => PerformDirect,
            130 => Unwrap,
            131 => SafeDiv,
            132 => SafeMod,
            133 => FSqrt,
            134 => FSin,
            135 => FCos,
            136 => FExp,
            137 => FLog,
            138 => FFloor,
            139 => FCeil,
            140 => FRound,
            141 => BitAnd,
            142 => BitOr,
            143 => BitXor,
            144 => BitShl,
            145 => BitShr,
            146 => FTan,
            147 => FAsin,
            148 => FAcos,
            149 => FAtan,
            150 => FSinh,
            151 => FCosh,
            152 => FTanh,
            153 => FTruncate,
            154 => DebugTrace,
            155 => TaskSpawn,
            156 => TaskBlockingJoin,
            157 => TaskCancel,
            158 => FiberSuspend,
            159 => FiberFork,
            160 => FiberGetContext,
            161 => FiberFail,
            162 => TaskAwait,
            163 => FiberRunAsync,
            164 => FiberYieldNow,
            165 => FiberSleep,
            166 => TcpConnect,
            167 => TcpRead,
            168 => TcpWriteAll,
            169 => TcpClose,
            170 => TcpListen,
            171 => TcpAccept,
            172 => FiberBoth,
            173 => FiberRace,
            174 => FiberTimeout,
            175 => FiberNewScope,
            176 => FiberForkScoped,
            177 => FiberCancelScope,
            178 => FiberCheckCancelled,
            179 => FiberRunAsyncWith,
            180 => FiberFirstOf,
            181 => FiberTry,
            182 => HttpServeConfig,
            183 => HttpShutdown,
            184 => HttpShutdownNow,
            185 => HttpParseRequest,
            186 => HttpWriteResponse,
            187 => HttpRegisterConnection,
            188 => HttpUnregisterConnection,
            189 => HttpActiveConnectionCount,
            190 => HttpIsShuttingDown,
            191 => HttpServerStopped,
            192 => HttpIsServerStopped,
            193 => HttpParseUrl,
            194 => HttpWriteRequest,
            195 => HttpParseResponse,
            196 => JsonParse,
            197 => JsonStringify,
            198 => HttpWriteChunkedHead,
            199 => HttpWriteChunk,
            200 => HttpWriteChunkedEnd,
            201 => FiberCurrentWorkerCount,
            202 => ChanMake,
            203 => ChanSend,
            204 => ChanRecv,
            205 => ChanTrySend,
            206 => ChanTryRecv,
            207 => ChanClose,
            208 => ChanLen,
            209 => ChanCap,
            210 => TaskSpawnScoped,
            211 => ChanIsClosed,
            212 => EventRecv,
            213 => EventSend,
            214 => EventAfter,
            215 => EventAlways,
            216 => EventNever,
            217 => EventChoose,
            218 => EventWrap,
            219 => EventSync,
            220 => EventPoll,
            221 => EventWait,
            222 => TaskSpawnMove,
            223 => TaskSpawnScopedMove,
            224 => ChanSendMove,
            225 => ChanTrySendMove,
            226 => EventSendMove,
            _ => return None,
        };
        Some(op)
    }

    /// The primop a call to the unbound function `name` becomes natively: LIR
    /// emits it as a direct `PrimCall`, and Aether reads what the call returns
    /// from it, so the two agree on the function's result.
    pub fn for_unbound_call(name: &str, arity: usize) -> Option<Self> {
        Self::from_library_name(name, arity).or_else(|| Self::from_name(name, arity))
    }

    /// The primop a `Flow.*` library function, or its builtin spelling,
    /// names; tried before [`Self::from_name`].
    fn from_library_name(name: &str, arity: usize) -> Option<Self> {
        // Strip module prefix (e.g. "Flow.List.first" → "first")
        let short = name.rsplit('.').next().unwrap_or(name);
        match (name, short, arity) {
            ("Flow.Map.get", _, 2) | (_, "map_get", 2) => Some(CorePrimOp::HamtGet),
            ("Flow.Map.set", _, 3) | (_, "map_set", 3) => Some(CorePrimOp::HamtSet),
            ("Flow.Map.delete", _, 2) | (_, "map_delete", 2) => Some(CorePrimOp::HamtDelete),
            ("Flow.Map.merge", _, 2) | (_, "map_merge", 2) => Some(CorePrimOp::HamtMerge),
            ("Flow.Map.keys", _, 1) | (_, "map_keys", 1) => Some(CorePrimOp::HamtKeys),
            ("Flow.Map.values", _, 1) | (_, "map_values", 1) => Some(CorePrimOp::HamtValues),
            ("Flow.Map.size", _, 1) | (_, "map_size", 1) => Some(CorePrimOp::HamtSize),
            ("Flow.Map.has", _, 2) | (_, "map_has", 2) => Some(CorePrimOp::HamtContains),
            (_, "safe_div", 2) => Some(CorePrimOp::SafeDiv),
            (_, "safe_mod", 2) => Some(CorePrimOp::SafeMod),
            _ => None,
        }
    }

    /// Resolve a function name + arity to a `CorePrimOp`, if it names a
    /// built-in primitive.  Used by the bytecode compiler to emit `OpPrimOp`.
    pub fn from_name(name: &str, arity: usize) -> Option<Self> {
        // Sorted by (name, arity) for binary search.
        static TABLE: &[(&str, usize, CorePrimOp)] = &[
            ("abs", 1, CorePrimOp::Abs),
            ("array_concat", 2, CorePrimOp::ArrayConcat),
            ("array_get", 2, CorePrimOp::ArrayGet),
            ("array_get_or", 3, CorePrimOp::ArrayGetOr),
            ("array_len", 1, CorePrimOp::ArrayLen),
            ("array_push", 2, CorePrimOp::ArrayPush),
            ("array_slice", 3, CorePrimOp::ArraySlice),
            ("array_set", 3, CorePrimOp::ArraySet),
            ("assert_throws", 1, CorePrimOp::AssertThrows),
            ("assert_throws", 2, CorePrimOp::AssertThrows),
            ("bit_and", 2, CorePrimOp::BitAnd),
            ("bit_or", 2, CorePrimOp::BitOr),
            ("bit_shl", 2, CorePrimOp::BitShl),
            ("bit_shr", 2, CorePrimOp::BitShr),
            ("bit_xor", 2, CorePrimOp::BitXor),
            ("clock_now", 0, CorePrimOp::ClockNow),
            ("cmp_eq", 2, CorePrimOp::CmpEq),
            ("cmp_ne", 2, CorePrimOp::CmpNe),
            ("__primop_clock_now", 0, CorePrimOp::ClockNow),
            ("__primop_debug_trace", 1, CorePrimOp::DebugTrace),
            ("__primop_now_ms", 0, CorePrimOp::ClockNow),
            ("__primop_print", 1, CorePrimOp::Print),
            ("__primop_println", 1, CorePrimOp::Println),
            ("__primop_read_file", 1, CorePrimOp::ReadFile),
            ("__primop_try_read_file", 1, CorePrimOp::TryReadFile),
            ("__primop_fs_exists", 1, CorePrimOp::FsExists),
            ("__primop_fs_is_dir", 1, CorePrimOp::FsIsDir),
            ("__primop_fs_is_file", 1, CorePrimOp::FsIsFile),
            ("__primop_fs_write_file", 2, CorePrimOp::FsWriteFile),
            ("__primop_fs_create_dir_all", 1, CorePrimOp::FsCreateDirAll),
            ("__primop_fs_remove_file", 1, CorePrimOp::FsRemoveFile),
            ("__primop_fs_remove_dir_all", 1, CorePrimOp::FsRemoveDirAll),
            ("__primop_fs_rename", 2, CorePrimOp::FsRename),
            ("__primop_fs_list_dir", 1, CorePrimOp::FsListDir),
            ("__primop_fs_metadata", 1, CorePrimOp::FsMetadata),
            ("__primop_sha256", 1, CorePrimOp::Sha256),
            ("__primop_sha256_file", 1, CorePrimOp::Sha256File),
            ("__primop_env_var", 1, CorePrimOp::EnvVar),
            ("__primop_env_args", 0, CorePrimOp::EnvArgs),
            ("__primop_env_cwd", 0, CorePrimOp::EnvCwd),
            ("__primop_env_home_dir", 0, CorePrimOp::EnvHomeDir),
            ("__primop_proc_run", 2, CorePrimOp::ProcRun),
            ("__primop_read_lines", 1, CorePrimOp::ReadLines),
            ("__primop_read_stdin", 0, CorePrimOp::ReadStdin),
            ("__primop_write_file", 2, CorePrimOp::WriteFile),
            ("fadd", 2, CorePrimOp::FAdd),
            ("fceil", 1, CorePrimOp::FCeil),
            ("fcmp_eq", 2, CorePrimOp::FCmpEq),
            ("fcmp_ge", 2, CorePrimOp::FCmpGe),
            ("fcmp_gt", 2, CorePrimOp::FCmpGt),
            ("fcmp_le", 2, CorePrimOp::FCmpLe),
            ("fcmp_lt", 2, CorePrimOp::FCmpLt),
            ("fcmp_ne", 2, CorePrimOp::FCmpNe),
            ("facos", 1, CorePrimOp::FAcos),
            ("fasin", 1, CorePrimOp::FAsin),
            ("fatan", 1, CorePrimOp::FAtan),
            ("fcos", 1, CorePrimOp::FCos),
            ("fcosh", 1, CorePrimOp::FCosh),
            ("fdiv", 2, CorePrimOp::FDiv),
            ("fexp", 1, CorePrimOp::FExp),
            ("ffloor", 1, CorePrimOp::FFloor),
            ("flog", 1, CorePrimOp::FLog),
            ("fmul", 2, CorePrimOp::FMul),
            ("fround", 1, CorePrimOp::FRound),
            ("fsin", 1, CorePrimOp::FSin),
            ("fsinh", 1, CorePrimOp::FSinh),
            ("fsqrt", 1, CorePrimOp::FSqrt),
            ("fsub", 2, CorePrimOp::FSub),
            ("ftan", 1, CorePrimOp::FTan),
            ("ftanh", 1, CorePrimOp::FTanh),
            ("ftruncate", 1, CorePrimOp::FTruncate),
            ("acos", 1, CorePrimOp::FAcos),
            ("asin", 1, CorePrimOp::FAsin),
            ("atan", 1, CorePrimOp::FAtan),
            ("ceil", 1, CorePrimOp::FCeil),
            ("cos", 1, CorePrimOp::FCos),
            ("cosh", 1, CorePrimOp::FCosh),
            ("exp", 1, CorePrimOp::FExp),
            ("floor", 1, CorePrimOp::FFloor),
            ("log", 1, CorePrimOp::FLog),
            ("sinh", 1, CorePrimOp::FSinh),
            ("tan", 1, CorePrimOp::FTan),
            ("tanh", 1, CorePrimOp::FTanh),
            ("truncate", 1, CorePrimOp::FTruncate),
            ("iadd", 2, CorePrimOp::IAdd),
            ("icmp_eq", 2, CorePrimOp::ICmpEq),
            ("icmp_ge", 2, CorePrimOp::ICmpGe),
            ("icmp_gt", 2, CorePrimOp::ICmpGt),
            ("icmp_le", 2, CorePrimOp::ICmpLe),
            ("icmp_lt", 2, CorePrimOp::ICmpLt),
            ("icmp_ne", 2, CorePrimOp::ICmpNe),
            ("idiv", 2, CorePrimOp::IDiv),
            ("imod", 2, CorePrimOp::IMod),
            ("imul", 2, CorePrimOp::IMul),
            ("is_array", 1, CorePrimOp::IsArray),
            ("is_bool", 1, CorePrimOp::IsBool),
            ("is_float", 1, CorePrimOp::IsFloat),
            ("is_hash", 1, CorePrimOp::IsMap),
            ("is_int", 1, CorePrimOp::IsInt),
            ("is_list", 1, CorePrimOp::IsList),
            ("is_map", 1, CorePrimOp::IsMap),
            ("is_none", 1, CorePrimOp::IsNone),
            ("is_some", 1, CorePrimOp::IsSome),
            ("is_string", 1, CorePrimOp::IsString),
            ("isub", 2, CorePrimOp::ISub),
            ("len", 1, CorePrimOp::Len),
            ("lower", 1, CorePrimOp::Lower),
            ("map_delete", 2, CorePrimOp::HamtDelete),
            ("map_get", 2, CorePrimOp::HamtGet),
            ("map_has", 2, CorePrimOp::HamtContains),
            ("map_keys", 1, CorePrimOp::HamtKeys),
            ("map_merge", 2, CorePrimOp::HamtMerge),
            ("map_set", 3, CorePrimOp::HamtSet),
            ("map_size", 1, CorePrimOp::HamtSize),
            ("map_values", 1, CorePrimOp::HamtValues),
            ("max", 2, CorePrimOp::Max),
            ("min", 2, CorePrimOp::Min),
            ("now_ms", 0, CorePrimOp::ClockNow),
            ("panic", 1, CorePrimOp::Panic),
            ("parse_int", 1, CorePrimOp::ParseInt),
            ("print", 1, CorePrimOp::Print),
            ("println", 1, CorePrimOp::Println),
            ("read_file", 1, CorePrimOp::ReadFile),
            ("read_lines", 1, CorePrimOp::ReadLines),
            ("read_stdin", 0, CorePrimOp::ReadStdin),
            ("replace", 3, CorePrimOp::Replace),
            ("round", 1, CorePrimOp::FRound),
            ("safe_div", 2, CorePrimOp::SafeDiv),
            ("safe_mod", 2, CorePrimOp::SafeMod),
            ("split", 2, CorePrimOp::Split),
            ("sin", 1, CorePrimOp::FSin),
            ("string_concat", 2, CorePrimOp::StringConcat),
            ("string_concat_builtin", 2, CorePrimOp::StringConcat),
            ("string_len", 1, CorePrimOp::StringLength),
            ("string_length", 1, CorePrimOp::StringLength),
            ("string_slice", 3, CorePrimOp::StringSlice),
            ("string_slice_builtin", 3, CorePrimOp::StringSlice),
            ("substring", 3, CorePrimOp::Substring),
            ("sqrt", 1, CorePrimOp::FSqrt),
            ("fiber_both", 2, CorePrimOp::FiberBoth),
            ("fiber_fail", 1, CorePrimOp::FiberFail),
            ("fiber_fork", 1, CorePrimOp::FiberFork),
            ("fiber_race", 2, CorePrimOp::FiberRace),
            ("fiber_timeout", 2, CorePrimOp::FiberTimeout),
            ("fiber_get_context", 0, CorePrimOp::FiberGetContext),
            ("fiber_run_async", 1, CorePrimOp::FiberRunAsync),
            ("fiber_sleep", 1, CorePrimOp::FiberSleep),
            ("fiber_suspend", 1, CorePrimOp::FiberSuspend),
            ("fiber_yield_now", 0, CorePrimOp::FiberYieldNow),
            ("fiber_check_cancelled", 0, CorePrimOp::FiberCheckCancelled),
            ("fiber_current_worker_count", 0, CorePrimOp::FiberCurrentWorkerCount),
            ("chan_cap", 1, CorePrimOp::ChanCap),
            ("chan_close", 1, CorePrimOp::ChanClose),
            ("chan_is_closed", 1, CorePrimOp::ChanIsClosed),
            ("chan_len", 1, CorePrimOp::ChanLen),
            ("chan_make", 1, CorePrimOp::ChanMake),
            ("chan_recv", 1, CorePrimOp::ChanRecv),
            ("chan_send", 2, CorePrimOp::ChanSend),
            ("chan_send_move", 2, CorePrimOp::ChanSendMove),
            ("chan_try_recv", 1, CorePrimOp::ChanTryRecv),
            ("chan_try_send", 2, CorePrimOp::ChanTrySend),
            ("chan_try_send_move", 2, CorePrimOp::ChanTrySendMove),
            ("event_after", 1, CorePrimOp::EventAfter),
            ("event_always", 1, CorePrimOp::EventAlways),
            ("event_choose", 1, CorePrimOp::EventChoose),
            ("event_never", 0, CorePrimOp::EventNever),
            ("event_recv", 1, CorePrimOp::EventRecv),
            ("event_send", 2, CorePrimOp::EventSend),
            ("event_send_move", 2, CorePrimOp::EventSendMove),
            ("event_sync", 1, CorePrimOp::EventSync),
            ("event_poll", 1, CorePrimOp::EventPoll),
            ("event_wait", 1, CorePrimOp::EventWait),
            ("event_wrap", 2, CorePrimOp::EventWrap),
            ("fiber_first_of", 1, CorePrimOp::FiberFirstOf),
            ("fiber_try", 1, CorePrimOp::FiberTry),
            ("fiber_run_async_with", 4, CorePrimOp::FiberRunAsyncWith),
            ("http_serve_config", 3, CorePrimOp::HttpServeConfig),
            ("http_shutdown", 1, CorePrimOp::HttpShutdown),
            ("http_shutdown_now", 1, CorePrimOp::HttpShutdownNow),
            ("http_parse_request", 2, CorePrimOp::HttpParseRequest),
            ("http_write_response", 2, CorePrimOp::HttpWriteResponse),
            ("http_register_connection", 2, CorePrimOp::HttpRegisterConnection),
            ("http_unregister_connection", 2, CorePrimOp::HttpUnregisterConnection),
            ("http_active_connection_count", 1, CorePrimOp::HttpActiveConnectionCount),
            ("http_is_shutting_down", 1, CorePrimOp::HttpIsShuttingDown),
            ("http_server_stopped", 1, CorePrimOp::HttpServerStopped),
            ("http_is_server_stopped", 1, CorePrimOp::HttpIsServerStopped),
            ("http_parse_url", 1, CorePrimOp::HttpParseUrl),
            ("http_write_request", 5, CorePrimOp::HttpWriteRequest),
            ("http_parse_response", 1, CorePrimOp::HttpParseResponse),
            ("json_parse", 1, CorePrimOp::JsonParse),
            ("json_stringify", 1, CorePrimOp::JsonStringify),
            ("http_write_chunked_head", 1, CorePrimOp::HttpWriteChunkedHead),
            ("http_write_chunk", 1, CorePrimOp::HttpWriteChunk),
            ("http_write_chunked_end", 0, CorePrimOp::HttpWriteChunkedEnd),
            ("task_await", 1, CorePrimOp::TaskAwait),
            ("task_blocking_join", 1, CorePrimOp::TaskBlockingJoin),
            ("task_cancel", 1, CorePrimOp::TaskCancel),
            ("task_spawn", 1, CorePrimOp::TaskSpawn),
            ("task_spawn_move", 1, CorePrimOp::TaskSpawnMove),
            ("task_spawn_scoped", 2, CorePrimOp::TaskSpawnScoped),
            ("task_spawn_scoped_move", 2, CorePrimOp::TaskSpawnScopedMove),
            ("tcp_accept", 1, CorePrimOp::TcpAccept),
            ("tcp_close", 1, CorePrimOp::TcpClose),
            ("tcp_connect", 2, CorePrimOp::TcpConnect),
            ("tcp_listen", 2, CorePrimOp::TcpListen),
            ("tcp_read", 2, CorePrimOp::TcpRead),
            ("tcp_write_all", 2, CorePrimOp::TcpWriteAll),
            ("time", 0, CorePrimOp::Time),
            ("to_string", 1, CorePrimOp::ToString),
            ("trim", 1, CorePrimOp::Trim),
            ("try_catch_prim", 1, CorePrimOp::Try),
            ("type_of", 1, CorePrimOp::TypeOf),
            ("unwrap", 1, CorePrimOp::Unwrap),
            ("upper", 1, CorePrimOp::Upper),
            ("write_file", 2, CorePrimOp::WriteFile),
        ];
        TABLE.iter().find(|(n, a, _)| *n == name && *a == arity).map(|(_, _, op)| *op)
    }

    /// True when `name` is a globally-available primop spelling — a builtin the
    /// surface language recognizes without an import (`cmp_eq`, `len`,
    /// `string_concat_builtin`, …). These never appear in a user's declarations
    /// yet are valid call targets, so frontend tools (the LSP's name-resolution
    /// pass) treat them as resolved. Probes every arity the table uses (max 5),
    /// so no separate arity argument is needed.
    pub fn is_builtin_helper_name(name: &str) -> bool {
        (0..=5).any(|arity| Self::from_name(name, arity).is_some())
    }

    /// Number of arguments this primop expects.
    pub fn arity(self) -> usize {
        use CorePrimOp::*;
        match self {
            ClockNow
            | ReadStdin
            | Time
            | FiberGetContext
            | FiberYieldNow
            | FiberNewScope
            | FiberCheckCancelled
            | FiberCurrentWorkerCount
            | EventNever
            | EnvArgs
            | EnvCwd
            | EnvHomeDir => 0,
            Abs
            | ArrayLen
            | BoxInt
            | UnboxInt
            | UnboxIntMove
            | BoxFloat
            | UnboxFloat
            | UnboxFloatMove
            | FNeg
            | DebugTrace
            | IsArray
            | IsBool
            | IsFloat
            | IsInt
            | IsList
            | IsMap
            | IsNone
            | IsSome
            | IsString
            | Len
            | Lower
            | Panic
            | ParseInt
            | Print
            | Println
            | ReadFile
            | TryReadFile
            | FsExists
            | FsIsDir
            | FsIsFile
            | FsCreateDirAll
            | FsRemoveFile
            | FsRemoveDirAll
            | FsListDir
            | FsMetadata
            | Sha256
            | Sha256File
            | EnvVar
            | ReadLines
            | StringLength
            | ToString
            | Trim
            | Try
            | AssertThrows
            | TypeOf
            | Upper
            | HamtKeys
            | HamtValues
            | HamtSize
            | Neg
            | Not
            | Unwrap
            | FSqrt
            | FSin
            | FCos
            | FExp
            | FLog
            | FFloor
            | FCeil
            | FRound
            | FTan
            | FAsin
            | FAcos
            | FAtan
            | FSinh
            | FCosh
            | FTanh
            | FTruncate
            | TaskSpawn
            | TaskSpawnMove
            | TaskBlockingJoin
            | TaskCancel
            | FiberSuspend
            | FiberFork
            | FiberFail
            | TaskAwait
            | FiberRunAsync
            | FiberSleep
            | TcpClose
            | TcpAccept
            | FiberCancelScope
            | FiberFirstOf
            | FiberTry
            | ChanMake
            | ChanRecv
            | ChanTryRecv
            | ChanClose
            | ChanLen
            | ChanCap
            | ChanIsClosed
            | EventAfter
            | EventAlways
            | EventChoose
            | EventRecv
            | EventSync
            | EventPoll
            | EventWait
            | HttpShutdown
            | HttpShutdownNow
            | HttpActiveConnectionCount
            | HttpIsShuttingDown
            | HttpServerStopped
            | HttpIsServerStopped
            | HttpParseUrl
            | HttpParseResponse
            | JsonParse
            | JsonStringify
            | HttpWriteChunkedHead
            | HttpWriteChunk => 1,
            HttpWriteChunkedEnd => 0,
            Add
            | Sub
            | Mul
            | Div
            | Mod
            | IAdd
            | ISub
            | IMul
            | IDiv
            | IMod
            | FAdd
            | FSub
            | FMul
            | FDiv
            | Eq
            | NEq
            | Lt
            | Le
            | Gt
            | Ge
            | ICmpEq
            | ICmpNe
            | ICmpLt
            | ICmpLe
            | ICmpGt
            | ICmpGe
            | FCmpEq
            | FCmpNe
            | FCmpLt
            | FCmpLe
            | FCmpGt
            | FCmpGe
            | CmpEq
            | CmpNe
            | And
            | Or
            | Concat
            | ArrayGet
            | ArrayPush
            | ArrayConcat
            | HamtGet
            | HamtContains
            | HamtDelete
            | HamtMerge
            | Index
            | Max
            | Min
            | Split
            | StringConcat
            | WriteFile
            | FsWriteFile
            | FsRename
            | SafeDiv
            | SafeMod
            | BitAnd
            | BitOr
            | BitXor
            | BitShl
            | BitShr
            | TcpConnect
            | TcpListen
            | TcpRead
            | TcpWriteAll
            | FiberBoth
            | FiberRace
            | FiberTimeout
            | FiberForkScoped
            | TaskSpawnScoped
            | TaskSpawnScopedMove
            | ChanSend
            | ChanSendMove
            | ChanTrySend
            | ChanTrySendMove
            | EventSend
            | EventSendMove
            | EventWrap
            | HttpWriteResponse
            | HttpRegisterConnection
            | HttpUnregisterConnection
            | HttpParseRequest
            | ProcRun => 2,
            ArrayGetOr | ArraySet | ArraySlice | HamtSet | Replace | StringSlice | Substring
            | HttpServeConfig => 3,
            FiberRunAsyncWith => 4,
            HttpWriteRequest => 5,
            // Variadic: MakeList, MakeArray, MakeTuple, MakeHash, Interpolate
            // are handled separately by the compiler, not via OpPrimOp.
            MakeList | MakeArray | MakeTuple | MakeHash | Interpolate => 0,
            // Effect handler ops (native-only, arity used for display only)
            EvvGet | IsYielding => 0,
            EvvSet | YieldExtend | FreshMarker => 1,
            YieldTo => 3,
            EvvInsert => 6,
            YieldPrompt => 4,
            PerformDirect => 5,
            InPlaceSetState => 1,
        }
    }

    /// Phase 1 inventory freeze classification.
    ///
    /// After Phase 7 removals, no primop is classified as
    /// `TransitionalStdlib` — the previously-transitional text helpers
    /// (`Split`, `Trim`, `Upper`, `Lower`, `Replace`, `Substring`) were
    /// reclassified to `CoreContract` because they depend on Unicode-aware
    /// C runtime behavior that can't be replicated efficiently in pure
    /// Flux. All surviving primops are part of the long-term internal
    /// contract.
    pub fn surface_kind(self) -> PrimSurfaceKind {
        PrimSurfaceKind::CoreContract
    }

    /// Legacy globally-recognized helper spellings that should move toward
    /// module-qualified `Flow.*` APIs. Returns the preferred replacement.
    pub fn legacy_surface_replacement(name: &str, arity: usize) -> Option<&'static str> {
        match (name, arity) {
            ("array_contains", 2) => Some("Flow.Array.contains"),
            ("array_concat", 2) => Some("Flow.Array.concat"),
            ("array_get", 2) => Some("Flow.Array.get"),
            ("array_len", 1) => Some("Flow.Array.length"),
            ("array_push", 2) => Some("Flow.Array.push"),
            ("array_reverse", 1) => Some("Flow.Array.reverse"),
            ("array_slice", 3) => Some("Flow.Array.slice"),
            ("array_set", 3) => Some("Flow.Array.update"),
            ("chars", 1) => Some("Flow.String.chars"),
            ("ends_with", 2) => Some("Flow.String.ends_with"),
            ("join", 2) => Some("Flow.String.join"),
            ("map_delete", 2) => Some("Flow.Map.delete"),
            ("map_get", 2) => Some("Flow.Map.get"),
            ("map_has", 2) => Some("Flow.Map.has"),
            ("map_keys", 1) => Some("Flow.Map.keys"),
            ("map_merge", 2) => Some("Flow.Map.merge"),
            ("map_set", 3) => Some("Flow.Map.set"),
            ("map_size", 1) => Some("Flow.Map.size"),
            ("map_values", 1) => Some("Flow.Map.values"),
            ("parse_ints", 1) => Some("Flow.IO.parse_ints"),
            ("split_ints", 2) => Some("Flow.IO.split_ints"),
            ("starts_with", 2) => Some("Flow.String.starts_with"),
            ("str_contains", 2) => Some("Flow.String.str_contains"),
            ("string_len", 1) | ("string_length", 1) => Some("Flow.String.string_len"),
            ("to_array", 1) => Some("Flow.List.to_array"),
            ("to_list", 1) => Some("Flow.Array.to_list"),
            _ => None,
        }
    }

    /// Whether the primop keeps argument `index`: the collection
    /// constructors store their elements, and the move primops hand the
    /// value they send to the channel, task or event (`transfer_value`,
    /// `runtime/c/channel.c`). `panic` and `fiber_fail` hand theirs to the
    /// catch point, while a caught panic's unwinding releases what the
    /// frames it leaves held (KI-126). The caller gives that argument away.
    pub fn takes_arg(self, index: usize) -> bool {
        match self {
            Self::MakeTuple | Self::MakeList | Self::MakeArray | Self::MakeHash => true,
            Self::Panic | Self::FiberFail => index == 0,
            Self::TaskSpawnMove => index == 0,
            // The box it reads goes with it, released by the unboxing.
            Self::UnboxIntMove | Self::UnboxFloatMove => index == 0,
            // The handler's state takes the new value.
            Self::InPlaceSetState => index == 0,
            // @KI-261: the runtime writes into an array it holds the only
            // reference to, which one lent to it never is, and stores the
            // value. `concat` copies its right side's elements.
            Self::ArraySet => index == 0 || index == 2,
            Self::ArrayPush => true,
            Self::ArrayConcat => index == 0,
            Self::TaskSpawnScopedMove
            | Self::ChanSendMove
            | Self::ChanTrySendMove
            | Self::EventSendMove => index == 1,
            _ => false,
        }
    }

    /// Whether the primop surely returns to its caller without yielding:
    /// arithmetic, float math, comparisons, bit operations, the Int and
    /// Float boxes and `Panic`.
    /// A raw Int worker (proposal 0209) may call only these, since natively
    /// a yield comes back as a sentinel in the uniform result word. The list
    /// is short on purpose: a primop left off it only costs a worker.
    // @KI-256: part b, which functions get a raw Int worker.
    pub fn cannot_suspend(self) -> bool {
        matches!(
            self,
            Self::Add
                | Self::Sub
                | Self::Mul
                | Self::Div
                | Self::Mod
                | Self::IAdd
                | Self::ISub
                | Self::IMul
                | Self::IDiv
                | Self::IMod
                | Self::FAdd
                | Self::FSub
                | Self::FMul
                | Self::FDiv
                | Self::Abs
                | Self::Min
                | Self::Max
                | Self::Neg
                | Self::Not
                | Self::And
                | Self::Or
                | Self::Eq
                | Self::NEq
                | Self::Lt
                | Self::Le
                | Self::Gt
                | Self::Ge
                | Self::ICmpEq
                | Self::ICmpNe
                | Self::ICmpLt
                | Self::ICmpLe
                | Self::ICmpGt
                | Self::ICmpGe
                | Self::FCmpEq
                | Self::FCmpNe
                | Self::FCmpLt
                | Self::FCmpLe
                | Self::FCmpGt
                | Self::FCmpGe
                | Self::CmpEq
                | Self::CmpNe
                | Self::SafeDiv
                | Self::SafeMod
                | Self::BitAnd
                | Self::BitOr
                | Self::BitXor
                | Self::BitShl
                | Self::BitShr
                | Self::BoxInt
                | Self::UnboxInt
                | Self::UnboxIntMove
                | Self::FNeg
                | Self::FSqrt
                | Self::FSin
                | Self::FCos
                | Self::FExp
                | Self::FLog
                | Self::FFloor
                | Self::FCeil
                | Self::FRound
                | Self::FTan
                | Self::FAsin
                | Self::FAcos
                | Self::FAtan
                | Self::FSinh
                | Self::FCosh
                | Self::FTanh
                | Self::FTruncate
                | Self::BoxFloat
                | Self::UnboxFloat
                | Self::UnboxFloatMove
                | Self::Panic
        )
    }

    /// Look up borrow modes for a named function that may be a primop.
    /// Returns whether each argument is borrowed if the name resolves at any
    /// arity. Used by Aether borrow inference.
    pub fn resolve_borrow_info(name: &str) -> Option<Vec<bool>> {
        // Try arities 0..=3 (covers all primops).
        for arity in 0..=3 {
            if let Some(op) = Self::from_name(name, arity) {
                return Some((0..arity).map(|index| !op.takes_arg(index)).collect());
            }
        }
        None
    }
}

fn camel_to_snake(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if idx != 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

// ── Case alternatives ─────────────────────────────────────────────────────────

/// A single `case` alternative: pattern + optional guard + body.
#[derive(Debug, Clone)]
pub struct CoreAlt {
    pub pat: CorePat,
    /// Optional guard expression (boolean). Guards can be eliminated
    /// by a desugaring pass that nests `Case` expressions.
    pub guard: Option<CoreExpr>,
    pub rhs: CoreExpr,
    pub span: Span,
}

/// Patterns that appear in `Case` alternatives.
///
/// Complex surface patterns (nested, guards, wildcards mixed with
/// constructors) are kept here and can be further simplified by a
/// pattern-compilation pass into a decision tree.
#[derive(Debug, Clone)]
pub enum CorePat {
    Wildcard,
    Lit(CoreLit),
    Var(CoreBinder),
    Con { tag: CoreTag, fields: Vec<CorePat> },
    Tuple(Vec<CorePat>),
    EmptyList,
}

// ── Effect handlers ───────────────────────────────────────────────────────────

/// One arm of a `Handle` expression — handles a single effect operation.
#[derive(Debug, Clone)]
pub struct CoreHandler {
    pub operation: Identifier,
    pub params: Vec<CoreBinder>,
    pub param_types: Vec<Option<CoreType>>,
    pub state: Option<CoreBinder>,
    pub state_ty: Option<CoreType>,
    pub resume: CoreBinder,
    pub resume_ty: Option<CoreType>,
    pub body: CoreExpr,
    pub span: Span,
}

// ── Core expression ───────────────────────────────────────────────────────────

/// The Core IR expression — the central type of this module.
///
/// ~12 variants replace the surface AST's many expression forms by eliminating
/// all syntactic sugar into these primitives.
#[derive(Debug, Clone)]
pub enum CoreExpr {
    Var {
        var: CoreVarRef,
        span: Span,
    },
    Lit(CoreLit, Span),
    Lam {
        params: Vec<CoreBinder>,
        param_types: Vec<Option<CoreType>>,
        result_ty: Option<CoreType>,
        body: Box<CoreExpr>,
        span: Span,
    },
    App {
        func: Box<CoreExpr>,
        args: Vec<CoreExpr>,
        span: Span,
    },
    Let {
        var: CoreBinder,
        rhs: Box<CoreExpr>,
        body: Box<CoreExpr>,
        span: Span,
    },
    LetRec {
        var: CoreBinder,
        rhs: Box<CoreExpr>,
        body: Box<CoreExpr>,
        span: Span,
    },
    /// Multi-binding recursive let for mutually recursive functions.
    /// All binders are in scope for all RHS expressions, enabling mutual
    /// recursion. Analogous to GHC's `Rec` / Koka's `DefRec`.
    LetRecGroup {
        bindings: Vec<(CoreBinder, Box<CoreExpr>)>,
        body: Box<CoreExpr>,
        span: Span,
    },
    Case {
        scrutinee: Box<CoreExpr>,
        alts: Vec<CoreAlt>,
        join_ty: Option<CoreType>,
        span: Span,
    },
    Con {
        tag: CoreTag,
        fields: Vec<CoreExpr>,
        span: Span,
    },
    PrimOp {
        op: CorePrimOp,
        args: Vec<CoreExpr>,
        span: Span,
    },
    /// Module/struct member access, resolved at compile time.
    /// Moved out of `CorePrimOp` because it carries data (`Identifier`)
    /// which prevents `#[repr(u8)]` on the primop enum.
    MemberAccess {
        object: Box<CoreExpr>,
        member: Identifier,
        span: Span,
    },
    /// Tuple field access by index.
    /// Moved out of `CorePrimOp` because it carries data (`usize`)
    /// which prevents `#[repr(u8)]` on the primop enum.
    TupleField {
        object: Box<CoreExpr>,
        index: usize,
        span: Span,
    },
    Return {
        value: Box<CoreExpr>,
        span: Span,
    },
    Perform {
        effect: Identifier,
        operation: Identifier,
        args: Vec<CoreExpr>,
        span: Span,
    },
    Handle {
        body: Box<CoreExpr>,
        effect: Identifier,
        parameter: Option<Box<CoreExpr>>,
        handlers: Vec<CoreHandler>,
        span: Span,
    },
}

// ── Top-level definitions ─────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct CoreDef {
    pub name: Identifier,
    pub binder: CoreBinder,
    pub expr: CoreExpr,
    /// True for compiler-generated type-class dictionary definitions.
    pub is_dict_def: bool,
    /// Compiler-owned borrow metadata inferred/registered for this definition.
    pub borrow_signature: Option<crate::aether::borrow_infer::BorrowSignature>,
    /// HM-inferred result type for this definition, if available.
    pub result_ty: Option<CoreType>,
    /// HM-inferred types of the `let` binders inside this definition's body.
    ///
    /// Core has no type annotation node and `CoreBinder` carries only a
    /// representation, so a `let`'s type would otherwise be lost at lowering.
    /// Dictionary elaboration needs it: the type a binding is required to have
    /// is what says which of two dictionaries for one class a call on its
    /// right-hand side means (Proposal 0179 Stage 4).
    pub binder_types: std::collections::HashMap<CoreBinderId, CoreType>,
    pub is_anonymous: bool,
    pub is_recursive: bool,
    /// FBIP annotation from source: `@fip` or `@fbip` (Perceus Section 2.6).
    pub fip: Option<crate::syntax::statement::FipAnnotation>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum CoreTopLevelItem {
    Let {
        is_public: bool,
        name: Identifier,
        span: Span,
    },
    Function {
        is_public: bool,
        name: Identifier,
        type_params: Vec<Identifier>,
        parameters: Vec<Identifier>,
        parameter_types: Vec<Option<TypeExpr>>,
        return_type: Option<TypeExpr>,
        effects: Vec<EffectExpr>,
        span: Span,
    },
    Module {
        name: Identifier,
        body: Vec<CoreTopLevelItem>,
        span: Span,
    },
    Import {
        name: Identifier,
        alias: Option<Identifier>,
        except: Vec<Identifier>,
        exposing: crate::syntax::statement::ImportExposing,
        span: Span,
    },
    Data {
        name: Identifier,
        type_params: Vec<Identifier>,
        variants: Vec<DataVariant>,
        span: Span,
    },
    EffectDecl {
        name: Identifier,
        ops: Vec<EffectOp>,
        span: Span,
    },
    Class {
        name: Identifier,
        type_params: Vec<Identifier>,
        superclasses: Vec<crate::syntax::type_class::ClassConstraint>,
        methods: Vec<crate::syntax::type_class::ClassMethod>,
        span: Span,
    },
    Instance {
        class_name: Identifier,
        type_args: Vec<TypeExpr>,
        context: Vec<crate::syntax::type_class::ClassConstraint>,
        methods: Vec<crate::syntax::type_class::InstanceMethod>,
        span: Span,
    },
}

/// A lambda the simplifier inlined where it was applied, in a debug build
/// (proposal 0188 S9c): its code keeps the lambda's places, and native debug
/// information describes it as inlined at the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineSite {
    /// The lambda's span.
    pub lambda: Span,
    /// The span of the call it replaced.
    pub call: Span,
}

#[derive(Debug, Clone)]
pub struct CoreProgram {
    pub defs: Vec<CoreDef>,
    pub top_level_items: Vec<CoreTopLevelItem>,
}

// ── CoreExpr helpers ──────────────────────────────────────────────────────────

impl CoreExpr {
    pub fn bound_var(binder: &CoreBinder, span: Span) -> CoreExpr {
        CoreExpr::Var { var: CoreVarRef::resolved(binder), span }
    }

    pub fn external_var(name: Identifier, span: Span) -> CoreExpr {
        CoreExpr::Var { var: CoreVarRef::unresolved(name), span }
    }

    /// The expression yielding the dictionary `dict_ref` names.
    ///
    /// A plain instance is its `__dict_*` global. A contextual one is that
    /// global applied to the dictionaries its context needs, each built the
    /// same way — `__dict_Eq_List(__dict_Eq_Int)`.
    ///
    /// Shared so that AST-to-Core lowering and dictionary elaboration cannot
    /// disagree about the shape of an evidence expression.
    pub fn dictionary_ref(
        dict_ref: &crate::types::class_env::ResolvedDictionaryRef,
        span: Span,
    ) -> CoreExpr {
        if dict_ref.context_args.is_empty() {
            return CoreExpr::external_var(dict_ref.dict_name, span);
        }
        CoreExpr::App {
            func: Box::new(CoreExpr::external_var(dict_ref.dict_name, span)),
            args: dict_ref
                .context_args
                .iter()
                .map(|arg| CoreExpr::dictionary_ref(arg, span))
                .collect(),
            span,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            CoreExpr::Var { span, .. } | CoreExpr::Lit(_, span) => *span,
            CoreExpr::Lam { span, .. }
            | CoreExpr::App { span, .. }
            | CoreExpr::Let { span, .. }
            | CoreExpr::LetRec { span, .. }
            | CoreExpr::LetRecGroup { span, .. }
            | CoreExpr::Case { span, .. }
            | CoreExpr::Con { span, .. }
            | CoreExpr::PrimOp { span, .. }
            | CoreExpr::Return { span, .. }
            | CoreExpr::Perform { span, .. }
            | CoreExpr::Handle { span, .. }
            | CoreExpr::MemberAccess { span, .. }
            | CoreExpr::TupleField { span, .. } => *span,
        }
    }

    pub fn apply(func: CoreExpr, args: Vec<CoreExpr>, span: Span) -> CoreExpr {
        if args.is_empty() { func } else { CoreExpr::App { func: Box::new(func), args, span } }
    }

    pub fn lambda(params: Vec<CoreBinder>, body: CoreExpr, span: Span) -> CoreExpr {
        Self::lambda_typed(params, Vec::new(), None, body, span)
    }

    pub fn lambda_typed(
        params: Vec<CoreBinder>,
        param_types: Vec<Option<CoreType>>,
        result_ty: Option<CoreType>,
        body: CoreExpr,
        span: Span,
    ) -> CoreExpr {
        if params.is_empty() {
            body
        } else {
            CoreExpr::Lam { params, param_types, result_ty, body: Box::new(body), span }
        }
    }

    pub fn let_seq(bindings: Vec<(CoreBinder, CoreExpr)>, body: CoreExpr, span: Span) -> CoreExpr {
        bindings.into_iter().rev().fold(body, |b, (var, rhs)| CoreExpr::Let {
            var,
            rhs: Box::new(rhs),
            body: Box::new(b),
            span,
        })
    }
}

impl CoreDef {
    pub fn new(binder: CoreBinder, expr: CoreExpr, is_recursive: bool, span: Span) -> Self {
        Self::new_with_flags(binder, expr, false, is_recursive, span)
    }

    pub fn new_anonymous(
        binder: CoreBinder,
        expr: CoreExpr,
        is_recursive: bool,
        span: Span,
    ) -> Self {
        Self::new_with_flags(binder, expr, true, is_recursive, span)
    }

    pub fn new_with_flags(
        binder: CoreBinder,
        expr: CoreExpr,
        is_anonymous: bool,
        is_recursive: bool,
        span: Span,
    ) -> Self {
        Self {
            name: binder.name,
            binder,
            expr,
            is_dict_def: false,
            borrow_signature: None,
            result_ty: None,
            binder_types: std::collections::HashMap::new(),
            is_anonymous,
            is_recursive,
            fip: None,
            span,
        }
    }

    pub fn is_anonymous(&self) -> bool {
        self.is_anonymous
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::syntax::{lexer::Lexer, parser::Parser};
    use crate::types::{infer_type::InferType, type_constructor::TypeConstructor};

    /// `rep_of` is the one map from a type to its representation: scalars
    /// are their own reps, every heap type is boxed, and a type that doesn't
    /// fix one (a variable, a scheme, a residue) is the uniform word.
    #[test]
    fn rep_of_maps_each_type_to_its_representation() {
        use super::{CoreAbstractType, CoreType as T, FluxRep as R, rep_of};
        let adt = crate::syntax::interner::Interner::new().intern("Tree");
        let int = || Box::new(T::Int);
        let cases = [
            (T::Int, R::IntRep),
            (T::Float, R::FloatRep),
            (T::Bool, R::BoolRep),
            (T::Unit, R::UnitRep),
            (T::Never, R::UnitRep),
            (T::String, R::BoxedRep),
            (T::List(int()), R::BoxedRep),
            (T::Array(int()), R::BoxedRep),
            (T::Tuple(vec![T::Int, T::Bool]), R::BoxedRep),
            (T::Function(vec![T::Int], int()), R::BoxedRep),
            (T::Option(int()), R::BoxedRep),
            (T::Either(int(), int()), R::BoxedRep),
            (T::Map(int(), int()), R::BoxedRep),
            (T::Adt(adt, vec![T::Int]), R::BoxedRep),
            (T::Var(0), R::TaggedRep),
            (T::Forall(vec![0], Box::new(T::Var(0))), R::TaggedRep),
            (T::Abstract(CoreAbstractType::HigherKindedApp), R::TaggedRep),
        ];
        for (ty, rep) in cases {
            assert_eq!(rep_of(&ty), rep, "{ty:?}");
        }
    }

    /// The boxing primops come only from the native boxing pass: each takes
    /// one Int, survives a round trip through its id, and has no source name.
    #[test]
    fn the_int_boxing_primops_are_compiler_only() {
        use super::CorePrimOp;
        for op in [CorePrimOp::BoxInt, CorePrimOp::UnboxInt, CorePrimOp::UnboxIntMove] {
            assert_eq!(CorePrimOp::from_id(op.id()), Some(op));
            assert_eq!(op.arity(), 1, "{op:?}");
        }
        for name in ["box_int", "unbox_int", "unbox_int_move", "BoxInt", "UnboxInt"] {
            assert_eq!(CorePrimOp::from_name(name, 1), None, "{name}");
        }
        assert!(CorePrimOp::UnboxIntMove.takes_arg(0));
        assert!(!CorePrimOp::UnboxInt.takes_arg(0));
    }

    /// The same for the Float boxes and `FNeg` (proposal 0210), which none
    /// of them may stop a worker.
    #[test]
    fn the_float_boxing_primops_are_compiler_only() {
        use super::CorePrimOp;
        for op in [
            CorePrimOp::BoxFloat,
            CorePrimOp::UnboxFloat,
            CorePrimOp::UnboxFloatMove,
            CorePrimOp::FNeg,
        ] {
            assert_eq!(CorePrimOp::from_id(op.id()), Some(op));
            assert_eq!(op.arity(), 1, "{op:?}");
            assert!(op.cannot_suspend(), "{op:?}");
        }
        for name in ["box_float", "unbox_float", "unbox_float_move", "fneg", "BoxFloat"] {
            assert_eq!(CorePrimOp::from_name(name, 1), None, "{name}");
        }
        assert!(CorePrimOp::UnboxFloatMove.takes_arg(0));
        assert!(!CorePrimOp::UnboxFloat.takes_arg(0));
        assert!(CorePrimOp::FSqrt.cannot_suspend());
    }

    /// Only the trailing run of fields declared `Float` is raw (proposal 0210
    /// S2): not a parameter, not an alias, not a Float before a boxed field.
    #[test]
    fn a_constructor_s_raw_floats_are_its_trailing_declared_floats() {
        let lexer = Lexer::new(
            r#"
alias Real = Float
data Body { Body(Float, Float, Float) }
data Item { Named(String, Float), Mixed(Float, Int, Float), Lead(Float, Int) }
data Box<a> { Boxed(a), Tail(Int, a, Float) }
data Aliased { Aliased(Real) }
data Nested { Nested(Option<Float>, List<Float>) }
fn main() { 0 }
"#,
        );
        let mut parser = Parser::new(lexer);
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
        let core = super::lower_ast::lower_program_ast(&program, &HashMap::new());
        let interner = parser.take_interner();
        let table = super::raw_float_fields_of_items(&core.top_level_items, &interner);
        let raw = |name: &str| {
            table
                .iter()
                .find(|(ctor, _)| interner.resolve(**ctor) == name)
                .map(|(_, raw)| *raw)
                .unwrap_or_else(|| panic!("no entry for {name}"))
        };
        assert_eq!(raw("Body"), 3);
        assert_eq!(raw("Named"), 1);
        assert_eq!(raw("Mixed"), 1);
        assert_eq!(raw("Lead"), 0);
        assert_eq!(raw("Boxed"), 0);
        assert_eq!(raw("Tail"), 1);
        assert_eq!(raw("Aliased"), 0);
        assert_eq!(raw("Nested"), 0);
    }

    /// Two declarations of one constructor name that disagree store no raw
    /// field, whichever is seen first.
    #[test]
    fn constructors_that_share_a_name_and_disagree_store_no_raw_float() {
        let mut interner = crate::syntax::interner::Interner::new();
        let circle = interner.intern("Circle");
        let rect = interner.intern("Rect");
        for order in [[1, 0], [0, 1]] {
            let mut table = HashMap::new();
            for raw in order {
                super::record_raw_float_fields(&mut table, circle, raw);
            }
            super::record_raw_float_fields(&mut table, rect, 2);
            super::record_raw_float_fields(&mut table, rect, 2);
            super::record_raw_float_fields(&mut table, circle, 1);
            assert_eq!(table[&circle], 0, "{order:?}");
            assert_eq!(table[&rect], 2);
        }
    }

    #[test]
    fn core_facade_lowers_typed_program() {
        let lexer = Lexer::new(
            r#"
fn inc(x) { x + 1 }
fn main() { inc(41) }
"#,
        );
        let mut parser = Parser::new(lexer);
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);

        let core = super::lower_ast::lower_program_ast(&program, &HashMap::new());
        assert_eq!(core.defs.len(), 2);
        assert_eq!(parser.take_interner().resolve(core.defs[0].name), "inc");
    }

    #[test]
    fn core_facade_runs_core_passes_and_backend_lowering() {
        let lexer = Lexer::new("fn main() { 40 + 2 }");
        let mut parser = Parser::new(lexer);
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);

        let mut core = super::lower_ast::lower_program_ast(&program, &HashMap::new());
        super::passes::run_core_passes(&mut core).expect("core passes should succeed");
        let ir = super::to_ir::lower_core_to_ir(&core);

        assert!(!ir.functions.is_empty(), "expected backend IR functions");
    }

    #[test]
    fn try_from_infer_preserves_unresolved_vars() {
        assert_eq!(
            super::CoreType::try_from_infer(&InferType::Var(0)),
            Some(super::CoreType::Var(0))
        );
    }

    #[test]
    fn try_from_infer_preserves_concrete_map_shape() {
        let inferred = InferType::App(
            TypeConstructor::Map,
            vec![InferType::Con(TypeConstructor::String), InferType::Con(TypeConstructor::Int)],
        );
        assert_eq!(
            super::CoreType::try_from_infer(&inferred),
            Some(super::CoreType::Map(
                Box::new(super::CoreType::String),
                Box::new(super::CoreType::Int),
            ))
        );
    }

    #[test]
    fn try_from_infer_preserves_parameterized_adt_shape() {
        let inferred = InferType::App(
            TypeConstructor::Adt(crate::syntax::symbol::Symbol::new(7)),
            vec![InferType::Con(TypeConstructor::Int), InferType::Var(3)],
        );
        assert_eq!(
            super::CoreType::try_from_infer(&inferred),
            Some(super::CoreType::Adt(
                crate::syntax::symbol::Symbol::new(7),
                vec![super::CoreType::Int, super::CoreType::Var(3)]
            ))
        );
    }

    #[test]
    fn try_from_infer_wraps_polymorphic_function_in_forall() {
        let inferred = InferType::Fun(
            vec![InferType::Var(1)],
            Box::new(InferType::Var(1)),
            crate::types::infer_effect_row::InferEffectRow::closed_empty(),
        );
        assert_eq!(
            super::CoreType::try_from_infer(&inferred),
            Some(super::CoreType::Forall(
                vec![1],
                Box::new(super::CoreType::Function(
                    vec![super::CoreType::Var(1)],
                    Box::new(super::CoreType::Var(1))
                ))
            ))
        );
    }

    #[test]
    fn primop_surface_kind_keeps_len_and_parse_int_in_core_contract() {
        assert_eq!(super::CorePrimOp::Len.surface_kind(), super::PrimSurfaceKind::CoreContract);
        assert_eq!(
            super::CorePrimOp::ParseInt.surface_kind(),
            super::PrimSurfaceKind::CoreContract
        );
        assert_eq!(
            super::CorePrimOp::ArrayLen.surface_kind(),
            super::PrimSurfaceKind::CoreContract
        );
    }

    /// Spot-check that `from_id` inverts `id` for a representative sample of
    /// variants across the whole range. Each entry pairs a variant with its
    /// expected numeric discriminant; if either side drifts, this fires and
    /// prevents a regression like the one that made `from_id(14)` return
    /// `Eq` instead of `Abs`.
    #[test]
    fn primop_from_id_roundtrips_representative_variants() {
        use super::CorePrimOp::*;
        let cases = [
            (Add, 0u8),
            (Abs, 14),
            (Not, 18),
            (Eq, 21),
            (CmpEq, 39),
            (MakeArray, 44),
            (Index, 47),
            (Print, 48),
            (StringLength, 54),
            (Trim, 60),
            (ArrayLen, 69),
            (HamtGet, 75),
            (TypeOf, 83),
            (ParseInt, 98),
            (Len, 103),
            (EvvGet, 121),
            (SafeDiv, 131),
            (FSqrt, 133),
            (BitAnd, 141),
            (FTan, 146),
            (FTruncate, 153),
        ];
        for (variant, id) in cases {
            assert_eq!(variant.id(), id, "variant {variant:?} should have discriminant {id}");
            assert_eq!(
                super::CorePrimOp::from_id(id),
                Some(variant),
                "from_id({id}) should return {variant:?}"
            );
        }
    }

    #[test]
    fn legacy_surface_replacements_point_to_flow_modules() {
        assert_eq!(
            super::CorePrimOp::legacy_surface_replacement("array_len", 1),
            Some("Flow.Array.length")
        );
        assert_eq!(
            super::CorePrimOp::legacy_surface_replacement("map_get", 2),
            Some("Flow.Map.get")
        );
        assert_eq!(
            super::CorePrimOp::legacy_surface_replacement("string_len", 1),
            Some("Flow.String.string_len")
        );
        assert_eq!(super::CorePrimOp::legacy_surface_replacement("len", 1), None);
    }
}
