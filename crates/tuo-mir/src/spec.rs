//! Lowered MIR for colocated `spec` blocks (ADR-0002).
//!
//! `tuo check` parses, resolves, and type-checks specs but never executes
//! them. Execution is the spec runner's job, and it runs **verified MIR** —
//! so specs, like every other body, must be lowered. A spec body is not a
//! function, though: it is a sequence of `given` / `when` / `then` / `assert`
//! clauses. [`lower_specs`](crate::lower_specs) turns each spec into a
//! [`SpecMir`] whose assertions are ordinary synthetic MIR functions in the
//! same [`Program`](crate::Program) — so the interpreter and the mandatory
//! verifier need no special cases, and every native backend could execute a
//! spec the same way.
//!
//! Each `then` / `assert` clause becomes one synthetic **condition function**
//! that replays the spec's setup (every clause up to and including the
//! assertion) and returns the assertion's `Bool` value. When the assertion is
//! a comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`), two more synthetic
//! functions are emitted — one returning each operand — so a failing
//! assertion can report concrete values, not just "expected true, got false". Everything is a normal function call
//! and a normal return; there is no new instruction.
//!
//! A `given` without a value (ADR-0053) becomes a **parameter** of those
//! functions, listed in [`SpecAssertion::inputs`]; the caller supplies the
//! values. Every other synthetic function takes no parameters.

use tuo_resolve::SymbolId;
use tuo_source::Span;
use tuo_types::{FloatKind, IntKind};

/// Every spec lowered from one program snapshot, plus the specs the v0
/// subset declined to lower.
#[derive(Clone, Debug, Default)]
pub struct SpecProgram {
    /// The MIR to execute: the program's ordinary functions (the specs'
    /// dependencies) **and** the synthetic assertion functions the specs
    /// lower to. This is what the interpreter is built over and what the
    /// verifier gates.
    pub program: crate::Program,
    /// One entry per spec that lowered, in source order.
    pub specs: Vec<SpecMir>,
    /// Specs that could not be lowered (a clause outside the v0 subset),
    /// with the reason — never silently dropped.
    pub skipped: Vec<SkippedSpec>,
}

/// One lowered spec: its identity and the assertions to run.
#[derive(Clone, Debug)]
pub struct SpecMir {
    /// The spec's own symbol (its stable identity; names may repeat —
    /// ADR-0002).
    pub symbol: SymbolId,
    /// The spec's name as written (identifier or string form).
    pub name: String,
    /// The targeted function, for identifier-named specs that resolved;
    /// `None` for free-standing (string-named) specs.
    pub target: Option<SymbolId>,
    /// The whole `spec { … }` block's span.
    pub span: Span,
    /// The spec's position among the specs of its name in its file, from 0,
    /// which keeps the generated inputs of two namesakes apart.
    pub ordinal: u32,
    /// The assertions to execute, in source order. A spec with no `then` /
    /// `assert` clause has none (it still lowers, proving its setup runs).
    pub assertions: Vec<SpecAssertion>,
}

/// One `then` / `assert` clause, lowered to runnable functions.
#[derive(Clone, Debug)]
pub struct SpecAssertion {
    /// Which clause keyword introduced it.
    pub kind: AssertionKind,
    /// The clause expression's span (what a failure points at, and what the
    /// runner slices to recover the assertion's source text).
    pub span: Span,
    /// The name of the synthetic function that returns this assertion's
    /// `Bool` value. Run it with one value per entry of `inputs`: `true`
    /// passes, `false` fails.
    pub condition: String,
    /// The inputs to generate: every `given` without a value written before
    /// the assertion, in source order. They are the parameters of
    /// `condition` and of both `comparison` functions. Usually empty.
    pub inputs: Vec<SpecInput>,
    /// When the assertion is a comparison, the two synthetic functions
    /// returning its operands, for richer failure reporting. `None` for any
    /// other assertion shape.
    pub comparison: Option<Comparison>,
}

/// One generated input: a `given` without a value (ADR-0053).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SpecInput {
    /// The name the spec binds it to.
    pub name: String,
    /// The values it ranges over.
    pub domain: InputDomain,
}

/// The values a generated input ranges over: a type, with every integer in it
/// limited to a range.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum InputDomain {
    /// `false` and `true`.
    Bool,
    /// The integers of `kind` from `min` to `max`, both included and
    /// `min <= max`.
    Int {
        /// The input's type.
        kind: IntKind,
        /// The least value.
        min: i128,
        /// The greatest value.
        max: i128,
    },
    /// The finite floats of a kind: no NaN and no infinity, which have no
    /// literal.
    Float(FloatKind),
    /// Every Unicode scalar value.
    Char,
    /// Borrowed text, `Str`.
    Str,
    /// Owned text, `String`.
    String,
    /// `Array[T]`, of any length the caller likes.
    Array(Box<InputDomain>),
    /// `[T; n]`.
    FixedArray(Box<InputDomain>, usize),
    /// A struct.
    Struct(Constructor),
    /// An enum, `Option` or `Result`: its variants in declaration order, at
    /// least one.
    Enum(Vec<Constructor>),
}

/// How to build a struct or one variant of an enum.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Constructor {
    /// How the spec's module names it: `Point`, `Shape::Line`, `Some`, or with
    /// the module's path if it belongs to another one.
    pub path: String,
    /// The fields in declaration order. A variant may have none.
    pub fields: Vec<(String, InputDomain)>,
}

/// The names of the two synthetic functions that evaluate the sides of a
/// comparison assertion.
#[derive(Clone, Debug)]
pub struct Comparison {
    /// The function returning the left-hand side.
    pub left: String,
    /// The function returning the right-hand side.
    pub right: String,
    /// Whether the operator is `==`, the one comparison whose sides are an
    /// *actual* (left) and an *expected* (right) value.
    pub equality: bool,
}

/// Whether a clause was written `then` or `assert` (they execute
/// identically; the distinction is preserved for reporting).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AssertionKind {
    /// A `then expr;` clause.
    Then,
    /// An `assert expr;` clause.
    Assert,
}

impl AssertionKind {
    /// The clause keyword, for diagnostics.
    #[must_use]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Then => "then",
            Self::Assert => "assert",
        }
    }
}

/// A spec the v0 lowering declined, with the reason.
#[derive(Clone, Debug)]
pub struct SkippedSpec {
    /// The spec's symbol.
    pub symbol: SymbolId,
    /// The spec's name as written.
    pub name: String,
    /// Why it was not lowered (a clause outside the v0 subset).
    pub reason: String,
    /// The spec block's span.
    pub span: Span,
}
