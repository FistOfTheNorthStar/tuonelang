//! End-to-end tests for `tuo spec` and `tuo verify`, run against the real
//! binary. `tuo check` still parses/resolves/type-checks specs but never
//! executes them; these commands do.

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/specs/fixtures")
        .join(relative)
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(args)
        .output()
        .expect("the tuo binary runs")
}

fn path(name: &str) -> String {
    fixture(name).to_str().expect("utf-8 path").to_owned()
}

#[test]
fn spec_passes_for_a_program_whose_specs_hold() {
    let output = run(&["spec", &path("passing.tuo")]);
    assert!(output.status.success(), "all specs pass → success exit");
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    // Every spec is reported ok, and the summary counts them.
    assert!(stderr.contains("ok add"));
    assert!(stderr.contains("ok doubling works"));
    // Two spec blocks (the `add` spec holds two assertions but is one spec).
    assert!(stderr.contains("2 passed, 0 failed"));
}

#[test]
fn a_spec_on_a_function_calling_impl_members_runs() {
    // ADR-0032 Stage B (Q3): impl members run in the interpreter through the
    // ordinary function that calls them by qualified path.
    let output = run(&["spec", &path("interface_calls.tuo")]);
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(output.status.success(), "the spec passes: {stderr}");
    assert!(stderr.contains("ok total"));
    assert!(stderr.contains("1 passed, 0 failed"));
}

#[test]
fn spec_fails_and_reports_expected_and_actual() {
    let output = run(&["spec", &path("failing.tuo")]);
    assert!(!output.status.success(), "a failing spec → failure exit");
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(stderr.contains("FAILED double"));
    assert!(stderr.contains("assert failed: double(10) == 999"));
    assert!(stderr.contains("expected: 999I64"));
    assert!(stderr.contains("actual:   20I64"));
}

