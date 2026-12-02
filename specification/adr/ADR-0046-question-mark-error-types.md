# ADR-0046: Q-0003 — `?` keeps exact-match error types

- **Status:** accepted
- **Date:** 2026-12-01

## Context

Q-0003 (`open-questions.md`) asks: when `?` propagates an `Err { error: e }`
with `e: E1` into a function returning `Result[_, E2]`, how does `E1` become
`E2`? The candidates it names are an interface-based `From`-style conversion,
exact match only, or an explicit conversion. Constitution §20 marked the rule
**Experimental** and said "an interface-based conversion is intended".

That intent has not survived later decisions. ADR-0032 D7 found that `?`
already works and already requires matching error types, and recommended
resolving Q-0003 as exact match, because a `From`-style conversion needs
generic interfaces, which ADR-0032 leaves out. ADR-0025's 2026-10-16
correction records the same: `?` exists and type-checks with exact-match error
types. What was missing was a decision that closes the question, and a
diagnostic that tells the author what to do when the types differ: a mismatch
was the generic `T0001` "mismatched types", with no advice.

## Options considered

**(a) An interface-based `From`-style conversion that `?` inserts.** `?` on
`Result[_, E1]` in a `Result[_, E2]` function would call
`From[E1]::from(error)` for an `impl From[E1] for E2`. It makes propagation
across layers one character long, and it is what Rust does. The cost: it needs
generic interfaces (`From[E]` is an interface with a type parameter), which
ADR-0032 explicitly does not propose, and it makes `?` call user code that is
not visible at the call site — the conversion is chosen by the types, not
written down. A reader of `parse()?` can no longer tell what the error becomes.

**(b) Exact match only.** `?` passes the error on unchanged, so `E1` must be
`E2`; any conversion is written by hand at the call site. This is the rule
that ships. Every conversion is visible in the source, and nothing new is
needed. The cost is verbosity: where the types differ, `?` becomes a
three-line `match` (P4 below).

**(c) A dedicated explicit-conversion construct.** For example a
`?`-with-a-function form (`parse()?(convert)`) or a `try … else` form. It
keeps the conversion visible and shortens it. The cost is new syntax, with a
second way to write propagation, against the Constitution's "one spelling of
each construct", and there is no measured need for it yet.

## Evidence

Probed against commit `28d75c5` (`origin/main`, 2026-12-01) on macOS arm64,
with the debug `tuo` built from that commit (`cargo build -p tuo-cli`) for the
"before" output, and from this change for the "after" output. P1, P3 and P4
print the same before and after, apart from spec timings. Commands are given as `tuo <command>`, run
as `cargo run -p tuo-cli -- <command>` from the repository root.

### P1 — matching error types check and run

```tuo
fn parse(take ok: Bool) -> Result[Int, Str] {
    if ok {
        Ok { value: 20 }
    } else {
        Err { error: "bad input" }
    }
}

fn doubled(take ok: Bool) -> Result[Int, Str] {
    let v = parse(ok)?;
    Ok { value: v * 2 }
}

fn or_zero(take r: Result[Int, Str]) -> Int {
    match r {
        Ok { value } => value,
        Err { error } => 0,
    }
}

spec doubled {
    then or_zero(doubled(true)) == 40;
    then or_zero(doubled(false)) == 0;
}

fn main() -> Int {
    or_zero(doubled(true)) + or_zero(doubled(false))
}
```

```
$ tuo check p1.tuo; echo $?
0
$ tuo spec p1.tuo
ok doubled (p1.tuo:21:1, 54µs)

1 passed, 0 failed of 1 spec in 54µs
$ tuo run p1.tuo; echo $?
40
```

### P2 — mismatched error types

```tuo
fn parse() -> Result[Int, Str] {
    Ok { value: 1 }
}

fn crossed() -> Result[Int, Bool] {
    let v = parse()?;
    Ok { value: v }
}

fn main() -> Int {
    0
}
```

Before this change, the generic mismatch, with no advice:

```
$ tuo check p2.tuo; echo $?
error[T0001]: mismatched types
 --> p2.tuo:6:13
  |
6 |     let v = parse()?;
  |             ^^^^^^^^ expected `Bool`, found `Str`
  = expected: `Bool`
  = actual: `Str`
1
```

After it, the same code and span, a message that names the rule, and the
hand-written conversion:

```
$ tuo check p2.tuo; echo $?
error[T0001]: `?` requires the same error type as the function returns
 --> p2.tuo:6:13
  |
6 |     let v = parse()?;
  |             ^^^^^^^^ expected error type `Bool`, found `Str`
  = expected: `Bool`
  = actual: `Str`
  = help: `?` passes the error on unchanged; convert it by hand: `let v = match call() { Ok { value } => value, Err { error } => return Err { error: convert(error) } };` where `convert` is a function you write from `Str` to `Bool`
1
```

