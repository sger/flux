//! What a call to another module's indexing helper reports (KI-321). The
//! helpers have no signature, because none can say "anything that can be
//! indexed", so strict mode rejects the module itself. A parity fixture also
//! runs in strict mode and would never reach these errors.
//! `tests/parity/index_unknown_collection_wrong_type_ki321.flx` covers the
//! same mistakes inside one file.

use crate::support::flux_runner;
use flux_runner::{Ran, flux_source};

const PROGRAM: &str = "import IndexThrough.Lookup as Lookup

fn or_zero(o: Option<Float>) -> Float { match o { Some(f) -> f + 0.5, None -> 0.0 } }

fn element_of_the_wrong_type() with IO {
    print(or_zero(Lookup.at([|1, 2|], 0)))
}

fn compared_element_of_the_wrong_type() with IO {
    print(or_zero(Lookup.bigger([|1, 2|])))
}

fn not_a_collection() with IO {
    print(Lookup.has_first(true))
}

fn main() with IO { print(0) }
";

/// Each reported error as `line code`, sorted.
fn reported(ran: &Ran) -> Vec<String> {
    let mut out = Vec::new();
    let mut code = None;
    for line in ran.stderr.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("error[") {
            code = rest.split(']').next();
        } else if let Some((_, position)) = line.split_once(".flx:")
            && let Some(code) = code.take()
        {
            let line = position.split(':').next().unwrap_or(position);
            out.push(format!("{line} {code}"));
        }
    }
    out.sort();
    out
}

fn assert_each_call_is_reported(ran: &Ran) {
    assert!(!ran.success, "the compile should fail:\n{}", ran.stderr);
    assert_eq!(reported(ran), ["10 E300", "14 E494", "6 E300"], "{}", ran.stderr);
}

#[test]
fn a_wrong_call_to_another_modules_indexing_helper_is_reported_ki321() {
    let run = || {
        flux_source(PROGRAM, "cross-module-index")
            .args(&["--root", "tests/parity"])
            .env("NO_COLOR", "1")
    };
    assert_each_call_is_reported(&run().run());
    assert_each_call_is_reported(&run().no_cache().run());
}
