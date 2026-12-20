//! End-to-end tests for spec mutation testing: source in, a report of which
//! one-token edits the specs noticed out. Every mutant goes through the real
//! front end and interpreter, so these pin both the edit catalogue and the
//! verdicts.

use tuo_source::SourceMap;
use tuo_spec::mutate::{MutantStatus, Operator};
use tuo_spec::{Limits, MutationOutcome, MutationReport};

fn outcome(source: &str, target: Option<&str>, limits: Limits) -> MutationOutcome {
    let mut map = SourceMap::new();
    let file = map.intern_file("test.tuo");
    let id = map.add_source(file, source).expect("source interns");
    tuo_spec::mutate(&map, &[id], &[id], target, limits)
}

fn report(source: &str) -> MutationReport {
    match outcome(source, None, Limits::default()) {
        MutationOutcome::Ran(report) => report,
        other => panic!("expected the mutants to run, got {other:#?}"),
    }
}

/// `(original, replacement, verdict)` for every mutant, in source order.
fn verdicts(report: &MutationReport) -> Vec<(String, String, &'static str)> {
    report
        .mutants
        .iter()
        .map(|mutant| {
            let verdict = match mutant.status {
                MutantStatus::Killed(_) => "killed",
                MutantStatus::Survived => "survived",
                MutantStatus::Invalid(_) => "invalid",
            };
            (mutant.original.clone(), mutant.replacement.clone(), verdict)
        })
        .collect()
}

#[test]
fn a_spec_that_checks_nothing_kills_nothing() {
    // The spec compares the function with itself, so it holds for every
    // version of `add`: every mutant survives. This is the case the tool
    // exists to expose.
    let report = report(concat!(
        "fn add(take a: Int, take b: Int) -> Int { a + b }\n",
        "spec add { then add(2, 3) == add(2, 3); }\n",
    ));
    assert_eq!(verdicts(&report), [("+".into(), "-".into(), "survived")]);
    assert_eq!(report.score(), Some(0.0));
}

#[test]
fn a_spec_that_pins_the_result_kills_the_mutant() {
    let report = report(concat!(
        "fn add(take a: Int, take b: Int) -> Int { a + b }\n",
        "spec add { then add(2, 3) == 5; }\n",
    ));
    assert_eq!(verdicts(&report), [("+".into(), "-".into(), "killed")]);
    let MutantStatus::Killed(kill) = &report.mutants[0].status else {
        unreachable!("checked above");
    };
    assert_eq!(kill.spec, "add");
    assert_eq!(kill.assertion, "add(2, 3) == 5");
    assert_eq!(kill.trap, None);
    assert_eq!(report.score(), Some(100.0));
}

#[test]
fn a_missing_boundary_case_survives_until_a_spec_covers_it() {
    let weak = concat!(
        "fn small(take x: Int) -> Bool { x < 10 }\n",
        "spec small { then small(3); then !small(20); }\n",
    );
    let strong = concat!(
        "fn small(take x: Int) -> Bool { x < 10 }\n",
        "spec small { then small(3); then !small(20); then !small(10); }\n",
    );
    let boundary = |report: &MutationReport| {
        report
            .mutants
            .iter()
            .find(|mutant| mutant.operator == Operator::Boundary)
            .map(|mutant| matches!(mutant.status, MutantStatus::Survived))
    };
    assert_eq!(
        boundary(&report(weak)),
        Some(true),
        "`x <= 10` passes the weak specs"
    );
    assert_eq!(
        boundary(&report(strong)),
        Some(false),
        "`small(10)` pins the boundary"
    );
}

#[test]
fn the_edit_catalogue_covers_operators_literals_and_conditions() {
    let report = report(concat!(
        "fn f(take a: Int, take b: Bool) -> Int {\n",
        "    if a >= 2 && !b { a * 3 } else { 7 }\n",
        "}\n",
        "spec f { then f(5, false) == 15; then f(1, false) == 7; then f(5, true) == 7; }\n",
    ));
    let edits: Vec<(String, String)> = report
        .mutants
        .iter()
        .map(|mutant| (mutant.original.clone(), mutant.replacement.clone()))
        .collect();
    for expected in [
        ("a >= 2 && !b", "!(a >= 2 && !b)"),
        (">=", ">"),
        ("2", "3"),
        ("2", "1"),
        ("&&", "||"),
        ("!", ""),
        ("*", "/"),
        ("3", "4"),
        ("7", "8"),
    ] {
        assert!(
            edits.contains(&(expected.0.to_owned(), expected.1.to_owned())),
            "missing {expected:?} in {edits:?}"
        );
    }
    // Mutants run in parallel, but the report is in source order.
    let starts: Vec<_> = report
        .mutants
        .iter()
        .map(|mutant| mutant.span.range().start())
        .collect();
    assert!(starts.is_sorted(), "{starts:?}");
    // Spec bodies are never mutated: every mutant is inside `f`.
    assert!(report.mutants.iter().all(|mutant| mutant.function == "f"));
}

