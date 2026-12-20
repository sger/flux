//! The benchmarks `cargo xtask bench` knows, the sizes it runs them at, and
//! the groups they belong to.
//!
//! Every program, the Flux one and each port, takes its workload size as
//! its first argument. The smoke size keeps a VM run to a few seconds; the
//! full size (`--full`) gives a native run of 100 ms or more, so process
//! startup is a small part of what is timed, as nofib's fast and slow modes
//! do.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Core,
    Extended,
    /// Programs written with effect handlers, from effect-handlers-bench and
    /// Koka's suite.
    Effects,
    /// Programs from nofib and the Benchmarks Game, added in Phase 4.
    Classic,
    /// Programs that pass values between fibers over channels, added in
    /// Phase 5.
    Runtime,
}

pub struct Benchmark {
    pub name: &'static str,
    pub title: &'static str,
    /// The `<!-- <tag>-report:start -->` marker in `benchmarks/README.md`.
    pub tag: &'static str,
    pub group: Group,
    pub smoke: &'static str,
    pub full: &'static str,
    /// Whether the program has a direct-style twin,
    /// `benchmarks/flux/{name}_direct.flx`: the same computation without
    /// effect handlers, timed beside it for the effect overhead.
    pub twin: bool,
}

impl Benchmark {
    pub fn flux_program(&self) -> String {
        format!("benchmarks/flux/{}.flx", self.name)
    }

    pub fn flux_twin(&self) -> Option<String> {
        self.twin.then(|| format!("benchmarks/flux/{}_direct.flx", self.name))
    }

    /// The program, then its direct-style twin if it has one.
    pub fn flux_programs(&self) -> Vec<String> {
        std::iter::once(self.flux_program()).chain(self.flux_twin()).collect()
    }

    /// The size every program of this benchmark is run with.
    pub fn size(&self, full: bool) -> &'static str {
        if full { self.full } else { self.smoke }
    }

    /// A runtime program runs its fibers on one worker, so its ports run on
    /// one core: Erlang and Elixir get one scheduler, and the Go ports set
    /// `GOMAXPROCS` themselves.
    pub fn one_core(&self) -> bool {
        self.group == Group::Runtime
    }

    /// The Haskell sources name a benchmark with dashes.
    pub fn haskell_source(&self) -> String {
        format!("benchmarks/haskell/{}.hs", self.name.replace('_', "-"))
    }

    /// Koka reads an underscore in a file name as a module path separator,
    /// so its sources name a benchmark with dashes too.
    pub fn koka_source(&self) -> String {
        format!("benchmarks/koka/{}.kk", self.name.replace('_', "-"))
    }

    /// `rbtree_del` is the Elixir module `Bench.RbtreeDel`.
    pub fn elixir_module(&self) -> String {
        self.name
            .split('_')
            .map(|part| {
                let mut chars = part.chars();
                chars.next().map_or(String::new(), |c| c.to_ascii_uppercase().to_string())
                    + chars.as_str()
            })
            .collect()
    }
}

const fn bench(
    name: &'static str,
    title: &'static str,
    tag: &'static str,
    group: Group,
    smoke: &'static str,
    full: &'static str,
) -> Benchmark {
    Benchmark { name, title, tag, group, smoke, full, twin: false }
}

/// An effects benchmark; `twin` says it has a direct-style twin.
const fn effect_bench(
    name: &'static str,
    title: &'static str,
    tag: &'static str,
    twin: bool,
    smoke: &'static str,
    full: &'static str,
) -> Benchmark {
    Benchmark { name, title, tag, group: Group::Effects, smoke, full, twin }
}

