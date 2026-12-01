# ADR-0049: The `unsafe` boundary — what it unlocks, and the FFI surface

- **Status:** proposed
- **Date:** 2026-12-01

## Context

Constitution §26 freezes that **`unsafe { … }` blocks and `unsafe fn`
declarations** exist, that the operations "that cannot be statically proven
safe (raw pointer dereference, FFI calls, and a few stdlib intrinsics)" are
confined to them, and that `unsafe` "does not disable the type checker, the
borrow rule for safe operations, or overflow checks". It leaves **the exact
intrinsic set Experimental**. `specification/open-questions.md` tracks that
gap as **Q-0009**, which blocks "stdlib low-level layer; FFI design".

What is already frozen around the answer:

- **`ownership.md` §14:** ownership and borrow checking apply *identically*
  inside `unsafe`, the operations `unsafe` unlocks "do not exist in v0 source
  yet", and "no future intrinsic may be specified to disable move or borrow
  checking of safe places".
- **`static-semantics.md` (the checking-responsibility table, line 805, and
  its mirror in `syntax.md` line 301):** "`unsafe`-only operations confined to
  `unsafe` blocks" is the type checker's job. No such operation exists, so the
  rule has nothing to check.
- **`R0007`** (`static-semantics.md` §2.3 and §3.6): a spec whose executed
  closure reaches an effectful function is refused statically, because the
  reference interpreter never performs an effect (`mir.md` §4.2, "the sandbox
  rule").
- **ADR-0006** proposed, as its part 2 (line 41), "**a single FFI/syscall
  effect primitive** … one narrow, `unsafe`-gated seam" with everything else
  built in tuonelang on top. That is not what was built. Its Resolution landed
  one compiler-known builtin per effect (`std::rt::write`, `read_byte`,
  `exit`), typed as effectful, **not gated by `unsafe`**, each lowered to a C
  shim. Every later effect ADR (0007, 0009, 0013, 0014, 0015, 0017, 0019)
  followed the per-builtin shape. ADR-0006 also said (line 78) that crossing
  the FFI/syscall boundary is a real overhead that needs its own benchmark
  against a C program making the same `write`, and its acceptance amendment
  (line 185) deferred that benchmark.
- **ADR-0007's no-data-race property**, kept by ADR-0015 and ADR-0034: the
  only values that cross a thread boundary are a `Copy` code pointer, an
  immutably lent `Array[Int]`, `Copy` `Int` tasks and disjoint result slots
  (`par_map`), and non-negative `Int` payloads (channels).
- **ADR-0020's `#[constant_time]` rules:** `T0017` refuses data-dependent
  control flow, and `T0020` refuses every builtin outside an eight-entry
  allowlist (`constant_time_builtin` in `crates/tuo-types/src/check.rs`).
- **The Rust workspace sets `unsafe_code = "forbid"`** (root `Cargo.toml`,
  `[workspace.lints.rust]`). That is why every runtime shim is C:
  `crates/tuo-runtime/src/effect.rs` and `alloc.rs` both say a real
  `write(2)` wrapper or aligned heap "cannot live here", because the crate
  forbids `unsafe`. The compiler itself has no unsafe Rust anywhere.

So the language has had an `unsafe` keyword from the start, and a working
effect boundary that never used it. This ADR records what `unsafe` does today,
lists the boundary that exists instead, and proposes what `unsafe` should
unlock.

## What the compiler does today

Probed against commit `07c4fb5` (`origin/main`, 2026-12-01) on macOS arm64
(Darwin 27, Apple Silicon), with the `tuo` debug binary built from the branch.
(The binary was built from `4a7448f`; `git diff 4a7448f 07c4fb5 -- crates/*/src`
is empty, so the compiler is the same.) The commands, per engine:

- check: `tuo check probe.tuo`
- interpreter: `tuo spec probe.tuo` (and `tuo verify probe.tuo`), over a spec
  `then main() == <expected>;` or a spec on the function under test
- Cranelift: `tuo run probe.tuo; echo $?`
- LLVM: `tuo run --release probe.tuo; echo $?`
- MIR: `tuo debug mir probe.tuo <fn>` and `tuo debug mir --opt probe.tuo <fn>`
- formatter: `tuo fmt --check probe.tuo`, then `tuo fmt probe.tuo`
- brief: `tuo cheatsheet`

The value-producing probe, verbatim:

```tuo
module app;

fn add(take a: Int, take b: Int) -> Int {
    unsafe { a + b }
}

spec main {
    then main() == 42;
}

fn main() -> Int {
    add(40, 2)
}
```

The others change one thing each, as the table says.

| Probe | check | interp | Cranelift | LLVM |
|---|---|---|---|---|
| Value-producing `unsafe { a + b }` (above) | ok | ok (`main() == 42`) | 42 | 42 |
| Statement `unsafe { let y = 2; x = x + y; }` in `main`, then `x` | ok | ok (42) | 42 | 42 |
| `unsafe fn f() -> Int { 1 }`, `main` returns `0` | **P0002** `` malformed item: skipped 1 token(s) starting with `unsafe` ``, at the keyword | not reached | not reached | not reached |
| Same `unsafe fn`, called as `unsafe { f() }` in `main` | **P0002**, the same, and nothing else | not reached | not reached | not reached |
| Same `unsafe fn`, called as `f()` outside any `unsafe` | **P0002**, the same, and nothing else | not reached | not reached | not reached |
| Use after move: `let s = std::string::from_str("abc")`, then `consume(s)` twice, inside `unsafe { … }` | **O0001** `` use of moved value `s` ``, at the second `s` | not reached | not reached | not reached |
| The same, with no `unsafe` | **O0001**, identical message, at the second `s` | not reached | not reached | not reached |
| Conflicting borrow: `bump(x, x)` with `fn bump(mut a: Int, in b: Int)`, inside `unsafe` | **O0005** `` conflicting borrows of `x` and `x` in one call `` | not reached | not reached | not reached |
| The same, with no `unsafe` | **O0005**, identical message | not reached | not reached | not reached |
| `unsafe` in a spec: `when let x = unsafe { add(1, 2) };` and `then unsafe { add(2, 2) } == 4;` | ok | ok (1 passed) | — | — |
| Pure: a spec on `add`, whose body is `unsafe { a + b }` | ok | ok (1 passed) | — | — |
| Effectful: `fn shout() -> Int { unsafe { std::rt::write(1, "x") } }` with `spec shout` | **R0007** `` spec `shout` reaches the effectful function `app::shout` `` | **R0007** (`spec` and `verify`) | **R0007** (refused before build) | **R0007** |
| Effectful, in the spec itself: `then unsafe { std::rt::write(1, "x") } == one();` | **R0007** `` … reaches the effectful function `std::rt::write` `` | **R0007** | **R0007** | **R0007** |
| `shout` with its spec removed | ok | — (no spec) | prints `x`, exit 1 | prints `x`, exit 1 |
| `#[constant_time] fn mix(take a: U64, take b: U64) -> U64 { unsafe { a ^ b } }` | ok | ok (`mix(5, 3) == 6`) | 42 (`main` maps `mix(40, 2)`) | 42 |
| `#[constant_time]` with `unsafe { if a == 0 { b } else { a } }` | **T0017** `` `if` is not allowed in a `#[constant_time]` function ``, at the `if` inside the block (5:14) | not reached | not reached | not reached |
| `fn square(take x: Int) -> Int { unsafe { x * x } }` passed to `std::rt::par_map` over `[1, 2, 3, 4, 5]`, 2 workers, summed | ok | ok (`square(6) == 36`; `main` is effectful and has no spec) | 55 | 55 |

"Not reached" means `tuo spec`, `tuo run` and `tuo run --release` print the
same diagnostic and stop with "the program has front-end errors", exit 1.

What the table shows:

1. **`unsafe { … }` is an ordinary block everywhere.** The parser builds
   `SyntaxKind::UnsafeExpr` (`crates/tuo-parser/src/handwritten.rs` line 1439,
   `grammar.rs` line 374), the AST and HIR keep it (`UnsafeExpr`,
   `ExprKind::Unsafe`; `tuo debug hir` prints an `unsafe` node), the resolver
   walks it (`resolver.rs` line 1263), and the type checker types its body as
   a block with no rule of its own (`check.rs` line 2842). The three engines
   agree on every program that reaches them.
2. **MIR lowering erases it.** `crates/tuo-mir/src/lower.rs` lines 1349 and
   3776 lower `ExprKind::Unsafe(block)` exactly like `ExprKind::Block(block)`.
   For the value probe, `tuo debug mir probe.tuo add` (with or without `--opt`)
   prints `_2 = add(copy _0, copy _1)` and `return copy _2`, and the word
   `unsafe` does not appear. Nothing after the type checker can tell an
   `unsafe` block was there.
3. **Ownership is unaffected, as §14 freezes.** `crates/tuo-ownership/src/check.rs`
   line 1019 walks the body like any block ("§14: ownership rules apply
   identically"), and the probes get the same `O0001` and `O0005`, with the
   same messages, inside and outside.
4. **`unsafe` hides nothing from `R0007`.** The effectful set is computed over
   the call graph, and the block is transparent to it, whether the block is in
   the spec or in a callee. A pure `unsafe` block runs in the spec sandbox.
   `R0007` is a front-end error, so `tuo run` refuses a program whose spec
   reaches an effect even though `run` executes no spec.
5. **`#[constant_time]` rules apply inside the block** (`T0017` points at the
   `if` inside it).
6. **`unsafe fn` is not in the grammar.** Constitution §26 names it, but
   `function_item` in `grammar.ebnf` (line 356) begins with `"fn"`, and the
   only `unsafe` production is `unsafe_block = "unsafe", block` (line 541, an
   expression alternative at line 531). The parser skips the keyword as a
   malformed item, **P0002**, and parses the rest as a plain `fn`. So a call to
   it outside `unsafe` gets no second diagnostic. This is a gap between two
   frozen documents, not a compiler bug: the grammar is the syntax authority
   and has never had the form. This ADR deals with it under "Decision".
7. **`tuo fmt` treats `unsafe` like any block.** It expands the one-line
   `unsafe { a + b }` to three lines (`fmt --check` exits 1 on the one-line
   form; the result is idempotent), and inside a spec it keeps
   `then unsafe { … } == 4;` valid. The statement probe is already canonical.
8. **The brief never mentions `unsafe`.** `tuo cheatsheet` has no occurrence
   of the word.
9. **No program uses it.** No `.tuo` file under `examples/`,
   `crates/tuo-stdlib/src/std/` or `corpus/` contains the keyword. Under
   `training/`, two comments in model-generated programs
   (`training/live/gemma4-latest-primed/boxed/reverse.tuo` and
   `…/crypto-encoding/payload_of.tuo`) use the English word. The only programs
   with `unsafe` blocks are the parser and formatter fixtures
   (`tests/parser/fixtures/valid/114-unsafe-block.tuo`,
   `115-unsafe-in-expr.tuo`, `showcase.tuo`, `control_flow.tuo`).

No probe found a crash, a hang, an engine disagreement, or a wrong or
misplaced diagnostic, so no follow-up issue was filed. Every outcome above is
pinned by `crates/tuo-cli/tests/unsafe_boundary.rs`.

## The effect boundary today

Everything a tuonelang program does outside its own memory goes through one of
two lists. Both were generated from the source, not written from memory.

### The compiler-known `std::rt` primitives

The `Rt*` variants of `Builtin` in `crates/tuo-resolve/src/builtin.rs`, with
their paths (`Builtin::path`), effectfulness (`Builtin::is_effect`, which
lists all 33) and the ADR named in each variant's doc comment. None is gated by
`unsafe`. Each lowers to a `Statement::Effect` in MIR and to a call to the C
symbol `tuo_rt_<name>` natively, except `write_string`, which loads the
`String` header and calls `tuo_rt_write`.

| Variant | Path | Effectful | ADR |
|---|---|---|---|
| `RtWrite` | `std::rt::write` | yes | ADR-0006 |
| `RtReadByte` | `std::rt::read_byte` | yes | ADR-0006 |
| `RtExit` | `std::rt::exit` | yes | ADR-0006 |
| `RtWriteString` | `std::rt::write_string` | yes | ADR-0009 |
| `RtParMap` | `std::rt::par_map` | yes | ADR-0007 |
| `RtNowNanos` | `std::rt::now_nanos` | yes | ADR-0013 |
| `RtRandomByte` | `std::rt::random_byte` | yes | ADR-0019 Stage B |
| `RtArgCount` | `std::rt::arg_count` | yes | ADR-0013 |
| `RtArgByte` | `std::rt::arg_byte` | yes | ADR-0013 |
| `RtOpen` | `std::rt::open` | yes | ADR-0013 |
| `RtClose` | `std::rt::close` | yes | ADR-0013 |
| `RtRemoveFile` | `std::rt::remove_file` | yes | ADR-0013 |
| `RtListen` | `std::rt::listen` | yes | ADR-0014 |
| `RtBoundPort` | `std::rt::bound_port` | yes | ADR-0014 |
| `RtAccept` | `std::rt::accept` | yes | ADR-0014 |
| `RtConnect` | `std::rt::connect` | yes | ADR-0014 |
| `RtAcceptTimeout` | `std::rt::accept_timeout` | yes | ADR-0017 |
| `RtConnectTimeout` | `std::rt::connect_timeout` | yes | ADR-0017 |
| `RtReadByteTimeout` | `std::rt::read_byte_timeout` | yes | ADR-0017 |
| `RtListen6` | `std::rt::listen6` | yes | ADR-0017 |
| `RtPeerFamily` | `std::rt::peer_family` | yes | ADR-0017 |
| `RtUdpBind` | `std::rt::udp_bind` | yes | ADR-0017 |
| `RtUdpSend` | `std::rt::udp_send` | yes | ADR-0017 |
| `RtUdpRecv` | `std::rt::udp_recv` | yes | ADR-0017 |
| `RtUdpByteAt` | `std::rt::udp_byte_at` | yes | ADR-0017 |
| `RtUdpPeerPort` | `std::rt::udp_peer_port` | yes | ADR-0017 |
| `RtChanNew` | `std::rt::chan_new` | yes | ADR-0015 |
| `RtChanSend` | `std::rt::chan_send` | yes | ADR-0015 |
| `RtChanRecv` | `std::rt::chan_recv` | yes | ADR-0015 |
| `RtChanClose` | `std::rt::chan_close` | yes | ADR-0015 |
| `RtMutexNew` | `std::rt::mutex_new` | yes | ADR-0015 |
| `RtMutexLock` | `std::rt::mutex_lock` | yes | ADR-0015 |
| `RtMutexUnlock` | `std::rt::mutex_unlock` | yes | ADR-0015 |

Programs normally reach these through the library's `EFFECT:` tier
(`std::io`, `std::fs`, `std::net`, `std::process`, `std::time`, `std::sync`),
which is plain tuonelang over the builtins. The pure builtins (`std::str`,
`std::string`, `std::array`, `std::map`, `std::boxed`, `std::int`,
`std::float`) are not effects. The heap ones among them also call C shims
natively (`tuo_rt_alloc`, `tuo_rt_map_*`), but the interpreter models them
exactly, so they stay inside the three-way differential.

### The C shims

`crates/tuo-cli/build.rs` compiles four C sources from `tuo-runtime` and links
them into every executable. The exported `tuo_rt_*` symbols, read from the
compiled objects with `nm -gU` (file-local `static` helpers in brackets):

| Source | Generated by | Exported symbols |
|---|---|---|
| `crates/tuo-runtime/src/lib.rs` | `trap_runtime_c_source()` | `tuo_rt_trap`, `tuo_rt_thread_guard`, `tuo_rt_thread_unguard` (static: `tuo_rt_arm`, `tuo_rt_on_fault`, `tuo_rt_record_stack`) |
| `crates/tuo-runtime/src/effect.rs` | `effect::effect_runtime_c_source()` | `tuo_rt_write`, `tuo_rt_read_byte`, `tuo_rt_exit`, `tuo_rt_par_map`, `tuo_rt_now_nanos`, `tuo_rt_random_byte`, `tuo_rt_arg_count`, `tuo_rt_arg_byte`, `tuo_rt_open`, `tuo_rt_close`, `tuo_rt_remove_file`, `tuo_rt_listen`, `tuo_rt_bound_port`, `tuo_rt_accept`, `tuo_rt_connect`, `tuo_rt_accept_timeout`, `tuo_rt_connect_timeout`, `tuo_rt_read_byte_timeout`, `tuo_rt_listen6`, `tuo_rt_peer_family`, `tuo_rt_udp_bind`, `tuo_rt_udp_send`, `tuo_rt_udp_recv`, `tuo_rt_udp_byte_at`, `tuo_rt_udp_peer_port`, `tuo_rt_chan_new`, `tuo_rt_chan_send`, `tuo_rt_chan_recv`, `tuo_rt_chan_close`, `tuo_rt_mutex_new`, `tuo_rt_mutex_lock`, `tuo_rt_mutex_unlock` (static: `tuo_rt_par_run`, `tuo_rt_par_worker`, `tuo_rt_capture_args`, `tuo_rt_path_copy`, `tuo_rt_addr_parse`, `tuo_rt_poll_until`, `tuo_rt_udp_slot_for`, `tuo_rt_chan_get`, `tuo_rt_mutex_get`) |
| `crates/tuo-runtime/src/alloc.rs` | `alloc::alloc_runtime_c_source()` | `tuo_rt_alloc`, `tuo_rt_dealloc` |
| `crates/tuo-runtime/src/map.rs` | `map::map_runtime_c_source()` | `tuo_rt_map_int_insert`, `tuo_rt_map_int_get`, `tuo_rt_map_int_remove`, `tuo_rt_map_int_keys`, `tuo_rt_map_str_insert`, `tuo_rt_map_str_get`, `tuo_rt_map_str_remove`, `tuo_rt_map_str_keys`, `tuo_rt_map_drop` |

Both backends declare these (`crates/tuo-codegen-cranelift/src/lower.rs`,
`crates/tuo-codegen-llvm/src/lower.rs`). Their layouts and calling
conventions are `specification/abi.md`, at `ABI_VERSION = 16`
(`crates/tuo-runtime/src/abi.rs`).

This is the boundary §26 was written for: raw pointers and host calls exist,
but only in C the compiler team writes, reached through a fixed list of
typed, checked builtins. The safe library on top is tuonelang. In effect the
whole of today's `unsafe` surface is those four C files.

## The options

Each option is judged on the same five questions:

- **`R0007` and the spec sandbox:** does a spec that reaches an `unsafe`
  operation get refused?
- **The interpreter:** it cannot call foreign code, so what do `tuo spec` and
  `tuo verify` do with such a program?
- **The three-way differential** (interpreter == Cranelift == LLVM, as
  `codegen_three_way.rs` pins it): does the program stay inside it, and if it
  leaves, is that visible at `check` time rather than at `build` time? Today
  an effectful program already leaves the interpreter leg (the sandbox rule),
  and it is pinned two ways natively (`effects_native.rs`), so "leaving" is
  not new. What matters is whether it is visible and checked.
- **The frozen constraints:** Constitution §26, `ownership.md` §14, ADR-0006's
  part 2, ADR-0007's no-data-race property, and `unsafe_code = forbid`.
- **Who can reach it.**

### (A) Nothing user-reachable for now

The keyword stays and keeps its meaning: an `unsafe` block is an ordinary
block, and an `unsafe fn` stays outside the grammar. No operation requires
`unsafe`. Every effect stays behind the `std::rt` builtins and the C shims,
and a new capability is a new builtin with a new shim, as every effect ADR
since ADR-0006 has done.

- **`R0007`:** unchanged. There is no `unsafe` operation to classify. The
  block is transparent to the effect computation (measured above).
- **Interpreter, `tuo spec`, `tuo verify`:** unchanged. A pure `unsafe` block
  runs in the sandbox; an effect inside one is `R0007`, refused statically.
- **Three-way differential:** every program that passes `check` without an
  effect stays inside it, `unsafe` blocks included (measured on four
  programs). Effectful programs leave the interpreter leg exactly as they do
  today, and that is visible at `check` time through the effect computation
  (`TypeckResult::is_effectful`), the same mechanism `R0007` uses.
- **Frozen constraints:** consistent with §26's frozen part (existence,
  delimitation, no orthogonal check disabled) because the intrinsic set is
  the Experimental part and may be empty. It leaves §26's design sentence
  ("raw pointer dereference, FFI calls, and a few stdlib intrinsics") and its
  `unsafe fn` unrealised. §14 holds trivially. It keeps ADR-0006's actual
  outcome: no `unsafe`-gated primitive, per-effect builtins instead. ADR-0007
  is untouched. `unsafe_code = forbid` is untouched; the raw code stays in C.
- **Who can reach it:** nobody. The trusted surface is the four C files and
  the builtin list, both owned by the compiler.

### (B) A fixed set of memory intrinsics over a raw pointer type, standard library only

A raw pointer type (spelled `RawPtr[T]` here; the name is open) and a small
fixed set of compiler-known intrinsics in a new builtin module, for example
`std::mem::{alloc, free, load, store, offset, copy}`, with `T` restricted to
`Copy` scalars. They can be called only inside `unsafe`, and they resolve only
from the standard library's own modules (the catalog under
`crates/tuo-stdlib/src/std/`). The purpose is to move low-level library code
out of C and into tuonelang: `std::map`'s table, for example, is
`tuo_rt_map_*` in C today.

