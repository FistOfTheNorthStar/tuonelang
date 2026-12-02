//! The runtime-benchmark suite: how a *compiled* tuonelang program performs —
//! and, just as importantly, an honest account of what the v0 language cannot
//! yet run at all.
//!
//! The prompt lists eight base runtime workloads: startup, integer computation,
//! allocation, collections, string processing, function calls, recursion, and
//! networking; ADR-0008 Tier 1 adds a ninth, **indirect-calls**, the
//! function-value sibling of function-calls, which dispatches through a fixed
//! table of function values selected by data (since issue #103; its first
//! single-target form was folded to a constant by optimizing compilers).
//! tuonelang v0 compiles and runs the
//! **scalar, control-flow core** — `Int` arithmetic, comparison, `if`/`else`,
//! function calls, and recursion — plus, since ADR-0004 Stage 2, the
//! **fixed-capacity array** `[T; N]` (inline, stack-allocated), which made the
//! collections workload measurable; since ADR-0006, the **borrowed `Str`**
//! (literals, equality, `std::str::{len, byte_at, slice}`), which makes the
//! string-processing workload measurable; since ADR-0009, the **allocator
//! core** — owned `String` and growable `Array[Int]` allocating and freeing real
//! heap memory natively — which makes the allocation workload measurable; and,
//! since ADR-0008 Tier 1, **first-class (non-capturing) function values** — a
//! bare `fn` name as a `Copy` code pointer, called indirectly with the identical
//! direct-call ABI — which makes the indirect-calls workload measurable; and,
//! since ADR-0014, the **socket effects** (`listen`/`bound_port`/`accept`/
//! `connect` over the descriptor seam), which made the networking workload —
//! the catalog's last unsupported entry — measurable too. ADR-0017 then added
//! two of its own: **udp-echo** (the datagram round-trip its UDP effects made
//! expressible) and **connect-timeout**, which measures a *bounded failure* —
//! a program that could not be written at all before that ADR, since a
//! blocking `connect` has no bounded outcome. Every named workload carries a
//! real program.
//!
//! The catalog's second half is the **Computer Language Benchmarks Game**
//! set ([`BENCHMARKS_GAME`]) — the established cross-language suite, so a
//! claim about tuonelang's speed is made on programs others recognise rather
//! than on microbenchmarks chosen here. Each is the benchmark's own algorithm
//! with its output folded into the exit byte, and each carries C, Go, **and
//! Rust** peers (Rust being the safe, AOT-native peer at the top of that
//! suite). `binary-trees`, a tree of individually boxed nodes, was recorded
//! **unsupported** until ADR-0028 Stage B gave `Box[T]` values a constructor
//! and a native lowering; it was the set's last entry to flip.
//!
//! The prompt's final rule governs this directly: *never publish unsupported
//! claims; make the repository capable of proving them.* So every workload is a
//! [`RuntimeWorkload`] with an explicit [`Support`]:
//!
//! - a **supported** workload carries a real scalar-core program and is measured
//!   by a host-injected [`NativeRunner`] (this crate cannot link or run a binary
//!   on its own — the CLI wires in the `cc`-backed builder, mirroring how the
//!   corpus injects its `NativeExecutor`);
//! - an **unsupported** workload carries the *exact reason* the v0 core cannot
//!   express it and **emits no number**. It is a standing, machine-readable
//!   record of a capability the lab will measure the moment the feature lands —
//!   not a fabricated figure and not silence.

use serde::{Deserialize, Serialize};

/// Whether a runtime workload can be measured on the current language, and if
/// not, precisely why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "support", rename_all = "snake_case")]
pub enum Support {
    /// The workload is expressible in the v0 scalar core; a real program exists
    /// to run.
    Supported {
        /// The tuonelang source that exercises the workload.
        source: String,
        /// The **observable process exit status** the program produces — i.e.
        /// the integer `main` returns truncated to a byte (`& 0xff`), exactly as
        /// the v0 entry ABI and a C `main` return both surface it. Using the
        /// observable byte (not the mathematical result) is what lets a native
        /// tuonelang run and an equivalent C run be compared like-for-like.
        expected_exit: i32,
    },
    /// The workload cannot be expressed in the v0 core. Carries the exact reason;
    /// no measurement is (or may be) reported.
    Unsupported {
        /// Why the v0 language cannot run this workload yet.
        reason: String,
    },
}

