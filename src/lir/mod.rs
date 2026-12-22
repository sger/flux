//! Low-Level IR (LIR) — native backend IR for Flux (Proposal 0132).
//!
//! LIR is a flat, pointer-tag-aware CFG with explicit memory operations.  It sits
//! between Core IR (functional, high-level) and LLVM IR (native binary).
//! The VM bytecode path uses CFG (`src/cfg/`) instead.
//!
//! ```text
//! Core IR (functional)
//!   │
//!   └── Core → LIR lowering (single pass)
//!         │
//!         └── LIR → LLVM IR emitter (native)
//! ```

pub mod cont_split;
#[cfg(feature = "llvm")]
pub mod emit_debug;
#[cfg(feature = "llvm")]
pub mod emit_llvm;
pub mod liveness;
pub mod lower;
pub mod run_async_outline;
pub mod verify;

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::core::CorePrimOp;
use crate::diagnostics::position::Span;

// ── Function identity ──────────────────────────────────────────────────────

/// Stable, unique identifier for a function in the LIR program.
///
/// For top-level functions, this is 1:1 with `CoreBinderId`.
/// For letrec/lambda-generated functions, synthetic IDs are assigned
/// starting above the max `CoreBinderId`.
///
/// Both the bytecode and LLVM backends resolve function references
/// through `LirFuncId`, following GHC's Unique-based Cmm labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LirFuncId(pub u32);

// ── Variables and constants ──────────────────────────────────────────────────

/// An SSA variable in LIR.  Each variable is assigned exactly once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LirVar(pub u32);

/// A block identifier in a function's CFG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

/// Literal constant values that can appear inline in LIR instructions.
#[derive(Debug, Clone, PartialEq)]
pub enum LirConst {
    /// A raw Int: the word holds the number itself, untagged.
    Int(i64),
    /// An Int literal outside the 63 bits a uniform word holds inline.
    /// @KI-039: emitted as the truncated tagged word `(n << 1) | 1` until
    /// native code boxes Ints that do not fit.
    BigInt(i64),
    /// IEEE 754 double (before boxing).
    Float(f64),
    /// A raw Float: the word holds the double's bits (proposal 0210).
    RawFloat(f64),
    /// Boolean value.
    Bool(bool),
    /// Interned string reference (index into string table).
    String(String),
    /// Option's `None` (0), also used as a filler word.
    None,
    /// The unit value `()` (12).
    ///
    /// @KI-307: not `None`, which unit used to share.
    Unit,
    /// The empty list sentinel (6).
    EmptyList,
    /// A pre-tagged i64 literal (already in runtime representation).
    Tagged(i64),
}

/// Integer comparison operators for `ICmp` instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Slt,
    Sle,
    Sgt,
    Sge,
}

/// A binary operation on raw Floats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LirFloatOp {
    Add,
    Sub,
    Mul,
    Div,
}

// ── Instructions ─────────────────────────────────────────────────────────────

/// A single LIR instruction.  All instructions operate on `LirVar` SSA values,
/// each an `i64` word. A word is uniform (pointer-tagged, the Flux runtime
/// representation) unless the function's `raw_words` makes it a raw Int or
/// a raw Float's bits.
#[derive(Debug, Clone)]
pub enum LirInstr {
    // ── Memory ──────────────────────────────────────────────────────
    /// Load a tagged word from `ptr + offset`.
    Load { dst: LirVar, ptr: LirVar, offset: i32 },
    /// Store a tagged word to `ptr + offset`.
    Store { ptr: LirVar, offset: i32, val: LirVar },
    /// Store a raw 32-bit integer to `ptr + offset`.
    StoreI32 { ptr: LirVar, offset: i32, value: i32 },
    /// Allocate `size` bytes of heap memory.  Returns a raw pointer, which
    /// the caller passes through `TagPtr` (a copy) before storing.
    Alloc {
        dst: LirVar,
        size: u32,
        /// Number of pointer-sized fields the GC/RC system should scan.
        scan_fields: u8,
        /// Object type tag for the RC runtime header.
        obj_tag: u8,
    },

