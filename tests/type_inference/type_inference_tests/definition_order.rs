use super::*;

/// The scheme of each top-level function of `definitions`, in that order,
/// when the program defines them in the order `written` lists them.
fn schemes_when_written(definitions: &[&str], written: &[usize]) -> Vec<Scheme> {
    let source = written.iter().map(|&index| definitions[index]).collect::<Vec<_>>().join("\n");
    let (result, program) = infer_program_from_source(&source);
    assert!(result.diagnostics.is_empty(), "{source}\n{:#?}", result.diagnostics);

    let mut schemes: Vec<(usize, Scheme)> = written
        .iter()
        .zip(&program.statements)
        .map(|(&index, stmt)| {
            let Statement::Function { name, .. } = stmt else {
                panic!("expected a function, got {stmt:?}");
            };
            (index, result.type_env.lookup(*name).expect("the function is bound").clone())
        })
        .collect();
    schemes.sort_by_key(|(index, _)| *index);
    schemes.into_iter().map(|(_, scheme)| scheme).collect()
}

#[test]
fn a_functions_scheme_does_not_depend_on_where_it_is_written_ki117() {
    let definitions = [
        "fn keep(x) { x }",
        "fn second_of(a, b) { keep(b) }",
        "fn first_of(a, b) { second_of(b, a) }",
        "fn apply_n(f, n, x) { if n <= 0 { x } else { apply_n(f, n - 1, f(x)) } }",
        "fn main() { (keep(1), first_of(1, true), apply_n(\\x -> x * 2, 2, 5)) }",
    ];

    let callees_first = schemes_when_written(&definitions, &[0, 1, 2, 3, 4]);
    let quantified: Vec<usize> = callees_first.iter().map(|scheme| scheme.forall.len()).collect();
    // `apply_n`'s `f` has no effects to quantify, as `apply_n` declares none.
    assert_eq!(quantified, [1, 2, 2, 1, 0], "{callees_first:#?}");

    for written in [[4, 3, 2, 1, 0], [2, 4, 0, 3, 1]] {
        let schemes = schemes_when_written(&definitions, &written);
        for (index, (expected, actual)) in callees_first.iter().zip(&schemes).enumerate() {
            assert!(
                expected.forall.len() == actual.forall.len()
                    && expected.infer_type.same_shape(&actual.infer_type),
                "`{}`, written in the order {written:?}:\n{expected:?}\n{actual:?}",
                definitions[index],
            );
        }
    }
}
