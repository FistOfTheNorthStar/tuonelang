//! The `tuo spec` and `tuo verify` commands.
//!
//! `tuo spec` **executes** a program's specs: it runs the front end, lowers
//! each spec to verified MIR, and drives its assertions through the reference
//! interpreter in a deterministic sandbox (bounded instruction fuel, recursion
//! depth, and memory). `tuo spec --target <name>` narrows execution to the
//! specs of one function (or a free-standing spec of that name). `tuo verify`
//! performs every static check *and* runs the specs — a superset of both
//! `tuo check` and `tuo spec`.
//!
//! Neither command promises any particular latency; both report the measured
//! execution time so it can be observed. A program with front-end errors is
//! refused (a broken spec does not run — ADR-0002).
//!
//! In `human` mode results render to stderr. In a machine format the run is a
//! [`crate::protocol`] event stream on stdout: `started`, a `progress` event
//! per stage (spec execution is potentially long-running), one `item` event
//! per executed spec as it finishes (payload `kind: "spec_result"`), then
//! `finished` with a summary. Because `json-lines` flushes each event
//! immediately, a consumer watches specs complete in real time.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};
use tuo_compiler::IncrementalSession;
use tuo_compiler::diagnostics;
use tuo_compiler::source::{SourceId, SourceMap, Span};
use tuo_spec::mutate::{MutantResult, MutantStatus};
use tuo_spec::report::{
    AssertionResult, CaseReport, Outcome, SkippedSpec, SpecReport, SpecRun, TrapReport,
};
use tuo_spec::{Limits, MutationOutcome, MutationReport, RunOutcome, Search, Selection};

use crate::output::OutputMode;
use crate::protocol::{self, Emitter, Event, ProtocolCommand, Status};

/// Load `files` into one program snapshot, reporting a read error through
/// `mode`.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: in human mode read errors go to stderr"
)]
fn load(
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
) -> Result<(SourceMap, Vec<SourceId>, Vec<SourceId>), ExitCode> {
    let mut map = SourceMap::new();
    let mut sources = Vec::new();
    for path in files {
        let display = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if mode.is_machine() {
                    protocol::io_error(command, mode, &display, &error.to_string());
                } else {
                    eprintln!("error: cannot read {display}: {error}");
                }
                return Err(ExitCode::FAILURE);
            }
        };
        let file = map.intern_file(&display);
        match map.add_source(file, text.as_str()) {
            Ok(id) => sources.push(id),
            Err(error) => {
                if mode.is_machine() {
                    protocol::io_error(command, mode, &display, &error.to_string());
                } else {
                    eprintln!("error: {display}: {error}");
                }
                return Err(ExitCode::FAILURE);
            }
        }
    }
    let program = crate::stdlib_input::with_referenced_stdlib(&mut map, &sources);
    Ok((map, program, sources))
}

/// `tuo spec [--target] <files>`: execute the selected specs.
pub(crate) fn run(
    target: Option<String>,
    files: &[PathBuf],
    search: Search,
    mode: OutputMode,
) -> ExitCode {
    let (map, sources, scope) = match load(files, ProtocolCommand::Spec, mode) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let selection = target.map_or(Selection::All, Selection::Target);
    execute(
        &map,
        &sources,
        &scope,
        (&selection, search),
        files,
        ProtocolCommand::Spec,
        mode,
    )
}

/// `tuo spec --mutate [--target] <files>`: measure whether the specs notice
/// small edits to the program (see [`tuo_spec::mutate`]).
///
/// Fails only when no measurement could be made — front-end errors, or a
/// spec that already fails on the unedited program. Surviving mutants are the
/// result, not a failure: some are edits that change nothing.
pub(crate) fn mutate(target: Option<&str>, files: &[PathBuf], mode: OutputMode) -> ExitCode {
    let (map, sources, scope) = match load(files, ProtocolCommand::Spec, mode) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    mutate_loaded(
        &map,
        &sources,
        &scope,
        target,
        files,
        ProtocolCommand::Spec,
        mode,
    )
}

