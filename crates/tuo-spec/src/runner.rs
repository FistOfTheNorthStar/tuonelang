//! The spec runner: front end → MIR spec lowering → sandboxed execution.
//!
//! [`run`] drives one program snapshot end to end. It runs the front-end
//! stages directly (parse → resolve → type-check → ownership-check, the same
//! sequence the `tuo check` facade runs); refuses to execute anything if the
//! program has front-end errors (a broken spec does not run — ADR-0002);
//! lowers every spec to verified MIR ([`tuo_mir::lower_specs`]); builds one
//! [`Interpreter`](tuo_mir_interp::Interpreter) over the whole program (whose
//! constructor enforces the mandatory verification gate); and executes each
//! selected spec's assertions under the configured [`Limits`].
//!
//! Every assertion runs in the interpreter's deterministic sandbox with
//! instruction fuel, a recursion-depth ceiling, and a memory (live-value)
//! budget — no host filesystem, network, clock, or randomness is reachable,
//! because MIR has no instruction that could reach them. Execution is timed
//! (per spec) so callers can report actual latency; the runner promises no
//! particular speed.

use std::time::Instant;

use tuo_ast::Ast;
use tuo_diagnostics::{Diagnostic, Severity};
use tuo_mir::{InputDomain, SpecAssertion, SpecMir};
use tuo_mir_interp::{Interpreter, RuntimeError, Value};
use tuo_resolve::{Resolution, SymbolId};
use tuo_source::{SourceId, SourceMap, Span};

pub use tuo_mir_interp::Limits;

use crate::generate::{self, Cases, Tree};
use crate::report::{
    AssertionResult, CaseReport, Counterexample, Failure, GeneratedInput, Outcome, SkippedSpec,
    SpecReport, SpecRun, TraceFrame, TrapReport,
};

/// Which specs to execute.
#[derive(Clone, Debug, Default)]
pub enum Selection {
    /// Every spec in the program.
    #[default]
    All,
    /// Only specs attached to the function named `target`, plus free-standing
    /// specs whose written name equals `target`.
    Target(String),
    /// Only the specs whose own symbol is in this set — the *affected* specs an
    /// edit may have changed, computed from their semantic dependency graphs
    /// (see `tuo_compiler::IncrementalSession::affected_specs`). A spec not in
    /// the set is skipped because nothing it depends on changed; this lets
    /// `tuo verify` re-run only the specs an edit could have invalidated.
    Affected(Vec<SymbolId>),
}

/// How hard to look for a failing input of a spec whose inputs are generated
/// (ADR-0053). Specs over fixed values are unaffected.
///
/// A spec tries the same inputs every time for the same `Search`, and the
/// default never varies; a larger or differently seeded search is something
/// to ask for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Search {
    /// How many cases each assertion is checked on, at least one.
    pub cases: u32,
    /// Selects a different sequence of inputs.
    pub seed: u64,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            cases: 100,
            seed: 0,
        }
    }
}

/// The instructions a spec may spend per case asked for, before it stops
/// starting new ones: 100,000,000 in all by default. Each case is also under
/// the ordinary per-run [`Limits`].
const FUEL_PER_CASE: u64 = 1_000_000;

/// The most runs spent simplifying one failure.
const MAX_SHRINK_RUNS: u32 = 2_000;

/// The outcome of attempting a spec run.
#[derive(Clone, Debug)]
pub enum RunOutcome {
    /// The front end rejected the program; no spec executed. The diagnostics
    /// are the front-end errors (and warnings) in stage order.
    NotChecked(Vec<Diagnostic>),
    /// The program checked; these are the results of the executed specs.
    Ran(SpecReport),
}

/// Run the specs of the program formed by `sources` (drawn from `map`),
/// selecting with `selection` and bounding each execution with `limits`.
///
/// Returns [`RunOutcome::NotChecked`] with the front-end diagnostics if the
/// program does not check, and [`RunOutcome::Ran`] with a [`SpecReport`]
/// otherwise. Never panics: interpreter aborts become structured
/// [`Outcome::Errored`] results.
#[must_use]
pub fn run(
    map: &SourceMap,
    sources: &[SourceId],
    selection: &Selection,
    limits: Limits,
) -> RunOutcome {
    run_scoped(map, sources, sources, selection, limits)
}

