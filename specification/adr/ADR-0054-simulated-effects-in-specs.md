# ADR-0054: Simulated effects in specs — files, output and the clock

- **Status:** proposed
- **Date:** 2026-12-30

## Context

A spec may not reach an effect (`R0007`, ADR-0006). The rule keeps specs
deterministic, and its cost is that effectful code has none. `guarantees.md` §3
says so, and advises keeping "effects in a thin shell over pure, spec-checked
logic".

The shell is where some of the mistakes are. ADR-0052's `std::fs::read` had to
tell an end of file from an error by hand, and could be tested only by building
a binary and running it. In the standard library, 42 of the 505 public
functions are documented as effects. None of them can have a spec, and neither
can any user function that calls one:

| # | Program | Result |
|---|---|---|
| P1 | `save_total(path, xs)`, which sums and calls `std::fs::write`, with a spec | `R0007` |
| P2 | the same function without the spec, under `--mutate` | "not mutated, no spec reaches it" |

A coding agent gets no feedback from TDG for any function like it.

The question was raised by a review of [Blood](https://github.com/anomalyco/blood),
whose tests can swap the file system for one in memory. There, functions
declare the services they need and a test provides stand-ins. Only the idea is
taken; no Blood code is used here.

## Options

- **(a) Do nothing.** Keep the thin-shell advice.
- **(b) Declared services**, as in Blood: a function's signature lists the
  services it needs, and callers provide them. It is the most general, since a
  user can write any stand-in. It also puts an effect list on signatures
  throughout the language, needs interface values or their equivalent
  (ADR-0045 rules those out of v0), and changes every effectful program that
  exists.
- **(c) Pass functions in.** A function takes its reader as a function value.
  This works today, and function values cannot capture (ADR-0024), so a
  stand-in cannot hold any state, such as which files exist.
- **(d) A simulated world in the interpreter.** An effect a spec reaches acts
  on a small in-memory world and not on the host.

## Decision (recommended)

**Option (d). The interpreter gains a simulated world for files, standard
streams, the clock and the command line. `R0007` then refuses only the effects
the world does not model.**

```tuo
spec save_total {
    then save_total("t.txt", [1, 2]);
    then {
        save_total("t.txt", [1, 2]);
        std::fs::exists("t.txt")
    };
}
```

1. **Nothing reaches the host.** The world is a value owned by one run. §27's
   contract, that a spec "may not mutate global state observable outside it",
   holds without change, and the verdict stays the same on every machine.
2. **Every assertion starts from an empty world.** Each already replays its
   own setup (ADR-0002), so assertions stay independent. A spec arranges files
   by writing them with the same functions the program uses, which means no
   second API for setting up a test.
3. **What is modelled.**

   | Effect | In the simulated world |
   |---|---|
   | `open`, `close`, `remove_file`, `read_byte`, `read_into`, `write`, `write_string` | an in-memory map from path to bytes, with the same result codes as the runtime |
   | descriptors 1 and 2 | accepted and discarded |
   | descriptor 0 | at end of input |
   | `now_nanos` | starts at 0 and advances by 1 at each call |
   | `arg_count`, `arg_byte` | no arguments |

4. **What stays refused.** Sockets, threads, channels, mutexes, randomness and
   `exit`. A model of the network or of scheduling that behaved unlike the
   real one would make a green spec misleading. Each could have its own ADR.
5. **The report says so.** A spec that used the world is marked `simulated` in
   human and machine output, naming what it used. Passing against a model is a
   weaker claim than passing on pure code, and a reader should see which one
   they have.

Expecting output, supplying input or arguments, and injecting a failure such as
a full disk each need a way to configure the world. They are left out here:
each would add an API, and the plan below measures first whether the plain
model is used.

## Consequences

- **The interpreter gains state.** Today an effect reaching it is an internal
  error. It would instead call a world passed in by the spec runner. The other
  users of the interpreter, the differential suites and the fuzzer, pass none
  and keep today's behaviour.
- **The model can be wrong.** That is the main risk, and it needs a gate and
  not only care: a differential suite must run each file program both natively,
  in a scratch directory, and in the simulated world, and require the same
  results. It joins the interpreter-versus-native suites as a release blocker.
- **`EFFECT:` changes meaning.** The standard library's rule is that an effect
  has no spec and names a native test. The file and clock functions would be
  expected to have both. The test that enforces the three tiers changes with
  it.
- **Weaker pressure to separate.** Being unable to spec an effect pushes code
  toward pure functions, which is good design. The brief should keep that
  advice, and offer simulated specs for the shell that is left.
- **`guarantees.md` §3** narrows "effect functions are not spec-checked" to the
  refused ones, and gains a line on what a simulated pass means.

## Order

ADR-0053 comes first. It helps every spec, changes neither the interpreter nor
the purity rule, and is smaller.

## Benchmark plan

Fixed before implementation:

1. **Faithfulness.** At least 30 file programs, including missing files,
   overwriting, reading a closed descriptor and removing an open file, agree
   natively on both backends and in the simulated world. Any disagreement
   blocks the change.
2. **Is it useful?** Write specs for the file code in `examples/file-report`
   and for `std::fs`, then run `--mutate` over them. Each function goes from
   "no spec reaches it" to a score, which must reach 80%.
3. **Cost.** `tuo verify` over the standard library, whose specs use no
   effects, must not slow by more than 2%.
4. **Do models benefit?** Add at least five core tasks that write or read a
   file, and compare Repair@1 with and without simulated specs.