/// Mutation-test an already-loaded program: the shared body of
/// `tuo spec --mutate <files>` and the package form `tuo test --mutate`.
/// `scope` is the sources whose functions are mutated and whose specs run.
pub(crate) fn mutate_loaded(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    target: Option<&str>,
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
) -> ExitCode {
    let outcome = tuo_spec::mutate(map, sources, scope, target, Limits::default());
    if mode.is_machine() {
        mutation_machine(&outcome, map, files, command, mode)
    } else {
        mutation_human(&outcome, map)
    }
}

/// Human mode for `--mutate`: survivors and invalid mutants one per line with
/// the edited source line, per-function tallies, unreached functions, then the
/// score.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: stderr carries diagnostics and results"
)]
fn mutation_human(outcome: &MutationOutcome, map: &SourceMap) -> ExitCode {
    match outcome {
        MutationOutcome::NotChecked(problems) => {
            if !problems.is_empty() {
                eprint!("{}", diagnostics::render::render_all(problems, map));
            }
            eprintln!("error: cannot mutate: the program has front-end errors");
            ExitCode::FAILURE
        }
        MutationOutcome::BaselineFailed(report) => {
            eprint!("{}", present(report, map));
            eprintln!("error: cannot mutate: the specs must pass on the unedited program first");
            ExitCode::FAILURE
        }
        MutationOutcome::Ran(report) => {
            eprint!("{}", present_mutation(report, map));
            ExitCode::SUCCESS
        }
    }
}

/// Render a mutation report as human-readable text.
fn present_mutation(report: &MutationReport, map: &SourceMap) -> String {
    let mut out = String::new();
    // A function is its name *and* its file: a package graph can hold two
    // `main`s (every scaffolded package has one), which must not be merged.
    let mut functions: Vec<(&str, SourceId)> = Vec::new();
    for mutant in &report.mutants {
        let key = (mutant.function.as_str(), mutant.span.source());
        if !functions.contains(&key) {
            functions.push(key);
        }
    }
    for &(function, source) in &functions {
        let mine: Vec<&MutantResult> = report
            .mutants
            .iter()
            .filter(|mutant| mutant.function == function && mutant.span.source() == source)
            .collect();
        let killed = mine
            .iter()
            .filter(|mutant| matches!(mutant.status, MutantStatus::Killed(_)))
            .count();
        let shared = functions
            .iter()
            .filter(|(name, _)| *name == function)
            .count()
            > 1;
        let label = match map.get_source(source) {
            Some(text) if shared => format!("{function} ({})", map.file_name(text.file())),
            _ => function.to_owned(),
        };
        out.push_str(&format!(
            "{label}: {killed} of {} mutant(s) killed\n",
            mine.len()
        ));
        for mutant in mine {
            let verdict = match &mutant.status {
                MutantStatus::Killed(_) => continue,
                MutantStatus::Survived => "survived",
                MutantStatus::Invalid(_) => "invalid ",
            };
            out.push_str(&format!(
                "  {verdict} {}  `{}` -> `{}`\n",
                location(map, mutant.span),
                mutant.original,
                mutant.replacement,
            ));
            if let MutantStatus::Invalid(reason) = &mutant.status {
                out.push_str(&format!("           {reason}\n"));
            } else if let Some(line) = mutant.edited_line(map) {
                out.push_str(&format!("           {line}\n"));
            }
        }
    }
    for function in &report.unreached {
        out.push_str(&format!(
            "{}: not mutated, no spec reaches it ({})\n",
            function.name,
            location(map, function.span)
        ));
    }
    let killed = report.killed();
    let valid = killed + report.survived();
    let score = report
        .score()
        .map_or_else(|| "n/a".to_owned(), |score| format!("{score:.0}%"));
    out.push_str(&format!(
        "\nmutation score {score}: {killed} of {valid} killed, {} survived, {} invalid, \
         {} function(s) unreached, in {}\n",
        report.survived(),
        report.invalid(),
        report.unreached.len(),
        format_duration(report.duration),
    ));
    if report.survived() > 0 {
        out.push_str(
            "a survivor is a behavior no spec pins down, or an edit that changes nothing\n",
        );
    }
    out
}