Two restrictions keep §14 and ADR-0007 intact:

1. **No address-of.** A raw pointer comes only from `std::mem::alloc` (or
   `offset` of one). There is no way to take the address of a tuonelang
   place, so no intrinsic can write to, or read past, a place the ownership
   checker tracks. Raw memory is a separate heap the checker never sees.
2. **No pointer-to-`Int` conversion.** A `RawPtr[T]` is `Copy`, but it is not
   an `Int`, so it cannot be a `par_map` task or result, or a channel payload.
   Nothing in today's thread-crossing signatures admits it.

- **`R0007`:** the intrinsics are **not effects**. They are deterministic
  computation on memory the program allocated, as `std::array` is (ADR-0009's
  reasoning: allocation is not I/O). A spec may reach a library function that
  uses them.
- **Interpreter, `tuo spec`, `tuo verify`:** the interpreter **executes** the
  intrinsics over a modelled raw heap: each allocation has an identity, a
  size and a live flag, and each pointer carries its allocation and offset.
  An out-of-bounds, misaligned, freed or double-freed access is a new
  `TrapKind`, a deterministic trap. So the spec sandbox is a checking
  executor for the library's unsafe code, which the native build is not. The
  sandbox's memory budget (`mir.md` §8.1) counts raw allocations too.
