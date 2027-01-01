# What a passing `tuo verify` means

`tuo verify` exiting 0 is a strong signal, but it is not a proof. This page
states exactly what it establishes, what it does not, and what you have to
trust for either to hold. It is written for the people and agents who treat a
green `verify` as the end of a task, so that they know where the edges are.

`tuo spec` runs the same checks over a selection of specs, and `tuo test` and
the package form of `verify` run the same checks over a package's sources, so
everything here applies to them too.

## 1. What `verify` runs

In order, stopping at the first stage that reports an error:

1. **The front end**: lexing, parsing, name resolution, type checking and
   ownership checking (`static-semantics.md`, `ownership.md`), over the files
   you named plus the standard-library modules they mention.
2. **Lowering to MIR and the mandatory verifier** (`mir.md` §7). The
   interpreter refuses MIR the verifier has not accepted.
3. **Every spec**, each assertion run on its own in the reference interpreter's
   sandbox (`mir.md` §8): no file system, network, clock, process or
   randomness, and three ceilings with these defaults:

   | Limit | Default | Breach |
   |---|---|---|
   | Instructions executed | 10,000,000 | `OutOfFuel` |
   | Call depth | 1,024 | `RecursionLimit` |
   | Live values | 10,000,000 | `MemoryBudget` |

`verify --affected-by <file>` runs only the specs whose dependency closure
touches a symbol defined in that file. Its selection is proven sound against a
full run in `crates/tuo-compiler/tests/affected_specs.rs`; a cold `verify` runs
every spec.

## 2. What a pass establishes

- **The program is accepted.** It is well-formed, well-typed and
  ownership-safe as the front end defines those terms, and its MIR verifies.
  Warnings, such as `T0022`, do not fail the run.
- **Every assertion that ran held.** Each `then` or `assert` evaluated to
  `true` on the reference interpreter, without a trap (overflow, division by
  zero, an out-of-bounds index, an invalid shift) and within the ceilings.
- **The verdict is reproducible.** The interpreter is deterministic and specs
  are pure, so the same program under the same limits passes or fails the same
  way on every run and every machine.

## 3. What a pass does not establish

Each gap names what narrows it.

- **Specs check some inputs, not every input.** An assertion is evaluated on
  the values written in it, or, after a `given` without a value, on 100
  generated ones (ADR-0053). A hundred passing cases are evidence and not a
  proof, unless the report says `all N cases`, which means there are no others.
  Generated floats are finite, and generated arrays and texts have at most 16
  elements, so NaN, infinity and long inputs need values of their own.
  *Narrow it:* write a property over a `given` without a value, which finds
  inputs neither the code nor the examples considered, and search further with
  `tuo spec --cases N`. `tuo spec --mutate` lists the one-token edits to each function
  that no spec notices, and the functions no spec reaches at all. A survivor is
  either a gap in the specs or an edit that changes nothing; the tool cannot
  tell which, so read each one.
- **A spec can be wrong.** `verify` checks the code against the specs, never
  the specs against your intent. A spec that restates the implementation
  (`then f(x) == f(x)`) passes for every version of `f`.
  *Narrow it:* specs that compare against independently known values (published
  test vectors, hand-computed results), and `--mutate`.
- **Effect functions are not spec-checked.** Specs may not reach anything that
  performs an effect (`R0007`), so I/O, sockets, threads, the clock and
  randomness are outside what `verify` runs. `--mutate` lists such functions as
  unreached.
  *Narrow it:* keep effects in a thin shell over pure, spec-checked logic, and
  pin the shell with a native test, as the standard library's effect tier does.
- **A skipped spec does not fail the run.** When a spec's MIR lowering is
  declined, it is reported as skipped with the reason, and the run can still
  exit 0. The standard library's own test refuses any skip; your program's
  run does not.
  *Narrow it:* treat any `skipped` line (or a nonzero `skipped` count in the
  machine summary) as a failure in CI.
- **It says nothing about the native binary directly.** Specs run on
  unoptimized, generic MIR in the interpreter. `build` and `run` compile MIR
  that has been monomorphized and optimized, then pass it through Cranelift or
  LLVM. Agreement between the three engines is **tested**, not proven: the
  differential suites (`crates/tuo-cli/tests/codegen_differential.rs`,
  `codegen_three_way.rs`, and the randomized `differential.rs`) are a
  mandatory CI gate, and any divergence is a backend bug. Two differences are
  by design:
  - **Some accepted programs do not build.** `check` and `verify` accept the
    `Shared`/`Weak` values and the other constructs the native core refuses;
    `T0022` warns where it can.
  - **Resource limits differ.** The interpreter stops at 1,024 calls; a native
    binary stops when its stack overflows. A spec that passes in the sandbox
    can still overflow natively on a larger input, and vice versa.
- **It says nothing about timing.** Measured spec durations are observations,
  not promises. Constant-time code has its own, separate, partial check
  (`#[constant_time]`, `T0017`–`T0021`, and the disassembly tests in
  `crates/tuo-cli/tests/constant_time.rs`), which `verify` does not replace.
- **It says nothing about resources beyond the ceilings.** Passing within
  10,000,000 instructions says nothing about performance; the performance lab
  (`tuo-bench`) measures that.

## 4. What you have to trust

A pass is only as good as the parts that produced it. None of these is
formally verified:

- **The front end**, which decides what is accepted. It is fuzzed through its
  real entry points (`tuo-fuzz`), with every found crash kept as a regression.
- **The MIR verifier and the reference interpreter**, which together define
  what a spec's verdict means. The interpreter never panics on verified MIR;
  reaching an impossible state is reported as `TrapKind::Internal`, a compiler
  bug, never a pass.
- **The native toolchain** for anything you build: Cranelift or LLVM, the
  system `cc` and linker, and the runtime's C shims (`tuo-runtime`).
- **The Rust toolchain** that built `tuo` (stable, pinned in
  `rust-toolchain.toml`; the compiler itself forbids `unsafe` code).

## 5. In short

A passing `verify` means: *the program is accepted, and on the inputs its specs
name, the reference interpreter computed what the specs say, deterministically.*
How much more than that you can claim depends on how well the specs pin the
code down, which is what `tuo spec --mutate` measures.
