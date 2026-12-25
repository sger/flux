# Flow Examples

Examples for the Flow standard library (`import Flow except [...]`, `Flow.name(...)`, and directive diagnostics).

## Valid examples

- `base_directives_ok.flx`
- `base_shadowing_ok.flx`
- `all_phase3.flx` (aggregated smoke example)

Run with VM:

```bash
cargo run -- tests/programs/flow/base_directives_ok.flx
cargo run -- tests/programs/flow/base_shadowing_ok.flx
cargo run -- tests/programs/flow/all_phase3.flx
```

Run natively:

```bash
cargo native tests/programs/flow/base_directives_ok.flx
cargo native tests/programs/flow/base_shadowing_ok.flx
cargo native tests/programs/flow/all_phase3.flx
```

## Error examples

- `base_alias_error.flx` -> `E078`
- `base_unknown_member_error.flx` -> `E080`
- `base_duplicate_except_error.flx` -> `E079`
- `base_unknown_except_error.flx` -> `E080`

Run:

```bash
cargo run -- tests/programs/flow/base_alias_error.flx
cargo run -- tests/programs/flow/base_unknown_member_error.flx
cargo run -- tests/programs/flow/base_duplicate_except_error.flx
cargo run -- tests/programs/flow/base_unknown_except_error.flx
```
