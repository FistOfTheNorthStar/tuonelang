//! Mutation testing: are the specs strong enough to notice a wrong program?
//!
//! A spec run that passes says the program agrees with its specs. It does
//! not say the specs would have noticed if the program were wrong: a spec
//! such as `then f(1) == f(1)` passes for every `f`. Under Test Driven
//! Generation the specs are the oracle a generated program is accepted
//! against, so a spec too weak to fail is a green light that means nothing.
//!
//! [`mutate`] measures that. It makes one small, plausible edit at a time to
//! the **source text** of a function body — `<` for `<=`, `+` for `-`, a
//! literal off by one, a condition negated — and re-runs the specs that can
//! reach that function against each edited program (a *mutant*). A mutant is
//! **killed** when some spec fails or traps on it, and **survives** when every
//! one still passes. A survivor points at behavior no spec pins down.
//!
//! # What it drives
//!
//! Each mutant is an ordinary tuonelang program, so it goes through the same
//! front end, MIR lowering, verification gate, and interpreter sandbox as
//! `tuo spec` — nothing is mutated below the source, so no compiler-inserted
//! code (bounds checks, loop counters) is ever edited, and every mutant can be
//! shown to a reader as the one-token edit it is. A mutant the front end
//! rejects (a type error the edit introduced) is reported as **invalid** and
//! left out of the score, never counted as killed.
//!
//! # Which specs run
//!
//! For each function, only the specs whose MIR call graph reaches it
//! (directly, or by naming it as a function value) are run — a spec that can
//! never call the function cannot kill its mutants. A function no spec
//! reaches is reported as **unreached** and not mutated: all its mutants
//! would survive, and the useful fact is that it has no spec at all.
//!
//! # What a survivor means
//!
//! Either the specs miss a behavior, or the mutant is *equivalent* — it
//! computes the same results as the original on every input (for example
//! `x * 1` versus `x / 1`). The tool cannot tell these apart; it reports the
//! survivor and leaves the judgement to the reader. The score is a measure of
//! the specs, not a verdict, so a survivor does not fail the run.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use tuo_diagnostics::Diagnostic;
use tuo_lexer::{Token, TokenKind};
use tuo_mir_interp::Interpreter;
use tuo_resolve::SymbolId;
use tuo_source::{ByteOffset, SourceId, SourceMap, Span, TextRange};

use crate::report::SpecReport;
use crate::runner::{
    Limits, Lowered, Search, Verdict, front_end, on_spec_stack, run_one, source_text,
    spec_stack_size, try_cases,
};

/// The result of a mutation run.
#[derive(Clone, Debug)]
pub enum MutationOutcome {
    /// The unmutated program did not pass the front end; nothing ran.
    NotChecked(Vec<Diagnostic>),
    /// The unmutated program's specs do not all pass, so a failing mutant
    /// would prove nothing. The report is the baseline run.
    BaselineFailed(SpecReport),
    /// The mutants ran.
    Ran(MutationReport),
}

/// Every mutant tried, and the functions no spec reaches.
#[derive(Clone, Debug, Default)]
pub struct MutationReport {
    /// One entry per mutant, in source order.
    pub mutants: Vec<MutantResult>,
    /// Functions in scope that no spec reaches; they were not mutated.
    pub unreached: Vec<FunctionRef>,
    /// The wall-clock time the whole run took (measured, never promised).
    pub duration: Duration,
}

impl MutationReport {
    /// How many mutants some spec killed.
    #[must_use]
    pub fn killed(&self) -> usize {
        self.count(|status| matches!(status, MutantStatus::Killed(_)))
    }

    /// How many mutants every reaching spec still passed.
    #[must_use]
    pub fn survived(&self) -> usize {
        self.count(|status| matches!(status, MutantStatus::Survived))
    }

    /// How many mutants could not be run (the edit did not compile).
    #[must_use]
    pub fn invalid(&self) -> usize {
        self.count(|status| matches!(status, MutantStatus::Invalid(_)))
    }

    /// Killed mutants as a share of the valid ones, in percent; `None` when no
    /// mutant was valid.
    #[must_use]
    pub fn score(&self) -> Option<f64> {
        let valid = self.killed() + self.survived();
        (valid > 0).then(|| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "mutant counts are far below 2^52"
            )]
            let share = self.killed() as f64 / valid as f64;
            share * 100.0
        })
    }

    fn count(&self, keep: impl Fn(&MutantStatus) -> bool) -> usize {
        self.mutants
            .iter()
            .filter(|mutant| keep(&mutant.status))
            .count()
    }
}