/// [`run`], executing only the specs written in `scope` — a subset of
/// `sources`.
///
/// The whole program is still checked and lowered; only which specs execute
/// changes. A host that loads standard-library modules beside the user's files
/// (ADR-0038) scopes the run to the user's files, so `tuo spec` reports the
/// program's specs rather than also re-running the library's own.
#[must_use]
pub fn run_scoped(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    selection: &Selection,
    limits: Limits,
) -> RunOutcome {
    run_searching(map, sources, scope, selection, limits, Search::default())
}

/// [`run_scoped`], with a chosen [`Search`] for specs whose inputs are
/// generated.
#[must_use]
pub fn run_searching(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    selection: &Selection,
    limits: Limits,
    search: Search,
) -> RunOutcome {
    on_spec_stack(limits, || {
        run_on_this_thread(map, sources, scope, selection, limits, search)
    })
}

/// Run `work` on a thread whose stack is sized for `limits`.
///
/// The interpreter recurses on the host stack once per tuonelang call, so
/// the recursion ceiling is only a ceiling if the host stack outlasts it. A
/// debug build spends ~10-13 KiB of host stack per interpreted call, and an
/// 8 MiB main thread overflowed at about 700 calls — before the default
/// 1,024 — killing the process (`fatal runtime error: stack overflow`)
/// instead of reporting `RecursionLimit`. So the run gets its own thread
/// with a stack sized from the configured depth.
pub(crate) fn on_spec_stack<T: Send>(limits: Limits, work: impl FnOnce() -> T + Send) -> T {
    let stack = spec_stack_size(limits);
    let work = std::sync::Mutex::new(Some(work));
    let take = || {
        work.lock()
            .ok()
            .and_then(|mut slot| slot.take())
            .map(|work| work())
    };
    std::thread::scope(|scope_| {
        let worker = std::thread::Builder::new()
            .name("tuo-spec".to_owned())
            .stack_size(stack)
            .spawn_scoped(scope_, take);
        let ran = match worker {
            Ok(handle) => match handle.join() {
                Ok(outcome) => outcome,
                Err(panic) => std::panic::resume_unwind(panic),
            },
            // No thread to be had (resource exhaustion): run here, as before.
            Err(_) => None,
        };
        match ran {
            Some(outcome) => outcome,
            None => take().unwrap_or_else(|| unreachable!("the work runs exactly once")),
        }
    })
}

/// The host stack a thread running specs under `limits` needs.
pub(crate) fn spec_stack_size(limits: Limits) -> usize {
    usize::try_from(limits.max_call_depth)
        .unwrap_or(usize::MAX)
        .saturating_mul(HOST_STACK_PER_CALL)
        .max(MIN_HOST_STACK)
}

/// Host stack reserved per permitted interpreter call (see [`run_scoped`]):
/// several times the debug build's measured use, so an optimized build has a
/// wide margin too. Reserved, not committed — untouched pages cost nothing.
const HOST_STACK_PER_CALL: usize = 64 * 1024;

/// The smallest stack a spec run gets, whatever its configured depth.
const MIN_HOST_STACK: usize = 64 * 1024 * 1024;

fn run_on_this_thread(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    selection: &Selection,
    limits: Limits,
    search: Search,
) -> RunOutcome {
    let lowered = match front_end(map, sources) {
        Ok(lowered) => lowered,
        Err(diagnostics) => return RunOutcome::NotChecked(diagnostics),
    };
    let (resolution, specs) = (&lowered.resolution, &lowered.specs);

    // The interpreter constructor is the mandatory verification gate. Lowering
    // is expected to emit verifiable MIR; if it somehow did not, surface that
    // as diagnostics rather than executing malformed MIR. Tracing stays off —
    // failure reporting uses the trap's own backtrace, not the full trace.
    let interpreter = match Interpreter::new(&specs.program, &lowered.types)
        .map(|interpreter| interpreter.with_limits(limits))
    {
        Ok(interpreter) => interpreter,
        Err(problems) => return RunOutcome::NotChecked(problems),
    };

    let mut report = SpecReport::default();
    for skipped in &specs.skipped {
        if !scope.contains(&skipped.span.source()) {
            continue;
        }
        report.skipped.push(SkippedSpec {
            symbol: skipped.symbol,
            name: skipped.name.clone(),
            reason: skipped.reason.clone(),
            span: skipped.span,
        });
    }
    for spec in &specs.specs {
        if !scope.contains(&spec.span.source()) || !selects(selection, spec, resolution) {
            continue;
        }
        report.runs.push(run_one(&interpreter, spec, map, search));
    }
    RunOutcome::Ran(report)
}

