# How a call to a builtin is resolved

A primop is an operation the compiler implements itself, such as `print`, `read_file` or
`array_len`. Everything else in the standard library is ordinary Flux code in `lib/Flow/`. This page
says which one a bare call like `foo(x)` reaches when both a primop and a definition are called
`foo`.

## The rule

**A definition in scope wins over a primop.** A call `foo(a, b)`, where `foo` is a plain name,
compiles to an ordinary call if `foo` is any of these:

- a library function that an `import ... exposing` or the prelude has made available as `foo`;
- a local, a function or a global;
- inside `module M`, another member of `M`.

Only when it is none of them does the compiler look for a primop called `foo` that takes this number
of arguments, and emit `OpPrimOp`. The code is `try_emit_primop_call` in
`src/compiler/expression.rs`, and `tests/flux/module_local_shadowing.flx` tests it.

Module members need their own check because they are stored under their full name, `M.foo`, so
looking up `foo` doesn't find them.

A module that defines its own `foo` can still call the primop by its full name,
`Flow.Primops.foo`, if `lib/Flow/Primops.flx` declares it.

`list(a, b, c)` is a special case. It takes any number of arguments, so it isn't in the primop table.
It builds a list directly, unless the program defines its own `list`.

## Primops with effects

A primop with an effect, such as `print` or `read_file`, isn't called directly. An earlier pass,
`src/ast/route_effectful_primops.rs`, turns `read_file(p)` into `perform FileSystem.read_file(p)`,
so that a program can handle the effect itself. The same rule applies there: if the program defines
its own `read_file`, the call is left alone.

## Where primops are defined

- `CorePrimOp` in `src/core/mod.rs` lists them. `CorePrimOp::from_name` maps a name and a number of
  arguments to a primop.
- `lib/Flow/Primops.flx` declares the ones that programs can call by name, with their types and
  effects.
- [Proposal 0164](../proposals/implemented/0164_internal_primop_contract_and_stdlib_surface.md)
  explains what should be a primop and what should be library code.