/// A function in scope, by name and declaration span.
#[derive(Clone, Debug)]
pub struct FunctionRef {
    /// The function's name as written.
    pub name: String,
    /// The span of its `fn` keyword through its body's closing brace.
    pub span: Span,
    /// Where its name starts, to find its lowered function by.
    name_offset: ByteOffset,
}

/// One mutant and what became of it.
#[derive(Clone, Debug)]
pub struct MutantResult {
    /// The function whose body was edited.
    pub function: String,
    /// The edited text's span in the **original** source.
    pub span: Span,
    /// The original text at `span`.
    pub original: String,
    /// What replaced it.
    pub replacement: String,
    /// The kind of edit, a stable label (see [`Operator::label`]).
    pub operator: Operator,
    /// Whether a spec noticed.
    pub status: MutantStatus,
    /// The time this mutant took to compile and run (measured).
    pub duration: Duration,
}

impl MutantResult {
    /// The source line the edit is on, with the edit applied and the
    /// indentation trimmed: what the mutant reads like. `None` if `map` is
    /// not the map the mutation ran over.
    #[must_use]
    pub fn edited_line(&self, map: &SourceMap) -> Option<String> {
        let text = map.get_source(self.span.source())?;
        let start = self.span.range().start();
        let line = text.line_col(start).ok()?.line;
        let range = text.line_range(line).ok()?;
        let whole = text.slice(range).ok()?;
        let at = start.as_usize().checked_sub(range.start().as_usize())?;
        let end = (at + self.original.len()).min(whole.len());
        let edited = format!(
            "{}{}{}",
            whole.get(..at)?,
            self.replacement,
            whole.get(end..)?
        );
        Some(edited.trim().to_owned())
    }
}

/// What a mutant's run showed.
#[derive(Clone, Debug)]
pub enum MutantStatus {
    /// A spec failed or trapped on the mutant.
    Killed(Kill),
    /// Every spec that reaches the function still passed.
    Survived,
    /// The mutant could not be run; the reason says why. Not scored.
    Invalid(String),
}

/// The spec assertion that noticed a mutant.
#[derive(Clone, Debug)]
pub struct Kill {
    /// The spec's name as written.
    pub spec: String,
    /// The assertion's source text.
    pub assertion: String,
    /// `None` when the assertion evaluated to `false`; the trap's label
    /// (`division_by_zero`, `out_of_fuel`, …) when it aborted instead.
    pub trap: Option<String>,
}

/// The kinds of edit a mutant makes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operator {
    /// An arithmetic operator swapped: `+`/`-`, `*`/`/`, `%` to `/`.
    Arithmetic,
    /// A comparison's boundary moved: `<`/`<=`, `>`/`>=`.
    Boundary,
    /// An equality inverted: `==`/`!=`.
    Equality,
    /// A logical connective swapped: `&&`/`||`.
    Logical,
    /// A bitwise operator swapped: `&` to `|`, `^` to `&`, `<<`/`>>`.
    Bitwise,
    /// A logical `!` removed.
    RemoveNot,
    /// A Boolean literal flipped.
    BoolLiteral,
    /// An integer literal moved by one.
    IntLiteral,
    /// An `if` or `while` condition negated.
    NegateCondition,
}

impl Operator {
    /// The stable label, as it appears in machine output.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Arithmetic => "arithmetic",
            Self::Boundary => "boundary",
            Self::Equality => "equality",
            Self::Logical => "logical",
            Self::Bitwise => "bitwise",
            Self::RemoveNot => "remove_not",
            Self::BoolLiteral => "bool_literal",
            Self::IntLiteral => "int_literal",
            Self::NegateCondition => "negate_condition",
        }
    }
}

/// Mutate the function bodies written in `scope` (a subset of `sources`),
/// or only the body of the function named `target`, and run the specs that
/// reach each mutated function against every mutant.
///
/// The unmutated program must pass the front end and all its in-scope specs
/// first. Each mutant runs under `limits` with its fuel capped at ten times
/// the costliest unedited assertion's, so an edit that makes a loop endless
/// is killed by running out of fuel quickly rather than stalling the run.
#[must_use]
pub fn mutate(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    target: Option<&str>,
    limits: Limits,
) -> MutationOutcome {
    on_spec_stack(limits, || {
        mutate_on_this_thread(map, sources, scope, target, limits)
    })
}

