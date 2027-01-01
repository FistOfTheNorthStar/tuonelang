//! End-to-end tests for generated spec inputs (ADR-0053): a `given` without a
//! value stands for every value of its type, a failure is shrunk, and what is
//! reported can be pasted back as an ordinary spec.

use tuo_source::SourceMap;
use tuo_spec::mutate::MutantStatus;
use tuo_spec::report::{AssertionResult, Outcome, SpecReport};
use tuo_spec::{Limits, MutationOutcome, RunOutcome, Search, Selection};

fn run_searching(source: &str, limits: Limits, search: Search) -> SpecReport {
    let mut map = SourceMap::new();
    let file = map.intern_file("test.tuo");
    let id = map.add_source(file, source).expect("source interns");
    match tuo_spec::run_searching(&map, &[id], &[id], &Selection::All, limits, search) {
        RunOutcome::Ran(report) => report,
        RunOutcome::NotChecked(problems) => {
            panic!("expected the program to check: {problems:#?}\n{source}")
        }
    }
}

fn run(source: &str) -> SpecReport {
    run_searching(source, Limits::default(), Search::default())
}

fn only(report: &SpecReport) -> &AssertionResult {
    assert_eq!((report.runs.len(), report.skipped.len()), (1, 0));
    assert_eq!(report.runs[0].assertions.len(), 1);
    &report.runs[0].assertions[0]
}

/// `name = value` for each input of the reported counterexample.
fn counterexample(assertion: &AssertionResult) -> Vec<String> {
    assertion
        .cases
        .as_ref()
        .and_then(|cases| cases.counterexample.as_ref())
        .map(|found| {
            found
                .inputs
                .iter()
                .map(|input| format!("{} = {}", input.name, input.value))
                .collect()
        })
        .unwrap_or_default()
}

const MID: &str = "fn mid(take lo: Int, take hi: Int) -> Int { (lo + hi) / 2 }\n";

#[test]
fn a_property_finds_what_strong_examples_miss() {
    // Every one-token edit of `mid` is noticed by these examples, so
    // mutation testing has nothing to say about it.
    let examples = format!("{MID}spec mid {{ then mid(0, 10) == 5; then mid(3, 4) == 3; }}\n");
    let mut map = SourceMap::new();
    let file = map.intern_file("test.tuo");
    let id = map.add_source(file, examples).expect("source interns");
    match tuo_spec::mutate(&map, &[id], &[id], None, Limits::default()) {
        MutationOutcome::Ran(report) => {
            assert!(!report.mutants.is_empty());
            assert!(
                report
                    .mutants
                    .iter()
                    .all(|mutant| matches!(mutant.status, MutantStatus::Killed(_)))
            );
        }
        other => panic!("{other:#?}"),
    }

    let report = run(&format!(
        "{MID}spec \"between its ends\" {{\n\
             given lo: Int, hi: Int;\n\
             then lo > hi || (lo <= mid(lo, hi) && mid(lo, hi) <= hi);\n\
         }}\n"
    ));
    let assertion = only(&report);
    match &assertion.outcome {
        Outcome::Errored(trap) => {
            assert_eq!(trap.label, "integer_overflow");
            assert_eq!(trap.trace[0].function, "mid");
        }
        other => panic!("{other:#?}"),
    }
    assert_eq!(
        counterexample(assertion),
        ["lo = 1", "hi = 9223372036854775807"]
    );
    let cases = assertion.cases.as_ref().expect("generated");
    let found = cases.counterexample.as_ref().expect("a failure");
    assert_eq!((found.case, cases.run, cases.planned), (4, 4, 100));
    assert!(found.shrunk);
}

#[test]
fn a_property_that_holds_reports_how_many_cases_ran() {
    let report = run("fn add(take a: Int, take b: Int) -> Int { a + b }\n\
         spec \"commutes\" {\n\
             given a: Int in -1000..1000, b: Int in -1000..1000;\n\
             when let s1 = add(a, b);\n\
             when let s2 = add(b, a);\n\
             then s1 == s2;\n\
         }\n");
    assert!(report.passed(), "{report:#?}");
    let cases = only(&report).cases.as_ref().expect("generated");
    assert_eq!((cases.run, cases.planned), (100, 100));
    assert!(!cases.exhaustive && cases.counterexample.is_none());
}