#[test]
fn a_failing_inequality_shows_both_sides() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("spec_operands");
    std::fs::create_dir_all(&dir).expect("scratch directory is creatable");
    let file = dir.join("pages.tuo");
    std::fs::write(
        &file,
        "fn pages(take rows: Int) -> Int { rows / 25 }\nspec pages { then pages(30) * 25 >= 30; }\n",
    )
    .expect("source is writable");
    let file = file.to_str().expect("a UTF-8 path");
    let output = run(&["spec", file]);
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(
        stderr.contains("    left:  25I64\n    right: 30I64\n"),
        "{stderr}"
    );
    assert!(!stderr.contains("expected:"), "{stderr}");

    let output = run(&["--message-format=json", "spec", file]);
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    let wire: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON envelope");
    let text = wire.to_string();
    assert!(text.contains(r#""left":"25I64""#), "{text}");
    assert!(text.contains(r#""right":"30I64""#), "{text}");
}

/// Write `source` to a scratch file named for the test, and return its path.
fn scratch(name: &str, source: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("spec_generated");
    std::fs::create_dir_all(&dir).expect("scratch directory is creatable");
    let file = dir.join(name);
    std::fs::write(&file, source).expect("source is writable");
    file.to_str().expect("a UTF-8 path").to_owned()
}

#[test]
fn a_failing_generated_input_is_shown_as_the_given_that_reproduces_it() {
    let file = scratch(
        "mid.tuo",
        "fn mid(take lo: Int, take hi: Int) -> Int { (lo + hi) / 2 }\n\
         spec \"between\" { given lo: Int, hi: Int; then lo > hi || lo <= mid(lo, hi); }\n\
         spec \"flag\" { given b: Bool; then b == !!b; }\n\
         spec \"range\" { given x: Int in 0..5000; then x >= 0; }\n",
    );
    let output = run(&["spec", &file]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(
        stderr.contains(
            "    given lo = 1, hi = 9223372036854775807 (case 4 of 100, shrunk)\n    \
             trap integer_overflow:"
        ),
        "{stderr}"
    );
    assert!(stderr.contains(", all 2 cases)\n"), "{stderr}");
    assert!(stderr.contains(", 100 cases)\n"), "{stderr}");

    let output = run(&["--message-format=json-lines", "spec", &file]);
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    let results: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON event"))
        .filter(|event: &serde_json::Value| event["event"] == "item")
        .collect();
    let cases = |index: usize| &results[index]["assertions"][0]["cases"];
    assert_eq!(
        *cases(0),
        serde_json::json!({
            "run": 4,
            "planned": 100,
            "exhaustive": false,
            "counterexample": {
                "inputs": [
                    { "name": "lo", "value": "1" },
                    { "name": "hi", "value": "9223372036854775807" },
                ],
                "case": 4,
                "shrunk": true,
            },
        }),
        "{stdout}"
    );
    assert_eq!(cases(1)["exhaustive"], true);
    assert_eq!(cases(2)["counterexample"], serde_json::Value::Null);
}

#[test]
fn cases_and_seed_search_further_on_request() {
    // One value in 4,000 fails, and the default hundred cases miss it.
    let file = scratch(
        "rare.tuo",
        "spec \"rare\" { given x: Int in 0..4000; then x != 2345; }\n",
    );
    assert!(run(&["spec", &file]).status.success());
    let output = run(&["spec", "--cases", "4000", &file]);
    assert!(!output.status.success(), "all 4,000 values are tried");
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(stderr.contains("given x = 2345 (case "), "{stderr}");
    assert!(run(&["spec", "--seed", "7", &file]).status.success());

    assert!(!run(&["spec", "--cases", "0", &file]).status.success());
    assert!(
        !run(&["spec", "--mutate", "--seed", "1", &file])
            .status
            .success()
    );
}

#[test]
fn spec_target_runs_only_the_named_function_s_specs() {
    // `--target double` in a program with `add` and `double` specs runs only
    // `double`'s (which fails here).
    let output = run(&["spec", "--target", "double", &path("passing.tuo")]);
    // `passing.tuo` has no `double` spec, so nothing runs → success.
    assert!(output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(stderr.contains("0 passed, 0 failed of 0 spec"));
}

#[test]
fn verify_runs_the_static_checks_and_the_specs() {
    let passing = run(&["verify", &path("passing.tuo")]);
    assert!(passing.status.success(), "clean program + passing specs");

    let failing = run(&["verify", &path("failing.tuo")]);
    assert!(!failing.status.success(), "a failing spec fails verify");
}

#[test]
fn check_does_not_execute_specs() {
    // `failing.tuo` type-checks fine; only its *assertion* is false. `check`
    // must succeed (it never runs specs), unlike `spec`/`verify`.
    let check = run(&["check", &path("failing.tuo")]);
    assert!(
        check.status.success(),
        "check parses/type-checks but does not execute specs"
    );
}

#[test]
fn spec_reports_measured_timing() {
    let output = run(&["spec", &path("passing.tuo")]);
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    // A duration unit appears in the summary — timing is instrumented.
    assert!(
        stderr.contains("µs") || stderr.contains("ms") || stderr.contains("s\n"),
        "the summary reports a measured duration"
    );
}

#[test]
fn a_runaway_recursion_is_a_failed_spec_not_a_crash() {
    let output = run(&["spec", &path("runaway-recursion.tuo")]);
    // A failing spec exits 1; a host stack overflow is an abort (signal).
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(stderr.contains("trap recursion_limit"), "{stderr}");
    // The thousand identical frames collapse into one line and a count.
    assert!(
        stderr.contains("more identical calls to `factorial`"),
        "{stderr}"
    );
    assert!(stderr.lines().count() < 20, "a compact report:\n{stderr}");
    // Locations are one-based, like every other diagnostic surface.
    assert!(stderr.contains("runaway-recursion.tuo:15:10"), "{stderr}");
}

#[test]
fn a_call_to_a_body_that_was_not_lowered_names_it_and_why() {
    // Before, the spec trapped "the interpreter only executes functions
    // present in the lowered MIR" and the build said a call left "the
    // lowered program", neither naming `widen` or the overflowing const.
    let spec = run(&["spec", &path("unlowered_body.tuo")]);
    assert!(!spec.status.success());
    let stderr = String::from_utf8(spec.stderr).expect("utf-8");
    assert!(
        stderr.contains(
            "`widen` was not lowered: `const BIG` cannot be evaluated: it overflows `I8`"
        ),
        "{stderr}"
    );
    let build = run(&["run", &path("unlowered_body.tuo")]);
    assert!(!build.status.success());
    let stderr = String::from_utf8(build.stderr).expect("utf-8");
    assert!(
        stderr
            .contains("error: lowering: `widen` was not lowered: `const BIG` cannot be evaluated"),
        "{stderr}"
    );
    // The interpreter cannot run an unlowered body either, so the note
    // pointing there must not appear.
    assert!(!stderr.contains("can still execute it"), "{stderr}");
}

#[test]
fn spec_mutate_reports_survivors_with_the_edited_line() {
    let output = run(&["spec", "--mutate", &path("mutation.tuo")]);
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    // Survivors are the result, not a failure.
    assert!(output.status.success(), "{stderr}");
    // The untested boundary survives and is shown as the edited source line.
    assert!(
        stderr.contains("in_range: 0 of 1 mutant(s) killed"),
        "{stderr}"
    );
    assert!(stderr.contains("survived"), "{stderr}");
    assert!(stderr.contains("`<=` -> `<`"), "{stderr}");
    assert!(stderr.contains("x < hi"), "{stderr}");
    // The exactly pinned function loses every mutant.
    assert!(
        stderr.contains("total: 1 of 1 mutant(s) killed"),
        "{stderr}"
    );
    // A function no spec reaches is named, not mutated.
    assert!(
        stderr.contains("report: not mutated, no spec reaches it"),
        "{stderr}"
    );
    assert!(
        stderr.contains("mutation score 50%: 1 of 2 killed, 1 survived"),
        "{stderr}"
    );
}

#[test]
fn spec_mutate_refuses_a_program_whose_specs_already_fail() {
    let output = run(&["spec", "--mutate", &path("failing.tuo")]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("utf-8");
    assert!(
        stderr.contains("the specs must pass on the unedited program first"),
        "{stderr}"
    );
}

#[test]
fn spec_mutate_machine_output_has_one_item_per_mutant() {
    let output = run(&[
        "--message-format=json-lines",
        "spec",
        "--mutate",
        &path("mutation.tuo"),
    ]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    let events: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is JSON"))
        .collect();
    let items = |kind: &str| -> Vec<&serde_json::Value> {
        events
            .iter()
            .filter(|event| event["event"] == "item" && event["kind"] == kind)
            .collect()
    };
    let mutants = items("mutant");
    assert_eq!(mutants.len(), 2, "{stdout}");
    let survivor = mutants
        .iter()
        .find(|event| event["verdict"] == "survived")
        .expect("one survivor");
    assert_eq!(survivor["function"], "in_range");
    assert_eq!(survivor["operator"], "boundary");
    assert_eq!(survivor["original"], "<=");
    assert_eq!(survivor["replacement"], "<");
    let killed = mutants
        .iter()
        .find(|event| event["function"] == "total")
        .expect("total's mutant");
    assert_eq!(killed["killed_by"]["spec"], "total");
    assert_eq!(items("mutation_unreached").len(), 1);
    let finished = events.last().expect("a finished event");
    assert_eq!(finished["event"], "finished");
    // An item's verdict never replaces the event's own status.
    assert!(mutants.iter().all(|event| event["status"] == "ok"));
    assert_eq!(finished["summary"]["killed"], 1);
    assert_eq!(finished["summary"]["survived"], 1);
    assert_eq!(finished["summary"]["unreached"], 1);
}