/// A function body found in the source, with the specs that reach it.
struct Body {
    function: FunctionRef,
    /// Token indices (into the lexed source) of the body's braces.
    open: usize,
    close: usize,
    /// The specs whose call graph reaches the function, its own first.
    specs: Vec<SymbolId>,
}

fn mutate_on_this_thread(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    target: Option<&str>,
    limits: Limits,
) -> MutationOutcome {
    let started = Instant::now();
    let baseline = match front_end(map, sources) {
        Ok(lowered) => lowered,
        Err(diagnostics) => return MutationOutcome::NotChecked(diagnostics),
    };
    let interpreter = match Interpreter::new(&baseline.specs.program, &baseline.types)
        .map(|interpreter| interpreter.with_limits(limits))
    {
        Ok(interpreter) => interpreter,
        Err(problems) => return MutationOutcome::NotChecked(problems),
    };
    let mut report = SpecReport::default();
    for spec in &baseline.specs.specs {
        if scope.contains(&spec.span.source()) {
            report
                .runs
                .push(run_one(&interpreter, spec, map, Search::default()));
        }
    }
    if !report.passed() {
        return MutationOutcome::BaselineFailed(report);
    }
    let limits = mutant_limits(&interpreter, &baseline, scope, limits);

    let reach = spec_reach(&baseline, scope);
    let mut result = MutationReport::default();
    let mut jobs: Vec<Job> = Vec::new();
    for &source in scope {
        let text = map.source(source).text();
        let lexed = tuo_lexer::lex(map.source(source));
        let tokens: Vec<Token> = lexed
            .tokens
            .iter()
            .copied()
            .filter(|token| !token.is_trivia() && token.kind != TokenKind::DocComment)
            .collect();
        for mut body in function_bodies(&tokens, text) {
            if target.is_some_and(|name| name != body.function.name) {
                continue;
            }
            body.specs = specs_reaching(&baseline.specs.program, &body.function, &reach);
            if body.specs.is_empty() {
                result.unreached.push(body.function);
                continue;
            }
            let specs = std::sync::Arc::new(body.specs.clone());
            for edit in mutations(&tokens, text, &body) {
                jobs.push(Job {
                    function: body.function.name.clone(),
                    source,
                    edit,
                    specs: std::sync::Arc::clone(&specs),
                });
            }
        }
    }
    let program = Program {
        map,
        sources,
        scope,
        limits,
    };
    result.mutants = run_jobs(&program, &jobs);
    result.duration = started.elapsed();
    MutationOutcome::Ran(result)
}

/// One mutant to run: an edit to `source`, and the specs to judge it by.
struct Job {
    function: String,
    source: SourceId,
    edit: Edit,
    specs: std::sync::Arc<Vec<SymbolId>>,
}

/// The unedited program every mutant is derived from.
struct Program<'a> {
    map: &'a SourceMap,
    sources: &'a [SourceId],
    scope: &'a [SourceId],
    limits: Limits,
}

impl Program<'_> {
    fn run(&self, job: &Job) -> MutantResult {
        let started = Instant::now();
        let status = run_mutant(
            self.map,
            self.sources,
            self.scope,
            job.source,
            &job.edit,
            &job.specs,
            self.limits,
        );
        MutantResult {
            function: job.function.clone(),
            span: Span::new(job.source, job.edit.range),
            original: slice(self.map.source(job.source).text(), job.edit.range).to_owned(),
            replacement: job.edit.replacement.clone(),
            operator: job.edit.operator,
            status,
            duration: started.elapsed(),
        }
    }
}

/// Run every job, across as many threads as the host offers, returning the
/// results in job order — so the report does not depend on scheduling.
///
/// Mutants are independent programs, so they parallelize perfectly; each
/// worker gets the same large stack a spec run does. A job no worker ran
/// (a thread could not be spawned) runs here, on the calling thread.
fn run_jobs(program: &Program<'_>, jobs: &[Job]) -> Vec<MutantResult> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let slots: Vec<Mutex<Option<MutantResult>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(jobs.len());
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(index) else {
                break;
            };
            let done = program.run(job);
            if let Ok(mut slot) = slots[index].lock() {
                *slot = Some(done);
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..workers {
            // A worker that cannot be spawned leaves its share to the others,
            // or to the calling thread below.
            let _ = std::thread::Builder::new()
                .name("tuo-mutant".to_owned())
                .stack_size(spec_stack_size(program.limits))
                .spawn_scoped(scope, work);
        }
    });
    slots
        .into_iter()
        .zip(jobs)
        .map(|(slot, job)| {
            slot.into_inner()
                .ok()
                .flatten()
                .unwrap_or_else(|| program.run(job))
        })
        .collect()
}

