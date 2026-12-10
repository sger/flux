- Feature Name: Unboxed Float
- Start Date: 2026-12-09
- Status: Implemented (on `bench/perf-gaps`, see [S1 as built](#s1-as-built) and [S2 as built](#s2-as-built))
- Proposal PR:
- Flux Issue: Perf Gaps task T14

## Summary
[summary]: #summary

Natively, every Flux `Float` is a 16-byte heap box. Each arithmetic
operation unboxes its operands through two out-of-line runtime calls and
allocates a box for its result, and every box is later freed through
reference counting. This proposal keeps a Float as a raw `double` wherever
its type is known.

- **S1:** inside function bodies, and in the Float parameters and results
  of proposal 0209's workers.
- **S2:** in the trailing Float fields of a constructor, stored raw in the
  cell, with the cell recording how many fields hold no pointer.

A Float in a polymorphic position, such as a list element, a closure
capture or an argument to another module, stays a box.

A hand-edited prototype of `benchmarks/flux/nbody.flx` at 250,000 steps
measured:
- S1: 52 ms, from 534 ms;
- S1 and S2: 19.8 ms, against OCaml 5's 18.1 ms on the same machine.

Allocations per step fall from 440 to 40 with S1, and to 10 with S2.

## Motivation
[motivation]: #motivation

nbody is the Perf Gaps page's floats finding. At `f8035ec1`, natively with
`-O` at 250,000 steps:
- Flux retires 18.07 G instructions in 534 ms.
- Rust retires 0.08 G in 5.7 ms.
- OCaml retires 0.51 G in 18.1 ms.

The debug heap counts 440 allocations a step, all freed again. A profile
(`.verify/perfgap/floats/nbody_A0.sample`) splits the time:

| Share | Where |
|---:|:---|
| 37% | allocation: `take_block`, `flux_gc_alloc_filled` |
| 33% | freeing: `flux_drop_free`, `flux_drop` |
| 13% | the box calls: `flux_unbox_float_rt`, `flux_box_float_rt` |
| 17% | the program itself |

`magnitude(dx, dy, dz)`, which computes `0.01 / (d2 * sqrt(d2))`, compiles to:

```llvm
define fastcc i64 @flux_nbody_magnitude(i64 %v0, i64 %v1, i64 %v2) uwtable {
  %v3 = call fastcc i64 @flux_fmul(i64 %v0, i64 %v0)   ; unbox, unbox, fmul, box
  %v4 = call fastcc i64 @flux_fmul(i64 %v1, i64 %v1)
  %v5 = call fastcc i64 @flux_fadd(i64 %v3, i64 %v4)
  call fastcc void @flux_drop_inline(i64 %v3)          ; free the box
  ...
  %v8 = call ccc i64 @flux_sqrt(i64 %v7)
```

`flux_fmul` (`src/llvm/codegen/arith.rs:560-620`) is an inlined helper that
calls `flux_unbox_float_rt` twice and `flux_box_float_rt` once. Float
comparisons go to the polymorphic `flux_rt_lt` family
(`src/lir/emit_llvm.rs:4094-4099`).

The 440 allocations a step come from three places, read from the `-O` LIR:
- **400:** each of the 20 pulls a step makes 20 boxes: 8 in `magnitude`, 9
  in `pull`, and 3 in `kick` for the differences it passes on.
- **30:** each of the 5 bodies' `BNil` arms makes 6 boxes, for `x`, `y`,
  `z` and their products.
- **10:** 5 `Body` cells and 5 `BCons` cells.

### The prototype

**Method.** It follows 0209's:
- nbody's own module was taken from a real `-O` build through a logging C
  compiler (`CC=clang-shim`);
- it was rewritten by a script (`mknbody.py`), compiled with
  `cc -c -x ir -O2` as the pipeline does, and linked with the captured
  link line;
- relinking the unmodified module reproduces the build exactly (18.07 G
  instructions both).

**Setup.** Apple M5 Pro, hyperfine `-N`, 2 warmups and 10 runs, twice. The
runs agree to the instruction. Files are in `.verify/perfgap/floats/`.

**Variants:**
- **L** keeps Floats raw inside `magnitude`, `pull` and `kick`:
  - inline `fmul`/`fadd`/`fsub`/`fdiv` and `llvm.sqrt.f64`;
  - the unbox is a load, and the box an inline bump allocation;
  - signatures are unchanged, so arguments, results and fields stay boxed.
- **W** adds internal fastcc workers `magnitude$w`, `pull$w` and `kick$w`
  that take and return `double`. The tagged functions stay as wrappers.
- **Wi** passes those positions as `i64` bit patterns instead.
- **F** makes `Body` a cell of seven raw doubles with `scan_fsize` 0. The
  list is converted at `run`'s entry and exit, once each per program.

| Variant | Stands for | Wall, mean | Instructions | Cycles | Allocations a step |
|:---|:---|---:|---:|---:|---:|
| as built | | 534.1 ms | 18.07 G | 2.38 G | 440 |
| L | raw bodies only | 150.2 ms | 4.51 G | 0.67 G | 165 |
| **W** | **S1** | **52.0 ms** | **1.63 G** | **0.23 G** | **40** |
| Wi | S1, `i64` positions | 54.8 ms | 1.66 G | 0.24 G | 40 |
| **F** | **S1 + S2** | **19.8 ms** | **0.64 G** | **0.09 G** | **10** |
| Rust | | 5.7 ms | 0.08 G | 0.02 G | |
| OCaml 5.5.2 | | 18.1 ms | 0.51 G | 0.08 G | |

**Results:**
- Every variant prints the same two energies as the build and the VM.
- The allocation counts come from a `--debug-heap` build captured the same
  way, and leave nothing live.
- Raw bodies alone (L) gain 3.6×, but most of the boxes move to the calls.
  Only with raw arguments and results (W) does the work leave the
  allocator.
- `double` positions beat `i64` bit patterns by 5% in time, since passing
  bits moves each value between register files.
- With W, `kick`'s call to `pull` becomes a tail call, because the
  differences it passes hold nothing to drop.

**Against the target.** The Perf Gaps card's target is nbody within 3× of
OCaml, so 56 ms or less. S1 meets it, and S2 brings nbody level with OCaml.

### Why it wasn't done before

The pieces are half there:
- **`FluxRep::FloatRep`.** Its comment says "raw IEEE 754 double. Not boxed"
  (`src/core/mod.rs:257-270`). But `needs_rc` is true for it (`:308-310`),
  so Aether counts every Float as a box.
- **`TagFloat` and `UntagFloat`** are LIR instructions the emitter knows
  (`src/lir/emit_llvm.rs:1586-1620`). Nothing lowers to them.
- **`ConstructorInfo::field_reps`** is computed from every constructor's
  declared field types (`src/compiler/adt_registry.rs:25-30`). Its comment
  says LIR "will eventually consume" it (`src/compiler/constructor_info.rs:7`).
- **Proposal 0209** built the raw calling convention for Int and left Float
  as its S3, because "a raw Float … needs raw Floats inside function bodies
  first".

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

Nothing changes in the language. For compiler contributors, on the native
backend:

**S1:**
- A binder whose type is `Float` holds a raw `double` and is never counted.
  Arithmetic, comparisons and the math primops (`sqrt`, `floor` and the
  rest) work on raw doubles. A literal is a constant.
- A Float that reaches a **uniform position** is boxed there. The uniform
  positions are:
  - a polymorphic argument or result;
  - a field that isn't raw;
  - a closure capture;
  - a call to another module or the runtime;
  - an element of a list or array.

  A Float read from a uniform position is unboxed where it is first read
  raw.
- A function that can't yield and has a Float parameter or a Float result
  gets a worker, as 0209's Int functions do. Its Float positions are LLVM
  `double`s.

**S2:**
- A constructor whose last fields are declared `Float` keeps those fields
  raw in its cell. For example, all seven fields of nbody's `Body`, both of
  `Point(Float, Float)`, and the second of `Named(String, Float)`.
- Matching such a constructor binds those fields as raw Floats. Building
  one stores them raw.

**What shows up in dumps and the debugger:**
- In `--dump-aether`, a Float operation's operands are no longer dup'd or
  dropped, and `BoxFloat` and `UnboxFloat` appear at uniform positions.
- In the LLVM IR, `fmul double` and friends appear in place of
  `@flux_fmul`.
- A raw Float shows in lldb as a `FluxFloat`.

**On the VM**, a Float is already an inline `Value::Float`, so the new boxing
primops are copies there, as `BoxInt` is (`src/core/to_ir/primop.rs`).

### What changes in a program's output

S1 and S2 change no output, apart from two cases where the result moves
toward the VM's:
- **NaN.** Natively, `flux_rt_eq` first returns true when its two words are
  equal (`runtime/c/flux_rt.c:2258`). So `x == x` for a NaN that is one box
  prints `true`, where the VM prints `false`. A raw `fcmp oeq` gives
  `false`, as the VM does.
- **Negative zero.** `-0.0` and `0.0` compare equal under both, as on the
  VM.

Native Float printing already differs from the VM's. It uses C's `%.15g`
(`runtime/c/string.c:115`, `runtime/c/flux_rt.c:315`), where the VM uses
Rust's shortest round trip:

| Expression | VM prints | Native prints |
|:---|:---|:---|
| `0.1 + 0.2` | `0.30000000000000004` | `0.3` |
| `1.0e20` | `100000000000000000000` | `1e+20` |
| NaN | `NaN` | `nan` |

That gap is unchanged by this proposal and outside it. The parity fixtures
avoid such values.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### S1: raw Floats in bodies and worker positions

**What `FloatRep` means.**
- After explicit boxing, a `FloatRep` binder is a raw double, and
  `FluxRep::needs_rc` returns false for it.
- A Float parameter, pattern field, handler parameter or capture stays a
  uniform **source**, retagged `BoxedRep`. That is the same as an Int source
  retagged `TaggedRep` (`src/aether/explicit_boxing/mod.rs:227-240`).
- Boxing runs before borrow inference and Dup/Drop insertion
  (`src/aether/mod.rs:1095`), so no raw Float ever reaches Aether's
  counting.
- These readers of `needs_rc` and `FloatRep` are checked one by one:
  - `borrow_infer.rs:549`;
  - `owned_clone.rs:198, 412`;
  - `held.rs:218, 299`;
  - `drop_spec.rs:695`;
  - `insert.rs:234, 278`;
  - `primop_result_is_fresh` (`insert.rs:1724`), whose Float results
    become raw.
- KI-097 records a top-level `Float` binding as `List<Int>` in Core. Boxing
  takes a binder's rep, not that type, so it is unaffected. S1 adds a
  fixture with a top-level Float to keep it that way.

**Boxing** (`src/aether/explicit_boxing/`).
- **New primops**, on both backends:
  - `BoxFloat`;
  - `UnboxFloat`, which borrows the box;
  - `UnboxFloatMove`, which consumes it;
  - `FNeg`.
- **A rep with a kind.** `Rep::Raw` gains a kind, Int or Float, taken from
  the binder's rep. `takes_raw`/`gives_raw` (`reps.rs:18-58`) list by kind:
  - `FAdd`, `FSub`, `FMul` and `FDiv` take and give a raw Float;
  - `FCmp*` take raw Floats and give a uniform Bool, which is an immediate;
  - the unary math primops (`FSqrt` to `FTruncate`, `src/core/mod.rs:593`
    on) take and give raw Floats where `primop_result_rep` gives `FloatRep`
    (`src/core/passes/anf.rs:224`).
- **Negation.** The generic `Neg` is typed by its operand, as `int_op` types
  `Add` (`reps.rs:67-83`): a raw Float operand gives `FNeg`. Core keeps
  `Neg`.
- **Parameters keep their borrow modes.** A Float parameter read raw is
  unboxed with the borrowing `UnboxFloat`, a load, so borrow inference sees
  the same uses as today. `UnboxFloatMove` is used only for values boxing
  itself made.
- **Checker.** The checker (`check.rs`) checks raw kinds as it checks raw
  Ints.

**Workers** (`src/aether/workers.rs`).
- `WorkerAbi` records a kind per position: `raw_params: Vec<Option<Raw>>`
  and `raw_result: Option<Raw>`.
- The seeds (`:74-76`) accept `FloatRep` beside `IntRep`.
  `explicit_boxing::reads_param_raw` counts the Float reads.
- `scalar_result_reps` (`src/core/passes/anf.rs:38-57`) gives `FloatRep`.
- `CorePrimOp::cannot_suspend` (`src/core/mod.rs:2004`) gains the unary
  float primops, `FNeg` and the Float boxing primops. Without them, no
  function that calls `sqrt` qualifies, nbody's `magnitude` among them.
- **Interfaces stay unchanged.** 0209 fixes a raw Int parameter at `Owned`,
  and the interface stays byte-identical because the mode was `Owned`
  already. A Float parameter may be borrowed today. Its worker's raw
  parameter needs no mode, since a raw double has nothing to count. So the
  worker gets no borrow signature of its own, and the wrapper keeps the
  inferred one: the wrapper is the symbol other modules call. S1 checks the
  40 `lib/Flow` interfaces byte for byte against the base, as 0209 did.

**LIR** (`src/lir/`).
- **Raw kinds.** `LirFunction.raw_ints: HashSet<LirVar>`
  (`src/lir/mod.rs:547`) becomes a map from a var to its kind. A raw Float
  is still an `i64` word holding the double's bits, so every other
  instruction is unchanged.
- **New instructions:** `FAdd`, `FSub`, `FMul`, `FDiv`, `FNeg`,
  `FCmp { cond }` and `FUnary { op }`, all on raw words. The emitter
  bitcasts at each one, and LLVM folds the bitcasts. The intrinsics are:

  | Primop | LLVM |
  |:---|:---|
  | `FSqrt` | `llvm.sqrt.f64` |
  | `FFloor`, `FCeil` | `llvm.floor`, `llvm.ceil` |
  | `FRound` | `llvm.round`, which rounds half away from zero, as C's `round` and Rust's `f64::round` do |
  | `FTruncate` | `llvm.trunc` |
  | `FSin`, `FCos`, `FTan`, `FExp`, `FLog` and the rest | the C library's functions on `double` |

- **Comparisons:** `oeq`, `une`, `olt`, `ole`, `ogt` and `oge`. These are
  the VM's `f64` results, NaN included.
- **Boxing:**
  - `BoxFloat` is an inline `flux_bump_alloc_filled(8, 0, 0xF8)` and a
    store, in place of the out-of-line `flux_box_float_rt` that `TagFloat`
    calls today.
  - `UnboxFloat` is a load. Its `release` form drops the box after the
    load.
  - Float literals in uniform positions stay static boxes (KI-161).
- **Verifier.** It checks kinds: a raw Float only into Float instructions,
  `BoxFloat`, a raw Float worker position, or a raw field (S2).

**Emitter.**
- A worker's Float positions are `double` in its signature. Signatures are
  built per position (`src/lir/emit_llvm.rs:1295-1320`), and a call
  bitcasts its raw words to `double` and back.
- The wrapper unboxes, calls and boxes, as 0209's does.
- Debug info gives a raw Float a base type `FluxFloat`, a DWARF float of 8
  bytes, beside `FluxInt` (`src/lir/emit_debug.rs:272-285`).
  `tools/lldb/flux_lldb.py` renders it with `rust_float` (`:402`).

**The cost that stays:** a Float stored in a field that isn't raw, in a
list, or in a closure is boxed once there, and freed when that value dies.

### S2: raw Float fields

**Which fields.** A constructor's raw fields are the longest run of
trailing fields whose declared type is `Float`. The declared types come
from `CoreTopLevelItem::Data` (`variants[i].fields`, through
`FluxRep::from_type_expr`), the place LIR already reads tags and field names
from (`collect_constructor_tags`, `src/lir/lower.rs:519`).
- A field whose declared type is a type variable is never raw, even when
  the type is used at `Float`. So `Some(1.5)` stays a box in a cell.
- The rule depends only on the declaration. Every module that sees the type
  computes the same layout.

**Why a trailing run, not a reordering.** Flux's runtime reads cells without
type information:
- `flux_print_value` (`runtime/c/flux_rt.c:349-380`);
- `flux_to_string` (`:3257`, `:3398`);
- `flux_rt_eq` (`:2309-2324`);
- `tools/lldb/flux_lldb.py:251-262`.

They walk the fields in declared order. With a trailing run, the cell's
fields stay in declared order, and the cell itself says where the raw ones
start. Koka, Lean and GHC put pointer fields first and reorder (see
[Prior art](#prior-art)). They have no generic runtime printer, so nothing
reads a cell without a table from the compiler. Reordering is a [future
possibility](#future-possibilities).

**Cell layout.**
- **Payload word 0** is `{i32 ctor_tag, i32 field_count}` today
  (`src/lir/lower.rs:48`). Its count half becomes `{u16 count, u16 raw}`,
  where `raw` is the number of trailing raw fields. E087 already caps a
  constructor at 255 fields (`MAX_SCANNED_FIELDS`,
  `src/lir/emit_llvm.rs:609`).
- **The header's `scan_fsize`** is `count - raw`. `flux_drop_free_recx`
  (`runtime/c/rc.c:852`) and `flux_rc_promote` already walk only the first
  `scan_fsize` fields (`scan_count`, `rc.c:739`), so freeing and promotion
  don't change.
- **Why not use the scan count alone:** the C builders already give some
  cells a short scan for immediates (`json.c:382`,
  `flux_async_make_adt0`/`1` in `tasks.c:1021-1029`). "Scan shorter than
  the count" can't by itself mean "raw f64".

**Writers:**
- **`emit_make_ctor` / `emit_adt_object` / `emit_filled_block`**
  (`src/lir/emit_llvm.rs:2719-2800`): they pass the shorter scan, write the
  `raw` half, and store raw fields as their bits.
- **Static constructors:** a constant constructor's raw fields are words of
  their own (`StaticWord`, `:633`, gains a raw case). They are not
  references to `flux.float.N`.
- **`write_over_cell`** (`src/lir/lower.rs:5533`):
  - it writes `scan_fsize` and the count word whenever it reuses a cell,
    since two constructors of one type can differ in their raw fields;
  - its `release_old` skips raw fields.
- **Drop specialisation's unique path** (`tested_fields`) never releases a
  raw field.

**Matching.**
- `bind_pattern` (`src/lir/lower.rs:5580`) loads a raw field as a raw Float
  word.
- Boxing binds the field's binder as a raw `FloatRep` binder, not a source,
  on both backends.
- A constructor's arguments are lowered at `Raw` for its raw fields.

**Readers outside the compiler:**
- **The C runtime.** Every reader of the count word uses two helpers in
  `runtime/c/flux_rt.h`, `flux_adt_count` and `flux_adt_raw`:
  - `flux_print_value` and `flux_to_string` print a raw field as a Float;
  - `flux_rt_eq` compares raw fields as doubles, as the VM's
    `Value::Float` equality does;
  - `flux_type_of` and the value-kind helpers read the masked count.

  The C builders (`flux_io_make_adt`, `json_make_adt_scan`,
  `http_make_adt_scan`, `flux_async_make_adt*`) write `raw` = 0.
- **`tools/lldb/flux_lldb.py`.** `Value.adt()` and `children()` read the
  `raw` half and render raw fields as doubles. As `CLAUDE.md` asks for any
  layout change, the lldb script and the debug-heap tests change together
  with the runtime.
- **Debug-heap tests** (`tests/debug/native_debug_heap_tests/`). Exact counts
  fall wherever a program stores Floats in such fields. Each change is
  explained in the commit that makes it.

### Tests

**S1:**
- **A LIR test** (`lir_of`, `tests/native_llvm/llvm_codegen.rs:640`). For
  `fn mix(a: Float, b: Float) -> Float { let c = a * b; c + a / b }`,
  `mix$w` has no `box_float` and no `unbox_float` between its operations.
  Today every operation is a `PrimCall`.
- **An IR test.** The module defines
  `internal fastcc double @"flux_..._mix$w"(double`, and its wrapper loads
  and boxes once each.
- **Unit tests:**
  - `workers.rs`: a Float parameter read raw qualifies; one only stored
    stays boxed; a `sqrt` call no longer disqualifies.
  - `explicit_boxing`: no box between chained operations; `Neg` of a raw
    Float becomes `FNeg`; a Float parameter is unboxed by borrowing.
  - The verifier: raw kinds.
- **A parity fixture**, `tests/parity/arith_float_unboxed.flx`, on `vm, llvm,
  vm_opt, llvm_opt, llvm_verify, llvm_heap, llvm_g`. It covers:
  - chained operations;
  - `-0.0` from negation and from multiplication;
  - NaN under `==`, `!=` and `<`;
  - infinities;
  - `sqrt`, `floor`, `round` and `truncate`;
  - Floats in a list and in an `Option`;
  - a closure capturing a Float;
  - a Float worker passed as a closure;
  - mutual tail recursion over Floats for 2,000,000 steps;
  - a Float parameter passed on unchanged;
  - a top-level Float (KI-097).

  It prints only values that `%.15g` and Rust format alike.
- **A debug-heap test.** nbody's allocations per step: 40 with S1, from 440
  (`per_thousand_cells`, `tests/debug/native_debug_heap_tests/mod.rs:130`).
- **An lldb test:** a breakpoint in a Float worker, then
  `frame variable` on a raw Float parameter and local.

**S2:**
- **An IR test.** A `Body`-shaped cell is allocated with
  `flux_bump_alloc_filled(i32 64, i32 0, i32 242)`.
- **The parity fixture** gains:
  - printing, `==` and string interpolation of a cell with raw fields;
  - a mixed `Named(String, Float)`;
  - reuse between two constructors of one type with different raw counts;
  - a list of such cells through a polymorphic function.
- **The debug-heap test:** 10 allocations a step.
- **An lldb test** that prints a cell with raw fields.

**Gate.** Each stage is a soundness change (boxing, counting, the cell
layout) and is gated with:

```sh
cargo xtask gate t14 --base t13 --fuzz-with classes,values,effects,async
```

S2's gate takes S1's run as its base.

### S1 as built
[s1-as-built]: #s1-as-built

On `bench/perf-gaps`, these commits:
- the tests (`dbf25aa4`);
- the primops (`1a0a3aaa`);
- raw kinds (`26e81166`);
- LIR (`e29bf6e9`), and the continuation fix (`9f495f2d`);
- boxing (`f1a7e558`), and the lldb test's line (`2eb904f6`);
- workers (`9d2c82ee`).

The design is as written above, with these differences:

- **`scalar_result_reps` is unchanged.** It feeds `type_call_results` in
  the normalize passes both backends share, so a `FloatRep` there would
  change the VM's Core. `workers.rs` reads `def_result_rep` instead.
  Boxing then retags a worker call's binder raw when the worker's result
  is raw.
- **Dictionaries.** Boxing still skips them, so a final sweep retags their
  `FloatRep` binders `BoxedRep`. The checker rejects a raw Float in a
  dictionary.
- **A Float parameter is never consumed**, even when it is read raw.
  - 0209 consumes a raw Int parameter and reboxes each uniform use. A
    Float's rebox is a heap cell.
  - The first build did consume them, and changed `Flow.Add`'s Float
    `add` from Borrowed to Owned in its interface.
  - A worker's Float position keeps the wrapper's mode.
- **Raw words at borrowed positions.** LIR's guard for a borrowed argument
  (`dup_guarded_borrowed_call_args`) skips raw words, since a raw Float
  at a borrowed position has nothing to count. Without the skip, nbody
  counted a double's bits as a pointer and crashed.
- **The instructions.** The four binary operations are one `FBin { op }`.
  The dead `TagFloat` and `UntagFloat` are gone.
- **A raw capture across a yield.**
  - `cont_split` boxed every raw capture as a tagged Int, which would
    corrupt a Float. `YieldCont.boxed` now carries the kind, and a Float
    goes through `BoxFloat` and `UnboxFloat`.
  - `flux_make_closure` retains each capture, so the yield drops the box
    it made (`9f495f2d`). A multi-shot continuation on `llvm_heap` showed
    the leak.
- **The invoke split.** `split_at_invoke` copied a call's result with
  `add`, which is invalid for `double`. A double result is copied with a
  bitcast instead.
- **Drop insertion's result temporary.**
  - A full call of a worker with a raw result now has a raw temporary
    (`BorrowRegistry.raw_results`, `result_rep` in `insert.rs`).
  - Before, a Float result was boxed into a uniform temporary and unboxed
    again, and the box leaked. KI-161's test found it.
  - The map holds Int results too, so 0209's leftover, an Int boxed and
    unboxed once a call, is gone.
  - A primop that gives a raw Float has a raw temporary too. `-2.5` in a
    function's tail is a generic `Neg` of a literal, a box, and the
    worker's `UnboxFloat` of it was held boxed again. The gate's heap
    parity found it in `arith_float_identities_ki200.flx`, which the
    suite runs on `vm, llvm` only.
- **The VM's counts.** Boxing runs for the VM too, so on the Float
  fixtures the Aether that the VM compiles has the new box and unbox
  nodes. `core_size` grows by up to 12%, and the VM runs up to 4 more
  instructions, while drops and dups fall. `verify` takes
  `--accept-metrics` for it.
- No cache key moves. With `FLUX_BUILD_ID` pinned, the 40 `lib/Flow`
  interfaces are byte-identical to the base's.
- `-g` keeps workers, and the debugger suites pass. As with 0209, a line
  that only returns a raw Float has no code of its own, so a breakpoint
  there binds to the next line.

**The census.**
- `lib/Flow` has 36 workers. The 16 with a `double` position are all in
  `Flow.Math`: `sqrt`, `exp`, `log`, the trigonometric and hyperbolic
  functions, `floor`, `ceil`, `round` and `truncate`.
- The benchmark programs have 100 workers of their own, in 34 of 51. The
  10 with a `double` position are all in nbody.

**nbody** at 250,000 steps, with `-O` on an Apple M5 Pro, hyperfine -N, 2
warmups and 10 runs:

| Build | Wall mean | Min | Instructions | Cycles | Allocations a step |
|:---|---:|---:|---:|---:|---:|
| Before (the prototype's A0) | 534.1 ms | 523.9 ms | 18.07 G | 2.38 G | 440 |
| The prototype's W | 52.0 ms | 50.7 ms | 1.63 G | 0.23 G | 40 |
| S1 | 54.9 ms | 52.8 ms | 1.48 G | 0.23 G | 40 |

- S1's run started at a load average of 4. Its cycles equal W's, and it
  retires fewer instructions.
- OCaml takes 18.1 ms, so S1 is within the T14 card's target of 3× OCaml
  (56 ms).
- The energies match the Rust port's at 250,000 steps, and the VM's at
  1,000.

### S2 as built
[s2-as-built]: #s2-as-built

On `bench/perf-gaps`, these commits:
- the tests (`0df33fe5`);
- the table of raw fields (`b6817aa0`);
- the runtime's readers and lldb (`fcfa5d81`);
- LIR and the emitter (`549f23d9`);
- boxing and `JsonFloat` (`d11a9020`).

The design is as written above, with these differences:

- **The table is seeded like the tags.** LIR and Aether see only their own
  module's `Data` items, but a constructor can be imported. So
  `Compiler::native_constructor_raw` is filled in the walk that seeds
  `native_constructor_tags`, over every module's AST, and handed to
  explicit boxing, workers and LIR (`AetherProgram.constructor_raw`,
  `LirProgram.constructor_raw`). One rule, `raw_float_fields` in
  `src/core/mod.rs`, computes it:
  - the field must be written `Float`, so a type alias of `Float` is not
    raw;
  - when two declarations of one constructor name disagree, the name gets
    no raw fields. Tags are keyed by name too, and taking the first would
    read one module's `Circle(Int)` as raw;
  - a single module with no seeding, as in unit tests, reads its own
    items.

  The VM's lowering gets an empty table, so the Aether the VM compiles
  doesn't change. `--metrics` counts the Aether that `--dump-aether`
  shows (`program_metrics`), which takes the full table. So the VM's
  counts move where a program's own code reads a raw field. In
  `json_derived_codecs.flx`, `ToString(r)` on `Circle(r)` now boxes `r`
  once: `core_size` grows by 3 and `aether_drops` by 1, on `vm` and
  `vm_opt` alike. `verify` takes `--accept-metrics` for it.
- **Reuse writes no header.** Reuse only ever overwrites a cell with the
  same constructor (`reuse.rs` requires `tag == pat_tag`), so the cell's
  `scan_fsize` is already right. `write_over_cell` writes the same packed
  count word, and its `release_old` skips raw fields. The fixture's
  "reuse between two constructors with different raw counts" can't occur.
- **`JsonFloat` is raw in C.** `JsonFloat(Float)` (`lib/Flow/Json.flx`)
  gets a raw field, and the C parser builds it. `json_make_float` writes
  the bits, scan 0 and `raw` = 1, and the stringifier reads them back. The
  other C builders write `raw` = 0, as planned.
- **Statics.** A constant constructor with a Float literal field is static
  for the first time. `StaticWord::Raw` holds the bits, and the static
  header's scan and count word come from the layout.
- **Drop specialisation is unchanged.** Boxing gives a wildcard at a raw
  position a minted `FloatRep` binder, so drop specialisation never names
  a raw field as a counted word.
- **The Core path.** LIR lowered straight from Core (tests only) reads
  every value as uniform, so it boxes a raw field when it binds it.
- **`MakeCtor` carries `raw`**, the count of trailing raw fields, in place
  of the always-empty `field_reps`.
- **The LIR verifier** checks `MakeCtor`'s positions and `MatchCtor`'s
  binders against `raw`. A `Store` may carry a raw Float, never a raw Int
  (`Rep::Stored`).
- **Debug info** gives the count word two u16 members, `count` and `raw`,
  and types a raw field `FluxFloat`.
- **Equality.** `flux_rt_eq` requires equal counts and equal `raw`
  halves, and compares raw fields as doubles, as the VM does. It still
  returns true at once when both sides are one object, so natively a cell
  holding a NaN equals itself. That was true of boxed Floats before S2.
  It is KI-266, filed separately, and its fixture skips the native ways.
- **Interfaces.** With `FLUX_BUILD_ID` pinned, 39 of the 40 `lib/Flow`
  interfaces are byte-identical to S1's. In `Flow.Json`,
  `Encode<Float>.encode` takes its parameter Borrowed, not Owned, since
  the Float is unboxed into `JsonFloat`'s raw field, not moved into a box.
- No cache key moves.
- **Heap parity** over `tests/parity` and `examples/aether` is unchanged
  from S1's run: the same two KI-234 and KI-235 mismatches and the same
  leaks. The new `json_float_raw_field.flx` leaks 12 blocks, within the
  bound of KI-209, which the other Json fixtures already show.

**The census.** `lib/Flow` has one constructor with raw fields,
`JsonFloat` with 1. The benchmark programs have one, nbody's `Body` with
all 7.

**nbody** at 250,000 steps, with `-O` on an Apple M5 Pro, hyperfine -N, 3
warmups and 20 runs:

| Build | Wall mean | Min | Instructions | Cycles | Allocations a step |
|:---|---:|---:|---:|---:|---:|
| S1 | 54.8 ms | 52.8 ms | 1.48 G | 0.23 G | 40 |
| The prototype's F | 19.8 ms | | 0.64 G | 0.09 G | 10 |
| S2 | 19.7 ms | 18.9 ms | 0.59 G | 0.08 G | 10 |
| OCaml 5.5.2 | 18.1 ms | | 0.51 G | 0.08 G | |

- The run started at a load average of 8, though no other heavy process
  was running. S1 and S2 were timed side by side.
- S2 retires fewer instructions than F, and the same cycles as OCaml. The
  debug-heap test counts 10 allocations a step, the ten `Body` cells.
- The energies match the Rust port's at 250,000 steps, and the VM's at
  1,000.

## Drawbacks
[drawbacks]: #drawbacks

- **More to enforce.** Boxing, its checker and the LIR verifier get a second
  raw kind.
- **S2 changes the cell layout,** which the C runtime, lldb and the
  debug-heap tests read. Every reader of the count word has to change at
  once. A reader that is missed misprints a raw field, or compares it as a
  word.
- **The trailing-run rule misses mixed constructors** whose Float fields
  aren't last, such as `Particle(Float, Float, String)`.
- **Polymorphic containers keep their boxes.** A `List<Float>` or an
  `Array<Float>` holds boxes, and generic code over Floats, such as
  `List.map` or `fold`, gains nothing.
- **One more function per Float worker,** as in 0209.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **NaN-boxing.** Make every word a double, with Ints and pointers in the
  NaN space. Rejected: it changes every value's representation, every
  pointer test and the 63-bit Int (KI-039), in both runtimes' views of a
  native value.
- **Koka's packed doubles.** Koka's default on 64-bit (`KK_BOX_DOUBLE64`,
  strategy A1) keeps a double with a small enough exponent inside the
  63-bit value word, and boxes the rest. Rejected for Flux: an odd word is
  an Int to the runtime.
  - Polymorphic arithmetic tests bit 0 (`flux_add`,
    `src/llvm/codegen/arith.rs:36-41`).
  - Printing and equality also decide from the word alone.

  Koka has no such generic functions, so it can choose the encoding from
  the static type.
- **OCaml's whole-block rule.** Flatten only constructors whose fields are
  all `Float`, with a new object tag. That covers nbody, but
  `Named(String, Float)` gets nothing. A new object tag would also need
  every match to accept it, since matches test the object tag before the
  constructor tag (`match.isadt`, `src/lir/emit_llvm.rs:3793`). The
  trailing run includes the all-Float case and needs no new tag.
- **Reordering, pointers first** (Koka, Lean, GHC). This is the general
  layout. Flux's generic printer and equality would need each
  constructor's permutation at run time. It is a future possibility.
- **Let LLVM remove the boxes.** A box is allocated through the runtime
  heap and freed through a count, so LLVM can't sink or delete it. A
  prototype that only inlines the box calls is variant L's code with the
  boxes kept: 150 ms.
- **S1 only.** S1 meets the card's target at 52 ms, 2.9× OCaml. S2 is
  proposed because it removes the remaining 30 boxes a step for a change
  that the existing scan count mostly carries.

## Prior art
[prior-art]: #prior-art

Read from the sources, cloned at Koka `v3.2.9`, OCaml `5.5.2` and Lean 4
`4b2ed5c7`. GHC is from its documentation, not read at a tag.

- **Koka.**
  - A heap block is a header, `scan_fsize` boxed fields, then raw bytes
    (`kklib/include/kklib.h:245`). The header holds `scan_fsize`
    (`kklib.h:136-141`), and release walks only those fields
    (`kklib/src/refcount.c:52-72`, `:220`).
  - `float64` is a value type of 8 raw bytes (`src/Kind/Repr.hs:127-145`).
  - `orderConFields` (`src/Kind/Repr.hs:175-218`) puts a constructor's
    scanned fields first, in source order, and its raw fields after them,
    sorted by alignment. The C backend passes the scan count to allocation
    (`src/Backend/C/FromCore.hs:520-530`, `:674`).
  - In a polymorphic position, a double is packed into the value word when
    its exponent fits, and is otherwise a heap box with `scan_fsize` 0
    (`kklib/include/kklib/box.h:25-46`, `kklib/src/box.c:273-355`).
  - Koka has no generic runtime print, equality or hash.
- **OCaml.**
  - A record whose fields are all floats is `Record_float`
    (`typing/typedecl.ml:462-472`, `typing/types.mli:593`). It is stored as
    a flat block with `Double_array_tag` (`runtime/caml/mlvalues.h:386`,
    `asmcomp/cmmgen.ml:778`). A record that mixes floats with other fields
    boxes each float.
  - The generic functions test the tag: `runtime/compare.c:239`,
    `runtime/hash.c:217`.
  - Across calls, a float is unboxed only by a peephole on `let` and join
    points (`asmcomp/cmmgen.ml:251-345`, `:1256`). Ordinary arguments and
    results stay boxed.
- **Lean 4.**
  - A constructor object holds pointer fields, then `USize` fields, then
    scalars by size (`src/Lean/Compiler/IR/Basic.lean:149-166`; the order
    is in `src/Lean/Compiler/LCNF/ToImpureType.lean`, `fillCache`). A
    `float` is an 8-byte scalar. Release walks only the object fields
    (`src/runtime/object.cpp:430-437`).
  - `ExplicitBoxing.lean` inserts `box`/`unbox` at polymorphic positions
    and makes `_boxed` wrappers for functions with scalar parameters
    (`src/Lean/Compiler/LCNF/ExplicitBoxing.lean:34-87`, `:145-151`). A
    boxed float is always a heap allocation (`src/include/lean/lean.h:3409`).
    Flux's explicit boxing follows Lean's already (0209).
- **GHC.**
  - `Double#` is unlifted.
  - Worker/wrapper with strictness and CPR analysis passes strict `Double`
    arguments and results as `Double#`.
  - A strict `{-# UNPACK #-}` field, unboxed by default for small fields,
    stores the raw double in the constructor. Info tables put pointer words
    before non-pointer words.
- **Flux.** Proposal 0209's workers, which S1 extends to Float positions,
  and the `scan_fsize` prefix scan, which S2 uses.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

All three are resolved by the stages as built.

- **Interfaces.** Whether S1 keeps every module interface byte-identical.
  The proposal requires it, and S1 checks it.
  - *Resolved.* S1 kept all 40 `lib/Flow` interfaces byte-identical. S2
    kept 39; `Flow.Json`'s `Encode<Float>.encode` now borrows its
    parameter, since the Float goes into a raw field rather than a box
    ([S2 as built](#s2-as-built)).
- **Imported types.** Whether every module that matches or builds a
  constructor sees its `Data` declaration in Core. LIR's tag numbering
  assumes it does (`collect_constructor_tags`). S2 checks it with a type
  declared in one module and matched in another, before relying on it.
  - *Resolved.* It doesn't: LIR and Aether see only their own module's
    `Data` items. S2 computes the raw fields in the walk that seeds the
    constructor tags, over every module, and hands the table to boxing,
    workers and LIR ([S2 as built](#s2-as-built)).
- **The census.** How many Float workers, and how many constructors with raw
  fields, `lib/Flow` and the benchmarks have. Each stage reports one.
  - *Resolved.* Float workers: 16 in `lib/Flow` (all `Flow.Math`) and 10
    in the benchmarks (all nbody) ([S1 as built](#s1-as-built)).
    Constructors with raw fields: one in `lib/Flow`, `JsonFloat` with 1,
    and one in the benchmarks, nbody's `Body` with all 7
    ([S2 as built](#s2-as-built)).

## Future possibilities
[future-possibilities]: #future-possibilities

- **Reordered fields.** Raw Float fields anywhere in a constructor, with a
  per-constructor permutation the runtime's printer and equality read.
- **Flat Float arrays.** `Array<Float>` as raw doubles with a scan count of
  0, as OCaml's float arrays are.
- **Cross-module Float workers.** These come with 0209's S2, through an
  interface field.
- **Raw Bool positions,** 0209's other S3 item.