/// One runtime workload the lab tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeWorkload {
    /// A stable label (e.g. `integer-computation`).
    pub label: String,
    /// A one-line description of what the workload exercises.
    pub description: String,
    /// Whether it is measurable on v0, with the source or the reason.
    pub support: Support,
}

impl RuntimeWorkload {
    /// A supported scalar-core workload.
    fn supported(label: &str, description: &str, source: &str, expected_exit: i32) -> Self {
        Self {
            label: label.to_string(),
            description: description.to_string(),
            support: Support::Supported {
                source: source.to_string(),
                expected_exit,
            },
        }
    }

    /// A workload the current language cannot express, with the exact reason.
    ///
    /// A workload whose primitive is missing enters through here, with a
    /// reason and no number, never through a faked `supported`. ADR-0014
    /// flipped the last of the original entries (networking), and ADR-0028
    /// Stage B the last Benchmarks Game one (`binary-trees`), so none is
    /// unsupported today; this stays the documented re-entry path.
    #[allow(
        dead_code,
        reason = "the documented re-entry path for a workload whose primitive is missing; \
                  no workload needs it today"
    )]
    fn unsupported(label: &str, description: &str, reason: &str) -> Self {
        Self {
            label: label.to_string(),
            description: description.to_string(),
            support: Support::Unsupported {
                reason: reason.to_string(),
            },
        }
    }

    /// Is this workload measurable on the current language?
    #[must_use]
    pub fn is_supported(&self) -> bool {
        matches!(self.support, Support::Supported { .. })
    }
}

/// The Computer Language Benchmarks Game workloads in [`workloads`], in
/// catalog order: the established cross-language suite, compared against C,
/// Go, and Rust peers, and the set the speed table reports on.
pub const BENCHMARKS_GAME: &[&str] = &[
    "nbody",
    "spectral-norm",
    "fannkuch-redux",
    "mandelbrot",
    "fasta",
    "binary-trees",
];