/// Machine mode for `--mutate`: one `item` per mutant (`kind: "mutant"`) and
/// per unreached function (`kind: "mutation_unreached"`), then a `finished`
/// summary with the score.
fn mutation_machine(
    outcome: &MutationOutcome,
    map: &SourceMap,
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
) -> ExitCode {
    let Some(mut emitter) = mode.emitter(command) else {
        return ExitCode::FAILURE;
    };
    let names: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
    let write = (|| -> std::io::Result<()> {
        emitter.emit(&Event::started(&names))?;
        match outcome {
            MutationOutcome::NotChecked(problems) => emit_not_checked(&mut emitter, problems, map),
            MutationOutcome::BaselineFailed(report) => emit_ran(&mut emitter, report, map),
            MutationOutcome::Ran(report) => emit_mutation(&mut emitter, report, map),
        }
    })();
    if write.is_err() {
        mode.log("protocol: stdout write failed");
    }
    if matches!(outcome, MutationOutcome::Ran(_)) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Emit the stream for a completed mutation run.
fn emit_mutation(
    emitter: &mut Emitter<std::io::Stdout>,
    report: &MutationReport,
    map: &SourceMap,
) -> std::io::Result<()> {
    emitter.emit(&Event::progress(
        "mutating",
        format!("ran {} mutant(s)", report.mutants.len()),
    ))?;
    for mutant in &report.mutants {
        let (verdict, killed_by, reason) = match &mutant.status {
            MutantStatus::Killed(kill) => (
                "killed",
                json!({
                    "spec": kill.spec,
                    "assertion": kill.assertion,
                    "trap": kill.trap,
                }),
                Value::Null,
            ),
            MutantStatus::Survived => ("survived", Value::Null, Value::Null),
            MutantStatus::Invalid(reason) => ("invalid", Value::Null, json!(reason)),
        };
        let payload = json!({
            "kind": "mutant",
            "function": mutant.function,
            "range": protocol::range(mutant.span, map),
            "operator": mutant.operator.label(),
            "original": mutant.original,
            "replacement": mutant.replacement,
            "verdict": verdict,
            "killed_by": killed_by,
            "reason": reason,
            "duration_micros": mutant.duration.as_micros(),
        });
        emitter.emit(&Event::item(Status::Ok, payload))?;
    }
    for function in &report.unreached {
        let payload = json!({
            "kind": "mutation_unreached",
            "function": function.name,
            "range": protocol::range(function.span, map),
        });
        emitter.emit(&Event::item(Status::Ok, payload))?;
    }
    let summary = json!({
        "mutants": report.mutants.len(),
        "killed": report.killed(),
        "survived": report.survived(),
        "invalid": report.invalid(),
        "unreached": report.unreached.len(),
        "score": report.score(),
        "duration_micros": report.duration.as_micros(),
    });
    emitter.emit(&Event::finished(Status::Ok, summary))?;
    emitter.finish()
}

/// `tuo verify [--affected-by <file>] <files>`: all static checks, then run
/// the selected specs.
///
/// `tuo spec` already runs the front end and refuses a program with errors,
/// so it *is* the static-plus-dynamic check; `verify` is its whole-program
/// form and exists as the named command the workflow expects. With
/// `affected_by` set, only the specs whose semantic dependencies touch a symbol
/// defined in that file execute — the specs an edit to it could have changed,
/// selected through the incremental dependency graph. Without it, every spec
/// runs.
pub(crate) fn verify(affected_by: Option<&Path>, files: &[PathBuf], mode: OutputMode) -> ExitCode {
    let (map, sources, scope) = match load(files, ProtocolCommand::Verify, mode) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let selection = match affected_by {
        Some(path) => match affected_selection(files, path, mode) {
            Ok(selection) => selection,
            Err(code) => return code,
        },
        None => Selection::All,
    };
    execute(
        &map,
        &sources,
        &scope,
        (&selection, Search::default()),
        files,
        ProtocolCommand::Verify,
        mode,
    )
}

/// Build a [`Selection::Affected`] for the specs whose dependencies touch a
/// symbol defined in `changed` (which must be one of `files`), driving the
/// incremental session's `affected_specs`.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: usage errors go to stderr in human mode"
)]
fn affected_selection(
    files: &[PathBuf],
    changed: &Path,
    mode: OutputMode,
) -> Result<Selection, ExitCode> {
    let mut session = IncrementalSession::new();
    let mut changed_file = None;
    for path in files {
        let display = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if mode.is_machine() {
                    protocol::io_error(ProtocolCommand::Verify, mode, &display, &error.to_string());
                } else {
                    eprintln!("error: cannot read {display}: {error}");
                }
                return Err(ExitCode::FAILURE);
            }
        };
        let file = session.set_file(&display, &text);
        if same_path(path, changed) {
            changed_file = Some(file);
        }
    }
    // Give the session the program `load` builds — the user's files, then the
    // standard-library modules they name — so the selection is computed over
    // the program that runs. (The user's files come first in both, so their
    // symbols coincide either way; this keeps the session from analysing a
    // program in which every library call is unresolved.)
    let texts: Vec<String> = files
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    for module in crate::stdlib_input::referenced_modules(&texts) {
        session.set_file(module.name, module.source);
    }
    let Some(changed_file) = changed_file else {
        if !mode.is_machine() {
            eprintln!(
                "error: --affected-by {} is not one of the input files",
                changed.display()
            );
        }
        return Err(ExitCode::FAILURE);
    };
    match session.affected_specs(&[changed_file]) {
        Ok(symbols) => Ok(Selection::Affected(symbols)),
        Err(_) => Ok(Selection::All),
    }
}