- **Three-way differential:** a program stays inside it **as long as its
  unsafe operations are in bounds**. For such a program the three engines
  agree. A program with an out-of-bounds access traps in the interpreter and
  is undefined natively. That is the meaning of `unsafe`. Because only the
  standard library can reach the intrinsics, such a divergence is a library
  bug. It is caught by the library's own specs and by differential fixtures,
  not by user programs. Nothing needs reporting at `check` time for a user
  program: it reaches the intrinsics only through the safe library API.
- **Frozen constraints:** realises §26's "a few stdlib intrinsics" and its
  rule that "the safe standard library is responsible for exposing sound
  abstractions over its internal `unsafe` use". §14 holds by restriction 1.
  It does not revive ADR-0006's part 2, since it adds no effect. ADR-0007
  holds by restriction 2. `unsafe_code = forbid` is unaffected: the backends
  emit plain loads and stores, and the interpreter models the raw heap in
  safe Rust. `#[constant_time]` refuses the intrinsics (`T0020`) unless they
  are added to the allowlist on purpose.
- **Who can reach it:** the standard library's maintainers.

### (C) The same set as (B), available to any package

(B)'s intrinsics, without the restriction to the standard library.

- **`R0007`:** as (B). The intrinsics are not effects, and specs may reach
  them.