/// The complete, honest v0 runtime-workload catalog — every workload the prompt
/// names, each tagged supported (with a real program) or unsupported (with the
/// exact reason it cannot run yet).
///
/// This is the single source of truth for what the runtime lab can and cannot
/// measure. When a feature lands (a heap, a socket effect), the corresponding
/// entry moves from [`Support::Unsupported`] to [`Support::Supported`] with a
/// program, and the lab measures it — no other change required. The
/// collections entry made exactly that move when ADR-0004 Stage 2 landed the
/// fixed-capacity array, the string-processing entry when ADR-0006 landed the
/// borrowed `Str` core, and the allocation entry when ADR-0009 landed the
/// allocator core (owned `String` + growable `Array[Int]`); the indirect-calls
/// entry was *added* supported when ADR-0008 Tier 1 landed first-class function
/// values, and since issue #103 dispatches through a data-selected
/// `[fn(take Int) -> Int; 8]` table rather than one compile-time-known target.
#[must_use]
pub fn workloads() -> Vec<RuntimeWorkload> {
    vec![
        // --- Supported: the scalar, control-flow core. ---
        //
        // Each supported workload's source is the committed file under
        // `benchmarks/runtime/programs/tuo/`, embedded via `include_str!` — so
        // the file on disk *is* the recorded source (the prompt's "record the
        // source code"), and there is one measurement of record with no drift.
        RuntimeWorkload::supported(
            "startup",
            "process startup and exit of a trivial program",
            include_str!("../../../../benchmarks/runtime/programs/tuo/startup.tuo"),
            0,
        ),
        RuntimeWorkload::supported(
            "integer-computation",
            "a tight integer arithmetic reduction (sum 1..=1000 by recursion)",
            include_str!("../../../../benchmarks/runtime/programs/tuo/integer-computation.tuo"),
            // sum(1..=1000) = 500500; observable exit byte = 500500 & 0xff = 20.
            20,
        ),
        RuntimeWorkload::supported(
            "function-calls",
            "many non-recursive function calls",
            include_str!("../../../../benchmarks/runtime/programs/tuo/function-calls.tuo"),
            30,
        ),
        RuntimeWorkload::supported(
            "indirect-calls",
            "a hot loop dispatching through a fixed table of eight dissimilar \
             function values (ADR-0008 Tier 1, ADR-0033 Stage A), the element \
             chosen each iteration by an LCG so the target is data-dependent — \
             the indirect-call sibling of function-calls, measured against C \
             and Go peers calling through a function-pointer / func array",
            include_str!("../../../../benchmarks/runtime/programs/tuo/indirect-calls.tuo"),
            // 2_000_000 LCG-selected indirect calls, each handler's result the
            // next accumulator (kept below 1000003): acc = 701354; observable
            // exit byte = 701354 % 256 = 170.
            170,
        ),
        RuntimeWorkload::supported(
            "recursion",
            "deep-ish recursion (naive Fibonacci, fib(20))",
            include_str!("../../../../benchmarks/runtime/programs/tuo/recursion.tuo"),
            // fib(20) = 6765; observable exit byte = 6765 & 0xff = 109.
            109,
        ),
        RuntimeWorkload::supported(
            "collections",
            "bulk construction, indexed lookups, and scans over the builtin \
             fixed-size array `[Int; N]` (ADR-0004 Stage 2), the v0 collection",
            include_str!("../../../../benchmarks/runtime/programs/tuo/collections.tuo"),
            // 200 rounds × (scan 31 + probes 10) = 8200; exit byte 8200 & 0xff = 8.
            8,
        ),
        RuntimeWorkload::supported(
            "string-processing",
            "byte-level tokenizing, scanning, and slice comparison over the borrowed \
             `Str` (ADR-0006): space/slash/digit counts and method/version slice checks \
             over a fixed request-log line",
            include_str!("../../../../benchmarks/runtime/programs/tuo/string-processing.tuo"),
            // 200 rounds × (4 spaces + 3 slashes + 11 digits + GET + HTTP/1.1) = 4000;
            // observable exit byte = 4000 & 0xff = 160.
            160,
        ),
        RuntimeWorkload::supported(
            "allocation",
            "heap allocation and deallocation throughput over the ADR-0009 allocator core: \
             a growable `Array[Int]` and an owned `String`, each built by repeated \
             push/append (doubling growth) and freed at scope end, over many rounds",
            include_str!("../../../../benchmarks/runtime/programs/tuo/allocation.tuo"),
            // 2000 rounds of round(16); each round's contribution (reassigned, not
            // accumulated) is array_sum(16) = 120 plus string_len(16) = 16, so main
            // returns 136; observable exit byte = 136.
            136,
        ),
        RuntimeWorkload::supported(
            "map-lookup",
            "keyed insert/lookup/churn throughput over the ADR-0011 hash map \
             `Map[Int, Int]`: 1000 inserts (doubling table growth), 1000 lookups \
             summed modulo 1000, and 500 removals per round, over many rounds",
            include_str!("../../../../benchmarks/runtime/programs/tuo/map-lookup.tuo"),
            // 50 rounds of round(1000); each round's contribution (reassigned, not
            // accumulated) is the lookup sum 3*999*1000/2 % 1000 = 500 plus the 500
            // surviving entries, so main returns 1000; exit byte 1000 & 0xff = 232.
            232,
        ),
        RuntimeWorkload::supported(
            "file-io",
            "effect-crossing throughput over the ADR-0013 OS boundary: per round, \
             open/write/close a 240-byte scratch file, reopen and read it back \
             byte-at-a-time through the read_byte seam, and remove it — the \
             deferred ADR-0006 effect-crossing benchmark, measured against a C \
             peer making the identical open/write/read/close/unlink calls",
            include_str!("../../../../benchmarks/runtime/programs/tuo/file-io.tuo"),
            // 200 rounds of round(15); each round's count (reassigned, not
            // accumulated) is 15 chunks × 16 bytes = 240; exit byte 240.
            240,
        ),
        RuntimeWorkload::supported(
            "networking",
            "a basic socket round-trip over the ADR-0014 socket effects: per \
             round, listen on an ephemeral loopback port, connect to it, \
             accept, send 128 bytes from the client, read them back on the \
             server byte-at-a-time through the read_byte seam, and close all \
             three descriptors — measured against C and Go peers making the \
             identical calls",
            include_str!("../../../../benchmarks/runtime/programs/tuo/networking.tuo"),
            // 100 rounds of round(8); each round's count (reassigned, not
            // accumulated) is 8 chunks × 16 bytes = 128; exit byte 128.
            128,
        ),
        RuntimeWorkload::supported(
            "channels",
            "synchronization-crossing throughput over the ADR-0015 channel \
             primitives: per round, send 500 values through one process-lived \
             channel and receive all 500 back — single-threaded so the number \
             isolates the locked-FIFO crossing itself — measured against a C \
             peer making the identical mutex-and-condvar crossings and a Go \
             peer using its native buffered channel",
            include_str!("../../../../benchmarks/runtime/programs/tuo/channels.tuo"),
            // 200 rounds of round(ch, 500); each round's count (reassigned,
            // not accumulated) is 500; exit byte 500 & 0xff = 244.
            244,
        ),
        RuntimeWorkload::supported(
            "json-parse",
            "JSON decoding throughput over the ADR-0016 data increment: per \
             round, recursive-descent parse of a fixed 149-byte document \
             into an Array[Int]/Array[Float] kind/number arena, folding a \
             structural checksum (3 × nodes + the truncated number sum) — \
             measured against a strtod-based C peer making the identical \
             walk and Go's standard encoding/json (the parity target) \
             walking to the same checksum",
            include_str!("../../../../benchmarks/runtime/programs/tuo/json-parse.tuo"),
            // 200 rounds; each round's checksum (reassigned, not
            // accumulated) is (21 * 3 + 247) % 256 = 54; exit byte 54.
            54,
        ),
        RuntimeWorkload::supported(
            "sha256-hash",
            "cryptographic hashing throughput over the ADR-0019 bitwise \
             operators: per round, the full FIPS 180-4 SHA-256 compression \
             function over a fixed 64-byte message (two padded blocks), \
             the hash words `U32` and combined with ADR-0031's \
             `std::int::wrapping_add`/`rotate_right` since a bare `+` traps \
             on the carry a checksum requires — measured against a \
             uint32_t C peer making the identical rotations and shifts and \
             Go's standard crypto/sha256 (the parity target). This workload \
             could not be written before ADR-0019 Stage A: SHA-256 is \
             *defined* in rotations, xors, and shifts, so without them it \
             has no expression at all",
            include_str!("../../../../benchmarks/runtime/programs/tuo/sha256-hash.tuo"),
            // 200 rounds; each round's first digest byte (reassigned, not
            // accumulated) is 0x96 = 150; exit byte 150.
            150,
        ),
        RuntimeWorkload::supported(
            "constant-time",
            "the price of branchless code (ADR-0020): per round, a 32-byte tag \
             comparison — the size of the SHA-256 digest `std::crypto::verify` \
             is actually called on — performed twice over the same inputs, \
             once branchlessly (scan every byte, accumulate the bitwise \
             difference, fold with masks and shifts) and once with the \
             early-returning form that is the textbook timing vulnerability. \
             Rounds alternate between tags differing at byte 0 (the naive \
             form's best case) and equal tags (its worst), so the gap is \
             averaged across both rather than measured at one extreme. Unlike \
             every other workload here this one measures a cost deliberately \
             paid rather than a throughput to improve: the branchless form \
             does strictly more work, and the argument for it is that the \
             extra work buys a security property. Measured against a C peer \
             using the same masking idioms — including the sign-smearing \
             `(bit << 63) >> 63` rather than the conventional `0 - bit`, \
             which tuonelang cannot use because `-` traps on i64::MIN — and \
             against Go's `crypto/subtle.ConstantTimeCompare`, the standard \
             library's own answer and so the parity target",
            include_str!("../../../../benchmarks/runtime/programs/tuo/constant-time.tuo"),
            // 500,000 rounds, each contributing one agreement between the
            // two comparison forms; 500000 % 256 = 32. A single disagreement
            // lowers the byte, so it checksums the whole run. The count is
            // far above sha256-hash's 200 because one 32-byte comparison is
            // a few dozen instructions: fewer rounds finish below the
            // timer's resolution and would record a meaningless zero.
            32,
        ),
        RuntimeWorkload::supported(
            "wrapping-add64",
            "modular 64-bit arithmetic (ADR-0031): 50,000,000 rounds of a \
             wrapping U64 add and a rotate right by 29 — the two operations \
             SHA-512, BLAKE2b, and every other 64-bit mixing function is \
             defined in, spelled with `std::int::wrapping_add` and \
             `std::int::rotate_right`, each a single instruction on both \
             backends. Before ADR-0031 a bare `+` trapped on the carry and \
             `std::sha512` rebuilt both from 32-bit halves and masks; this is \
             the smallest program that is nothing but the two, so its gap to \
             C's wrapping `uint64_t` (and Go's `math/bits.RotateLeft64`) is \
             the cost of the spelling and nothing else",
            include_str!("../../../../benchmarks/runtime/programs/tuo/wrapping-add64.tuo"),
            // The low byte of x ^ y after 50,000,000 rounds.
            231,
        ),
        RuntimeWorkload::supported(
            "wire-decode",
            "binary protocol framing throughput over the ADR-0019 bitwise \
             operators: per round, walk a fixed 256-byte buffer of 16 \
             length-prefixed frames, decoding a big-endian 4-byte length and \
             2-byte type per frame, re-encoding the length to verify the \
             round-trip, and folding the payload — the shape of every binary \
             wire protocol, and the concrete PostgreSQL message header \
             ADR-0019 was opened for — measured against a uint32_t C peer \
             making the identical shifts and masks and a Go peer using \
             encoding/binary's BigEndian.Uint32/PutUint32 (the parity \
             target)",
            include_str!("../../../../benchmarks/runtime/programs/tuo/wire-decode.tuo"),
            // 200 rounds; each round's checksum (reassigned, not
            // accumulated) is 120; exit byte 120.
            120,
        ),
        RuntimeWorkload::supported(
            "udp-echo",
            "datagram round-trip throughput over the ADR-0017 UDP effects: \
             per round, bind two ephemeral loopback UDP sockets, then for \
             each of 8 datagrams send 16 bytes, receive the message (whose \
             boundary udp_recv reports), read all 16 bytes back through \
             udp_byte_at, and echo a reply to the port udp_peer_port names — \
             measured against a sendto/recvfrom C peer and a Go peer using \
             net.ListenPacket/WriteTo/ReadFrom (the parity target)",
            include_str!("../../../../benchmarks/runtime/programs/tuo/udp-echo.tuo"),
            // 100 rounds of round(8); each round's count (reassigned, not
            // accumulated) is 8 datagrams × 16 bytes = 128; exit byte 128.
            128,
        ),
        RuntimeWorkload::supported(
            "connect-timeout",
            "the cost of a bounded failure over the ADR-0017 timeout \
             effects: per round, connect_timeout to a loopback port nothing \
             listens on and require the attempt to come back — refused or \
             timed out — rather than hang. This workload could not be \
             written before ADR-0017, since a blocking connect has no \
             bounded outcome; measured against a non-blocking connect+poll C \
             peer and a Go peer using net.DialTimeout, both with the same \
             deadline",
            include_str!("../../../../benchmarks/runtime/programs/tuo/connect-timeout.tuo"),
            // 200 rounds, each contributing 1 bounded outcome; exit byte 200.
            200,
        ),
        // --- The Computer Language Benchmarks Game. ---
        //
        // Each program is the benchmark's own algorithm at a size where the
        // C peer runs for tens to hundreds of milliseconds, with its output
        // (an energy, a norm, an image, a sequence) folded into the exit byte
        // so all four languages are checked to compute the same answer.
        RuntimeWorkload::supported(
            "nbody",
            "the Benchmarks Game's n-body: a Jovian-planet orbit simulation, \
             1,000,000 symplectic steps over five bodies held in parallel \
             Array[Float] columns — floating-point arithmetic and one square \
             root per body pair per step, the hardware instruction on every \
             side since ADR-0029's std::float::sqrt (before it, std::math::sqrt \
             was a twenty-step Newton iteration and this ran 6x slower than C)",
            include_str!("../../../../benchmarks/runtime/programs/tuo/nbody.tuo"),
            // (-energy * 1e9) as Int % 256 after 1,000,000 steps.
            232,
        ),
        RuntimeWorkload::supported(
            "spectral-norm",
            "the Benchmarks Game's spectral-norm: ten rounds of the power \
             method for the norm of A(i,j) = 1/((i+j)(i+j+1)/2+i+1) on a \
             2000-element vector — dense floating-point dot products with \
             integer index arithmetic",
            include_str!("../../../../benchmarks/runtime/programs/tuo/spectral-norm.tuo"),
            // (norm * 1e9) as Int % 256 for norm = 1.2742241...
            24,
        ),
        RuntimeWorkload::supported(
            "fannkuch-redux",
            "the Benchmarks Game's fannkuch-redux: every permutation of \
             0..10, counting prefix reversals until 0 leads — integer array \
             shuffling in place, the benchmark's rotation-order walk",
            include_str!("../../../../benchmarks/runtime/programs/tuo/fannkuch-redux.tuo"),
            // checksum 73196 + maximum flips 38 = 73234; 73234 % 256 = 18.
            18,
        ),
        RuntimeWorkload::supported(
            "mandelbrot",
            "the Benchmarks Game's mandelbrot: the 1600 x 1600 bitmap of the \
             Mandelbrot set at 50 iterations per point, packed eight pixels \
             to a byte and checksummed — a tight floating-point escape loop",
            include_str!("../../../../benchmarks/runtime/programs/tuo/mandelbrot.tuo"),
            // The folded image checksum % 256.
            145,
        ),
        RuntimeWorkload::supported(
            "fasta",
            "the Benchmarks Game's fasta: 10,000,000 DNA bases — ALU repeated, \
             then IUB and Homo sapiens frequencies drawn with the benchmark's \
             linear congruential generator — wrapped at 60 per line and \
             checksummed rather than printed",
            include_str!("../../../../benchmarks/runtime/programs/tuo/fasta.tuo"),
            // The folded byte-stream checksum % 256.
            175,
        ),
        RuntimeWorkload::supported(
            "binary-trees",
            "the Benchmarks Game's binary-trees: allocate, walk, and free many \
             perfect binary trees of individually allocated nodes — the \
             allocator and pointer-chasing benchmark, each node behind a \
             `Box` (ADR-0028 Stage B) and freed as the walk counts it",
            include_str!("../../../../benchmarks/runtime/programs/tuo/binary-trees.tuo"),
            // The summed node counts % 256 at a maximum depth of 16.
            174,
        ),
    ]
}