/// Whether two paths refer to the same file (canonicalizing when possible, so
/// `./a.tuo` matches `a.tuo`; falls back to a literal compare).
fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Run the specs and present the outcome; the shared body of `spec`/`verify`
/// and the package-aware `tuo test`/`tuo verify`, which pre-load a resolved
/// package graph into `map`/`sources`.
pub(crate) fn execute(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    (selection, search): (&Selection, Search),
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
) -> ExitCode {
    // Only the program's own specs run; a standard-library module loaded
    // beside it (ADR-0038) is checked with it but keeps its specs to itself.
    let outcome =
        tuo_spec::run_searching(map, sources, scope, selection, Limits::default(), search);
    if mode.is_machine() {
        report_machine(&outcome, map, files, command, mode)
    } else {
        report_human(&outcome, map)
    }
}

/// Human mode: render diagnostics or results to stderr; exit by outcome.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: stderr carries diagnostics and results"
)]
fn report_human(outcome: &RunOutcome, map: &SourceMap) -> ExitCode {
    match outcome {
        RunOutcome::NotChecked(problems) => {
            if !problems.is_empty() {
                eprint!("{}", diagnostics::render::render_all(problems, map));
            }
            eprintln!("error: cannot run specs: the program has front-end errors");
            ExitCode::FAILURE
        }
        RunOutcome::Ran(report) => {
            eprint!("{}", present(report, map));
            if report.passed() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

/// Machine mode: drive the protocol event stream on stdout.
fn report_machine(
    outcome: &RunOutcome,
    map: &SourceMap,
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
) -> ExitCode {
    let Some(mut emitter) = mode.emitter(command) else {
        return ExitCode::FAILURE;
    };
    let names: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
    let write = (|| -> std::io::Result<()> {
        emitter.emit(&Event::started(&names))?;
        match outcome {
            RunOutcome::NotChecked(problems) => emit_not_checked(&mut emitter, problems, map),
            RunOutcome::Ran(report) => emit_ran(&mut emitter, report, map),
        }
    })();
    if write.is_err() {
        mode.log("protocol: stdout write failed");
    }
    let passed = match outcome {
        RunOutcome::NotChecked(_) => false,
        RunOutcome::Ran(report) => report.passed(),
    };
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Emit the stream for a program the front end rejected: each diagnostic as a
/// `diagnostic` event, then `finished`/`error`.
fn emit_not_checked(
    emitter: &mut Emitter<std::io::Stdout>,
    problems: &[diagnostics::Diagnostic],
    map: &SourceMap,
) -> std::io::Result<()> {
    for problem in problems {
        emitter.emit(&Event::diagnostic(problem, map))?;
    }
    let summary = json!({ "checked": false, "reason": "front-end errors" });
    emitter.emit(&Event::finished(Status::Error, summary))?;
    emitter.finish()
}

/// Emit the stream for an executed program: a `progress` event, one `item`
/// event per run (and per skipped spec), then a `finished` summary.
fn emit_ran(
    emitter: &mut Emitter<std::io::Stdout>,
    report: &SpecReport,
    map: &SourceMap,
) -> std::io::Result<()> {
    emitter.emit(&Event::progress(
        "executing",
        format!("running {} spec(s)", report.runs.len()),
    ))?;
    for run in &report.runs {
        let status = if run.passed() {
            Status::Ok
        } else {
            Status::Error
        };
        emitter.emit(&Event::item(status, spec_run_payload(run, map)))?;
    }
    for skipped in &report.skipped {
        emitter.emit(&Event::item(Status::Ok, skipped_payload(skipped, map)))?;
    }
    let ran = report.ran();
    let failed = report.failures();
    let summary = json!({
        "passed": ran - failed,
        "failed": failed,
        "ran": ran,
        "skipped": report.skipped.len(),
        "duration_micros": report.total_duration().as_micros(),
    });
    let status = if report.passed() {
        Status::Ok
    } else {
        Status::Error
    };
    emitter.emit(&Event::finished(status, summary))?;
    emitter.finish()
}

/// The `item` event payload for one executed spec: its stable identity, source
/// range, per-assertion results, and measured duration.
fn spec_run_payload(run: &SpecRun, map: &SourceMap) -> Value {
    json!({
        "kind": "spec_result",
        "id": run.symbol.to_string(),
        "name": run.name,
        "target": run.target.map(|symbol| symbol.to_string()),
        "range": protocol::range(run.span, map),
        "duration_micros": run.duration.as_micros(),
        "passed": run.passed(),
        "assertions": run
            .assertions
            .iter()
            .map(|assertion| assertion_payload(assertion, map))
            .collect::<Vec<_>>(),
    })
}

/// The payload for one assertion result.
fn assertion_payload(assertion: &AssertionResult, map: &SourceMap) -> Value {
    let (status, detail) = match &assertion.outcome {
        Outcome::Passed => ("passed", Value::Null),
        Outcome::Failed(failure) => (
            "failed",
            json!({
                "expected": failure.expected,
                "actual": failure.actual,
                "left": failure.left,
                "right": failure.right,
            }),
        ),
        Outcome::Errored(trap) => ("errored", trap_payload(trap, map)),
    };
    json!({
        "assertion": assertion.kind.keyword(),
        "source": assertion.source,
        "range": protocol::range(assertion.span, map),
        "outcome": status,
        "detail": detail,
        "cases": assertion.cases.as_ref().map(cases_payload),
    })
}

/// The payload for an assertion's generated cases (ADR-0053).
fn cases_payload(cases: &CaseReport) -> Value {
    json!({
        "run": cases.run,
        "planned": cases.planned,
        "exhaustive": cases.exhaustive,
        "counterexample": cases.counterexample.as_ref().map(|found| json!({
            "inputs": found
                .inputs
                .iter()
                .map(|input| json!({ "name": input.name, "value": input.value }))
                .collect::<Vec<_>>(),
            "case": found.case,
            "shrunk": found.shrunk,
        })),
    })
}

/// The payload for a trap: its label, message, span, and TDG call trace.
fn trap_payload(trap: &TrapReport, map: &SourceMap) -> Value {
    json!({
        "trap": trap.label,
        "message": trap.message,
        "range": protocol::range(trap.span, map),
        "trace": trap
            .trace
            .iter()
            .map(|frame| json!({
                "function": frame.function,
                "range": protocol::range(frame.span, map),
            }))
            .collect::<Vec<_>>(),
    })
}

/// The payload for a skipped (not-lowered) spec.
fn skipped_payload(skipped: &SkippedSpec, map: &SourceMap) -> Value {
    json!({
        "kind": "spec_skipped",
        "id": skipped.symbol.to_string(),
        "name": skipped.name,
        "reason": skipped.reason,
        "range": protocol::range(skipped.span, map),
    })
}

// ---- Human rendering (deterministic text; not a protocol) ----

/// Render a report as human-readable text.
fn present(report: &SpecReport, map: &SourceMap) -> String {
    let mut out = String::new();
    for run in &report.runs {
        present_run(&mut out, run, map);
    }
    for skipped in &report.skipped {
        out.push_str(&format!(
            "skip {} — {} ({})\n",
            skipped.name,
            skipped.reason,
            location(map, skipped.span)
        ));
    }
    out.push_str(&summary(report));
    out
}

/// Render one spec's assertions and per-spec timing.
fn present_run(out: &mut String, run: &SpecRun, map: &SourceMap) {
    let status = if run.passed() { "ok" } else { "FAILED" };
    out.push_str(&format!(
        "{status} {} ({}, {}{})\n",
        run.name,
        location(map, run.span),
        format_duration(run.duration),
        cases_tried(run)
    ));
    for assertion in &run.assertions {
        match &assertion.outcome {
            Outcome::Passed => {}
            Outcome::Failed(failure) => {
                out.push_str(&format!(
                    "  {} failed: {} ({})\n",
                    assertion.kind.keyword(),
                    assertion.source,
                    location(map, assertion.span)
                ));
                present_counterexample(out, assertion);
                if let (Some(expected), Some(actual)) = (&failure.expected, &failure.actual) {
                    out.push_str(&format!("    expected: {expected}\n"));
                    out.push_str(&format!("    actual:   {actual}\n"));
                } else if let (Some(left), Some(right)) = (&failure.left, &failure.right) {
                    out.push_str(&format!("    left:  {left}\n"));
                    out.push_str(&format!("    right: {right}\n"));
                }
            }
            Outcome::Errored(trap) => {
                out.push_str(&format!(
                    "  {} trapped: {} ({})\n",
                    assertion.kind.keyword(),
                    assertion.source,
                    location(map, assertion.span)
                ));
                present_counterexample(out, assertion);
                present_trap(out, trap, &run.name, map);
            }
        }
    }
}

/// How many generated inputs a passing spec was checked on, as a suffix for its
/// line; empty when it has none, or when it failed (the counterexample says).
/// The assertion that ran the fewest speaks for the spec.
fn cases_tried(run: &SpecRun) -> String {
    let fewest = run
        .assertions
        .iter()
        .filter_map(|assertion| assertion.cases.as_ref())
        .min_by_key(|cases| (cases.run >= cases.planned, cases.run));
    let Some(cases) = fewest.filter(|_| run.passed()) else {
        return String::new();
    };
    let plural = if cases.planned == 1 { "" } else { "s" };
    if cases.run < cases.planned {
        format!(
            ", {} of {} cases: instruction budget used up",
            cases.run, cases.planned
        )
    } else if cases.exhaustive {
        format!(", all {} case{plural}", cases.run)
    } else {
        format!(", {} case{plural}", cases.run)
    }
}

/// Render the generated inputs that made an assertion fail, as the `given`
/// that would reproduce it.
fn present_counterexample(out: &mut String, assertion: &AssertionResult) {
    let Some(cases) = &assertion.cases else {
        return;
    };
    let Some(found) = &cases.counterexample else {
        return;
    };
    let inputs: Vec<String> = found
        .inputs
        .iter()
        .map(|input| format!("{} = {}", input.name, input.value))
        .collect();
    out.push_str(&format!(
        "    given {} (case {} of {}{})\n",
        inputs.join(", "),
        found.case,
        cases.planned,
        if found.shrunk { ", shrunk" } else { "" }
    ));
}

/// Render a trap's cause and TDG call trace.
fn present_trap(out: &mut String, trap: &TrapReport, spec: &str, map: &SourceMap) {
    out.push_str(&format!(
        "    trap {}: {} ({})\n",
        trap.label,
        trap.message,
        location(map, trap.span)
    ));
    // A runaway recursion is a thousand identical frames; one line and a
    // count say the same thing, and a report a person (or a model being
    // shown its own failure) can read.
    let mut frames = trace_runs(&trace_frames(trap));
    for (function, span, repeats) in frames.drain(..) {
        // An assertion runs as a synthetic `spec$…` function; name it as the
        // reader wrote it.
        let shown = if function.starts_with("spec$") {
            format!("spec {spec}")
        } else {
            function.to_owned()
        };
        out.push_str(&format!("      at {shown} ({})\n", location(map, span)));
        if repeats > 1 {
            out.push_str(&format!(
                "      ... {} more identical call{} to `{function}`\n",
                repeats - 1,
                if repeats == 2 { "" } else { "s" }
            ));
        }
    }
}

/// The trace's frames as `(function, span)` pairs.
fn trace_frames(trap: &TrapReport) -> Vec<(&str, Span)> {
    trap.trace
        .iter()
        .map(|frame| (frame.function.as_str(), frame.span))
        .collect()
}

/// Collapse consecutive identical frames into `(function, span, count)` runs.
fn trace_runs<'a>(frames: &[(&'a str, Span)]) -> Vec<(&'a str, Span, usize)> {
    let mut runs: Vec<(&str, Span, usize)> = Vec::new();
    for &(function, span) in frames {
        match runs.last_mut() {
            Some((last, last_span, count)) if *last == function && *last_span == span => {
                *count += 1;
            }
            _ => runs.push((function, span, 1)),
        }
    }
    runs
}

/// A one-line pass/fail/timing summary.
fn summary(report: &SpecReport) -> String {
    let ran = report.ran();
    let failed = report.failures();
    let passed = ran - failed;
    let mut line = format!(
        "\n{passed} passed, {failed} failed of {ran} spec{} in {}",
        if ran == 1 { "" } else { "s" },
        format_duration(report.total_duration())
    );
    if !report.skipped.is_empty() {
        line.push_str(&format!("; {} skipped", report.skipped.len()));
    }
    line.push('\n');
    line
}

/// `file:line:col` for a span (one-based, as every other diagnostic surface
/// prints it), or `?` if it cannot be located.
fn location(map: &SourceMap, span: Span) -> String {
    let Some(text) = map.get_source(span.source()) else {
        return "?".to_owned();
    };
    let file = map.file_name(text.file());
    match text.line_col(span.range().start()) {
        Ok(lc) => format!("{file}:{}:{}", lc.line + 1, lc.column + 1),
        Err(_) => file.to_owned(),
    }
}

/// A stable, human-readable duration rendering.
fn format_duration(duration: Duration) -> String {
    let micros = duration.as_micros();
    if micros < 1_000 {
        format!("{micros}µs")
    } else if micros < 1_000_000 {
        format!("{:.3}ms", duration.as_secs_f64() * 1_000.0)
    } else {
        format!("{:.3}s", duration.as_secs_f64())
    }
}