    // ── Tagging ─────────────────────────────────────────────────────
    // In a worker (the raw-i64 copy of an all-`IntRep` function, 0140
    // Phase 10) the integer and boolean forms are copies instead.
    /// Tag a raw i64 as an integer: `(raw << 1) | 1`.
    TagInt { dst: LirVar, raw: LirVar },
    /// Untag an integer to raw i64: an arithmetic shift right by 1.
    UntagInt { dst: LirVar, val: LirVar },
    /// Load the constructor tag (`i32` at offset 0) of an ADT value.
    GetTag { dst: LirVar, val: LirVar },
    /// Tag a raw heap pointer: a copy, since an aligned address is already
    /// a valid pointer word.
    TagPtr { dst: LirVar, ptr: LirVar },
    /// Untag a pointer word to a raw heap pointer: a copy.
    UntagPtr { dst: LirVar, val: LirVar },
    /// Tag a boolean (0 or 1): `false` is 2, `true` is 4.
    TagBool { dst: LirVar, raw: LirVar },
    /// Untag a boolean to 0 or 1.
    UntagBool { dst: LirVar, val: LirVar },
    /// A raw Int as a uniform word: inline when it fits 63 bits, otherwise
    /// a box. Unlike `TagInt`, which is only for words known to fit.
    /// @KI-039: emitted like `TagInt` until native code boxes big Ints.
    BoxInt { dst: LirVar, raw: LirVar },
    /// The raw Int a uniform word holds, inline or boxed. With `release`, the
    /// word is given away here and a box it names is let go.
    /// @KI-039: emitted like `UntagInt`, ignoring `release`, until native
    /// code boxes big Ints.
    UnboxInt { dst: LirVar, val: LirVar, release: bool },
    /// A raw Float, the double's bits, as a uniform word: a fresh box
    /// (proposal 0210).
    BoxFloat { dst: LirVar, raw: LirVar },
    /// The raw Float a boxed one holds. With `release`, the box is given
    /// away here and let go after the read.
    UnboxFloat { dst: LirVar, val: LirVar, release: bool },

