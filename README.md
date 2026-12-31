<h1 align="center">
  <img src="docs/assets/flux-banner.png" alt="Flux" width="640">
</h1>

<p align="center">
  <a href="https://github.com/sger/flux/actions/workflows/ci.yml"><img src="https://github.com/sger/flux/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/rust-2024%20edition-orange.svg" alt="Rust 2024"></a>
  <a href="#project-status"><img src="https://img.shields.io/badge/status-experimental-yellow.svg" alt="Status: experimental"></a>
</p>

**Flux is an experimental, pure functional language with type inference and algebraic
effects. It has two backends, a bytecode VM and an LLVM native compiler, that share one
frontend.**

Flux began as a project for learning how compilers work. It borrows ideas from four
languages: purity and type inference from [Haskell](https://www.haskell.org/), effects from
[Koka](https://koka-lang.github.io/koka/doc/index.html), readable error messages from
[Elm](https://elm-lang.org/), and syntax and tooling from [Rust](https://www.rust-lang.org/).

```flux
// Types are inferred. Effects are tracked. Pattern matching is exhaustive.
type Shape = Circle(Float) | Rect(Float, Float)

fn area(s) {
    match s {
        Circle(r)    -> 3.14159 * r * r,
        Rect(w, h)   -> w * h,
    }
}

fn main() with IO {
    let shapes = [Circle(2.0), Rect(3.0, 4.0)]
    let total  = fold(map(shapes, area), 0.0, \(acc, a) -> acc + a)
    print("total area = " + to_string(total))   // "total area = 24.56636"
}
```

---

## Features

- **Type inference.** Most code needs no type annotations, and everything is still checked
  at compile time. Flux uses Hindley–Milner inference with type classes, and checks that
  every `match` covers all cases.
- **Algebraic effects.** You declare an effect with `effect`, use it with `perform`, and
  decide what it does with `handle`. State, logging, async and I/O all work this way. A
  function that takes another function can pass its effects along, whatever they are.
- **Purity by default.** A function that does I/O says so in its signature, as in
  `fn main() with IO`. Without that, the compiler rejects the I/O.
- **Two backends.** Programs run on a bytecode VM or compile to native code through LLVM.
  The `parity-check` command runs a program on both and compares the output.
- **Readable errors.** Each error has a code, shows the source it's about and, where
  possible, suggests a fix.
- **Async and concurrency.** Flux has lightweight fibers, scopes that wait for the fibers
  they start, channels and timeouts, along with helpers such as `both`, `race` and
  `first_of`.
- **Packages.** Flume, the package manager, is part of the `flux` command and is written in
  Flux.
- **Editor support.** A language server provides completion, hover, go to definition, rename
  and more. There's also a debugger and an extension for VS Code.

## Quick start

You need Rust 1.100.1. If you use [rustup](https://rustup.rs), it installs that version the
first time you build.

```sh
git clone https://github.com/sger/flux.git
cd flux

# Run a program on the VM, the default backend
cargo run -- examples/guide/fibonacci.flx

# Run the test_* functions in a file
cargo run -- --test examples/tests/array_test.flx
```

The native backend is optional and needs LLVM. CI uses LLVM 18. This command builds Flux
with the native backend and runs a program with it:

```sh
cargo native examples/guide/factorial.flx
```

To install the `flux` command:

```sh
cargo install --path .
flux examples/guide/fibonacci.flx
```

Add `--features llvm` to the install command to include the native backend.

To start a project of your own:

```sh
flux new hello
cd hello
flux run
```

## A tour of the language

**Algebraic effects.** Declare an effect, perform it, and handle it. The handler receives
`resume`, which continues the program from the point where the effect was performed:

```flux
effect Audit {
    log: String -> Int
}

fn audited_value() -> Int with Audit {
    perform Audit.log("started") + 1
}

fn main() with IO {
    let value = audited_value() handle Audit {
        log(resume, message) -> resume(len(message))
    }
    print("audit_value=" + to_string(value))   // "audit_value=8"
}
```

**Structured concurrency.** `both` runs two functions at the same time and waits for both
results. The results come back in the order you wrote the functions, not the order they
finished:

```flux
import Flow.Async exposing (..)

fn left()  -> Int with Async { sleep(60); 10 }   // slow on purpose
fn right() -> Int with Async { sleep(20); 20 }   // fast; finishes first

fn body() -> (Int, Int) with Async {
    both(left, right)   // result is (left, right) regardless of finish order
}

fn main() with IO {
    let pair = run_async(body)
    print("left = "  + to_string(pair.0))   // "left = 10"
    print("right = " + to_string(pair.1))   // "right = 20"
}
```

**Records, pipes and pattern matching.** `|>` passes a value to the next function, and
`match` handles each case:

```flux
data Student { Student { name: String, score: Int } }

fn passed(s: Student) -> Bool {
    s.score >= 60
}

fn grade(grades, name) {
    match grades[name] {
        Some(letter) -> name + ": " + letter,
        None         -> name + ": not found",
    }
}

fn main() with IO {
    let students = [
        Student { name: "Alice", score: 92 },
        Student { name: "Bob", score: 48 },
    ]
    let names = students |> filter(passed) |> map(\s -> s.name)
    print(names)                               // ["Alice"]

    let grades = {"Alice": "A", "Bob": "F"}
    print(grade(grades, "Alice"))              // "Alice: A"
    print(grade(grades, "Carol"))              // "Carol: not found"
}
```

For more, see the programs in [`examples/`](examples/). Good places to start are
[`guide/`](examples/guide/), [`effects/`](examples/effects/),
[`guide_async/`](examples/guide_async/) and [`http/`](examples/http/).

## CLI

| Command | What it does |
| --- | --- |
| `flux <file>` or `flux run <file>` | Run a program on the VM |
| `flux run --native <file>` | Compile a program to native code and run it |
| `flux --test <file>` | Run the `test_*` functions in a file |
| `flux new <name>` | Create a package |
| `flux build`, `flux run`, `flux test` | Build, run or test the package in this directory |
| `flux add <name>` | Add a dependency to the package |
| `flux repl` | Start an interactive session |
| `flux debug <file>` | Debug a program |
| `flux fmt <file>` | Format a file |
| `flux lint <file>` | Check a file for common problems |
| `flux fix <file>` | Fix the mistakes in a file that have one right correction |
| `flux parity-check <file or dir>` | Check that both backends give the same output |
| `flux clean` | Remove cached build files |

`--native` and `parity-check` need a `flux` built with `--features llvm`. Run `flux --help`
for all the commands and flags.

## Architecture

Both backends share the same frontend and the same intermediate representation, Core:

```
Source → syntax/ (lexer, parser, module graph) → AST
       → HM inference (ast/type_infer + types/)
       → core/   (the only semantic IR)
       → aether/ (reference counting, reuse and ownership)
       ├── cfg/ → compiler/ → bytecode/ → vm/        (VM backend)
       └── lir/ → llvm/                              (native backend)
```

A program's meaning is settled in Core. After that, `cfg/` is used only by the VM and `lir/`
only by the native backend.
[`docs/internals/compiler_architecture.md`](docs/internals/compiler_architecture.md)
describes the design in full.

## Workspace layout

The repository is a Cargo workspace with four members:

- **`flux`**, at the root: the compiler, the VM, the native backend and the `flux` command.
- **[`crates/flux-lsp`](crates/flux-lsp/)**: the language server. It uses the compiler's own
  parser and type inference.
- **[`crates/flux-dap`](crates/flux-dap/)**: the debug adapter that VS Code uses to debug Flux
  programs.
- **[`xtask`](xtask/)**: the repository's development commands, run with `cargo xtask`.

The standard library is in [`lib/Flow/`](lib/Flow/) and the C runtime for native programs is
in [`runtime/c/`](runtime/c/). [`proofs/`](proofs/) holds the Lean models, which are not
part of the Cargo build.

The VS Code extension is in [`editors/vscode/`](editors/vscode/), and its
[README](editors/vscode/README.md) explains how to install it. To rebuild it, run
`scripts/rebuild-vsix.sh`, or `scripts/rebuild-vsix.ps1` on Windows.

## Development

[CI](.github/workflows/ci.yml) runs these checks. The tests need
[`cargo-nextest`](https://nexte.st/):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test-all
cargo test --workspace --all-features --doc
```

`cargo test-all` needs LLVM. While you work, `cargo test-fast` runs only the main package's
tests and doesn't need it.
[`TESTING.md`](TESTING.md) describes the other test commands, and
[`tests/README.md`](tests/README.md) explains where each kind of test goes.

Run these two commands once in each clone:

```sh
git config core.hooksPath .githooks
git config blame.ignorerevsfile .git-blame-ignore-revs
```

The first turns on the git hooks, which check formatting, the test layout and the commit
message before each commit, and run clippy before each push. The second makes `git blame`
skip commits that only changed formatting.

- **Commit messages** follow
  [`docs/internals/commit_messages.md`](docs/internals/commit_messages.md).
- **Snapshot tests** use [`insta`](https://insta.rs/). Run `cargo insta review` to look at the
  changes and accept them.
- **Before a change merges**, run `cargo xtask verify <tag> --base main`.
  [`docs/internals/verification.md`](docs/internals/verification.md) explains what it checks
  and what to do when a check fails.
- **Some of the compiler's rules have a Lean model** in [`proofs/`](proofs/README.md). You
  need it only if you change one of those rules, such as the ones in `src/aether/verify.rs`.
- **The changelog**, [`CHANGELOG.md`](CHANGELOG.md), is written at release time from the
  descriptions of the merged pull requests.
- **To debug the compiler itself**, you need a build with full debug information.
  [`TESTING.md`](TESTING.md#debugging-the-compiler-itself) has the command.
- **If you use an LLM or a coding agent**, read the [LLM usage policy](docs/llm_policy.md)
  first. Agents follow [`AGENTS.md`](AGENTS.md).

## Documentation

- [`docs/guide/`](docs/guide/): the language guide. Start with
  [Getting Started](docs/guide/01_getting_started.md).
- [`lib/Flume/README.md`](lib/Flume/README.md): how to use the package manager.
- [`docs/internals/`](docs/internals/): how the compiler works.
- [`docs/known_issues.md`](docs/known_issues.md): known bugs and limitations.
- [`docs/proposals/`](docs/proposals/): design proposals for the language and the compiler.
- [`docs/roadmaps/`](docs/roadmaps/): the plan for each version.

## Project status

Flux is **experimental**. The latest release is `v0.0.7`, and `v0.0.8` is in development. The
language, the libraries and the compiler still change without notice, so use Flux to learn
and experiment, not in production.

## License

[MIT](LICENSE) © Spiros Gerokostas