- **Interpreter, `tuo spec`, `tuo verify`:** as (B), the checked raw heap. A
  user's spec over their own unsafe code traps where native code would be
  undefined. That is useful, but it is only as good as the specs.
- **Three-way differential:** as (B), the guarantee holds only for programs
  whose unsafe operations are in bounds. The difference is that the program
  that breaks it is now a user's program, not the library. So it must be
  visible at `check` time: `tuo check` reports each function that contains an
  unsafe operation (in the protocol, a per-function flag next to
  `is_effectful`), and a package must opt in, for example with an `unsafe =
  true` line in `tdg.toml` that `tuo-package` shows for each dependency.
  Without both, "this program compiled" no longer implies "the three engines
  agree on it", and nothing would say so.
- **Frozen constraints:** consistent with §26's wording, but against its
  expectation that "application code is expected to need `unsafe` rarely or
  never": (C) makes it available to every package, and models that write
  tuonelang from Rust habits would reach for it. §14 and ADR-0007 hold by the
  same two restrictions as (B). `unsafe_code = forbid` is unaffected.
- **Who can reach it:** every package. The audit surface becomes every
  dependency that opts in.

### (D) User-declared foreign functions with a stated calling convention

A declaration form such as `unsafe extern "C" fn sqlite3_open(in path: Str,
…) -> Int;`, callable only inside `unsafe`, linked against a library the
package names. Parameter types are restricted to an FFI-safe set (integers,
floats, `Bool`, a lent `Str` as `{ptr, len}`, and the raw pointer of (B) if
that exists).