    // ── Inline arithmetic (no C call overhead) ──────────────────────
    /// Integer addition on raw (untagged) i64 values.
    IAdd { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer subtraction on raw (untagged) i64 values.
    ISub { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer multiplication on raw (untagged) i64 values.
    IMul { dst: LirVar, a: LirVar, b: LirVar },
    /// Signed integer division on raw i64 values.
    IDiv { dst: LirVar, a: LirVar, b: LirVar, span: Span },
    /// Signed integer remainder on raw i64 values.
    IRem { dst: LirVar, a: LirVar, b: LirVar, span: Span },
    /// Integer bitwise and on raw i64 values.
    IAnd { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer bitwise or on raw i64 values.
    IOr { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer bitwise xor on raw i64 values.
    IXor { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer left shift on raw i64 values.
    IShl { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer arithmetic right shift on raw i64 values.
    IShr { dst: LirVar, a: LirVar, b: LirVar },
    /// Integer comparison on raw i64 values.  Result is 0 or 1.
    ICmp { dst: LirVar, op: CmpOp, a: LirVar, b: LirVar },

    // ── Raw Float arithmetic (proposal 0210) ────────────────────────
    // Each operand and result is a raw word holding a double's bits.
    /// `+ - * /` on raw Floats.
    FBin { dst: LirVar, op: LirFloatOp, a: LirVar, b: LirVar },
    /// The negation of a raw Float: its sign flipped, so `-0.0` stays apart.
    FNeg { dst: LirVar, a: LirVar },
    /// An ordered comparison of raw Floats (`Ne` is unordered, true for a
    /// NaN), as the VM's `f64` gives. Result is 0 or 1. The signed ops
    /// stand for `<`, `<=`, `>` and `>=`.
    FCmp { dst: LirVar, op: CmpOp, a: LirVar, b: LirVar },
    /// A one-argument math primop on a raw Float: `FSqrt` to `FTruncate`.
    FUnary { dst: LirVar, op: CorePrimOp, a: LirVar },

    // ── C runtime calls (CorePrimOp dispatch) ───────────────────────
    /// Call a C runtime function identified by `CorePrimOp`.
    /// Arguments and result are tagged i64 values.
    PrimCall { dst: Option<LirVar>, op: CorePrimOp, args: Vec<LirVar> },

    // ── Aether reference counting ───────────────────────────────────
    /// Increment the reference count of a tagged value.
    /// No-op for non-pointer values (Int, Bool, None and the other sentinels).
    Dup { val: LirVar },
    /// Decrement the reference count and free if zero.
    /// No-op for non-pointer values.
    Drop { val: LirVar },
    /// Free a unique cell's block without releasing its fields, which the
    /// arm that matched it took over (Aether's `FreeShell`).
    FreeShell { val: LirVar },
    /// Check if a value's refcount is exactly 1 (uniquely owned).
    /// Result is 0 or 1 (raw, not tagged).
    IsUnique { dst: LirVar, val: LirVar },
    /// Drop for reuse: decrement refcount.  If unique, return the raw
    /// pointer for in-place reuse.  If shared, return null.
    /// `size` is the allocation size in bytes (header + fields) needed for
    /// fresh allocation when the value is shared.
    DropReuse { dst: LirVar, val: LirVar, size: u32 },

    // ── Closures ─────────────────────────────────────────────────────
    /// Create a closure from a nested function and captured values.
    /// `func_id` is the stable unique identity of the target function,
    /// resolved via `LirProgram.func_index` by each backend.
    /// `captures` are outer-scope LirVars whose values are baked into the closure.
    MakeClosure { dst: LirVar, func_id: LirFuncId, captures: Vec<LirVar> },
    /// Create a closure from an externally linked top-level function symbol.
    /// Used by the native backend when an imported public function is referenced
    /// as a first-class value across module boundaries.
    MakeExternClosure { dst: LirVar, symbol: String, arity: usize },

    // ── Collection construction ────────────────────────────────────
    /// Build an array from elements on the stack.
    MakeArray { dst: LirVar, elements: Vec<LirVar> },
    /// Build a tuple from elements.
    MakeTuple { dst: LirVar, elements: Vec<LirVar> },
    /// Build a hash map from interleaved key-value pairs.
    MakeHash { dst: LirVar, pairs: Vec<LirVar> },
    /// Build a cons list from elements (syntactic `[a, b, c]`).
    MakeList { dst: LirVar, elements: Vec<LirVar> },
    /// String interpolation from parts.
    Interpolate { dst: LirVar, parts: Vec<LirVar> },

    // ── Field access ──────────────────────────────────────────────────
    /// Extract a field from a tuple by index.
    ///
    /// High-level instruction: the bytecode emitter maps this to `OpTupleIndex`,
    /// the LLVM emitter expands to UntagPtr + Load at the field offset.
    TupleGet { dst: LirVar, tuple: LirVar, index: usize },

    // ── Constructor creation ────────────────────────────────────────
    /// Build a constructor value from a tag and fields.
    ///
    /// This is a high-level instruction that the bytecode emitter maps to
    /// VM-specific opcodes (OpSome, OpCons, OpMakeAdt, etc.) and the LLVM
    /// emitter expands to Alloc/Store/TagPtr sequences.
    ///
    /// `ctor_tag`: the constructor's integer tag (Some=1, Left=2, Right=3, Cons=4, user=5+)
    /// `ctor_name`: the constructor's string name (for OpMakeAdt which needs it in the constant pool)
    /// `fields`: the field values (already lowered to LirVars)
    MakeCtor {
        dst: LirVar,
        ctor_tag: i32,
        ctor_name: Option<String>,
        fields: Vec<LirVar>,
        /// How many of the last fields are raw Float words, which the cell
        /// stores as their bits and its header does not scan (proposal 0210
        /// S2).
        raw: u8,
    },

    // ── Variables ───────────────────────────────────────────────────
    /// Copy a value (no ref-count change — use Dup for ownership).
    Copy { dst: LirVar, src: LirVar },
    /// Load an immediate constant.
    Const { dst: LirVar, value: LirConst },

    // ── Globals ────────────────────────────────────────────────────────
    /// Load a value from the VM's global variable table.
    /// Used for imported/prelude functions that were compiled by the
    /// regular CFG pipeline and stored as globals.
    GetGlobal { dst: LirVar, global_idx: usize },
}

// ── Block terminators ────────────────────────────────────────────────────────

/// What a frame holds across a call Aether planned. If the call suspends,
/// the frame becomes a continuation that takes these over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldAcross {
    /// One entry per reference the frame holds after the call and releases
    /// later.
    pub owned: Vec<LirVar>,
    /// Source variables the frame only reads after the call.
    pub lent: Vec<LirVar>,
    /// References a scope around the call releases when it ends, such as a
    /// `handle`'s evidence. Only an unwinding call releases them here: on a
    /// yield the continuation copies the scope's end along with the rest.
    pub scoped: Vec<LirVar>,
}

/// The continuation a call that suspends leaves behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YieldCont {
    pub func: LirFuncId,
    /// What is live after the call, stored in the continuation closure,
    /// which takes a reference of its own to each.
    pub captures: Vec<LirVar>,
    /// The frame's own references among `captures`, once per reference.
    /// The yield releases them once the closure holds its own, and each
    /// resume copies them again, because the rest of the frame releases
    /// them. A borrowed capture is only read, from the closure.
    pub moved: Vec<LirVar>,
    /// The raw words among `captures`, with their kinds. The yield stores
    /// each as a box, and the continuation unboxes it at its entry, since a
    /// closure holds uniform words. The closure owns the box, so nothing
    /// counts the word.
    pub boxed: Vec<(LirVar, crate::core::RawKind)>,
}

/// The terminator of a basic block — exactly one per block.
#[derive(Debug, Clone)]
pub enum LirTerminator {
    /// Return a value from the current function.
    Return(LirVar),
    /// Unconditional jump to a block.
    Jump(BlockId),
    /// Conditional branch on a boolean (0 or 1).
    Branch { cond: LirVar, then_block: BlockId, else_block: BlockId },
    /// Multi-way switch on an integer tag.
    Switch { scrutinee: LirVar, cases: Vec<(i64, BlockId)>, default: BlockId },
    /// Tail call (reuses the current stack frame).
    TailCall { func: LirVar, args: Vec<LirVar>, kind: CallKind },
    /// Non-tail function call with a continuation block.
    /// The result is bound to `dst` in `cont`.
    Call {
        dst: LirVar,
        func: LirVar,
        args: Vec<LirVar>,
        cont: BlockId,
        kind: CallKind,
        /// When true, suppress the native backend's post-call yield check for
        /// this call site even when `FLUX_YIELD_CHECKS=1`.
        ///
        /// Proposal 0162 Phase 3 slice 4-prereq: the handle body's final call
        /// must let the yield sentinel flow into `flux_yield_prompt` instead
        /// of returning early from the enclosing function.
        suppress_yield_check: bool,
        /// Optional yield continuation function (Proposal 0134).
        /// When present, the LLVM emitter inserts a yield check after the call:
        /// if `flux_is_yielding()`, build a closure from this function + captured
        /// live vars, call `flux_yield_extend`, and return YIELD_SENTINEL.
        yield_cont: Option<YieldCont>,
        /// What the frame holds across the call, when Aether planned it.
        /// `None` for a call lowering made on its own.
        held: Option<Box<HeldAcross>>,
    },
    /// Constructor pattern match on a scrutinee value.
    ///
    /// High-level terminator that the bytecode emitter maps to VM-specific
    /// opcodes (OpIsCons, OpIsEmptyList, OpIsAdtJump, etc.) and the LLVM
    /// emitter expands to GetTag + Switch + Load sequences.
    ///
    /// Each arm has a constructor tag, field binders, and a target block.
    /// Field binders are LirVars that receive the extracted constructor fields
    /// at the start of the target block.
    MatchCtor { scrutinee: LirVar, arms: Vec<CtorArm>, default: BlockId },
    /// Marks unreachable code (after panic, exhaustive match, etc.).
    Unreachable,
}

/// A single arm of a `MatchCtor` terminator.
#[derive(Debug, Clone)]
pub struct CtorArm {
    /// The constructor tag to match against.
    pub tag: CtorTag,
    /// LirVars that receive the extracted fields in the target block.
    pub field_binders: Vec<LirVar>,
    /// Target block if this constructor matches.
    pub target: BlockId,
}

/// Constructor tags for pattern matching.
#[derive(Debug, Clone)]
pub enum CtorTag {
    /// None value (the sentinel word 0).
    None,
    /// Empty list `[]` (the sentinel word 6).
    EmptyList,
    /// `Some(val)` — built-in, ctor_tag = 1.
    Some,
    /// `Left(val)` — built-in, ctor_tag = 2.
    Left,
    /// `Right(val)` — built-in, ctor_tag = 3.
    Right,
    /// `[h | t]` cons cell — built-in, ctor_tag = 4.
    Cons,
    /// User-defined ADT constructor with string name.
    Named(String),
    /// Tuple.
    Tuple,
}

// ── Call kind ───────────────────────────────────────────────────────────────

/// Distinguishes known direct calls from unknown closure dispatch.
/// Following GHC's Cmm approach: known calls use direct `call @func(i64, ...)`
/// while unknown/higher-order calls go through `flux_call_closure`.
#[derive(Debug, Clone)]
pub enum CallKind {
    /// Known top-level function — emit direct call with individual i64 params.
    Direct { func_id: LirFuncId },
    /// Known nested function with captures — emit a direct call to the
    /// capture-worker entry using the provided capture values followed by args.
    DirectClosure { func_id: LirFuncId, captures: Vec<LirVar> },
    /// Known imported top-level function — emit direct call to an external symbol.
    DirectExtern { symbol: String },
    /// Unknown closure or higher-order value — dispatch via `flux_call_closure`.
    Indirect {
        /// True when type/effect context proves the closure call can suspend.
        async_capable: bool,
    },
    /// Proposal 0162 Phase 3 slice 5-tr-fix: a `YieldTo` PrimCall has already
    /// been emitted inline in this block; the terminator exists purely to
    /// give `cont_split` + the yield-check machinery a Call-shaped hook so
    /// the post-perform continuation can be synthesized and the sentinel
    /// propagated. The LLVM emitter skips call-emission for this kind and
    /// goes straight to the yield check.
    YieldTo,
    /// @KI-238: a `YieldPrompt` PrimCall has already been emitted inline in
    /// this block, and `func` is its result. A prompt passes a yield for an
    /// outer handler on, wrapped so that resuming it enters the prompt again,
    /// and gives back the sentinel: the rest of the function is a
    /// continuation like a call's. Only a function that may yield has one,
    /// since its prompts see a yield only from its own handle bodies.
    Prompt,
}

// ── Program structure ────────────────────────────────────────────────────────

/// A basic block: a sequence of instructions followed by a terminator.
#[derive(Debug, Clone)]
pub struct LirBlock {
    pub id: BlockId,
    /// Block parameters (like phi-node arguments in SSA).
    pub params: Vec<LirVar>,
    pub instrs: Vec<LirInstr>,
    pub terminator: LirTerminator,
    /// Where each instruction came from in the source, by index; an
    /// instruction past the end of the list has no location. Native debug
    /// builds turn these into line tables (proposal 0188 S5).
    pub locs: Vec<LirLoc>,
    /// Where the terminator came from.
    pub term_loc: LirLoc,
}

impl LirBlock {
    /// The source location of instruction `index`.
    pub fn loc(&self, index: usize) -> LirLoc {
        self.locs.get(index).copied().unwrap_or_default()
    }
}

/// A source position: line and column from 1. Line 0 is code the compiler
/// made (reference counting, glue), which a debugger steps over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LirLoc {
    pub line: u32,
    pub col: u32,
    /// Inside a lambda the simplifier inlined (proposal 0188 S9c): 1 + its
    /// index in the function's `LirFnDebug::inline_sites`; 0 otherwise.
    pub inlined: u32,
}

impl LirLoc {
    pub const NONE: LirLoc = LirLoc { line: 0, col: 0, inlined: 0 };

    /// From a source span; a span the compiler made up has no location.
    pub fn from_span(span: crate::diagnostics::position::Span) -> Self {
        if span.start.line == 0 {
            return Self::NONE;
        }
        LirLoc { line: span.start.line as u32, col: span.start.column as u32 + 1, inlined: 0 }
    }

    pub fn is_none(self) -> bool {
        self.line == 0
    }
}

/// What a debugger calls a function (proposal 0188 S5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LirFnDebug {
    pub kind: LirFnKind,
    /// Where the function is defined.
    pub loc: LirLoc,
    /// Made by the compiler: a debugger does not stop in it.
    pub artificial: bool,
    /// The source variables bound in the function, and the LIR variable
    /// holding each (proposal 0188 S6).
    pub vars: Vec<LirVarBinder>,
    /// The lambdas inlined into the function, which its locations' `inlined`
    /// numbers name (proposal 0188 S9c).
    pub inline_sites: Vec<LirInlineSite>,
}

/// A lambda inlined where it was applied: where the lambda is, and the call
/// it replaced, itself perhaps inside another inlined lambda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LirInlineSite {
    pub lambda: LirLoc,
    pub call: LirLoc,
}

/// A source variable and the LIR variable that holds its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LirVarBinder {
    pub var: LirVar,
    pub name: String,
    pub kind: LirVarKind,
    /// Where it is bound: the `let`, the lambda, or the case arm.
    pub loc: LirLoc,
    /// How its value is represented, when lowering knew.
    pub rep: crate::core::FluxRep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LirVarKind {
    Param,
    Let,
    Pattern,
    Captured,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LirFnKind {
    /// A function with a source name.
    Named(String),
    /// A lambda, named after where it is: `<lambda file:line:col>`.
    Lambda,
    /// The rest of `parent` after a call that can suspend returns.
    Resumed { parent: String, after: LirLoc },
}

/// A function in LIR.
#[derive(Debug, Clone)]
pub struct LirFunction {
    /// Human-readable name for debugging / symbol tables.
    pub name: String,
    /// Stable unique identity (1:1 with CoreBinderId for top-level defs).
    pub id: LirFuncId,
    /// Module-qualified symbol name for LLVM emission.
    /// E.g. `"Flow_List_sort"`, `"main"`, `"lambda_42"`.
    pub qualified_name: String,
    /// True for compiler-generated type-class dictionary definitions.
    pub is_dict_def: bool,
    /// Parameter variables.
    pub params: Vec<LirVar>,
    /// The entry block is always `blocks[0]`.
    pub blocks: Vec<LirBlock>,
    /// Next free variable ID for this function (for allocating fresh vars).
    pub next_var: u32,
    /// LirVars in this function that are free (captured from the enclosing scope).
    /// The bytecode emitter maps these to `OpGetFree(index)` instead of `OpGetLocal`.
    pub capture_vars: Vec<LirVar>,
    /// Per-parameter runtime representation (from CoreBinder::rep via HM inference).
    /// Used by the LLVM emitter for worker/wrapper unboxing (Phase 10).
    pub param_reps: Vec<crate::core::FluxRep>,
    /// Return type representation (from CoreDef::result_ty).
    pub result_rep: crate::core::FluxRep,
    /// Variables that hold a raw word, and its kind, although no instruction
    /// made them raw: a raw parameter or a raw call result. The verifier takes
    /// these with the words it sees made raw (`UntagInt`, the `I*` ops and
    /// the like) when it checks that a raw word never reaches a slot that
    /// holds a uniform one.
    pub raw_words: std::collections::HashMap<LirVar, crate::core::RawKind>,
    /// The raw word the function returns: a worker whose result is raw
    /// (proposals 0209, 0210). Every other function returns a uniform word.
    pub raw_result: Option<crate::core::RawKind>,
    /// A raw Int worker (proposal 0209): internal, called only by known
    /// calls of its own module, and never made into a closure.
    pub is_worker: bool,
    /// Its name and place for a debugger, when lowering knew them.
    pub debug: Option<LirFnDebug>,
}

/// A complete LIR program — a collection of functions.
#[derive(Debug, Clone)]
pub struct LirProgram {
    pub functions: Vec<LirFunction>,
    /// String constants referenced by `LirConst::String`.
    pub string_pool: Vec<String>,
    /// Index from stable function ID → position in `functions[]`.
    /// Both backends use this to resolve `LirFuncId` references.
    pub func_index: HashMap<LirFuncId, usize>,
    /// User-defined ADT constructor name → tag ID.
    /// Built-in constructors (Some=1, Left=2, Right=3, Cons=4) are implicit.
    /// User constructors start at 5 and are assigned sequentially.
    pub constructor_tags: HashMap<String, i32>,
    /// How many trailing Float fields each constructor's cell stores raw
    /// (proposal 0210 S2), keyed like `constructor_tags`. A constructor not
    /// listed stores none.
    pub constructor_raw: HashMap<String, u8>,
    /// The field names of each constructor this module declares: `None`
    /// for a positional field. A debugger shows a value's fields by them.
    pub constructor_fields: HashMap<String, Vec<Option<String>>>,
    /// Native symbols of imported functions whose call can suspend, taken from
    /// the declared effect row of each import (`can_suspend` on
    /// `ImportedNativeSymbol`).
    ///
    /// `direct_async_func_ids` reasons over `LirFuncId`s, which are unique only
    /// within one module, so a call into another module is a `DirectExtern`
    /// carrying nothing but a symbol name. This set is how that call site
    /// learns the callee can yield; before it existed the only answer was the
    /// hardcoded `Flow_Async_*` allowlist in `is_direct_async_extern_symbol`,
    /// which no user-defined effect could ever match (KI-034).
    pub suspending_extern_symbols: std::collections::HashSet<String>,
    /// Monotonic allocator for synthetic nested-function IDs.
    next_synthetic_func_id: u32,
    /// The raw positions of each function with a raw Int worker, by the
    /// binder its known calls name (proposal 0209).
    pub workers: crate::aether::workers::WorkerMap,
    /// The function a known call of each of `workers` reaches. A consuming
    /// clone is its own worker; any other worker has a synthetic id, beside
    /// its def's tagged wrapper.
    pub worker_ids: HashMap<crate::core::CoreBinderId, LirFuncId>,
    /// The functions nothing in which can yield (Aether's `cannot_yield`).
    pub cannot_yield: std::collections::HashSet<crate::core::CoreBinderId>,
}

/// True for direct imported symbols whose native execution can suspend through
/// the async runtime. `run_async` is intentionally excluded: it is the async
/// boundary and must return a completed value to its caller.
pub fn is_direct_async_extern_symbol(symbol: &str) -> bool {
    let normalized = symbol.replace(['.', '-'], "_");
    const ASYNC_SYMBOLS: &[&str] = &[
        "Flow_Async_sleep",
        "Flow_Async_fiber_sleep_prim",
        "Flow_Async_scope",
        "Flow_Async_new_scope",
        "Flow_Async_fork",
        "Flow_Async_cancel",
        "Flow_Async_both",
        "Flow_Async_fiber_both_prim",
        "Flow_Async_race",
        "Flow_Async_fiber_race_prim",
        "Flow_Async_first",
        "Flow_Async_first_of",
        "Flow_Async_fiber_first_of_prim",
        "Flow_Async_timeout",
        "Flow_Async_timeout_result",
        "Flow_Async_fiber_timeout_prim",
        "Flow_Async_try",
        "Flow_Async_fiber_try_prim",
        "Flow_Async_finally",
        "Flow_Async_bracket",
        "Flow_Async_result_or_else_async",
        "Flow_Async_result_or_timeout_with_async",
        "Flow_Async_yield_now",
        "Flow_Async_fiber_yield_now_prim",
        "Flow_Async_check_cancelled",
        "Flow_Async_bail_if_cancelled",
        "Flow_Async_fail",
        "Flow_Async_fiber_fail_prim",
        "Flow_Task_await",
        "Flow_Task_task_await_id",
        "Flow_Task_spawn_scoped_move",
        "Flow_Task_task_spawn_scoped_move_id",
        "Flow_Channel_send_move",
        "Flow_Channel_chan_send_move_id",
        "Flow_Event_event_wait_id",
        "Flow_Event_run_selected",
        "Flow_Event_sync",
        "Flow_Event_sync_id",
        "Flow_Http_get",
        "Flow_Http_post",
        "Flow_Http_request",
        "Flow_Http_serve",
        "Flow_Http_serve_stream",
        "Flow_Http_shutdown",
        "Flow_Http_shutdown_now",
        "Flow_Tcp_connect",
        "Flow_Tcp_tcp_connect_prim",
        "Flow_Tcp_read",
        "Flow_Tcp_tcp_read_prim",
        "Flow_Tcp_write_all",
        "Flow_Tcp_tcp_write_all_prim",
        "Flow_Tcp_listen",
        "Flow_Tcp_tcp_listen_prim",
        "Flow_Tcp_accept",
        "Flow_Tcp_tcp_accept_prim",
    ];

    ASYNC_SYMBOLS.iter().any(|needle| {
        if *needle == "Flow_Event_sync" {
            // `sync` must not match `sync_id`; the latter has its own entry.
            // Still allow mangled symbols that end in `_Flow_Event_sync`.
            normalized == *needle
                || normalized.strip_suffix(needle).is_some_and(|prefix| prefix.ends_with('_'))
        } else {
            normalized.contains(needle)
        }
    })
}

pub fn call_kind_is_direct_async(kind: &CallKind, async_funcs: &HashSet<LirFuncId>) -> bool {
    call_kind_is_direct_async_in(kind, async_funcs, &HashSet::new())
}

/// As [`call_kind_is_direct_async`], but also treating a `DirectExtern` call as
/// suspending when its symbol is in `suspending_externs` — the set built from
/// the imports' declared effect rows.
///
/// The name-based [`is_direct_async_extern_symbol`] stays as a fallback for the
/// stdlib async surface, whose symbols reach lowering without a scheme. It
/// cannot answer for a user-defined effect, which is what made cross-module
/// `perform` miscompile (KI-034).
pub fn call_kind_is_direct_async_in(
    kind: &CallKind,
    async_funcs: &HashSet<LirFuncId>,
    suspending_externs: &HashSet<String>,
) -> bool {
    match kind {
        CallKind::Direct { func_id } | CallKind::DirectClosure { func_id, .. } => {
            async_funcs.contains(func_id)
        }
        CallKind::DirectExtern { symbol } => {
            is_direct_async_extern_symbol(symbol) || suspending_externs.contains(symbol)
        }
        CallKind::Indirect { async_capable } => *async_capable,
        CallKind::YieldTo => true,
        // A prompt only passes on what its body yields, which already makes
        // the function one that may yield.
        CallKind::Prompt => false,
    }
}

/// Compute the set of local LIR functions that can suspend through direct
/// native async calls. This is intentionally direct-call only; higher-order
/// closure-call metadata is a later phase.
pub fn direct_async_func_ids(program: &LirProgram) -> HashSet<LirFuncId> {
    let mut async_funcs = HashSet::new();

    loop {
        let mut changed = false;
        for func in &program.functions {
            if async_funcs.contains(&func.id) {
                continue;
            }
            if function_has_direct_async_site(
                func,
                &async_funcs,
                &program.suspending_extern_symbols,
            ) {
                async_funcs.insert(func.id);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    async_funcs
}

/// The "return tail" blocks of `func`: blocks whose one param flows to
/// `Return` with no work on the way. A call whose continuation is one of
/// them, taking the call's result as that param, only has its result
/// returned.
///
/// A block is a return tail if:
///   - it has exactly one param;
///   - all its instructions are phi-bridge `Copy`s (into a block param);
///   - its terminator is `Return(param)`, or `Return` of a copy of it;
///   - OR its terminator is a `Jump` to another return tail whose param it
///     copies its own param into. A jump that forwards some other value
///     returns that value, not the call's result (KI-173).
///
/// Keyed by block id, which `cont_split`'s continuations don't keep equal to
/// a block's position. @KI-241: shared by `promote_tail_calls` and
/// `cont_split`, which gives such a call no continuation.
pub(crate) fn return_tail_blocks(func: &LirFunction) -> HashSet<BlockId> {
    let block_param_set: HashSet<LirVar> =
        func.blocks.iter().flat_map(|b| b.params.iter().copied()).collect();
    let by_id: HashMap<BlockId, &LirBlock> = func.blocks.iter().map(|b| (b.id, b)).collect();
    let bridges_only = |block: &LirBlock| {
        block.params.len() == 1
            && block.instrs.iter().all(
                |instr| matches!(instr, LirInstr::Copy { dst, .. } if block_param_set.contains(dst)),
            )
    };

    let mut tails: HashSet<BlockId> = func
        .blocks
        .iter()
        .filter(|block| {
            bridges_only(block)
                && matches!(&block.terminator, LirTerminator::Return(v)
                    if *v == block.params[0] || forwards(block, block.params[0], *v))
        })
        .map(|block| block.id)
        .collect();

    // Fixed point: propagate through Copy+Jump chains.
    loop {
        let mut changed = false;
        for block in &func.blocks {
            if tails.contains(&block.id) || !bridges_only(block) {
                continue;
            }
            if let LirTerminator::Jump(target) = &block.terminator
                && tails.contains(target)
                && by_id.get(target).is_some_and(|t| forwards(block, block.params[0], t.params[0]))
            {
                tails.insert(block.id);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    tails
}

/// Whether `block` leaves `from` in `to`: the last copy into `to` reads `from`.
fn forwards(block: &LirBlock, from: LirVar, to: LirVar) -> bool {
    block.instrs.iter().rev().find_map(|instr| match instr {
        LirInstr::Copy { dst, src } if *dst == to => Some(*src == from),
        _ => None,
    }) == Some(true)
}

fn function_has_direct_async_site(
    func: &LirFunction,
    async_funcs: &HashSet<LirFuncId>,
    suspending_externs: &HashSet<String>,
) -> bool {
    func.blocks.iter().any(|block| {
        let has_async_call = match &block.terminator {
            LirTerminator::Call { kind, .. } | LirTerminator::TailCall { kind, .. } => {
                call_kind_is_direct_async_in(kind, async_funcs, suspending_externs)
            }
            _ => false,
        };
        let has_async_filesystem_primop = block.instrs.iter().any(|instr| {
            matches!(
                instr,
                LirInstr::PrimCall {
                    op: crate::core::CorePrimOp::TryReadFile
                        | crate::core::CorePrimOp::FsExists
                        | crate::core::CorePrimOp::FsIsDir
                        | crate::core::CorePrimOp::FsIsFile
                        | crate::core::CorePrimOp::FsWriteFile
                        | crate::core::CorePrimOp::FsCreateDirAll
                        | crate::core::CorePrimOp::FsRemoveFile
                        | crate::core::CorePrimOp::FsRemoveDirAll
                        | crate::core::CorePrimOp::FsRename
                        | crate::core::CorePrimOp::FsListDir
                        | crate::core::CorePrimOp::FsMetadata,
                    ..
                }
            )
        });
        has_async_call || has_async_filesystem_primop
    })
}

// ── Display ──────────────────────────────────────────────────────────────────

impl fmt::Display for LirFuncId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fn#{}", self.0)
    }
}

impl fmt::Display for LirVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "%{}", self.0)
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bb{}", self.0)
    }
}

impl fmt::Display for CmpOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CmpOp::Eq => write!(f, "eq"),
            CmpOp::Ne => write!(f, "ne"),
            CmpOp::Slt => write!(f, "slt"),
            CmpOp::Sle => write!(f, "sle"),
            CmpOp::Sgt => write!(f, "sgt"),
            CmpOp::Sge => write!(f, "sge"),
        }
    }
}

