//! Static and formatted text fragments used by CLI parsing and help output.

/// Returns the top-level help text shown by `flux --help`.
pub fn help_text() -> &'static str {
    "\
Flux CLI

Usage:
  flux <file.flx>
  flux run <file.flx>
  flux debug <file.flx> [--script <commands>]

Packages (in a directory holding a flux.toml):
  flux new <name> [--lib]     Create a package in a new directory
  flux init [--lib]           Create a package in the current directory
  flux build [--profile <name>] Compile the package and its dependencies
  flux run [--profile <name>]   Build and run the package
  flux test [--profile <name>]  Run the package's test_* functions
  flux check [--profile <name>] Report errors without running
  flux tree                   Print the resolved dependency graph
  flux add <name> --git <url> [--tag|--branch|--rev <ref>]
  flux add <name> --path <dir> | --version <req> [--dev]
  flux remove <name> [--dev]  Drop a dependency from flux.toml
  flux update [-p <name>]     Re-resolve dependencies and rewrite flux.lock
  flux publish [--dry-run]    Verify and package the current project
  flux metadata --format json Emit the resolved graph as JSON

Other:
  flux tokens <file.flx>
  flux bytecode <file.flx>
  flux lint <file.flx>
  flux fmt [--check] <file.flx>
  flux fix [--check] [--all] <file.flx>
  flux eval \"<expr>\"
  flux repl
  flux cache-info <file.flx>
  flux module-cache-info <file.flx>
  flux native-cache-info <file.flx>
  flux interface-info <file.flxi>
  flux clean [--deps] [--store] [<file.flx>]
  flux analyze-free-vars <file.flx>
  flux analyze-tail-calls <file.flx>
  flux parity-check <file-or-dir> [--ways vm,llvm] [--root <path> ...]
  flux <file.flx> --root <path> [--root <path> ...]
  flux run <file.flx> --root <path> [--root <path> ...]

Flags:
  --verbose          Show cache status (hit/miss/store)
  --quiet            Print only errors and what the program prints
  --explain-rebuild  Explain why package units were rebuilt
  --trace            Print VM instruction trace
  --trace-aether     Print Aether report plus backend/execution path, then run
  --test             Run test_* functions and report results
  --test-filter <s>  Only run tests whose names contain <s>
  --leak-detector    Print approximate allocation stats after run
  --no-cache         Disable bytecode cache for this run
  --deps             With `clean`: also remove downloaded git dependencies
  --offline          Resolve dependencies without network access
  --locked           Fail if `flux.lock` would change (for CI)
  --frozen           Both --offline and --locked
  --cache-dir <dir>  Override cache root (default: nearest Cargo.toml target/flux, else .flux/cache)
  --optimize, -O     Enable AST optimizations (desugar + constant fold)
  --no-optimize       Disable optimization, overriding the selected profile
  --profile <name>    Package profile: dev (default), release, or one from flux.toml
  --analyze, -A      Enable analysis passes (free vars + tail calls)
  --format <f>       Diagnostics format: text|json|json-compact (default: text)
  --max-errors <n>   Limit displayed errors (default: 50)
  --root <path>      Add a module root (can be repeated)
  --roots-only       Use only explicitly provided --root values
  --stats            Print execution analytics (parse/compile/execute times, module info)
  --pass-times       Print how long each compiler pass took, before the program starts.
                    Cached modules skip their passes; add --no-cache to time them all
  --prof             Print per-function profiling report (call counts, time, allocations)
  --strict           Enable strict type/effect boundary checks
  --debug, -g        Build debug information (locations, variables and types)
  --no-debug         Leave it out, overriding the selected profile
  --lto              Optimize a native program as a whole when it is linked (macOS only)
  --no-lto           Link without that, overriding the selected profile
  --all-errors       Show diagnostics from all phases (disable stage-aware filtering)
  --dump-repr        Print the backend representation contract summary and exit
  --dump-cfg         Lower to Flux CFG IR, print a readable dump, and exit
  --dump-core        Lower to Flux Core IR, print a readable dump, and exit
  --dump-core=debug  Lower to Flux Core IR, print a raw debug dump, and exit
  --dump-core=lowered  Print Core before any pass, with its types, and exit
  --dump-debug-info  Print each module's debug information and exit (implies -g)
  --dump-aether      Show Aether memory model report (per-function reuse/drop stats)
  --dump-aether=debug
                    Show detailed Aether debug report (borrow signatures, call modes, dup/drop, reuse)
  --dump-aether=plans
                    Write each function's ownership plan for the Lean checker in proofs/aether
  --native           Compile via Core IR -> LLVM text IR -> native binary (requires LLVM tools)
  --vm               Compile via the bytecode VM, overriding a package profile
  --emit-llvm        Emit LLVM IR text (.ll) to stdout (with --native)
  --emit-binary      Compile to native binary via opt + llc + cc (with --native)
  --debug-heap       Link the debug-heap runtime: a dup or drop of freed memory stops
                    the program, naming where it was allocated and freed (with --native)
  --leak-check       The debug heap, and at the end of the program name the blocks
                    nothing freed, with where each was allocated; exits 3 (with --native)
  -o <path>          Output path for --emit-llvm or --emit-binary
  -h, --help         Show this help message