#[test]
fn an_edit_that_does_not_compile_is_invalid_and_unscored() {
    // Moving the array length makes the literal `[1, 2, 3]` the wrong type.
    let report = report(concat!(
        "fn first() -> Int { let xs: [Int; 3] = [1, 2, 3]; xs[0] + 1 }\n",
        "spec first { then first() == 2; }\n",
    ));
    let invalid = report
        .mutants
        .iter()
        .find(|mutant| mutant.original == "3" && mutant.replacement == "4")
        .expect("the length literal is mutated");
    assert!(
        matches!(&invalid.status, MutantStatus::Invalid(reason) if reason.contains("front end")),
        "{:?}",
        invalid.status
    );
    assert!(report.invalid() >= 1);
    let valid = report.killed() + report.survived();
    assert_eq!(valid + report.invalid(), report.mutants.len());
}

#[test]
fn an_endless_mutant_is_killed_by_running_out_of_fuel() {
    // Under the default ten-million-instruction budget; the mutant's own
    // budget is capped relative to the unedited specs, so this is quick.
    let source = concat!(
        "fn count(take n: Int) -> Int {\n",
        "    var i = 0;\n",
        "    while i < n { i = i + 1; }\n",
        "    i\n",
        "}\n",
        "spec count { then count(3) == 3; }\n",
    );
    let MutationOutcome::Ran(report) = outcome(source, None, Limits::default()) else {
        panic!("expected the mutants to run");
    };
    let endless = report
        .mutants
        .iter()
        .find(|mutant| mutant.original == "+")
        .expect("`i + 1` is mutated");
    let MutantStatus::Killed(kill) = &endless.status else {
        panic!("an endless loop must not survive: {:?}", endless.status);
    };
    assert_eq!(kill.trap.as_deref(), Some("out_of_fuel"));
}

#[test]
fn functions_no_spec_reaches_are_reported_not_mutated() {
    let report = report(concat!(
        "fn helper(take x: Int) -> Int { x + 1 }\n",
        "fn covered(take x: Int) -> Int { helper(x) * 2 }\n",
        "fn lonely(take x: Int) -> Int { x - 1 }\n",
        "spec covered { then covered(1) == 4; }\n",
    ));
    let unreached: Vec<&str> = report.unreached.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(unreached, ["lonely"]);
    // `helper` has no spec of its own, but `covered`'s spec reaches it, so
    // its mutant is run against that spec and killed.
    let helper: Vec<_> = report
        .mutants
        .iter()
        .filter(|mutant| mutant.function == "helper")
        .collect();
    assert!(!helper.is_empty());
    assert!(
        helper
            .iter()
            .all(|mutant| matches!(mutant.status, MutantStatus::Killed(_)))
    );
}

#[test]
fn a_function_named_only_as_a_value_is_still_reached() {
    let report = report(concat!(
        "fn inc(take x: Int) -> Int { x + 1 }\n",
        "fn apply(take f: fn(take Int) -> Int, take x: Int) -> Int { f(x) }\n",
        "spec apply { then apply(inc, 1) == 2; }\n",
    ));
    assert!(report.unreached.is_empty(), "{:?}", report.unreached);
    assert!(report.mutants.iter().any(|mutant| mutant.function == "inc"));
}

#[test]
fn target_restricts_the_mutated_functions() {
    let source = concat!(
        "fn a(take x: Int) -> Int { x + 1 }\n",
        "fn b(take x: Int) -> Int { x - 1 }\n",
        "spec a { then a(1) == 2; }\n",
        "spec b { then b(1) == 0; }\n",
    );
    let MutationOutcome::Ran(report) = outcome(source, Some("b"), Limits::default()) else {
        panic!("expected the mutants to run");
    };
    assert!(!report.mutants.is_empty());
    assert!(report.mutants.iter().all(|mutant| mutant.function == "b"));
}

#[test]
fn a_failing_baseline_refuses_to_mutate() {
    let source = concat!(
        "fn add(take a: Int, take b: Int) -> Int { a + b }\n",
        "spec add { then add(2, 3) == 6; }\n",
    );
    assert!(matches!(
        outcome(source, None, Limits::default()),
        MutationOutcome::BaselineFailed(report) if !report.passed()
    ));
}

#[test]
fn a_program_with_front_end_errors_is_not_mutated() {
    let source = "fn add(take a: Int) -> Int { a + missing }\n";
    assert!(matches!(
        outcome(source, None, Limits::default()),
        MutationOutcome::NotChecked(problems) if !problems.is_empty()
    ));
}

#[test]
fn a_match_guard_is_negated_up_to_its_arrow() {
    // A guard is an `if` too; its condition ends at `=>`, not at the next
    // `{`, or every guard mutant would be a parse error reported `invalid`.
    let report = report(concat!(
        "fn sign(take o: Option[Int]) -> Int {\n",
        "    match o {\n",
        "        Some { value } if value > 0 => 1,\n",
        "        _ => 0,\n",
        "    }\n",
        "}\n",
        "spec sign { then sign(Some { value: 5 }) == 1; then sign(Some { value: 0 }) == 0; }\n",
    ));
    let negated: Vec<_> = verdicts(&report)
        .into_iter()
        .filter(|(original, _, _)| original == "value > 0")
        .collect();
    assert_eq!(
        negated,
        [("value > 0".into(), "!(value > 0)".into(), "killed")]
    );
    assert_eq!(report.invalid(), 0, "{:#?}", report.mutants);
}