impl LirFunction {
    /// Allocate a fresh `LirVar`.
    pub fn fresh_var(&mut self) -> LirVar {
        let v = LirVar(self.next_var);
        self.next_var += 1;
        v
    }
}

impl LirProgram {
    /// Create an empty program.
    pub fn new() -> Self {
        Self {
            functions: Vec::new(),
            string_pool: Vec::new(),
            func_index: HashMap::new(),
            constructor_tags: HashMap::new(),
            constructor_raw: HashMap::new(),
            constructor_fields: HashMap::new(),
            suspending_extern_symbols: std::collections::HashSet::new(),
            next_synthetic_func_id: u32::MAX,
            workers: HashMap::new(),
            worker_ids: HashMap::new(),
            cannot_yield: std::collections::HashSet::new(),
        }
    }

    /// Push a function and register it in the index.
    pub fn push_function(&mut self, func: LirFunction) -> usize {
        let idx = self.functions.len();
        self.func_index.insert(func.id, idx);
        self.functions.push(func);
        idx
    }

    /// Look up a function by its stable `LirFuncId`.
    pub fn func_by_id(&self, id: LirFuncId) -> Option<&LirFunction> {
        self.func_index.get(&id).map(|&idx| &self.functions[idx])
    }

    /// Get the position index for a `LirFuncId`.
    pub fn func_idx(&self, id: LirFuncId) -> Option<usize> {
        self.func_index.get(&id).copied()
    }

