# ADR-0052: Bulk reads — `std::rt::read_into`

- **Status:** accepted (2026-12-30 — landed with this ADR; the `file-read` lab
  workload is open)
- **Date:** 2026-12-30

## Context

ADR-0013 made `read_byte` the only way to read a descriptor, and said what
would change that: byte-at-a-time reads "are slow but keep the seam scalar and
auditable; a buffered read primitive is a later, additive optimization if the
file-io benchmark shows it matters", additive "when its need is demonstrated by
dogfooding".

`examples/moon-render`, which ray traces the Moon from 200 MB of NASA maps,
demonstrated it. `std::fs::read` called `read_byte` in a loop, so every byte of
a file was a system call. On an Apple Silicon Mac (10 cores, macOS 27.0,
`--release`):

| `std::fs::read` of | before | with `read_into` |
|---|---|---|
| a 10 MB file, three runs | 5.6 s, 6.4 s, 7.2 s | 2 ms, 3 ms, 4 ms |
| a 100 MB file, one run | not run | 24 ms |

Ten threads each reading a 33 MB file with the old `read` were stopped,
unfinished, at a two-minute limit; one thread alone took 11 seconds. The
renderer could not load its maps at all and compiled them into its executable
as string literals.

No library function can fix this: a buffer needs a primitive that fills it.

## Decision

One new effect builtin:

```
std::rt::read_into(take fd: Int, mut into: String, take max: Int) -> Int
```

It performs **one** host read of at most `max` bytes and appends what arrived
to `into`. The result is:

- the number of bytes appended, which may be fewer than `max`;
- `-1` at the end of input, or another negative value on a host error, exactly
  `read_byte`'s codes, with the contents of `into` unchanged;
- `0` only when `max < 1`, in which case nothing is read.

It never traps, and `R0007` keeps it out of specs like every other effect.

`std::fs::read` is now a loop over it. Its signature and results are unchanged.

### Why this shape

- **It appends to a `String` the caller owns**, rather than returning a new
  one, so the count, the end of input, and an error fit in one `Int`, as they
  do everywhere on this seam, and a loop reuses one buffer.
- **It is one read, not "read it all".** On a socket or a terminal a single
  read returns what is there; a primitive that insisted on `max` bytes would
  block waiting for bytes the peer has no reason to send.
- **It is not a hidden buffer behind `read_byte`.** That would have sped up
  existing programs unchanged, but a runtime buffer holds bytes the program has
  not seen, which `read_byte_timeout`, a second reader of the descriptor, or a
  child process would then miss.
- **One call asks for at most 1 MiB**, whatever `max` says. The buffer is grown
  before the host says how much there is, so an unbounded `max` would be an
  unbounded allocation.

### Lowering

`EffectOp::ReadInto` is the first effect with an `Arg::BorrowMut` argument. The
verifier checks the kind (`M0011`), and its dataflow and the optimizer passes
already treated such an argument as they do a call's. Both backends pass the
`String` header's address to `tuo_rt_read_into`, which grows the buffer through
the allocation seam by the backends' own rule. ABI version 17: no layout
changes, but the header is now a contract with the runtime as well as between
the backends.

`std::io::read_line` and `std::tls` still read a byte at a time. `read_line`
has to: it cannot give back what it reads past the newline.

## Benchmark plan

The lab's `file-io` workload reads back byte by byte on purpose; it measures
the cost of crossing the effect boundary, and stays as it is. Still to
come is a **`file-read`** workload beside it: write a file of several
megabytes, read it back with `std::fs::read`, and fold its bytes into the exit
status, against a C peer using `read(2)` with the same chunk size and a Go peer
using `os.ReadFile`. It is not written yet.

## Consequences

- Programs can load files of a useful size.
- One builtin joins `std::rt`, so later symbol IDs shift by one in the pinned
  goldens.
- It does not let threads share what was read. `par_map` still hands a worker
  one `Int`, so `examples/moon-render` keeps its maps in the executable;
  ADR-0034 D2 is the decision that would change that. *(It has: D2 landed the
  same day, and the renderer now loads its maps.)*