Before the change, a nested mismatch reported only the inner part where
unification failed: `Result[Int, Array[Str]]` propagated into a
`Result[Int, Array[Int]]` function printed ``expected `I64`, found `Str` ``.
The new diagnostic reports the whole error types,
``expected error type `Array[I64]`, found `Array[Str]` ``, in its label and in
its structured expected/actual values.

### P3 — `?` on a `Result` in a function that does not return `Result`

```tuo
fn parse() -> Result[Int, Str] {
    Ok { value: 1 }
}

fn plain() -> Int {
    let v = parse()?;
    v
}

fn main() -> Int {
    plain()
}
```

```
$ tuo check p3.tuo; echo $?
error[T0009]: `?` on a `Result` requires the function to return `Result` with the same error type
 --> p3.tuo:6:13
  |
6 |     let v = parse()?;
  |             ^^^^^^^^
  = actual: `I64`
1
```

### P4 — converting the error by hand

`Str` errors become an `AppError`, with a `match` that re-wraps the error and
returns early. `main` adds the `Ok` path's value (40) to a value read from the
converted error (100 + the length of `"bad input"`, 109), so it is 149 only
if both paths work.

```tuo
enum AppError {
    Parse { length: Int },
}

fn parse(take ok: Bool) -> Result[Int, Str] {
    if ok {
        Ok { value: 20 }
    } else {
        Err { error: "bad input" }
    }
}

fn convert(take error: Str) -> AppError {
    AppError::Parse { length: std::str::len(error) }
}

fn doubled(take ok: Bool) -> Result[Int, AppError] {
    let v = match parse(ok) {
        Ok { value } => value,
        Err { error } => return Err { error: convert(error) },
    };
    Ok { value: v * 2 }
}

fn score(take r: Result[Int, AppError]) -> Int {
    match r {
        Ok { value } => value,
        Err { error: AppError::Parse { length } } => 100 + length,
    }
}

spec doubled {
    then score(doubled(true)) == 40;
    then score(doubled(false)) == 109;
}

spec main {
    then main() == 149;
}

fn main() -> Int {
    score(doubled(true)) + score(doubled(false))
}
```

```
$ tuo check p4.tuo; echo $?
0
$ tuo spec p4.tuo
ok doubled (p4.tuo:32:1, 35µs)
ok main (p4.tuo:37:1, 17µs)

2 passed, 0 failed of 2 specs in 53µs
$ tuo run p4.tuo; echo $?
149
$ tuo run --release p4.tuo; echo $?
149
```

All three engines agree: the interpreter's `spec main` holds at 149, and the
Cranelift and LLVM executables both exit 149. The `let v = match … { … =>
return Err { … } };` form is the one the new diagnostic's help shows; P4 is
its `tuo fmt` layout, and `tests/types/fixtures/ok/option_result.tuo` pins the
help's one-line spelling as type-checking.

## Decision

**`?` requires exact-match error types, and a conversion is written
explicitly.** `?` on a `Result[T, E1]` is allowed only in a function returning
`Result[_, E2]` where `E1` and `E2` are the same type; it passes the error on
unchanged. When they differ, the author converts by hand with a `match` that
re-wraps the error and returns early, as in P4.

- `From`-style conversion (a) is not available, because it needs generic
  interfaces (`From[E]`), which ADR-0032 explicitly leaves out.
- A dedicated construct (c) would be new syntax with no measured need.
- The mismatch stays `T0001`, since it is still a type mismatch with
  structured expected/actual values. Its message now says that `?` needs the
  same error type, its expected/actual are the whole error types, and its help
  shows the hand-written `match`. Which programs are accepted does not change.

**Reopen** Q-0003 when generic interfaces are accepted (option (a) becomes
expressible), or when dogfooding shows hand-written conversion to be a real
burden (for example, a program where conversion `match`es crowd out the code).

## Benchmark

None needed: no accepted program's behaviour changes, only a diagnostic's
text.

## Consequences

*Easier:* the rule is settled and matches what ships, so §20 is no longer
Experimental on this point. Every error conversion is visible at its call
site. An author who hits the mismatch is told the rule and the fix.

*Harder:* propagation across a change of error type costs a `match` of three
lines plus a conversion function, against one character for `?`.

*Follow-up, not part of this change:* P4 shows the cost is per call site. A
`map_err`-style helper would bring a conversion back to one line,
`let v = map_err(parse(ok), convert)?;`. While probing, a user-written generic
`fn map_err[T, E, F](take r: Result[T, E], take f: fn(take E) -> F) ->
Result[T, F]` built from the same `match` checked, passed its specs and exited
149 on both native backends with P4's `main`, so such a helper needs no
language change. Adding one to the standard library is a separate decision,
to be taken if dogfooding shows the hand-written form to be a burden.