/// A program that passed the front end, lowered for spec execution.
pub(crate) struct Lowered {
    /// Name resolution, for spec selection.
    pub(crate) resolution: Resolution,
    /// The type-check result the interpreter is built over.
    pub(crate) types: tuo_types::TypeckResult,
    /// The program's functions and the specs' synthetic assertion functions.
    pub(crate) specs: tuo_mir::spec::SpecProgram,
}

/// Run the front end over `sources` and lower the specs, or return the
/// front-end diagnostics if any is an error.
///
/// The spec runner is a MIR consumer, like a backend: it drives the
/// front-end stages directly rather than through the orchestration facade
/// (which sits above it). A program with front-end errors does not run
/// (ADR-0002).
pub(crate) fn front_end(map: &SourceMap, sources: &[SourceId]) -> Result<Lowered, Vec<Diagnostic>> {
    let parses: Vec<tuo_parser::ParseResult> = sources
        .iter()
        .map(|&id| tuo_parser::parse(map.source(id)))
        .collect();
    let mut diagnostics: Vec<Diagnostic> = parses
        .iter()
        .flat_map(tuo_parser::ParseResult::all_diagnostics)
        .collect();
    let asts: Vec<Ast<'_>> = parses
        .iter()
        .zip(sources)
        .map(|(parse, &id)| Ast::new(&parse.tree, map.source(id).text()))
        .collect();
    let resolution = tuo_resolve::resolve(&asts);
    let types = tuo_types::check(&asts, &resolution);
    let ownership = tuo_ownership::check(&asts, &resolution, &types);
    diagnostics.extend_from_slice(resolution.diagnostics());
    diagnostics.extend_from_slice(types.diagnostics());
    diagnostics.extend_from_slice(ownership.diagnostics());
    if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
    {
        return Err(diagnostics);
    }
    let lowered_hir = tuo_hir::lower(&asts, &resolution);
    let specs = tuo_mir::lower_specs(&lowered_hir, &resolution, &types);
    Ok(Lowered {
        resolution,
        types,
        specs,
    })
}

/// Does `selection` include `spec`?
fn selects(selection: &Selection, spec: &SpecMir, resolution: &Resolution) -> bool {
    match selection {
        Selection::All => true,
        Selection::Target(target) => {
            // An identifier-named spec matches when its target function's name
            // matches; a string-named spec matches on its own written name.
            let by_target = spec
                .target
                .is_some_and(|function| resolution.symbol(function).name == *target);
            by_target || spec.name == *target
        }
        // A spec matches when its own symbol is in the affected set.
        Selection::Affected(symbols) => symbols.contains(&spec.symbol),
    }
}

/// Execute one spec's assertions, timing the whole spec.
pub(crate) fn run_one(
    interpreter: &Interpreter<'_>,
    spec: &SpecMir,
    map: &SourceMap,
    search: Search,
) -> SpecRun {
    let started = Instant::now();
    let assertions = spec
        .assertions
        .iter()
        .map(|assertion| run_assertion(interpreter, spec, assertion, map, search))
        .collect();
    let duration = started.elapsed();
    SpecRun {
        symbol: spec.symbol,
        name: spec.name.clone(),
        target: spec.target,
        span: spec.span,
        assertions,
        duration,
    }
}