    /// Allocate a unique synthetic function id for nested lambdas/handlers.
    pub fn alloc_synthetic_func_id(&mut self) -> LirFuncId {
        let id = self.next_synthetic_func_id;
        self.next_synthetic_func_id = self.next_synthetic_func_id.saturating_sub(1);
        LirFuncId(id)
    }

    /// Intern a string constant, returning its index.
    pub fn intern_string(&mut self, s: String) -> usize {
        if let Some(idx) = self.string_pool.iter().position(|existing| *existing == s) {
            idx
        } else {
            let idx = self.string_pool.len();
            self.string_pool.push(s);
            idx
        }
    }
}

impl Default for LirProgram {
    fn default() -> Self {
        Self::new()
    }
}

// ── Pointer-tag helpers for LIR constants ───────────────────────────────────

/// The Ints a native word holds inline: 63 bits, the range of
/// `FLUX_MIN_INLINE_INT..=FLUX_MAX_INLINE_INT` in `runtime/c/flux_rt.h`. The
/// VM's NaN box holds fewer (`runtime::nanbox`), so its range must not be used
/// here.
pub const NATIVE_MIN_INLINE_INT: i64 = -(1 << 62);
pub const NATIVE_MAX_INLINE_INT: i64 = (1 << 62) - 1;

/// Produce a pre-tagged pointer-tagged integer literal (inline).
/// Encoding: `(raw << 1) | 1` — LSB=1 marks an integer.
/// Used for effect tags and other small compile-time constants.
pub fn nanbox_tag_int(raw: i64) -> i64 {
    (raw << 1) | 1
}