#[test]
fn few_enough_values_are_all_tried() {
    // 1 of the 60 combinations fails: sampling could miss it.
    let report = run("spec \"all\" { given a: I8 in -15..15, b: Bool; then a != -13 || !b; }\n");
    let assertion = only(&report);
    assert_eq!(counterexample(assertion), ["a = -13", "b = true"]);
    let cases = assertion.cases.as_ref().expect("generated");
    assert!(cases.exhaustive);
    assert_eq!(cases.planned, 60);
}

#[test]
fn fixed_values_are_checked_once_and_say_so() {
    let report = run("spec \"fixed\" { given a: Int = 2; then a == 2; }\n");
    assert!(report.passed());
    assert!(only(&report).cases.is_none());
}

#[test]
fn fixed_values_steps_and_later_inputs_mix() {
    // `n` arrives after a step and a first assertion, which must not take it.
    let report = run("fn twice(take x: Int) -> Int { x * 2 }\n\
         spec twice {\n\
             given k: Int = 3, x: Int in -50..50;\n\
             when let y = twice(x);\n\
             then y == x + x;\n\
             given n: U8;\n\
             then twice(k) == 6 && y - x == x && n == n;\n\
         }\n");
    assert!(report.passed(), "{report:#?}");
    let planned: Vec<_> = report.runs[0]
        .assertions
        .iter()
        .map(|assertion| {
            let cases = assertion.cases.as_ref().expect("generated");
            (cases.planned, cases.exhaustive)
        })
        .collect();
    assert_eq!(planned, [(100, true), (100, false)]);
}

#[test]
fn every_integer_type_is_generated_at_its_own_width() {
    for (ty, max) in [
        ("I8", "127"),
        ("I16", "32767"),
        ("I32", "2147483647"),
        ("I64", "9223372036854775807"),
        ("Isize", "9223372036854775807"),
        ("U8", "255"),
        ("U16", "65535"),
        ("U32", "4294967295"),
        ("U64", "18446744073709551615"),
        ("Usize", "18446744073709551615"),
    ] {
        let report = run(&format!(
            "fn next(take x: {ty}) -> {ty} {{ x + 1 }}\n\
             spec next {{ given x: {ty}; then next(x) > x; }}\n"
        ));
        let assertion = only(&report);
        assert!(matches!(assertion.outcome, Outcome::Errored(_)), "{ty}");
        assert_eq!(counterexample(assertion), [format!("x = {max}")]);
    }
}

#[test]
fn a_run_never_varies_and_a_seed_varies_it() {
    // Fails on about one input in 40, so where it fails shows the sequence.
    let source = "spec \"s\" { given x: Int in 0..1000000; then x % 41 != 5; }\n";
    let facts = |seed| {
        let search = Search { cases: 1000, seed };
        let report = run_searching(source, Limits::default(), search);
        let assertion = only(&report);
        let cases = assertion.cases.clone().expect("generated");
        (cases.run, counterexample(assertion))
    };
    assert_eq!(facts(0), facts(0));
    let runs: std::collections::BTreeSet<u32> = (0..8).map(|seed| facts(seed).0).collect();
    assert!(runs.len() > 3, "{runs:?}");
}

#[test]
fn a_spec_stops_starting_cases_when_its_instructions_are_used_up() {
    // About 6,000,000 instructions a case, so the 100,000,000 a spec gets
    // stop it part-way; ten cases get 10,000,000.
    let source = "fn count(take n: Int) -> Int {\n\
             var i = 0;\n\
             while i < 700000 { i = i + 1; }\n\
             i + n - n\n\
         }\n\
         spec count { given n: Int in 0..1000; then count(n) == 700000; }\n";
    let search = Search { cases: 10, seed: 0 };
    let report = run_searching(source, Limits::default(), search);
    assert!(report.passed(), "{report:#?}");
    let cases = only(&report).cases.clone().expect("generated");
    assert_eq!(cases.planned, 10);
    assert!((1..5).contains(&cases.run), "{cases:?}");
    let again = run_searching(source, Limits::default(), search);
    assert_eq!(only(&again).cases.as_ref().map(|c| c.run), Some(cases.run));
}