/// Execute one `then` / `assert` clause and explain a failure.
fn run_assertion(
    interpreter: &Interpreter<'_>,
    spec: &SpecMir,
    assertion: &SpecAssertion,
    map: &SourceMap,
    search: Search,
) -> AssertionResult {
    let tried = try_cases(interpreter, spec, assertion, search);
    let generated = !assertion.inputs.is_empty();
    let mut counterexample = None;
    let outcome = match tried.failure {
        None => Outcome::Passed,
        Some(mut failing) => {
            if generated {
                let found = failing.inputs.clone();
                failing = simplify(interpreter, assertion, failing, tried.budget);
                counterexample = Some(Counterexample {
                    shrunk: failing.inputs != found,
                    inputs: assertion
                        .inputs
                        .iter()
                        .zip(&failing.inputs)
                        .map(|(input, value)| GeneratedInput {
                            name: input.name.clone(),
                            value: generate::literal(&input.domain, value),
                        })
                        .collect(),
                    case: tried.run,
                });
            }
            match failing.verdict {
                Verdict::Trapped(error) => Outcome::Errored(trap_report(&error)),
                Verdict::False => {
                    let arguments = arguments(assertion, &failing.inputs);
                    Outcome::Failed(explain(interpreter, assertion, &arguments))
                }
            }
        }
    };
    AssertionResult {
        kind: assertion.kind,
        source: source_text(map, assertion.span),
        span: assertion.span,
        outcome,
        cases: generated.then_some(CaseReport {
            run: tried.run,
            planned: tried.planned,
            exhaustive: tried.exhaustive,
            counterexample,
        }),
    }
}

/// How an assertion failed.
pub(crate) enum Verdict {
    /// It evaluated to `false`.
    False,
    /// It aborted.
    Trapped(RuntimeError),
}

impl Verdict {
    /// Whether two failures are the same kind of failure: both `false`, or the
    /// same trap. Shrinking keeps to one kind, so it reports the failure it
    /// found and not another it met on the way.
    fn same_kind(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::False, Self::False) => true,
            (Self::Trapped(a), Self::Trapped(b)) => a.label() == b.label(),
            _ => false,
        }
    }
}

/// Inputs that failed, and how. No inputs for an assertion that generates none.
pub(crate) struct Failing {
    inputs: Vec<Tree>,
    pub(crate) verdict: Verdict,
}

/// What running an assertion's cases showed.
pub(crate) struct Tried {
    /// The cases run, the failing one included.
    run: u32,
    planned: u32,
    exhaustive: bool,
    /// The instructions the spec allows this assertion's cases in all.
    budget: u64,
    /// The most instructions any one case used.
    pub(crate) costliest: u64,
    pub(crate) failure: Option<Failing>,
}

/// Run `assertion` on each of its cases, stopping at the first failure. An
/// assertion with no generated inputs has exactly one.
///
/// The spec's instruction budget is split evenly between its assertions with
/// generated inputs, and no case starts once an assertion has used its share.
/// Fuel is deterministic, so the number of cases is too. The first always runs.
pub(crate) fn try_cases(
    interpreter: &Interpreter<'_>,
    spec: &SpecMir,
    assertion: &SpecAssertion,
    search: Search,
) -> Tried {
    let domains: Vec<&InputDomain> = assertion.inputs.iter().map(|i| &i.domain).collect();
    let seed = generate::spec_seed(&spec.name, spec.ordinal, search.seed);
    let cases = Cases::new(domains, search.cases, seed);
    let sharing = spec
        .assertions
        .iter()
        .filter(|assertion| !assertion.inputs.is_empty())
        .count()
        .max(1);
    let budget = u64::from(search.cases).saturating_mul(FUEL_PER_CASE) / sharing as u64;
    let mut tried = Tried {
        run: 0,
        planned: cases.planned(),
        exhaustive: cases.exhaustive(),
        budget,
        costliest: 0,
        failure: None,
    };
    let mut spent = 0_u64;
    for index in 0..cases.planned() {
        if index > 0 && spent >= budget {
            break;
        }
        let inputs = cases.values(index);
        let (verdict, cost) = judge(interpreter, assertion, &inputs);
        tried.run += 1;
        tried.costliest = tried.costliest.max(cost);
        spent = spent.saturating_add(cost);
        if let Some(verdict) = verdict {
            tried.failure = Some(Failing { inputs, verdict });
            break;
        }
    }
    tried
}