- **`R0007`:** **every foreign function is effectful.** The compiler cannot
  know what the foreign code does, so `is_effect` grows to include foreign
  declarations, and the effect computation propagates them as it does
  `std::rt`. A spec that reaches one is `R0007`, refused statically.
- **Interpreter, `tuo spec`, `tuo verify`:** the interpreter cannot call
  foreign code, and by the sandbox rule it never will. `tuo spec` and
  `tuo verify` never get as far as running such a program, because `R0007`
  refuses it at `check` time. There is no runtime "cannot call this" path.
- **Three-way differential:** a program that reaches a foreign function
  leaves the interpreter leg, exactly as an effectful program does today, and
  the effect computation says so at `check` time. It keeps only the two-way
  native comparison, and that comparison covers the tuonelang side, not what
  the foreign code does. Two things must be checked at `check` time rather
  than found at `build` time: the parameter types are FFI-safe (a new
  diagnostic), and the library is declared in the package manifest. Whether
  the symbol exists can only be known at link time; a missing symbol is a
  `build` error, and that cannot be moved earlier.
- **Frozen constraints:** realises §26's "FFI calls". §14 holds for
  tuonelang's own places, because a `Str` is only lent for the call, but
  nothing stops the foreign code from keeping the pointer, so the guarantee
  ends at the call. It is ADR-0006's part 2 in a larger form: not one
  `unsafe`-gated primitive but any number, written by any package. ADR-0006
  chose the opposite design. ADR-0007's property is **not checkable**: foreign
  code can start threads and share memory. That makes "no data race" a claim
  about each binding, not a property the checker proves. `unsafe_code =
  forbid` is unaffected in the compiler; the linker resolves the symbols.