/// The outcome of running one supported workload natively.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeOutcome {
    /// The process exit status the built binary produced.
    pub exit_status: i32,
    /// Whether the exit status matched the workload's expected value. A run that
    /// disagrees is a correctness failure, not a performance result.
    pub matched_expected: bool,
}

/// A host-injected native compile-link-run seam.
///
/// `tuo-bench` names no concrete backend and cannot invoke `cc`, so the ability
/// to turn a source program into a running binary is supplied by the host (the
/// CLI wires in its Cranelift-backed `native_run`). This mirrors the corpus
/// pipeline's `NativeExecutor` and the codegen benchmark's `ModelAdapter`: the
/// crate owns the *what*, the host owns the *how*.
pub trait NativeRunner {
    /// Compile, link, and run `source` (a whole program whose entry is `main`),
    /// returning its process exit status, or an error string on any failure.
    ///
    /// # Errors
    ///
    /// Returns a human-readable reason if compilation, linking, or execution
    /// failed. A returned `Ok(status)` means the program actually ran.
    fn compile_link_run(&self, source: &str) -> Result<i32, String>;
}

/// Run every **supported** workload through `runner` and report each outcome.
///
/// Unsupported workloads are skipped here by construction — there is no source to
/// run — and remain visible only in the [`workloads`] catalog with their reason.
/// A workload whose native exit disagrees with its expected value is reported
/// with `matched_expected == false`, surfacing a correctness problem rather than
/// hiding it behind a timing number.
#[must_use]
pub fn run_supported<R: NativeRunner>(runner: &R) -> Vec<(String, Result<NativeOutcome, String>)> {
    workloads()
        .into_iter()
        .filter_map(|workload| match workload.support {
            Support::Supported {
                source,
                expected_exit,
            } => {
                let outcome = runner
                    .compile_link_run(&source)
                    .map(|exit_status| NativeOutcome {
                        exit_status,
                        matched_expected: exit_status == expected_exit,
                    });
                Some((workload.label, outcome))
            }
            Support::Unsupported { .. } => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prompt_workload_is_present() {
        let all = workloads();
        let labels: Vec<&str> = all.iter().map(|w| w.label.as_str()).collect();
        for required in [
            "startup",
            "integer-computation",
            "allocation",
            "collections",
            "string-processing",
            "function-calls",
            "indirect-calls",
            "recursion",
            "map-lookup",
            "file-io",
            "networking",
            "channels",
            "json-parse",
            "udp-echo",
            "connect-timeout",
            "nbody",
            "spectral-norm",
            "fannkuch-redux",
            "mandelbrot",
            "fasta",
            "binary-trees",
        ] {
            assert!(labels.contains(&required), "missing workload `{required}`");
        }
    }

    #[test]
    fn indirect_calls_dispatches_through_a_function_table() {
        // A single compile-time-known target is devirtualized and the loop
        // folded to a constant (issue #103), so the workload must keep its
        // table of function values.
        let workload = workloads()
            .into_iter()
            .find(|w| w.label == "indirect-calls")
            .expect("indirect-calls is in the catalog");
        let Support::Supported { source, .. } = &workload.support else {
            panic!("indirect-calls must be supported");
        };
        assert!(
            source.contains("[fn(take Int) -> Int; "),
            "indirect-calls must call through a `[fn(...) -> Int; N]` table"
        );
    }

    #[test]
    fn unsupported_workloads_carry_a_reason_and_no_source() {
        for workload in workloads() {
            if let Support::Unsupported { reason } = &workload.support {
                assert!(
                    !reason.trim().is_empty(),
                    "unsupported workload `{}` must explain itself",
                    workload.label
                );
            }
        }
    }

    #[test]
    fn exactly_the_runnable_core_is_supported() {
        let supported: Vec<String> = workloads()
            .into_iter()
            .filter(|w| w.is_supported())
            .map(|w| w.label)
            .collect();
        // Precisely the four scalar-core workloads plus the fixed-array
        // collections workload (ADR-0004 Stage 2), the borrowed-`Str`
        // string-processing workload (ADR-0006), the allocator-core allocation
        // workload (ADR-0009), the function-value indirect-calls workload
        // (ADR-0008 Tier 1), the hash-map map-lookup workload (ADR-0011),
        // the OS-boundary file-io workload (ADR-0013), the socket networking
        // workload (ADR-0014), the channel workload (ADR-0015), and the
        // ADR-0017 udp-echo / connect-timeout pair, and every Benchmarks Game
        // program (binary-trees since ADR-0028 Stage B's native `Box`).
        assert_eq!(
            supported,
            vec![
                "startup".to_string(),
                "integer-computation".to_string(),
                "function-calls".to_string(),
                "indirect-calls".to_string(),
                "recursion".to_string(),
                "collections".to_string(),
                "string-processing".to_string(),
                "allocation".to_string(),
                "map-lookup".to_string(),
                "file-io".to_string(),
                "networking".to_string(),
                "channels".to_string(),
                "json-parse".to_string(),
                "sha256-hash".to_string(),
                "constant-time".to_string(),
                "wrapping-add64".to_string(),
                "wire-decode".to_string(),
                "udp-echo".to_string(),
                "connect-timeout".to_string(),
                "nbody".to_string(),
                "spectral-norm".to_string(),
                "fannkuch-redux".to_string(),
                "mandelbrot".to_string(),
                "fasta".to_string(),
                "binary-trees".to_string(),
            ]
        );
    }

    #[test]
    fn the_benchmarks_game_set_is_in_the_catalog_and_all_supported() {
        let all = workloads();
        for label in BENCHMARKS_GAME {
            let workload = all.iter().find(|w| w.label == *label).unwrap_or_else(|| {
                panic!("Benchmarks Game workload `{label}` is not in the catalog")
            });
            assert!(
                workload.is_supported(),
                "Benchmarks Game workload `{label}` is not supported"
            );
        }
    }

    /// A fake runner that "runs" a program by returning a fixed status, letting
    /// us exercise `run_supported` offline without a real backend.
    struct FakeRunner {
        status: i32,
    }

    impl NativeRunner for FakeRunner {
        fn compile_link_run(&self, _source: &str) -> Result<i32, String> {
            Ok(self.status)
        }
    }

    #[test]
    fn run_supported_only_runs_supported_workloads() {
        // Return the startup workload's expected value; only startup will match.
        let results = run_supported(&FakeRunner { status: 0 });
        assert_eq!(results.len(), 25, "exactly the supported workloads run");
        let startup = results
            .iter()
            .find(|(label, _)| label == "startup")
            .expect("startup ran");
        let outcome = startup.1.as_ref().expect("ran");
        assert!(outcome.matched_expected);
    }

    #[test]
    fn a_wrong_exit_is_reported_as_a_mismatch_not_a_number() {
        // A runner returning the wrong status flags the correctness failure.
        let results = run_supported(&FakeRunner { status: 42 });
        let recursion = results
            .iter()
            .find(|(label, _)| label == "recursion")
            .expect("recursion ran");
        assert!(!recursion.1.as_ref().expect("ran").matched_expected);
    }
}