/// Run `assertion` once on `inputs`: how it failed, if it did, and the
/// instructions it used.
fn judge(
    interpreter: &Interpreter<'_>,
    assertion: &SpecAssertion,
    inputs: &[Tree],
) -> (Option<Verdict>, u64) {
    let (result, cost) =
        interpreter.run_metered(&assertion.condition, arguments(assertion, inputs));
    let verdict = match result {
        Ok(value) if value.as_bool() == Some(true) => None,
        Ok(_) => Some(Verdict::False),
        Err(error) => Some(Verdict::Trapped(error)),
    };
    (verdict, cost)
}

/// The arguments the assertion's functions take for `inputs`.
fn arguments(assertion: &SpecAssertion, inputs: &[Tree]) -> Vec<Value> {
    assertion
        .inputs
        .iter()
        .zip(inputs)
        .map(|(input, value)| generate::argument(&input.domain, value))
        .collect()
}

/// Look for simpler inputs that fail the same way, within `budget`
/// instructions and [`MAX_SHRINK_RUNS`] runs.
fn simplify(
    interpreter: &Interpreter<'_>,
    assertion: &SpecAssertion,
    mut failing: Failing,
    budget: u64,
) -> Failing {
    let domains: Vec<&InputDomain> = assertion.inputs.iter().map(|i| &i.domain).collect();
    let (mut runs, mut spent) = (0_u32, 0_u64);
    let start = failing.inputs.clone();
    // `shrink` keeps exactly the inputs this last answered `true` for.
    generate::shrink(&domains, start, &mut |inputs| {
        if runs >= MAX_SHRINK_RUNS || spent >= budget {
            return false;
        }
        let (verdict, cost) = judge(interpreter, assertion, inputs);
        runs += 1;
        spent = spent.saturating_add(cost);
        match verdict {
            Some(verdict) if verdict.same_kind(&failing.verdict) => {
                failing = Failing {
                    inputs: inputs.to_vec(),
                    verdict,
                };
                true
            }
            _ => false,
        }
    });
    failing
}

/// Build the failure detail for a `false` assertion: for a comparison,
/// evaluate both operands to report their values; otherwise leave them unset
/// (the assertion is simply `false`).
fn explain(
    interpreter: &Interpreter<'_>,
    assertion: &SpecAssertion,
    arguments: &[Value],
) -> Failure {
    let Some(comparison) = &assertion.comparison else {
        return Failure::default();
    };
    // Operand evaluation can itself trap; a trap there means we cannot render
    // that side, so we leave it unset rather than inventing a value.
    let render = |function: &str| {
        interpreter
            .run(function, arguments.to_vec())
            .ok()
            .map(|value| value.render())
    };
    let (left, right) = (render(&comparison.left), render(&comparison.right));
    let (actual, expected) = if comparison.equality {
        (left.clone(), right.clone())
    } else {
        (None, None)
    };
    Failure {
        expected,
        actual,
        left,
        right,
    }
}

/// Translate an interpreter abort into a reportable trap. The spans travel
/// raw in the report; a caller with the [`SourceMap`] renders them.
fn trap_report(error: &RuntimeError) -> TrapReport {
    TrapReport {
        label: error.label().to_owned(),
        message: error.message.clone(),
        span: error.span,
        trace: error
            .backtrace
            .iter()
            .map(|frame| TraceFrame {
                function: frame.function.clone(),
                span: frame.span,
            })
            .collect(),
    }
}

/// The source text a span covers, or an empty string if it cannot be located
/// (a defensive fallback; spec spans always resolve for a checked program).
pub(crate) fn source_text(map: &SourceMap, span: Span) -> String {
    let Some(text) = map.get_source(span.source()) else {
        return String::new();
    };
    let source = text.text();
    let range = span.range();
    let (start, end) = (range.start().as_usize(), range.end().as_usize());
    source.get(start..end).unwrap_or_default().to_owned()
}