#[test]
fn a_property_kills_a_mutant_the_examples_let_live() {
    let clamp = "fn clamp(take x: Int, take lo: Int, take hi: Int) -> Int {\n\
             if x < lo { lo } else if x > hi { hi } else { x }\n\
         }\n";
    let survivors = |specs: &str| -> Vec<String> {
        let mut map = SourceMap::new();
        let file = map.intern_file("test.tuo");
        let id = map
            .add_source(file, format!("{clamp}{specs}"))
            .expect("source interns");
        match tuo_spec::mutate(&map, &[id], &[id], None, Limits::default()) {
            MutationOutcome::Ran(report) => report
                .mutants
                .iter()
                .filter(|mutant| matches!(mutant.status, MutantStatus::Survived))
                .map(|mutant| mutant.replacement.clone())
                .collect(),
            other => panic!("{other:#?}"),
        }
    };
    // Nothing here is above the range, so the second test's condition can be
    // replaced by its opposite only if an in-range value notices.
    let weak = "spec clamp { then clamp(-5, 0, 10) == 0; }\n";
    let property = "spec \"stays in range\" {\n\
             given x: Int, lo: Int in -100..0, hi: Int in 0..100;\n\
             then lo <= clamp(x, lo, hi) && clamp(x, lo, hi) <= hi;\n\
         }\n";
    let before = survivors(weak);
    let after = survivors(&format!("{weak}{property}"));
    assert!(before.contains(&"!(x > hi)".to_owned()), "{before:?}");
    // What is left changes nothing: `<=` for `<` returns the same value.
    assert_eq!(after, ["<=", ">="]);
}

#[test]
fn a_type_from_another_module_is_named_by_its_path() {
    let shapes = "module lib::shapes;\n\
         pub struct Size { pub w: Int, pub h: Int }\n\
         pub enum Shape { Dot, Box2 { size: Size } }\n\
         pub fn width(in s: Shape) -> Int {\n\
             match s { Shape::Dot => 0, Shape::Box2 { size } => size.w }\n\
         }\n";
    let given = |given: &str| {
        let main = format!(
            "module app;\n\
             import lib::shapes;\n\
             spec \"flat\" {{ given s: lib::shapes::Shape{given}; then lib::shapes::width(s) < 3; }}\n"
        );
        let mut map = SourceMap::new();
        let ids = [("shapes.tuo", shapes.to_owned()), ("app.tuo", main)].map(|(name, text)| {
            let file = map.intern_file(name);
            map.add_source(file, text).expect("source interns")
        });
        match tuo_spec::run(&map, &ids, &Selection::All, Limits::default()) {
            RunOutcome::Ran(report) => report,
            RunOutcome::NotChecked(problems) => panic!("{problems:#?}"),
        }
    };
    let report = given("");
    let literal = "lib::shapes::Shape::Box2 { size: lib::shapes::Size { w: 3, h: 0 } }";
    assert_eq!(counterexample(only(&report)), [format!("s = {literal}")]);
    let pasted = given(&format!(" = {literal}"));
    assert!(matches!(only(&pasted).outcome, Outcome::Failed(_)));
}

#[test]
fn a_mutant_only_a_generated_array_notices_is_killed() {
    let count = "fn count(in xs: Array[Int], take x: Int) -> Int {\n\
             var n = 0;\n\
             for v in xs { if v == x { n = n + 1; } }\n\
             n\n\
         }\n";
    let survivors = |spec: &str| {
        let mut map = SourceMap::new();
        let file = map.intern_file("test.tuo");
        let id = map
            .add_source(file, format!("{count}{spec}"))
            .expect("source interns");
        match tuo_spec::mutate(&map, &[id], &[id], None, Limits::default()) {
            MutationOutcome::Ran(report) => report
                .mutants
                .iter()
                .filter(|mutant| matches!(mutant.status, MutantStatus::Survived))
                .count(),
            other => panic!("{other:#?}"),
        }
    };
    let weak = "spec count { given none: Array[Int] = []; then count(none, 1) == 0; }\n";
    let property = "spec \"bounded\" {\n\
             given xs: Array[Int], x: Int;\n\
             then count(xs, x) >= 0 && count(xs, x) <= std::array::len(xs);\n\
             then std::array::len(xs) == 0 || count(xs, xs[0]) >= 1;\n\
         }\n";
    assert!(survivors(weak) >= 2);
    assert_eq!(survivors(&format!("{weak}{property}")), 0);
}