- **Who can reach it:** every package, with a C library behind each binding.

## Decision (proposed)

**Adopt (A) now: `unsafe` stays reserved and unlocks nothing, and every
effect stays a compiler-known `std::rt` builtin over a C shim. Name (B) as the
one admissible next step, taken only when a standard-library module needs it
and the benchmark plan below shows the gain. Defer (C) and (D) to a later
edition, each with its own ADR.**

Reasons:

1. **The current boundary works and is checked.** All 33 `std::rt` builtins
   are typed, effectful and covered by `R0007`. The library builds every I/O
   module on them, and even TLS was written in tuonelang with no external
   dependency (ADR-0036). No module under `crates/tuo-stdlib/src/std/` needs an
   operation it cannot express.
2. **It keeps every program the compiler accepts inside a guarantee it can
   state.** Pure programs agree three ways; effectful ones are known to be
   effectful at `check` time. (B), (C) and (D) each add a program class where
   "it compiled" no longer means that: (B) for the library only, (C) for every
   package, (D) for every program with a binding.
3. **The audit surface stays where `unsafe_code = forbid` already put it**:
   four C files, written and reviewed with the compiler, behind a list of 33
   typed entry points.
4. **(D) is the design ADR-0006 proposed and did not build,** and it makes
   ADR-0007's no-data-race property unprovable. It needs a positive reason,
   such as a library the project decides to bind rather than write, and none
   exists today.
5. **(C) works against §26's own expectation** that application code rarely
   or never needs `unsafe`, and against the model-facing goal: a model that
   reaches for `unsafe` out of Rust habit would find it working.

