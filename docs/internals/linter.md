# Linter

> Source: `src/syntax/linter.rs`

`flux lint` parses one file and prints warnings about its style and structure. It doesn't check
types.

```bash
cargo run -- lint examples/guide/variables.flx
```

Warnings don't change the exit code: it is 0 even when there are some.

`flux fix` acts on two of them: it removes an import (`W003`) and renames a variable to start with `_`
(`W001`). The linter doesn't look at types or instances, so `flux fix` checks each one first. See
[Suggestions and `flux fix`](diagnostics.md#suggestions-and-flux-fix).

## The warnings

| Code | Warns about |
|---|---|
| `W001` | a variable that is never used |
| `W002` | a parameter that is never used |
| `W003` | an import that is never used |
| `W004` | a name that hides one from an outer scope |
| `W005` | a function name that isn't `snake_case` |
| `W006` | a module name in an import that isn't `UpperCamelCase` |
| `W007` | a function that is never called |
| `W008` | code after a `return` |
| `W009` | a function longer than 50 lines |
| `W010` | a function with more than 5 parameters |
| `W011` | a function with a cyclomatic complexity above 10 |
| `W012` | a function nested more than 4 levels deep |
| `W013` | `+` between effects in a `with` clause where `,` is meant |

A name that starts with `_` never gets `W001`, `W002`, `W003` or `W007`.

`src/ast/complexity.rs` works out the numbers for `W011` and `W012`. Complexity starts at 1. Each `if`
adds 1, and each `match` adds its number of arms minus 1. Each `if` or `match` inside another adds a
level of nesting.

## How it works

`Linter` is an AST [visitor](visitor_pattern_guide.md). It keeps a stack of scopes. Each scope maps a
name to where it was defined and whether it has been used. When a scope ends, the names that weren't
used become warnings.

`Linter::new(file, interner).lint(&program)` returns the warnings as `Diagnostic`s, which are printed
the same way as compiler errors.

## Adding a warning

1. Take the next free `W` code.
2. Do the check in the `visit_*` method for the node, and report it with `push_warning`.
3. Add a test, and a row to the table above.
