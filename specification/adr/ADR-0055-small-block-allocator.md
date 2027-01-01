# ADR-0055: A small-block allocator behind the allocation seam

- **Status:** accepted (2027-01-01 — landed with this ADR)
- **Date:** 2027-01-01

## Context

Eight of the lab's workloads were ported to
[Blood](https://github.com/anomalyco/blood), which like tuonelang compiles to
native code and checks overflow and bounds. Most ran at the same speed.
`binary-trees` did not: tuonelang took 176 ms and Blood 99 ms, both allocating
about fifteen million nodes. tuonelang matched C (178 ms), because both spend
their time in the same place. A profile put about 80% of the run in the system's
`malloc` and `free`.

`tuo_rt_alloc` and `tuo_rt_dealloc` are the only way a tuonelang program gets or
releases heap memory, and `dealloc` is already told the block's size, so a
faster allocator needs no header, no address lookup, and no change to either
signature. No Blood code is used here.

## Decision

Requests of at most **256 bytes** come from a pool. Larger ones, and any
alignment stricter than `malloc` guarantees, go to `malloc` as before.

- **Size classes** are 16 bytes apart. Each thread has a free list per class:
  allocating pops a block, freeing pushes it, with no lock.
- **A thread's cache is bounded.** It holds at most two batches of a class (a
  batch is up to 128 blocks or 8 KiB). When a free fills the second, the older
  batch goes to a shared pool under a lock, and a thread that runs out takes a
  whole batch back.
- **A finishing thread returns its cache** through a new runtime symbol,
  `tuo_rt_alloc_thread_exit`, which `par_map`'s workers call last. It is an
  explicit call and not a thread-local destructor because the order in which
  the platforms run those, against freeing the thread-local storage itself, is
  not something to depend on.
- **Fresh memory** is carved from 64 KiB chunks taken from `malloc`.

The bound and the exit call are what make this safe to ship. `par_map` results
are allocated on workers and freed on the main thread, round after round. A
plain per-thread free list, which is what the first prototype had, lets the main
thread hoard every block while the workers keep asking for new ones.

### Consequences for the ABI (version 19)

- **The size and alignment passed to `tuo_rt_dealloc` are now load-bearing.**
  They were informational. They choose the free list, so a wrong one corrupts
  the heap instead of being ignored.
- **Small blocks are never returned to the host.** A process keeps its peak.
- **Platform leak checkers stop seeing small blocks**, which live inside chunks
  the pool still points to. `alloc_sizes.rs` counts allocations and frees
  instead.

### One definition instead of two

The release backend used to carry a hand-written LLVM copy of the allocator so
that `malloc` could be called directly. That was two functions with no state.
A copy of the pool would be a second definition of a thread-local, mutable
structure, to be kept in step by hand, so the copy is removed.

That leaves speed on the table. In a C version of `binary-trees`, inlining the
pool took the run from 87 ms to 64 ms. It can be revisited if a real program
needs it, ideally by generating the copy from the C rather than writing it.

## Measurements

Apple M4, macOS 27.0, `--release`, old and new binaries interleaved, medians:

| Program | before | after | ratio |
|---|---|---|---|
| `binary-trees` | 174.1 ms | 86.1 ms | 0.49 |
| `arena-vs-box`, box side | 126.5 ms | 62.7 ms | 0.50 |
| strings built on 8 `par_map` workers, freed on the main thread | 141.2 ms | 71.1 ms | 0.50 |
| 3,000,000 short strings in arrays | 66.4 ms | 38.9 ms | 0.59 |
| `channels` | 5.0 ms | 4.2 ms | 0.85 |
| `map-lookup`, 3,000 rounds | 40.4 ms | 41.8 ms | 1.04 |

The lab's other 21 non-network programs measured between 0.96 and 1.03.
Peak memory changed by at most 0.1 MiB in any of them. `map-lookup`'s
3 to 4% repeats, but it is code placement and not the allocator. Its 24,000
allocations are all too large for the pool, its machine code is unchanged, and
both builds run 951 million instructions. The larger allocator moved the map
functions that are linked after it. Relinked with those functions at each
build's address, both allocators take 137 million cycles at the old one and 142
to 143 million at the new one. Which part of the processor is responsible was
not found. A difference this small in the lab is not evidence of a real change.

`binary-trees`'s C peer still calls `malloc`, so tuonelang now beats it. That
compares allocators, not languages: the same pool under the C program takes it
to 87 ms.

### Linux

glibc's `malloc` has its own per-thread cache for small blocks, so the gain
could have been smaller there, and this ADR was first written with the pool to
be limited to macOS or withdrawn if `binary-trees` did not beat its C peer. In
the pull request's CI run,
it did:

| `binary-trees` on CI | tuonelang | C | ratio |
|---|---|---|---|
| four runs of `main` before this change | 234 to 345 ms | 199 to 288 ms | 1.17 to 1.20 |
| with this change, one run | 107.8 ms | 240.1 ms | 0.45 |

Runners differ in speed from run to run, so the ratio is the figure to read. The
table's other five programs stayed within their usual variation.

## Tests

- `tuo-runtime/tests/alloc_pool.rs` drives the C directly: random churn over
  blocks whose bytes are checked, on one thread and several, then 400
  `par_map`-shaped rounds that must stop taking memory from `malloc`. It runs
  plain, under AddressSanitizer with UndefinedBehaviorSanitizer, and under
  ThreadSanitizer. Removing the thread-exit call, the batch bound, or the lock,
  losing a full batch, or freeing to the wrong class each fail it.
- `tuo-cli/tests/alloc_sizes.rs` runs every codegen fixture the backends accept
  and the allocating workloads, on both backends, against an allocator that
  stops the program when a block is freed with a size or alignment it was not
  allocated with. Passing a length where a capacity belongs fails it, in the
  LLVM backend and in `read_into`.