/// How much more fuel than the costliest unedited assertion a mutant may
/// use before it counts as killed by running out.
const FUEL_FACTOR: u64 = 10;

/// The least fuel a mutant gets, however cheap the unedited assertions are.
const MIN_MUTANT_FUEL: u64 = 100_000;

/// The limits each mutant runs under: `limits`, with the fuel capped at
/// [`FUEL_FACTOR`] times the most any unedited in-scope assertion used (and
/// at least [`MIN_MUTANT_FUEL`]).
///
/// An edit that makes a loop endless would otherwise burn the whole default
/// budget — ten million instructions, seconds each in a debug build — and a
/// program with a few dozen such mutants took minutes. A mutant that runs ten
/// times longer than every unedited assertion is killed `out_of_fuel`, the
/// usual treatment of a timeout in mutation testing: a spec with a time bound
/// would notice it.
fn mutant_limits(
    interpreter: &Interpreter<'_>,
    baseline: &Lowered,
    scope: &[SourceId],
    limits: Limits,
) -> Limits {
    let costliest = baseline
        .specs
        .specs
        .iter()
        .filter(|spec| scope.contains(&spec.span.source()))
        .flat_map(|spec| {
            spec.assertions
                .iter()
                .map(move |assertion| (spec, assertion))
        })
        .map(|(spec, assertion)| {
            try_cases(interpreter, spec, assertion, Search::default()).costliest
        })
        .max()
        .unwrap_or(0);
    let fuel = costliest
        .saturating_mul(FUEL_FACTOR)
        .max(MIN_MUTANT_FUEL)
        .min(limits.fuel);
    Limits { fuel, ..limits }
}

/// For each in-scope spec, the function symbols its assertions can reach.
fn spec_reach(
    lowered: &Lowered,
    scope: &[SourceId],
) -> Vec<(SymbolId, Option<SymbolId>, HashSet<SymbolId>)> {
    let program = &lowered.specs.program;
    lowered
        .specs
        .specs
        .iter()
        .filter(|spec| scope.contains(&spec.span.source()))
        .map(|spec| {
            let roots = spec.assertions.iter().filter_map(|assertion| {
                program
                    .functions
                    .iter()
                    .find(|function| function.name == assertion.condition)
                    .map(|function| function.symbol)
            });
            (
                spec.symbol,
                spec.target,
                tuo_mir::reachable_from(program, roots),
            )
        })
        .collect()
}

/// The specs that reach the lowered function declared at `function`, the
/// ones targeting it first. Empty when it was not lowered (nothing can call
/// it from a spec) or nothing reaches it.
fn specs_reaching(
    program: &tuo_mir::Program,
    function: &FunctionRef,
    reach: &[(SymbolId, Option<SymbolId>, HashSet<SymbolId>)],
) -> Vec<SymbolId> {
    // A lowered function's span may start before `fn` (at its doc comment or
    // attributes), so match the innermost one that covers the function's name.
    let name = function.name_offset;
    let Some(symbol) = program
        .functions
        .iter()
        .filter(|lowered| {
            let range = lowered.span.range();
            lowered.span.source() == function.span.source()
                && range.start() <= name
                && name < range.end()
        })
        .min_by_key(|lowered| lowered.span.range().len())
        .map(|lowered| lowered.symbol)
    else {
        return Vec::new();
    };
    let mut own: Vec<SymbolId> = Vec::new();
    let mut others: Vec<SymbolId> = Vec::new();
    for (spec, target, reached) in reach {
        if *target == Some(symbol) {
            own.push(*spec);
        } else if reached.contains(&symbol) {
            others.push(*spec);
        }
    }
    own.extend(others);
    own
}