What it costs:

- **Q-0009's "stdlib low-level layer" stays in C.** `std::map`'s table is
  `tuo_rt_map_*`, and a new container or allocator strategy needs a shim, both
  backends and an ABI bump, not just a tuonelang module. That is the cost
  every container ADR since ADR-0009 has paid.
- **No user can bind a C library.** A program that needs SQLite or a GPU API
  cannot be written in tuonelang until (D) is decided.
- **§26 stays partly a promise.** Its design text names raw pointers and FFI.
  This ADR keeps the text, and the open-questions entry says why nothing
  backs it yet.
- **A meaningless `unsafe` block compiles silently.** A program can wrap any
  code in `unsafe { … }` and get no signal that it did nothing (measured).
  See decision 4 below.

**`unsafe fn`.** §26 names it, the grammar never had it, and today it is
`P0002`. Under (A) there is nothing an `unsafe fn` could do, because no
operation needs `unsafe`. This ADR recommends **keeping it out of the grammar**
and amending §26 (in the follow-up PR that accepts this ADR) to say that `unsafe
fn` is reserved and enters `grammar.ebnf` together with the first
`unsafe`-only operation. The alternative, adding `unsafe fn` to the grammar
now as an inert marker, adds a form whose only effect is to be accepted. Until
it is added, `P0002` stays the diagnostic, with its help text changed (same
code) to say that `unsafe fn` is reserved by §26 and not part of v0, and that
removing `unsafe` gives the same program.

## Staged implementation

Each stage is one PR. Nothing here is done in this ADR's PR.

### Stage A1 — record the decision (documents only)

- **Constitution §26:** the Status line records that the v0 intrinsic set is
  **empty** (this ADR), and the Design text says `unsafe fn` is reserved until
  the first `unsafe`-only operation exists. This is an amendment to a
  Constitution section, so it needs the owner's approval with this ADR.
- **`grammar.ebnf`:** unchanged. A comment at `function_item` notes that
  `unsafe fn` is reserved (§26, ADR-0049).
- **`ownership.md` §14:** its "surface deferred, Q-0009" becomes "the v0 set
  is empty (ADR-0049)".
- **`static-semantics.md` line 805 and `syntax.md` line 301:** the row stays,
  marked "no `unsafe`-only operation exists in v0 (ADR-0049)".
- **`open-questions.md`:** Q-0009 becomes `resolved (→ ADR-0049)` and is
  removed, as the register's process says.
- **Cheat sheet:** one line in "DOES NOT EXIST": "`unsafe` unlocks nothing
  in v0, and `unsafe fn` is refused: every effect is a `std::rt` builtin
  reached through the library". Regenerate `tuonelang-cheat-sheet.txt`; it is
  pinned by `cheatsheet_command.rs`.
- **Tests:** `unsafe_boundary.rs` is unchanged; it already pins the A
  behaviour.
- **MIR, backends, runtime, ABI:** none. **ABI:** no bump.

### Stage A2 — the `unsafe fn` help text

- **Parser:** when the skipped token is `unsafe` and the next is `fn`, the
  `P0002` help says that `unsafe fn` is reserved (§26) and not part of v0, and
  offers the machine-applicable edit that deletes `unsafe`. The code stays
  `P0002`. No new code.
- **Tests:** `unsafe_boundary.rs`'s `unsafe fn` test gains the help line, and
  a parser fixture under `tests/parser/fixtures/` is added with its snapshot.
- **Everything else:** none. **ABI:** no bump.

### Stage B — only if (B) is later approved

Listed so the cost of (B) is visible now. It needs its own ADR amendment,
with the benchmark plan's result.

- **Grammar:** a `RawPtr[T]` type name (an ordinary generic type path, no new
  syntax) and `unsafe fn` (`function_item = ["unsafe"], "fn", …`).
- **Resolver:** the `std::mem` builtin module, visible only from catalog
  modules. A reference from anywhere else is a visibility error (`R0005`).
- **Type checker:** the "`unsafe`-only operations confined to `unsafe`
  blocks" rule, implemented: a call to a `std::mem` intrinsic or an
  `unsafe fn` outside an `unsafe` block or `unsafe fn` body is a new `T` code.
  A new warning for an `unsafe` block that contains no `unsafe`-only
  operation becomes meaningful at this point. `T0020` keeps refusing the
  intrinsics in `#[constant_time]`.
- **Ownership checker:** none. `RawPtr[T]` is `Copy`, and there is no
  address-of. The §14 comment at `check.rs` line 1019 stays true.
- **MIR:** a `RawOp` rvalue (`alloc`, `free`, `load`, `store`, `offset`,
  `copy`), verified like `HeapOp`. `Unsafe` blocks are still erased: the
  rule is enforced before MIR.