// Sizes measured on an Apple M5 Pro: smoke runs take 0.5–2.5 s on the VM,
// full runs 0.1–2 s natively. The programs' own defaults, used when no size
// is given, are the sizes the suite was first written with.
pub const BENCHMARKS: &[Benchmark] = &[
    bench("binarytrees", "Binary Trees", "binarytrees", Group::Core, "12", "21"),
    bench("cfold", "Constant Folding", "cfold", Group::Core, "16", "20"),
    bench("deriv", "Symbolic Differentiation", "deriv", Group::Core, "8", "10"),
    bench("nqueens", "N-Queens", "nqueens", Group::Core, "11", "13"),
    bench("qsort", "Quicksort", "qsort", Group::Core, "48", "96"),
    bench("rbtree_del", "Red-Black Tree Delete", "rbtree-del", Group::Core, "50000", "1000000"),
    bench("nbody", "N-Body", "nbody", Group::Core, "20000", "250000"),
    bench("tak", "Takeuchi", "tak", Group::Core, "27", "33"),
    bench("rbtree_ck", "Red-Black Tree", "rbtree-ck", Group::Extended, "50000", "1000000"),
    bench("rbtree", "Red-Black Tree Insert", "rbtree", Group::Extended, "50000", "1000000"),
    bench(
        "rbtree2",
        "Red-Black Tree Insert BigInt",
        "rbtree2",
        Group::Extended,
        "50000",
        "1000000",
    ),
    bench("sfib", "Wrapping Fibonacci", "sfib", Group::Extended, "5000000", "200000000"),
    bench(
        "rbtree_poly",
        "Red-Black Tree with Ord Keys",
        "rbtree-poly",
        Group::Extended,
        "50000",
        "1000000",
    ),
    // Koka's 1000 takes about 2.8 s natively, past the full size's 0.1-2 s.
    bench("lookup", "List Lookup", "lookup", Group::Extended, "3", "200"),
    bench("pyth", "Pythagorean Triples", "pyth", Group::Extended, "800", "4000"),
    bench("hamming", "Hamming Numbers", "hamming", Group::Extended, "20", "1000"),
    bench("exp3_8", "Peano Powers", "exp3-8", Group::Classic, "200", "15000"),
    bench("clausify", "Clausal Form", "clausify", Group::Classic, "10", "1000"),
    bench("lambda", "Lambda Interpreter", "lambda", Group::Classic, "40", "4000"),
    bench("life", "Game of Life", "life", Group::Classic, "200", "15000"),
    bench("knights", "Knight's Tour", "knights", Group::Classic, "128", "30000"),
    bench("boyer", "Boyer Rewriting", "boyer", Group::Classic, "4", "400"),
    bench("constraints", "Constraint Solvers", "constraints", Group::Classic, "2", "350"),
    bench("fannkuch_redux", "Fannkuch Redux", "fannkuch-redux", Group::Classic, "8", "10"),
    bench("spectral_norm", "Spectral Norm", "spectral-norm", Group::Classic, "200", "2000"),
    bench("mandelbrot", "Mandelbrot", "mandelbrot", Group::Classic, "280", "6000"),
    bench("fasta", "FASTA", "fasta", Group::Classic, "40000", "2500000"),
    bench("k_nucleotide", "K-Nucleotide", "k-nucleotide", Group::Classic, "20000", "1000000"),
    // The suite's 200000000 takes about 15 s natively, past the full size's
    // 0.1-2 s.
    effect_bench("countdown", "Countdown", "countdown", true, "2000000", "20000000"),
    effect_bench("iterator", "Iterator", "iterator", true, "2000000", "40000000"),
    // Koka's 100100100 takes about 8 s natively, past the full size's 0.1-2 s.
    effect_bench("counter", "Counter", "counter", true, "2000000", "20000000"),
    // The suite's height of 25 takes about 4.4 s natively, past the full size's
    // 0.1-2 s.
    effect_bench("generator", "Generator", "generator", true, "17", "23"),
    effect_bench("triples", "Triples", "triples", true, "200", "300"),
    effect_bench("tree_explore", "Tree Explore", "tree-explore", true, "11", "16"),
    // The suite's 20000 lines take about 9 s natively, past the full size's
    // 0.1-2 s: the reads grow with the square of the lines.
    effect_bench("parsing_dollars", "Parsing Dollars", "parsing-dollars", true, "1500", "8000"),
    // No effects: the group's baseline for the cost of a call.
    effect_bench(
        "fibonacci_recursive",
        "Recursive Fibonacci",
        "fibonacci-recursive",
        false,
        "33",
        "42",
    ),
    effect_bench(
        "product_early",
        "Product with Early Exit",
        "product-early",
        true,
        "2000",
        "100000",
    ),
    effect_bench("resume_nontail", "Non-Tail Resume", "resume-nontail", true, "400", "10000"),
    effect_bench("nqueens_choice", "N-Queens by Choice", "nqueens-choice", true, "10", "12"),
    // The suite's 60000 takes about 12.5 s natively, past the full size's
    // 0.1-2 s: each number is tested by a handler per prime below it.
    effect_bench("handler_sieve", "Handler Sieve", "handler-sieve", true, "6000", "20000"),
    // Koka's 10100 runs natively in milliseconds, and 300000 in about 0.06 s:
    // natively 500000 still runs, and 600000 dies with SIGBUS.
    effect_bench("mstate", "Monadic State", "mstate", true, "200000", "300000"),
    // The sandmark pairs below install a handler at every call and never
    // perform it. Where sandmark's own size runs natively past the full
    // size's 0.1-2 s, the full size is the largest that stays under it.
    // Sandmark's ack(3, 11) takes about 2.9 s natively; ack(3, 10) 0.75 s.
    effect_bench("rec_ack", "Recursive Ackermann", "rec-ack", true, "6", "10"),
    // Sandmark's 40 takes about 8.3 s natively; 36 about 1.2 s.
    effect_bench("rec_fib", "Recursive Fibonacci with Handlers", "rec-fib", true, "28", "36"),
    // Sandmark's tak(40, 20, 11) takes about 17 s natively; tak(32, 20, 11)
    // about 1.2 s.
    effect_bench("rec_tak", "Recursive Tak", "rec-tak", true, "25", "32"),
    // Sandmark's 21 takes about 2.2 s natively; 20 about 0.9 s.
    effect_bench("rec_motzkin", "Recursive Motzkin", "rec-motzkin", true, "16", "20"),
    // Sandmark's 10000000 takes about 10 s natively; 1000000 about 1 s.
    effect_bench("rec_sudan", "Recursive Sudan", "rec-sudan", true, "30000", "1000000"),
    // Sandmark's 500000000 is a depth no native stack holds: the handler
    // keeps even's call from being a tail call, so the recursion is n / 2
    // calls deep. Natively 1000000 runs in about 0.04 s, under the full
    // size's floor, and 2000000 overflows the stack.
    effect_bench("rec_evenodd", "Recursive Even/Odd", "rec-evenodd", true, "10000", "1000000"),
    bench("ping_pong", "Channel Ping-Pong", "ping-pong", Group::Runtime, "300000", "800000"),
    bench("chameneos", "Chameneos", "chameneos", Group::Runtime, "50000", "200000"),
];