#[test]
fn a_long_fixed_array_shrinks_to_the_elements_that_matter() {
    let sum = "fn sum(in xs: [Int; 32]) -> Int { var t = 0; for x in xs { t = t + x; } t }\n";
    let found = |condition: &str, range: &str| {
        let report = run(&format!(
            "{sum}spec \"s\" {{ given xs: [Int; 32] {range}; then {condition}; }}\n"
        ));
        counterexample(only(&report)).concat()
    };
    let zeros = |count: usize| "0, ".repeat(count);
    assert_eq!(
        found("xs[17] < 1000", ""),
        format!("xs = [{}1000, {}0]", zeros(17), zeros(13))
    );
    assert_eq!(
        found("sum(xs) < 5000", "in 0..1000"),
        format!("xs = [{}5, 999, 999, 999, 999, 999]", zeros(26))
    );
}

/// A planted bug: helper functions, the inputs (`name`, type, range), the
/// condition, and the simplest inputs that break it, worked out by hand.
type Planted = (
    &'static str,
    &'static [(&'static str, &'static str, &'static str)],
    &'static str,
    &'static [&'static str],
);

/// ADR-0053's third benchmark. "Simplest" is the first input as near zero as
/// it can be, then the second, and so on.
const PLANTED: &[Planted] = &[
    ("", &[("x", "Int", "")], "x <= 1000", &["1001"]),
    ("", &[("x", "Int", "")], "x >= -500", &["-501"]),
    ("", &[("x", "Int", "")], "x == 0", &["1"]),
    ("", &[("x", "Int", "in 100..5000")], "x < 2500", &["2500"]),
    (
        "",
        &[("x", "Int", "in -5000..-100")],
        "x > -2500",
        &["-2500"],
    ),
    ("", &[("b", "Bool", "")], "b", &["false"]),
    ("", &[("b", "Bool", "")], "!b", &["true"]),
    (
        "",
        &[("a", "Int", "in 0..1000"), ("b", "Int", "in 0..1000")],
        "a + b <= 100",
        &["0", "101"],
    ),
    (
        "",
        &[("a", "Int", "in 0..1000"), ("b", "Int", "in 0..1000")],
        "a * b <= 1000",
        &["2", "501"],
    ),
    (
        "",
        &[("a", "Int", "in 0..1000000"), ("b", "Int", "in 0..1000000")],
        "a != b || a < 50",
        &["50", "50"],
    ),
    (
        "",
        &[
            ("a", "Int", "in -1000..1000"),
            ("b", "Int", "in -1000..1000"),
        ],
        "b - a < 10",
        &["0", "10"],
    ),
    (
        "",
        &[("a", "Int", ""), ("b", "Int", ""), ("c", "Int", "")],
        "a <= b || b <= c",
        &["0", "-1", "-2"],
    ),
    (
        "",
        &[("x", "Int", "in 0..1000000")],
        "x % 2 != 0 || x <= 100",
        &["102"],
    ),
    (
        "",
        &[("x", "Int", "in 0..1000000")],
        "x % 10 != 7 || x < 1000",
        &["1007"],
    ),
    (
        "",
        &[("x", "Int", "in -1000..1000")],
        "x * x < 10000",
        &["100"],
    ),
    (
        "fn next(take x: U8) -> U8 { x + 1 }\n",
        &[("x", "U8", "")],
        "next(x) > 0",
        &["255"],
    ),
    (
        "fn negate(take x: Int) -> Int { 0 - x }\n",
        &[("x", "Int", "")],
        "negate(x) == 0 - x",
        &["-9223372036854775808"],
    ),
    (
        MID,
        &[("lo", "Int", ""), ("hi", "Int", "")],
        "lo > hi || lo <= mid(lo, hi)",
        &["1", "9223372036854775807"],
    ),
    (
        "fn gap(take a: I8, take b: I8) -> I8 { a - b }\n",
        &[("a", "I8", ""), ("b", "I8", "")],
        "gap(a, b) == gap(a, b)",
        &["0", "-128"],
    ),
    (
        "fn share(take x: Int) -> Int { 100 / x }\n",
        &[("x", "Int", "")],
        "share(x) <= 100",
        &["0"],
    ),
    (
        "fn pick(take i: Int) -> Int { let xs = [4, 5, 6, 7]; xs[i] }\n",
        &[("i", "Int", "in 0..100")],
        "pick(i) > 3",
        &["4"],
    ),
    (
        "fn digits(take n: Int) -> Int {\n\
             if n < 10 { n } else { n % 10 + digits(n / 10) }\n\
         }\n",
        &[("n", "Int", "in 0..1000000")],
        "digits(n) <= 30",
        &["4999"],
    ),
];

