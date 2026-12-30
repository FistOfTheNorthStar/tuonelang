# tuonelang examples

Real, multi-function tuonelang programs, dogfooded against v0 (Prompt 39). These
are not toys chosen to flatter the language: each is genuine application logic
written in whatever v0 can actually express, validated by the **real compiler**,
and re-checked on every `cargo test` by
[`crates/tuo-cli/tests/dogfood_examples.rs`](../crates/tuo-cli/tests/dogfood_examples.rs)
so they cannot rot. The findings from building them — and the ADRs those
findings produced — are written up in [`../DOGFOODING.md`](../DOGFOODING.md).

tuonelang v0 runs the **scalar, control-flow core** (`Int`, `if`/`else`, calls,
recursion) plus the ADR-0004 aggregates (structs, enums, fixed `[T; N]` arrays,
bounded `for`), the borrowed `Str` core and effect boundary (ADR-0006), the
allocator core — owned `String` and growable `Array[T]` (ADR-0009/0012) — the
hash map (ADR-0011), first-class non-capturing function values (ADR-0008
Tier 1), structured fork-join concurrency (ADR-0007), and the OS/socket effect
boundary (ADR-0013/0014/0015/0017). The `CONTRACT:` tier these examples once
needed is now **empty**: every example below runs for real. What v0 still
cannot express is documented *in place* by the example that hit it — see
`router/`, whose split table is the shape ADR-0012 forced. Dogfooding also
*fixes* the compiler when it finds a gap: `log-analytics/` was refused
natively because neither backend lowered `Rvalue::Len` (what `for x in xs`
over a **growable** `Array[T]` compiles to), so both backends gained that
lowering, pinned three-way by `tests/codegen/fixtures/arr_for_len.tuo`.
Dogfooding also *confirms* the language when it finds no gap: `gguf-reader/`
was written to test whether ADR-0019's bitwise surface generalizes past the
big-endian network protocol it was opened for, and it does — a little-endian
64-bit container format parses in the shipped operators with **no ADR and no
compiler change**. Its one real boundary (GGUF's `u64` offsets vs the signed
`Int`) is pinned as a *documented refusal* rather than widened speculatively.
Nothing here pretends to do what the language cannot.

| Example | Kind | v0 status | `main` exit |
|---------|------|-----------|:-----------:|
| [`cli-stats/`](cli-stats/) | command-line application | runs natively, prints its report via `std::io::println` | 18 |
| [`data-pipeline/`](data-pipeline/) | JSON/record processing | runs natively | 144 |
| [`workspace/`](workspace/) | medium multi-package project (`app → geometry → numeric`) | builds natively | 26 |
| [`http-service/`](http-service/) | HTTP service *(serves a real request over a live loopback socket)* | runs natively | 200 |
| [`concurrent-worker/`](concurrent-worker/) | concurrent worker *(runs its pool live via `par_map` + a channel-drained queue)* | runs natively | 15 |
| [`router/`](router/) | declarative request router *(dispatch table, indirect calls; **serves real HTTP** with bodies, serially or from a **concurrent worker pool**)* | runs natively | 74 |
| [`log-analytics/`](log-analytics/) | log aggregation *(one-pass keyed rollup over `Map[Int, Int]`)* | runs natively | 42 |
| [`file-report/`](file-report/) | report generator *(renders, writes, reads back, verifies, cleans up)* | runs natively | 7 |
| [`postgres-auth/`](postgres-auth/) | PostgreSQL v3 auth handshake *(wire framing + SCRAM-SHA-256 vs RFC 7677, and the legacy MD5 challenge)* | runs natively | 48 |
| [`postgres-client/`](postgres-client/) | PostgreSQL client *(connects to a **real server**, SCRAM-SHA-256 over TCP, runs a query)* | runs natively | 42 |
| [`gguf-reader/`](gguf-reader/) | GGUF container parsing *(little-endian 64-bit file format: header, metadata, tensor descriptors)* | runs natively | 2 |
| [`moon-render/`](moon-render/) | ray-traced film of the Moon *(ten threads sharing NASA's maps through `par_map_with`)* | runs natively; needs a 775 MB download to draw | 0 (2 without the maps) |
| [`after-humans/`](after-humans/) | animated film with sound *(an antialiasing rasteriser; ten threads sharing one scene through `par_map_with`)* | runs natively, writes raw frames to stdout | 0 |
| [`bloedpolder/`](bloedpolder/) | first-person game *(rules, renderer, sound and WebSocket link in tuonelang; a browser page is the screen; ten threads draw through `par_map_with`)* | runs natively at 60 frames a second | 0 for `trial` |

## Running them

```bash
# A program: check, run its specs, execute it. (cli-stats consumes the stdlib
# std::io module as input — src/std_io.tuo, a pinned verbatim copy — so the
# file-based commands take both sources.)
tuo check examples/cli-stats/src/main.tuo examples/cli-stats/src/std_io.tuo
tuo test  --manifest examples/cli-stats
tuo run   examples/cli-stats/src/main.tuo examples/cli-stats/src/std_io.tuo ; echo $?
# count 7 / mean 12 / sd 6 / report 18, then exit 18

# The router: 14 specs over the dispatch table, then a real indirect-call run
# that also serves its six sample requests over a live loopback socket.
tuo test --manifest examples/router                    # 14 passed, 0 failed
tuo run  examples/router/src/main.tuo ; echo $?        # 74

# …or serve real traffic. `curl http://127.0.0.1:8080/` returns a real 200
# with a body; `/health` returns a 204 with none.
tuo build -o /tmp/router examples/router/src/main.tuo
/tmp/router 8080 4     # serially, 4 connections
/tmp/router 8080 0     # …or from a concurrent worker pool (4 threads)

# log-analytics: the map rollup is pinned against an independent re-scan, and
# the program is asserted to give the same answer on BOTH backends.
tuo test --manifest examples/log-analytics             # 16 passed, 0 failed
tuo run  examples/log-analytics/src/main.tuo ; echo $?           # 42
tuo run  --release examples/log-analytics/src/main.tuo ; echo $? # 42

# file-report: really writes, reads back, verifies, and removes a file, so run
# it from a scratch directory. Its exit byte is the number of report lines it
# verified through the disk, and it leaves nothing behind.
tuo test --manifest examples/file-report               # 6 passed, 0 failed
cd /tmp && tuo run ~/Projects/tuonelang/examples/file-report/src/main.tuo ; echo $?
# the 7-line report, then `verified 7`, then exit 7

# gguf-reader: a LITTLE-endian, 64-bit file format — the counter-case to every
# other wire example here, which are all big-endian. Bit manipulation is where
# two backends are most likely to disagree, so both are asserted.
tuo test --manifest examples/gguf-reader               # 31 passed, 0 failed
tuo run examples/gguf-reader/src/main.tuo examples/gguf-reader/src/std_str.tuo ; echo $?           # 2
tuo run --release examples/gguf-reader/src/main.tuo examples/gguf-reader/src/std_str.tuo ; echo $? # 2

# The multi-package workspace: check/test the graph, then run the binary.
tuo test  --manifest examples/workspace/app            # 14 specs across 3 packages
tuo run   --manifest examples/workspace/app ; echo $?  # 26
tuo build --manifest examples/workspace/app -o /tmp/app && /tmp/app ; echo $?   # 26
```

Each package resolves a `tdg.lock` on build. The lockfile records each
dependency relative to the root package, so it is portable between checkouts
(DOGFOODING.md finding D-6, fixed). The examples' lockfiles are still
gitignored and regenerated on demand, since nothing requires them pinned.