- **Interpreter:** the checked raw heap, and a new `TrapKind` for an invalid
  raw access, counted against the sandbox memory budget.
- **Cranelift and LLVM:** `RawPtr[T]` is a pointer-width scalar.
  `alloc`/`free` call `tuo_rt_alloc`/`tuo_rt_dealloc`; `load`, `store` and
  `offset` are plain machine operations with no bounds check; `copy` is a
  `memmove`.
- **Runtime:** no new symbol (the allocator shims exist).
- **ABI:** **bump**, because `abi.md` gains a new scalar type's layout and the
  backends rely on it.
- **Diagnostics:** the new `T` code above, the warning, and the new trap
  kind's message.
- **Cheat sheet:** the "DOES NOT EXIST" line from A1 is narrowed. `std::mem`
  is not listed, because users cannot call it.
- **First user:** one standard-library module rewritten over `std::mem`, with
  the C shim it replaces kept until the benchmark gate passes.

(C) and (D) are not staged here. Each needs its own ADR.

## Benchmark plan

Behaviour changes only at Stage B (or at (C) or (D), if later chosen). Stages
A1 and A2 change no generated code, and their only check is that the full lab
is unchanged. Nothing below is run in this PR.

1. **Workload `map-lookup`**, which exists today with C and Go peers
   (`benchmarks/runtime/programs/{tuo,c}/map-lookup.*`). Today the map is the C
   shim `tuo_rt_map_*`. After Stage B, a second variant
   `map-lookup-mem.tuo` runs the same insert-1000/lookup-1000 workload on a
   tuonelang map over `std::mem`. The C peer `map-lookup.c` is the reference
   for both. All three exit with the same checksum.
2. **Workload `raw-copy`** (new, Stage B): copy and sum a 1 MiB buffer, in
   three versions: `std::array::get`/`set` today (bounds-checked),
   `std::mem::load`/`store` after Stage B, and a C peer using a plain loop.
   It isolates the per-access cost the intrinsics remove.
3. **Comparison:** `tuo build --release`, fastest of 9 runs after a warm-up,
   on the lab machine, through `crates/tuo-bench/src/lab/runtime.rs` and
   `compare.rs`.
4. **The gate for Stage B's first library module:** the tuonelang version
   must be within 1.2× of the shim version on `map-lookup`. If it is slower
   than that, the module stays a shim, and (B) is not worth its audit cost
   for that module.
5. **If (D) is ever proposed:** an `effect-crossing` workload, one million
   1-byte `write`s to `/dev/null` through `std::rt::write` (the shim) and
   through a declared foreign `write`, with a C peer calling `write(2)`
   directly. That is the measurement ADR-0006 asked for (line 78) and
   deferred (line 185).
6. **No regression:** the full lab and the Benchmarks Game speed table,
   before and after each stage.

## Decisions asked of the owner

1. **Approve (A)** as the answer to Q-0009 for v0: `unsafe` unlocks nothing,
   and every effect stays a `std::rt` builtin over a C shim.
2. **Approve the Constitution §26 amendment** in Stage A1: the v0 intrinsic
   set is empty, and `unsafe fn` is reserved until the first `unsafe`-only
   operation. Or choose instead to add `unsafe fn` to `grammar.ebnf` now as an
   inert marker.
3. **Approve (B) as the only admissible next step**, under the two
   restrictions (no address-of, no pointer-to-`Int`) and the benchmark gate.
   Or rule it out for v0 as well.
4. **The meaningless `unsafe` block.** This ADR recommends no warning under
   (A), since a warning there would be a new diagnostic for code that is
   correct, and adding it with (B) where it means something. Or ask for a
   warning now.
5. **Defer (C) and (D)** to a later edition, each needing its own ADR and a
   named use case. Or ask for one of them to be designed now.
6. **Stage A2:** approve the help-text change to `P0002` for `unsafe fn`.

## Consequences

- Q-0009 gets an answer that changes no accepted program and no generated
  code. Every behaviour in "What the compiler does today" stays as it is, and
  `unsafe_boundary.rs` keeps pinning it.
- The low-level library stays in C. Each new container or effect still costs
  a builtin, a shim, two backends and an ABI bump.
- `unsafe` stays visible in source and does nothing. The brief says so after
  Stage A1, so models stop guessing.
- If (B) is later approved, the spec sandbox becomes the place where the
  library's unsafe code is checked, which no native build can do.

## What this ADR does not propose

- Any change in this PR to the grammar, the parser, the checkers, MIR, the
  interpreter, either backend, the runtime, `tuo fmt` or the cheat sheet.
- Any edit to `CONSTITUTION.md`, `grammar.ebnf`, `ownership.md`,
  `static-semantics.md`, `syntax.md` or `abi.md`. Stage A1 makes them after
  approval.
- A raw pointer type, an intrinsic, an `extern` declaration, or a new
  diagnostic code.
- Any unsafe Rust. `unsafe_code = forbid` stays as it is under every option.
