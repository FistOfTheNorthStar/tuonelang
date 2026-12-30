# ADR-0053: Generated spec inputs — a `given` without a value

- **Status:** accepted (2026-12-30); Stage A landed
- **Date:** 2026-12-30

## Context

A spec checks the values written in it and no others. `guarantees.md` §3 lists
that as the first gap in what a passing `verify` means, and names
`tuo spec --mutate` as what narrows it. Mutation testing measures whether the
specs notice an edit to the code. It cannot notice a case that neither the
code nor the specs consider.

Constitution §27 already describes the missing half. Its example is:

```
spec "add is commutative" {
    given a: Int, b: Int;
    when let s1 = add(a, b);
    when let s2 = add(b, a);
    then s1 == s2;
}
```

"`given` introduces inputs", and a spec passes if and only if every `then`
holds "for the covered inputs". Nothing covers any inputs today.

The question was raised by a review of [Blood](https://github.com/anomalyco/blood),
whose tests can draw their inputs from a recorded stream of choices, shrink a
failure, and print a token that replays it. Only the idea is taken; no Blood
code is used here.

### Probes

Run with a debug build of `tuo` at `8493bb9` plus the change that prints both
operands of a failed comparison, which affects only failure output.

| # | Program | Result |
|---|---|---|
| P1 | the §27 example above, with `fn add` | `check` exits 0; `spec` fails with `M0004`, "reads _0 which is not initialized on every path" |
| P2 | `mid(lo, hi) = (lo + hi) / 2` with three examples, under `--mutate` | **4 of 4 mutants killed, score 100%** |
| P3 | the same `mid`, called with two inputs near the top of `Int` | traps `integer_overflow` |
| P4 | `given a: Int in 0..10;` | `P0002`: a parse error, so the form is free |
| P5 | 100 assertions calling `clamp` | 0.3 ms |
| P6 | 100 assertions each summing a 16-element array | 3.0 ms |

P2 and P3 are the case for this ADR. `mid` holds the best-known bug in binary
search. Its specs pass and are as strong as mutation testing can show, and any
generator that tries large inputs finds the bug at once.

P5 and P6 are the case that it is affordable: a hundred runs of a small spec
cost milliseconds in an unoptimized compiler.

## Options

- **(a) Do nothing.** A spec can call a helper that loops over a
  hand-written generator. That works today, but a failure says only that the
  helper returned `false`: no input is reported, and nothing is shrunk.
- **(b) A library function taking a property as a function value.** There are
  no capturing closures (ADR-0024) and no generic interface to generate
  through, so each input type would need its own function, and the runner
  could not see the inputs in order to report them.
- **(c) A new block, `property "…" { … }`.** It would be a second kind of spec
  for `--target`, `--affected-by`, `--mutate`, the agent protocol and the
  corpus to learn, for something §27 already spells.
- **(d) Give `given x: T;` the meaning §27 describes.**

## Decision (recommended)

**Option (d). `given x: T;` means "for every `x` of `T`", checked on a fixed
number of generated values.**

```tuo
spec "the midpoint lies between its ends" {
    given lo: Int, hi: Int;
    then lo > hi || (lo <= mid(lo, hi) && mid(lo, hi) <= hi);
}

spec "addition commutes where it does not overflow" {
    given a: Int in -1000..1000, b: Int in -1000..1000;
    then add(a, b) == add(b, a);
}
```

1. **An optional range.** `given x: T in lo..hi;` restricts an integer. The
   bounds are integer literals, optionally negated, so an empty range is a
   check-time error. Without a range the type's whole span is covered,
   because that is what the type says the function accepts. §27's own example
   needs a range: `a + b` overflows for large inputs, and a trap fails a spec.
2. **Deterministic.** §27 requires the same verdict on every run and machine.
   The generator is seeded from the spec's name and position among its
   namesakes, never from the clock. `--cases N` and `--seed N` search further
   on request; the default run never varies.
3. **Edges first.** The first cases are the simplest values (0, `false`) and
   the ends of the range, then values spread over magnitudes. Uniform 64-bit
   integers are almost all enormous, and would rarely try 1.
4. **100 cases, within a budget.** Each case has the ordinary limits, and a
   spec stops generating after 100,000,000 instructions in total. It reports
   how many cases ran. Fuel is deterministic, so that count is too.
5. **A failure is shrunk and printed as source.** The runner re-runs with
   simpler values while the assertion still fails, then reports:

   ```
   FAILED "the midpoint lies between its ends"
     then trapped: lo > hi || (lo <= mid(lo, hi) && mid(lo, hi) <= hi)
       given lo = 1, hi = 9223372036854775807   (case 4 of 100, shrunk)
       trap integer_overflow: I64 arithmetic overflowed
   ```

   The values are tuonelang literals, so the counterexample can be pasted in as
   an ordinary spec, which then keeps it forever. No replay token is needed.
   The machine protocol and the agent carry the inputs as a new field.
6. **No filter clause.** A precondition is written in the `then`, as above, or
   avoided with a range. A filter that rejects most inputs passes without
   testing much, and would need its own report to say so.

### Stages

- **Stage A:** `Bool` and every integer type, with ranges.
- **Stage B:** `Float`, `Str`, `String`, `Array[T]`, and structs and enums of
  supported fields. A range then bounds every integer inside the value, and
  a length is at most 16. Which floats to include (NaN, infinities) is
  decided there.

Until Stage B, a `given` of another type is a check-time error naming the types
that work. That fixes P1's defect, a program `check` accepts and `spec`
rejects with a MIR error.

## Relation to ADR-0044

ADR-0044 is also proposed, and recommends dropping `given`, `when` and `assert`
because a `given` without a value "promises" a meaning "that does not exist".
This ADR supplies the meaning, so the two combine as:

- `when`, `assert`, and `given` **with** a value go, as ADR-0044 recommends.
  Each duplicates `then` or `let`.
- `given` **without** a value stays, with the one meaning here.

ADR-0044 also keeps `given … in {` free for a possible table form. A range never
starts with `{`, so that stays free: the parser reads a block there and the
checker refuses it (`T0043`).

This ADR was accepted first, so ADR-0044 is narrowed to the first bullet.

## Consequences

- **Implementation.** `lower_specs` emits a synthetic function per assertion,
  run today with no arguments. A `given` becomes a parameter of it, and
  `Interpreter::run` already takes arguments. MIR, the verifier and both
  backends do not change. Generation and shrinking live in `tuo-spec`.
- **`--mutate` gets stronger and slower.** Generated inputs kill mutants that
  examples miss, and each surviving mutant costs up to 100 runs.
  `--affected-by` is unaffected, since dependencies do not depend on inputs.
- **A green spec can still be wrong.** One hundred cases are evidence and not
  a proof, and `guarantees.md` §3 must say so in place of "nothing generates
  inputs".
- **A property can restate the code.** `then f(x) == f(x)` passes for any
  number of inputs. The brief should teach the useful shapes: a round trip, an
  invariant, agreement with a slower version.
- **Grammar.** `given_binding` gains `[ "in", range ]`. That is additive, so
  `GRAMMAR-VERSION` moves and `EDITION` does not.

## Benchmark plan

Fixed before implementation:

1. **Does it find what examples miss?** Take the core benchmark tasks whose
   functions take only integers and `Bool`. For each, write one property from
   its instruction text alone, without looking at the reference. Count the
   known near-miss programs (`tuo spec --mutate` over the reference) killed by
   the shown specs alone, and by the specs plus the property. Stage B goes
   ahead only if properties kill a near miss the shown specs do not in at
   least a fifth of those tasks.
2. **Cost.** `tuo verify` over the standard library must not slow by more than
   10% from the lowering change alone. A Stage A property over a function the
   size of `clamp` must finish 100 cases within 10 ms in a release build.
3. **Shrinking.** Over a fixed set of planted bugs with known smallest
   counterexamples, at least 90% shrink to that value.
4. **Do models use it?** Run the core tasks primed with and without the brief's
   property section, and compare SpecPass@1 and held-out TestPass@1. A drop in
   either keeps the section out of the brief.

## Results (Stage A)

Measured on 2026-12-30, on an Apple silicon Mac.

1. **It finds what examples miss.** Nineteen core tasks have functions taking
   only integers and `Bool`. One property was written for each from its
   instruction, before opening any reference. In **5 of 19** (26%) the property
   killed a near miss the shown specs did not: `fizzbuzz-code`, `in-range`,
   `int-sqrt`, `is-prime` and `parse-digit`, 7 near misses in all. That passes
   the one-fifth threshold, so Stage B may go ahead. In all of the other 14, the
   shown specs already killed every near miss that changes an answer. The
   `collatz-steps` property was first written with its recurrence backwards;
   the counterexample showed it, and it was corrected and rerun.
2. **Cost.** `tuo verify` over the 24 standard library modules took a median of
   8.44 s against 8.39 s before (+0.6%, four alternating release-build runs
   each). A property over `clamp` ran its 100 cases in 0.09 ms, against a limit
   of 10 ms.
3. **Shrinking.** 21 of 22 planted bugs shrink to the smallest counterexample
   worked out by hand (95%), and all 22 counterexamples fail the same way when
   pasted back as fixed values (`crates/tuo-spec/tests/generated.rs`). The first
   version managed 19. It was then taught to move all inputs together and to
   step over short periods, so the set is not an independent test of those two.
   The miss is a condition on a number's decimal digits.
4. **Do models use it?** Not measured yet. The brief therefore has no section on
   properties. Its existing `given` example was corrected, since it overflowed
   once it could run.

### Settled while building it

- **Small spaces are covered completely.** With no more combinations than cases,
  every one is tried, and the report says `all N cases`.
- **An eighth of the draws are equal or next to another input**, because that is
  where comparisons go wrong. Independent 64-bit draws would almost never be
  equal.
- **Shrinking keeps to one kind of failure**: a `false` does not turn into a
  trap on the way.
- **`--cases` raises the instruction budget with it**, by 1,000,000 each, and
  the budget is shared evenly between a spec's assertions.
- **`tuo verify` takes neither `--cases` nor `--seed`**, so that its verdict
  stays the same for everyone.