Optimization & Analysis:
  --optimize         Apply transformations (faster bytecode)
  --analyze          Collect analysis data (free vars, tail calls)
  -O -A              Both optimization and analysis
"
}

/// Error shown when a package-only profile is supplied to a source-file run.
pub fn profile_source_error() -> &'static str {
    "Error: --profile applies to package commands (build, run, test, check), not to a source file."
}

/// Error shown when a native release profile is unavailable in this build.
pub fn profile_native_without_llvm(name: &str) -> String {
    format!(
        "Error: profile `{name}` selects the native backend, but this flux was built\n\
         without LLVM support.\n\
         help: rebuild the compiler with `cargo build --features llvm`\n\
         help: or build with `--profile dev`"
    )
}

/// Returns the `fmt` usage text shown when formatter arguments are missing.
pub fn fmt_usage() -> &'static str {
    "Usage: flux fmt [--check] <file.flx>"
}

/// Returns the `fix` usage text shown when the file is missing.
pub fn fix_usage() -> &'static str {
    "Usage: flux fix [--check] [--all] <file.flx>"
}

/// Returns the `fmt --check` usage text shown when the checked formatter path is missing.
pub fn fmt_check_usage() -> &'static str {
    "Usage: flux fmt --check <file.flx>"
}

/// Formats the error shown when a command expects a `.flx` source file.
pub fn expected_flx(path: &str) -> String {
    format!(
        "Error: expected a `.flx` file, got `{path}`. Pass a Flux source file like `path/to/file.flx`."
    )
}

/// Formats the error shown when a command expects a `.flxi` interface file.
pub fn expected_flxi(path: &str) -> String {
    format!(
        "Error: expected a `.flxi` file, got `{path}`. Pass a Flux interface file like `path/to/module.flxi`."
    )
}

/// Formats the error shown when the CLI receives an unknown command token.
pub fn unknown_command(command: &str) -> String {
    format!(
        "Error: unknown command or invalid input `{command}`. Pass a `.flx` file or a valid subcommand."
    )
}

#[cfg(test)]
mod tests {
    use super::{
        expected_flx, expected_flxi, fmt_check_usage, fmt_usage, help_text, unknown_command,
    };

    #[test]
    fn help_text_mentions_core_commands_and_flags() {
        let text = help_text();

        assert!(text.contains("flux run <file.flx>"));
        assert!(text.contains("--dump-core"));
        assert!(text.contains("--format <f>"));
        assert!(text.contains("--profile <name>"));
    }

    #[test]
    fn expected_flx_message_mentions_bad_path_and_example() {
        let message = expected_flx("bad.txt");

        assert!(message.contains("bad.txt"));
        assert!(message.contains("file.flx"));
    }

    #[test]
    fn expected_flxi_message_mentions_bad_path_and_example() {
        let message = expected_flxi("bad.txt");

        assert!(message.contains("bad.txt"));
        assert!(message.contains("module.flxi"));
    }

    #[test]
    fn fmt_usage_messages_match_cli_contract() {
        assert!(fmt_usage().contains("flux fmt"));
        assert!(fmt_check_usage().contains("--check"));
    }

    #[test]
    fn unknown_command_message_mentions_bad_token() {
        let message = unknown_command("wat");

        assert!(message.contains("wat"));
        assert!(message.contains("valid subcommand"));
    }
}