/// A benchmark's name, or `core`, `extended`, `effects`, `classic`, `runtime`
/// or `all`.
pub fn select(target: &str) -> Result<Vec<&'static Benchmark>, String> {
    let in_group = |group: Option<Group>| -> Vec<&'static Benchmark> {
        BENCHMARKS.iter().filter(|b| group.is_none_or(|g| b.group == g)).collect()
    };
    match target {
        "core" => Ok(in_group(Some(Group::Core))),
        "extended" => Ok(in_group(Some(Group::Extended))),
        "effects" => Ok(in_group(Some(Group::Effects))),
        "classic" => Ok(in_group(Some(Group::Classic))),
        "runtime" => Ok(in_group(Some(Group::Runtime))),
        "all" => Ok(in_group(None)),
        name => BENCHMARKS.iter().find(|b| b.name == name).map(|b| vec![b]).ok_or_else(|| {
            let names: Vec<&str> = BENCHMARKS.iter().map(|b| b.name).collect();
            format!(
                "unknown benchmark {name}; one of {}, or core, extended, effects, classic, runtime, all",
                names.join(", ")
            )
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_hold_every_benchmark_once() {
        let core = select("core").unwrap().len();
        let extended = select("extended").unwrap().len();
        let effects = select("effects").unwrap().len();
        let classic = select("classic").unwrap().len();
        let runtime = select("runtime").unwrap().len();
        assert_eq!(core + extended + effects + classic + runtime, select("all").unwrap().len());
        assert_eq!(core, 8);
        assert!(select("effects").unwrap().iter().all(|b| b.group == Group::Effects));
    }

    #[test]
    fn each_benchmark_has_its_flux_source_and_two_sizes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for b in BENCHMARKS {
            assert!(root.join(b.flux_program()).is_file(), "{}", b.flux_program());
            if let Some(twin) = b.flux_twin() {
                assert!(root.join(&twin).is_file(), "{twin}");
            }
            // Koka's handlers are the effects group's closest comparison.
            if b.group == Group::Effects {
                assert!(root.join(b.koka_source()).is_file(), "{}", b.koka_source());
            }
            let (smoke, full): (u64, u64) = (b.smoke.parse().unwrap(), b.full.parse().unwrap());
            assert!(smoke < full, "{}: the full size is the larger", b.name);
        }
    }

    // verify's metrics step gates a program's VM counts through its parity
    // fixture, so a benchmark without one would go ungated.
    #[test]
    fn each_benchmark_has_a_parity_fixture() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for b in BENCHMARKS {
            let plain = format!("tests/parity/bench_{}.flx", b.name);
            let effects = format!("tests/parity/effect_bench_{}.flx", b.name);
            assert!(
                root.join(&plain).is_file() || root.join(&effects).is_file(),
                "{}: no parity fixture; add {plain}",
                b.name
            );
        }
    }

    #[test]
    fn port_names_follow_each_language() {
        let b = select("rbtree_del").unwrap()[0];
        assert_eq!(b.elixir_module(), "RbtreeDel");
        assert_eq!(b.haskell_source(), "benchmarks/haskell/rbtree-del.hs");
        assert_eq!(b.koka_source(), "benchmarks/koka/rbtree-del.kk");
        assert_eq!(b.size(false), "50000");
        assert_eq!(select("binarytrees").unwrap()[0].size(true), "21");
    }
}