/// The same for Stage B's types, written down with their simplest inputs
/// before the search that finds them. "Simplest" goes on inside a value: a
/// shorter list or text before a longer one and then element by element; a
/// variant without fields before one with, then in declaration order; a
/// struct field by field; a letter from `a` before any other character; and a
/// whole number before a fraction, which has as few digits as it can.
const PLANTED_VALUES: &[Planted] = &[
    ("", &[("x", "Float", "")], "x <= 1000.5", &["1001.0"]),
    ("", &[("x", "Float", "")], "x >= -2.0", &["-3.0"]),
    (
        "",
        &[("x", "Float", "")],
        "x < 1.0 || x >= 2.0 || x == 1.0",
        &["1.1"],
    ),
    (
        "",
        &[("x", "Float", "")],
        "x + 1.0 != x",
        &["9007199254740992.0"],
    ),
    (
        "",
        &[("a", "Float", ""), ("b", "Float", "")],
        "a != b",
        &["0.0", "0.0"],
    ),
    (
        "",
        &[("a", "Float", ""), ("b", "Float", "")],
        "a <= b",
        &["0.0", "-1.0"],
    ),
    (
        "",
        &[("s", "Str", "")],
        "std::str::len(s) < 5",
        &["\"aaaaa\""],
    ),
    (
        "fn has(in s: Str, take b: Int) -> Bool {\n\
             var i = 0;\n\
             var found = false;\n\
             while i < std::str::len(s) {\n\
                 if std::str::byte_at(s, i) == b { found = true; }\n\
                 i = i + 1;\n\
             }\n\
             found\n\
         }\n",
        &[("s", "Str", "")],
        "!has(s, 55)",
        &["\"7\""],
    ),
    (
        "fn doubled(in s: Str) -> Bool {\n\
             var i = 1;\n\
             var found = false;\n\
             while i < std::str::len(s) {\n\
                 if std::str::byte_at(s, i) == std::str::byte_at(s, i - 1) { found = true; }\n\
                 i = i + 1;\n\
             }\n\
             found\n\
         }\n",
        &[("s", "Str", "")],
        "!doubled(s)",
        &["\"aa\""],
    ),
    (
        "",
        &[("a", "Str", ""), ("b", "Str", "")],
        "a != b || std::str::len(a) < 2",
        &["\"aa\"", "\"aa\""],
    ),
    (
        "fn size(in s: String) -> Int { std::string::len(s) }\n",
        &[("s", "String", "")],
        "size(s) != 3",
        &["std::string::from_str(\"aaa\")"],
    ),
    (
        "fn total(in xs: Array[Int]) -> Int { var t = 0; for x in xs { t = t + x; } t }\n",
        &[("xs", "Array[Int]", "in 0..100")],
        "total(xs) <= 150",
        &["[52, 99]"],
    ),
    (
        "fn total(in xs: Array[Int]) -> Int { var t = 0; for x in xs { t = t + x; } t }\n",
        &[("xs", "Array[Int]", "")],
        "total(xs) == total(xs)",
        &["[1, 9223372036854775807]"],
    ),
    (
        "fn sorted(in xs: Array[Int]) -> Bool {\n\
             var i = 1;\n\
             var ok = true;\n\
             while i < std::array::len(xs) {\n\
                 if xs[i] < xs[i - 1] { ok = false; }\n\
                 i = i + 1;\n\
             }\n\
             ok\n\
         }\n",
        &[("xs", "Array[Int]", "in -50..50")],
        "sorted(xs)",
        &["[0, -1]"],
    ),
    (
        "",
        &[("xs", "Array[Bool]", ""), ("i", "Int", "in 0..20")],
        "i >= std::array::len(xs) || !xs[i]",
        &["[true]", "0"],
    ),
    (
        "fn at(in xs: Array[Int], take i: Int) -> Int { if i > std::array::len(xs) { 0 } else { xs[i] } }\n",
        &[("xs", "Array[Int]", ""), ("i", "Int", "in 0..20")],
        "at(xs, i) == at(xs, i)",
        &["[]", "0"],
    ),
    (
        "fn repeats(in xs: Array[Int]) -> Bool {\n\
             var i = 0;\n\
             var found = false;\n\
             while i < std::array::len(xs) {\n\
                 var j = i + 1;\n\
                 while j < std::array::len(xs) {\n\
                     if xs[i] == xs[j] && xs[i] > 10 { found = true; }\n\
                     j = j + 1;\n\
                 }\n\
                 i = i + 1;\n\
             }\n\
             found\n\
         }\n",
        &[("xs", "Array[Int]", "")],
        "!repeats(xs)",
        &["[11, 11]"],
    ),
    (
        "",
        &[("xs", "[Int; 3]", "in 0..1000")],
        "xs[0] < xs[1] || xs[1] < xs[2] || xs[2] < 5",
        &["[5, 5, 5]"],
    ),
    (
        "struct Point { x: Int, y: Int }\n",
        &[("p", "Point", "in 0..1000")],
        "p.x + p.y <= 100",
        &["Point { x: 0, y: 101 }"],
    ),
    (
        "enum Shape { Dot, Square { side: Int }, Oblong { w: Int, h: Int } }\n\
         fn area(in s: Shape) -> Int {\n\
             match s { Shape::Dot => 0, Shape::Square { side } => side * side, Shape::Oblong { w, h } => w * h }\n\
         }\n",
        &[("s", "Shape", "in 0..1000")],
        "area(s) <= 50",
        &["Shape::Square { side: 8 }"],
    ),
    (
        "fn or(in o: Option[Int], take d: Int) -> Int { match o { Some { value } => value, None => d } }\n",
        &[("o", "Option[Int]", ""), ("d", "Int", "")],
        "or(o, d) == d",
        &["Some { value: 0 }", "1"],
    ),
    (
        "struct Row { id: Int, tag: Str }\n\
         fn longest(in rows: Array[Row]) -> Int {\n\
             var n = 0;\n\
             var i = 0;\n\
             while i < std::array::len(rows) {\n\
                 let k = std::str::len(rows[i].tag);\n\
                 if k > n { n = k; }\n\
                 i = i + 1;\n\
             }\n\
             n\n\
         }\n",
        &[("rows", "Array[Row]", "")],
        "longest(rows) < 3",
        &["[Row { id: 0, tag: \"aaa\" }]"],
    ),
];