/// Rebuild the program with one source edited, and run `specs` against it.
fn run_mutant(
    map: &SourceMap,
    sources: &[SourceId],
    scope: &[SourceId],
    edited: SourceId,
    edit: &Edit,
    specs: &[SymbolId],
    limits: Limits,
) -> MutantStatus {
    let mut mutant = SourceMap::new();
    let mut ids = Vec::with_capacity(sources.len());
    let mut mutant_scope = Vec::with_capacity(scope.len());
    for &id in sources {
        let original = map.source(id);
        let file = mutant.intern_file(map.file_name(original.file()));
        let text = if id == edited {
            edit.apply(original.text())
        } else {
            original.text().to_owned()
        };
        let Ok(new_id) = mutant.add_source(file, text) else {
            return MutantStatus::Invalid("the edited source is too large".to_owned());
        };
        ids.push(new_id);
        if scope.contains(&id) {
            mutant_scope.push(new_id);
        }
    }
    let lowered = match front_end(&mutant, &ids) {
        Ok(lowered) => lowered,
        Err(diagnostics) => {
            let first = diagnostics
                .iter()
                .find(|diagnostic| diagnostic.severity == tuo_diagnostics::Severity::Error)
                .map_or_else(String::new, |diagnostic| {
                    format!(": {} {}", diagnostic.code, diagnostic.message)
                });
            return MutantStatus::Invalid(format!("the front end rejects it{first}"));
        }
    };
    let interpreter = match Interpreter::new(&lowered.specs.program, &lowered.types)
        .map(|interpreter| interpreter.with_limits(limits))
    {
        Ok(interpreter) => interpreter,
        Err(_) => return MutantStatus::Invalid("its MIR does not verify".to_owned()),
    };
    for symbol in specs {
        let Some(spec) = lowered
            .specs
            .specs
            .iter()
            .find(|spec| spec.symbol == *symbol && mutant_scope.contains(&spec.span.source()))
        else {
            // The edit moved a spec that reaches this function out of the
            // runnable set (its body no longer lowers): nothing ran, so the
            // mutant cannot honestly be called a survivor.
            return MutantStatus::Invalid("a spec that reaches it no longer lowers".to_owned());
        };
        for assertion in &spec.assertions {
            let tried = try_cases(&interpreter, spec, assertion, Search::default());
            let trap = match tried.failure.map(|failing| failing.verdict) {
                None => continue,
                Some(Verdict::False) => None,
                Some(Verdict::Trapped(error)) if error.label() == "internal" => {
                    return MutantStatus::Invalid(format!(
                        "the interpreter could not run it: {}",
                        error.message
                    ));
                }
                Some(Verdict::Trapped(error)) => Some(error.label().to_owned()),
            };
            return MutantStatus::Killed(Kill {
                spec: spec.name.clone(),
                assertion: source_text(&mutant, assertion.span),
                trap,
            });
        }
    }
    MutantStatus::Survived
}

/// One source edit: replace `range` with `replacement`.
#[derive(Clone, Debug)]
struct Edit {
    range: TextRange,
    replacement: String,
    operator: Operator,
}

impl Edit {
    fn apply(&self, text: &str) -> String {
        let (start, end) = bounds(self.range);
        let mut edited = String::with_capacity(text.len() + self.replacement.len());
        edited.push_str(&text[..start]);
        edited.push_str(&self.replacement);
        edited.push_str(&text[end..]);
        edited
    }
}

/// Find every function with a body: `fn name … { … }` where the `{` is the
/// first one outside parentheses and brackets after the name. A `fn` not
/// followed by a name is a function *type*; one whose signature ends in `;`
/// (an interface member) has no body. Bodies are skipped over whole, so a
/// `fn` type inside one is never taken for a declaration.
fn function_bodies(tokens: &[Token], text: &str) -> Vec<Body> {
    let mut bodies = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        let named = tokens
            .get(index + 1)
            .filter(|next| token.kind == TokenKind::KwFn && next.kind == TokenKind::Ident);
        if token.kind == TokenKind::KwSpec {
            index = skip_block(tokens, index).unwrap_or(index) + 1;
            continue;
        }
        let Some(name) = named else {
            index += 1;
            continue;
        };
        let Some(open) = body_open(tokens, index + 2) else {
            index += 2;
            continue;
        };
        let Some(close) = matching_brace(tokens, open) else {
            break;
        };
        let Ok(range) = TextRange::new(token.range().start(), tokens[close].range().end()) else {
            break;
        };
        bodies.push(Body {
            function: FunctionRef {
                name: slice(text, name.range()).to_owned(),
                span: Span::new(token.span.source(), range),
                name_offset: name.range().start(),
            },
            open,
            close,
            specs: Vec::new(),
        });
        index = close + 1;
    }
    bodies
}

/// The index of a signature's body `{`, scanning from `from`; `None` if the
/// signature ends in `;` first.
fn body_open(tokens: &[Token], from: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(from) {
        match token.kind {
            TokenKind::OpenParen | TokenKind::OpenBracket => depth += 1,
            TokenKind::CloseParen | TokenKind::CloseBracket => depth = depth.saturating_sub(1),
            TokenKind::OpenBrace if depth == 0 => return Some(index),
            TokenKind::Semi | TokenKind::Eof if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The index of the `}` closing the `{` at `open`.
fn matching_brace(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.kind {
            TokenKind::OpenBrace => depth += 1,
            TokenKind::CloseBrace => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the `}` ending the block an item keyword at `at` opens.
fn skip_block(tokens: &[Token], at: usize) -> Option<usize> {
    let open = tokens
        .iter()
        .enumerate()
        .skip(at)
        .find(|(_, token)| token.kind == TokenKind::OpenBrace)?
        .0;
    matching_brace(tokens, open)
}

/// Every mutant of `body`, in source order.
fn mutations(tokens: &[Token], text: &str, body: &Body) -> Vec<Edit> {
    let mut edits = Vec::new();
    for index in body.open + 1..body.close {
        let token = tokens[index];
        let lexeme = slice(text, token.range());
        let previous = tokens[index - 1].kind;
        let mut push = |replacement: &str, operator: Operator| {
            edits.push(Edit {
                range: token.range(),
                replacement: replacement.to_owned(),
                operator,
            });
        };
        match token.kind {
            TokenKind::Plus => push("-", Operator::Arithmetic),
            TokenKind::Minus if ends_operand(previous) => push("+", Operator::Arithmetic),
            TokenKind::Star => push("/", Operator::Arithmetic),
            TokenKind::Slash => push("*", Operator::Arithmetic),
            TokenKind::Percent => push("/", Operator::Arithmetic),
            TokenKind::Lt => push("<=", Operator::Boundary),
            TokenKind::LtEq => push("<", Operator::Boundary),
            TokenKind::Gt => push(">=", Operator::Boundary),
            TokenKind::GtEq => push(">", Operator::Boundary),
            TokenKind::EqEq => push("!=", Operator::Equality),
            TokenKind::NotEq => push("==", Operator::Equality),
            TokenKind::AmpAmp => push("||", Operator::Logical),
            TokenKind::PipePipe => push("&&", Operator::Logical),
            TokenKind::Amp => push("|", Operator::Bitwise),
            TokenKind::Caret => push("&", Operator::Bitwise),
            TokenKind::LtLt => push(">>", Operator::Bitwise),
            TokenKind::GtGt => push("<<", Operator::Bitwise),
            TokenKind::Bang => push("", Operator::RemoveNot),
            TokenKind::BoolLiteral => {
                push(
                    if lexeme == "true" { "false" } else { "true" },
                    Operator::BoolLiteral,
                );
            }
            TokenKind::IntLiteral => {
                if let Some(value) = decimal(lexeme) {
                    if let Some(up) = value.checked_add(1) {
                        push(&up.to_string(), Operator::IntLiteral);
                    }
                    if value > 0 {
                        push(&(value - 1).to_string(), Operator::IntLiteral);
                    }
                }
            }
            TokenKind::KwIf | TokenKind::KwWhile => {
                if let Some(range) = condition(tokens, index + 1, body.close) {
                    edits.push(Edit {
                        range,
                        replacement: format!("!({})", slice(text, range)),
                        operator: Operator::NegateCondition,
                    });
                }
            }
            _ => {}
        }
    }
    edits
}

/// Whether a token of this kind can end an operand, so a `-` after it is
/// binary subtraction rather than negation.
fn ends_operand(kind: TokenKind) -> bool {
    kind.is_literal()
        || matches!(
            kind,
            TokenKind::Ident
                | TokenKind::KwSelfValue
                | TokenKind::CloseParen
                | TokenKind::CloseBracket
        )
}

/// A plain decimal literal's value (`_` separators allowed); `None` for a
/// prefixed (`0x…`) or suffixed literal, which is left alone.
fn decimal(lexeme: &str) -> Option<u128> {
    let digits: String = lexeme.chars().filter(|c| *c != '_').collect();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The source range of an `if`/`while` condition starting at token `from`:
/// everything up to the first `{` outside parentheses and brackets, or, for
/// a match-arm guard (`pattern if cond => …`), up to its `=>`.
fn condition(tokens: &[Token], from: usize, limit: usize) -> Option<TextRange> {
    let first = tokens.get(from)?;
    if first.kind == TokenKind::OpenBrace {
        return None;
    }
    let mut depth = 0_usize;
    for index in from..limit {
        match tokens[index].kind {
            TokenKind::OpenParen | TokenKind::OpenBracket => depth += 1,
            TokenKind::CloseParen | TokenKind::CloseBracket => depth = depth.saturating_sub(1),
            TokenKind::OpenBrace | TokenKind::FatArrow if depth == 0 => {
                if index == from {
                    return None;
                }
                let last = tokens[index - 1];
                return TextRange::new(first.range().start(), last.range().end()).ok();
            }
            _ => {}
        }
    }
    None
}

fn bounds(range: TextRange) -> (usize, usize) {
    (range.start().as_usize(), range.end().as_usize())
}

fn slice(text: &str, range: TextRange) -> &str {
    let (start, end) = bounds(range);
    text.get(start..end).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(text: &str) -> Vec<Token> {
        let mut map = SourceMap::new();
        let file = map.intern_file("t.tuo");
        let id = map.add_source(file, text).expect("small source");
        tuo_lexer::lex(map.source(id))
            .tokens
            .into_iter()
            .filter(|token| !token.is_trivia() && token.kind != TokenKind::DocComment)
            .collect()
    }

    fn edits(text: &str) -> Vec<(String, String)> {
        let tokens = lex(text);
        function_bodies(&tokens, text)
            .iter()
            .flat_map(|body| mutations(&tokens, text, body))
            .map(|edit| (slice(text, edit.range).to_owned(), edit.replacement))
            .collect()
    }

    #[test]
    fn finds_bodies_but_not_function_types_specs_or_interface_members() {
        let text = "module m;\n\
            struct S { f: fn(take Int) -> Int }\n\
            interface I { fn g(in self: Self) -> Int; }\n\
            fn apply(take f: fn(take Int) -> Int, take x: Int) -> Int { f(x + 1) }\n\
            spec apply { then 1 + 1 == 2; }\n";
        let tokens = lex(text);
        let names: Vec<String> = function_bodies(&tokens, text)
            .into_iter()
            .map(|body| body.function.name)
            .collect();
        assert_eq!(names, ["apply"]);
        assert_eq!(
            edits(text),
            [
                ("+".into(), "-".into()),
                ("1".into(), "2".into()),
                ("1".into(), "0".into())
            ]
        );
    }

    #[test]
    fn unary_minus_and_prefixed_literals_are_left_alone() {
        let text = "module m;\nfn f(take x: Int) -> Int { -x - 0x10 }\n";
        assert_eq!(edits(text), [("-".into(), "+".into())]);
    }

    #[test]
    fn a_guard_is_negated_up_to_its_arrow() {
        let text =
            "fn f(take o: Option[Int]) -> Int { match o { Some(x) if x > 0 => { 1 } _ => { 0 } } }";
        let tokens = lex(text);
        let guard = tokens
            .iter()
            .position(|token| token.kind == TokenKind::KwIf)
            .expect("a guard");
        let range = condition(&tokens, guard + 1, tokens.len()).expect("a condition");
        assert_eq!(slice(text, range), "x > 0");
    }

    #[test]
    fn conditions_are_negated_whole() {
        let text = "module m;\nfn f(take x: Int) -> Bool { if g(x) { true } else { false } }\n";
        let all = edits(text);
        assert!(all.contains(&("g(x)".into(), "!(g(x))".into())), "{all:?}");
        assert!(all.contains(&("true".into(), "false".into())), "{all:?}");
    }

    #[test]
    fn edits_replace_exactly_their_range() {
        let edit = Edit {
            range: TextRange::new(ByteOffset::new(2), ByteOffset::new(3)).expect("ordered"),
            replacement: "<=".to_owned(),
            operator: Operator::Boundary,
        };
        assert_eq!(edit.apply("a < b"), "a <= b");
    }
}