#[test]
#[expect(
    clippy::print_stdout,
    reason = "the measured share is the benchmark's result, shown with --nocapture"
)]
fn failures_shrink_to_the_simplest_inputs() {
    for (types, planted) in [("integers and Bool", PLANTED), ("the rest", PLANTED_VALUES)] {
        let missed = missed(planted);
        println!(
            "{types}: {} of {} shrunk to the simplest inputs\n{}",
            planted.len() - missed.len(),
            planted.len(),
            missed.join("\n")
        );
        // ADR-0053 asks for at least 90%.
        assert!(missed.len() * 10 <= planted.len(), "{missed:#?}");
    }
}

/// The planted bugs whose reported inputs are not the simplest, having checked
/// that every report fails the same way when pasted back.
fn missed(planted: &[Planted]) -> Vec<String> {
    let mut missed = Vec::new();
    for (functions, inputs, condition, simplest) in planted {
        let spec = |given: Vec<String>| {
            format!(
                "{functions}spec \"planted\" {{ given {}; then {condition}; }}\n",
                given.join(", ")
            )
        };
        let report = run(&spec(
            inputs
                .iter()
                .map(|(name, ty, range)| format!("{name}: {ty} {range}"))
                .collect(),
        ));
        let assertion = only(&report);
        let Some(found) = assertion
            .cases
            .as_ref()
            .and_then(|cases| cases.counterexample.as_ref())
        else {
            missed.push(format!("`{condition}`: no failing input found"));
            continue;
        };
        let values: Vec<&str> = found.inputs.iter().map(|i| i.value.as_str()).collect();
        if values != *simplest {
            missed.push(format!("`{condition}`: {values:?}, not {simplest:?}"));
        }

        // Pasted back as fixed values, it fails the same way.
        let pasted = run(&spec(
            inputs
                .iter()
                .zip(&values)
                .map(|((name, ty, _), value)| format!("{name}: {ty} = {value}"))
                .collect(),
        ));
        match (&assertion.outcome, &only(&pasted).outcome) {
            (Outcome::Failed(generated), Outcome::Failed(pasted)) => {
                assert_eq!(generated.left, pasted.left, "{condition}");
                assert_eq!(generated.right, pasted.right, "{condition}");
            }
            (Outcome::Errored(generated), Outcome::Errored(pasted)) => {
                assert_eq!(generated.label, pasted.label, "{condition}");
            }
            other => panic!("`{condition}` does not reproduce: {other:#?}"),
        }
    }
    missed
}
