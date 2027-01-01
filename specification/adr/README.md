# Architecture Decision Records (ADRs)

An **Architecture Decision Record** captures a single significant decision — its
context, the choice made, and the consequences — so that the *reasoning* behind
tuonelang's design and implementation is durable and reviewable.

## When to write an ADR

Write an ADR when a decision is hard to reverse or shapes later work, for
example:

- a language design choice (syntax, type system, ownership model, diagnostics
  contract);
- a compiler-architecture choice (IR design, crate boundaries, backend
  strategy);
- a tooling or process choice with long-lived consequences.

Routine, easily reversible changes do not need an ADR.

## Naming convention

ADRs are numbered sequentially and named:

```
ADR-NNNN-short-kebab-case-title.md
```

For example: `ADR-0001-use-mir-as-single-semantic-ir.md`. Numbers are never
reused, even if an ADR is later superseded.

## Format

Each ADR should contain at least:

```markdown
# ADR-NNNN: <title>

- **Status:** proposed | accepted | superseded (by ADR-XXXX) | deprecated
- **Date:** YYYY-MM-DD
- **Context:** What situation forces a decision? What constraints apply?
- **Decision:** What was decided, stated plainly.
- **Consequences:** What becomes easier or harder as a result, including
  trade-offs and follow-up work.
```

Superseding an ADR does not delete it: mark the old one `superseded` and link
the replacement, preserving the decision history.

## Current ADRs

| ADR | Title | Status |
|-----|-------|--------|
| [ADR-0001](ADR-parser-strategy.md) | Parser implementation strategy | accepted |
| [ADR-0002](ADR-0002-spec-semantics.md) | First-class `spec` semantics | accepted |
| [ADR-0003](ADR-0003-ownership-model.md) | The v0 ownership model | accepted |
| [ADR-0004](ADR-0004-aggregates-in-the-runnable-core.md) | Aggregates and iteration in the runnable core | accepted |
| [ADR-0006](ADR-0006-effect-boundary-and-strings.md) | The effect boundary and runtime strings | accepted |
| [ADR-0007](ADR-0007-concurrency-model.md) | The concurrency model | accepted |
| [ADR-0008](ADR-0008-first-class-functions.md) | First-class functions | accepted (Tier 1; Tier 2 closures deferred) |
| [ADR-0009](ADR-0009-allocator-core.md) | The allocator core — owned `String` and growable `Array` | accepted |
| [ADR-0010](ADR-0010-string-to-str-view.md) | The `String` → `Str` borrowing view (Q-0012) | accepted |
| [ADR-0011](ADR-0011-hash-map.md) | The hash map — a keyed associative container | accepted |
| [ADR-0012](ADR-0012-generic-array-elements.md) | Generic `Array[T]` element types — widening the monomorphic builtin surface | accepted |
| [ADR-0013](ADR-0013-os-effect-boundary.md) | The OS effect boundary — clock, argv, and files | accepted |
| [ADR-0014](ADR-0014-socket-effects.md) | Socket effects — the network joins the descriptor seam | accepted |
| [ADR-0015](ADR-0015-channels-and-mutexes.md) | Channels and mutexes — communication joins the effect seam | accepted |
| [ADR-0016](ADR-0016-json-and-the-data-increment.md) | `std::json` and the data increment — Float elements, indexed writes, and the recursion boundary | accepted |
| [ADR-0017](ADR-0017-timeouts-ipv6-and-udp.md) | Timeouts, IPv6, and UDP — the socket seam's additive increment | accepted |
| [ADR-0018](ADR-0018-context-injectable-cheat-sheet.md) | The context-injectable cheat sheet — a generated, compiler-backed language brief | accepted |
| [ADR-0019](ADR-0019-bitwise-operations-and-crypto.md) | Bitwise operations and the crypto primitives | accepted |
| [ADR-0020](ADR-0020-constant-time-code.md) | Constant-time code — the branchless subset and what tuonelang can honestly promise | accepted |
| [ADR-0021](ADR-0021-secret-taint-tracking.md) | Secret taint tracking — marking data, not just functions | proposed |
| [ADR-0022](ADR-0022-constant-time-bignum.md) | A constant-time bignum — why `std::bignum` cannot simply adopt `std::ct` | accepted (X25519's field landed as `std::fe25519`; Ed25519 signing and Poly1305 moved onto fixed limbs) |
| [ADR-0023](ADR-0023-map-value-widening.md) | Widening the map surface — values beyond `Int`, and what still needs traits | proposed (Stages A/B/C, B2.1 `Str`, and B2.2's owned `String` landed; struct/enum values open) |
| [ADR-0024](ADR-0024-capturing-closures.md) | Capturing closures — the four decisions Tier 2 actually requires | proposed |
| [ADR-0025](ADR-0025-no-exceptions.md) | No exceptions — `Result[T, E]` and the trap are the two failure modes | accepted |
| [ADR-0026](ADR-0026-fixed-width-integers.md) | `Int` is `I64` and traps — fixed-width integers, and why `std::bignum` is not the same thing | accepted |
| [ADR-0027](ADR-0027-monomorphization.md) | Monomorphization — making the generics the front end already accepts run natively | accepted (Stages A–B landed; Stage C gated on Q6) |
| [ADR-0028](ADR-0028-heap-wrapper-values.md) | Heap-wrapper values — giving `Box[T]` a constructor, and recursive types a runtime | proposed (Stages A/B landed; C open) |
| [ADR-0029](ADR-0029-native-square-root.md) | A native, correctly-rounded square root — `std::float::sqrt` | accepted |
| [ADR-0030](ADR-0030-scratch-buffers.md) | Scratch buffers — indexed assignment, and arrays made at their size | accepted |
| [ADR-0031](ADR-0031-wrapping-arithmetic-and-rotation.md) | Wrapping arithmetic and rotation — named non-trapping integer operations (Q-0006) | accepted (all stages landed) |
| [ADR-0032](ADR-0032-traits-and-method-dispatch.md) | Interfaces and method dispatch — bounds first, and no `x.f()` until it is measured | proposed (Stage A landed) |
| [ADR-0033](ADR-0033-function-valued-array-elements.md) | Function-valued array elements — admitting `fn` values to the growable `Array` | proposed (Stage A landed) |
| [ADR-0034](ADR-0034-shared-state-across-threads.md) | Shared state across threads — what may cross `par_map`, atomic `Shared`, and one atomic cell | proposed (worker stacks, D1 and D2 landed) |
| [ADR-0035](ADR-0035-integer-index-operand.md) | The index operand — any integer type, bounds-checked, never cast | proposed (Stage A landed) |
| [ADR-0036](ADR-0036-tls-in-tuonelang.md) | TLS in tuonelang — admitting ciphers, key exchange, and certificates into the standard library | accepted (retroactive; conformance gaps fixed) |
| [ADR-0037](ADR-0037-reading-through-borrows.md) | Reading through borrows — lent pattern bindings, and a boxed pointee lent without a copy | accepted |
| [ADR-0038](ADR-0038-the-standard-library-is-in-scope.md) | The standard library is in scope — a host loads the modules a program names | accepted |
| [ADR-0039](ADR-0039-for-borrows-what-it-walks.md) | `for` borrows what it walks — reading an array without an index loop | accepted (Stage A landed) |
| [ADR-0040](ADR-0040-growable-array-literals.md) | Array literals for growable arrays — a literal takes its array type from context | proposed |
| [ADR-0041](ADR-0041-remote-dependencies.md) | Remote dependencies — git sources for `tdg.toml`, pinned by commit and checksum | proposed |
| [ADR-0042](ADR-0042-nested-owned-containers.md) | Nested owned containers — `Array` and `Map` inside each other, and `Box` as an element or value | proposed |
| [ADR-0043](ADR-0043-structural-equality.md) | Structural `==` for arrays and aggregates — compared part by part, read in place | proposed |
| [ADR-0044](ADR-0044-spec-surface-syntax.md) | The surface syntax of `spec` — `then` conditions over ordinary statements | proposed |
| [ADR-0045](ADR-0045-no-interface-objects-or-associated-items-in-v0.md) | No interface objects or associated items in v0 — resolving Q-0002 | proposed |
| [ADR-0046](ADR-0046-question-mark-error-types.md) | Q-0003 — `?` keeps exact-match error types | accepted |
| [ADR-0047](ADR-0047-reproducible-builds.md) | Reproducible builds — what already reproduces, how MIR is content-addressed, and which configuration counts | proposed |
| [ADR-0048](ADR-0048-parent-modules-and-relative-imports.md) | Parent modules and relative imports — the `module` declaration names the module, and paths stay absolute | proposed |
| [ADR-0049](ADR-0049-the-unsafe-boundary-and-ffi.md) | The `unsafe` boundary — what it unlocks, and the FFI surface | proposed |
| [ADR-0050](ADR-0050-deferred-type-system-features.md) | Deferred type-system features — tuple structs, range and `ref` patterns, const generics, higher-kinded types, and the rest of user generics (Q-0010) | proposed |
| [ADR-0051](ADR-0051-user-written-destructors.md) | User-written destructors — what dropping does today, and a compiler-known `Drop` | proposed |
| [ADR-0052](ADR-0052-bulk-reads.md) | Bulk reads — `std::rt::read_into`, and a `std::fs::read` that is not a system call per byte | accepted |
| [ADR-0053](ADR-0053-generated-spec-inputs.md) | Generated spec inputs — a `given` without a value means "for every value", with shrinking | accepted (Stages A and B landed) |
| [ADR-0054](ADR-0054-simulated-effects-in-specs.md) | Simulated effects in specs — files, output and the clock, in memory | proposed |
| [ADR-0055](ADR-0055-small-block-allocator.md) | A small-block allocator — per-thread pools behind the allocation seam | accepted |

(`ADR-parser-strategy.md` carries number 0001 without it in the filename;
new ADRs should follow the `ADR-NNNN-…` naming above. ADR-0005 is intentionally
unallocated; ADRs 0004/0006/0007/0008 were opened together by the Prompt 39
dogfooding exercise — see [`DOGFOODING.md`](../../DOGFOODING.md). ADR-0004,
ADR-0006, ADR-0009, and ADR-0008 (Tier 1) have since been accepted and landed,
each having added or flipped a performance-lab workload (`collections`,
`string-processing`, `allocation`, and the new `indirect-calls`, respectively).
ADR-0008 landed **Tier 1** — non-capturing first-class function values and the
generic higher-order stdlib combinators — with **Tier 2 capturing closures
explicitly deferred** to a future ADR increment. ADR-0009 is the allocator ADR
that ADR-0006's first amendment promised — it landed the owned `String` and
growable `Array[Int]`. Of the ten runtime workloads, nine now measure —
`map-lookup` joined with ADR-0011 — leaving only `networking`; the
parallel-speedup category (ADR-0007) measures alongside them.

**ADR-0010** and **ADR-0012** have since been accepted together (2026-08-21):
ADR-0010 (the `String`→`Str` borrowing view that resolves the long-deferred
Q-0012) landed all three stages — the borrow rule, the three-way-pinned native
zero-copy lowering, and the Stage C stdlib payoff (the
`to_upper`/`to_lower`/`to_string` specs compare `as_str(…) == "<literal>"`, and
`data-pipeline` composes a `String` producer into `Str` consumers natively) —
and ADR-0012 (generic `Array[T]` element types — widening the ADR-0009 array
builtins from `Int` to a defined element set) landed its full staging: the
checker widening, native lowering including the owned-element increment
(deep-copy `get` + recursive drop glue on both backends, so
`std::str::split`/`join` run natively), the ADR-0008 combinators'
`String`/struct instantiations, and the dogfood oracle (`data-pipeline` holding
parsed records in an `Array[Record]`, spec-pinned equal to its packed-`Int`
predecessor). Neither needed a trait system: both ride the same
monomorphic-builtin machinery ADR-0009 used for `Array[Int]` — ADR-0012 is that
machinery's element-surface widening, explicitly **not** user-written generics
(`fn f[T]`, generic structs). Generic functions have since landed natively
under ADR-0027 Stage B. Native generic structs and enums, generic impls and
enforced bounds are still open under Q-0010 (see ADR-0050).

**ADR-0011** and **ADR-0007** have since been accepted as well (2026-08-22):
ADR-0011 (the hash map) landed all three stages — `Ty::Map` with the
monomorphic `Map[Int, Int]`/`Map[Str, Int]` surface, the insertion-ordered
reference semantics, the native `tuo_rt_map_*` table on both backends (ABI
v6, vector-pinned FNV-1a/splitmix64), `std::collections::counts`, the
data-pipeline keyed-aggregation oracle, and the gating `map-lookup` lab
workload with C and Go peers — and ADR-0007 (the concurrency model) resolved
its deferred decision to **structured fork-join over one primitive**
(`std::rt::par_map`: non-capturing function values over `Copy` tasks,
round-robin, join-before-return — no data race expressible by construction),
landed it as a typed effect through both backends' pthreads runtime,
turned `concurrent-worker` into a live pool whose exit survives only if the
run agrees with the spec-checked scheduling model, and added the gating
**parallel-speedup** benchmark category (serial vs `par_map` wall clock with
a same-thread-count C peer).

**ADR-0013** has since been accepted as well (2026-08-23): the OS effect
boundary — six further `std::rt` primitives (`now_nanos`, `arg_count`,
`arg_byte`, `open`, `close`, `remove_file`, ABI v7) that made
`std::time::now`, `std::process::arg_count`/`arg`, and the whole `std::fs`
disk tier real EFFECT-tier code, and landed the gating **`file-io`** lab
workload (with C and Go peers) — the effect-crossing benchmark ADR-0006's
acceptance had deferred to exactly this ADR.

**ADR-0014, ADR-0015, and ADR-0016** were accepted together (2026-08-24) as
the Go-parity closing sweep. ADR-0014 (socket effects, ABI v8) added
`listen`/`bound_port`/`accept`/`connect` on the descriptor seam, the
`std::net` module, http-service's live loopback `serve_once` (replacing its
last CONTRACT), and flipped the lab's `networking` entry — the catalog's
final `Unsupported` — to measured. ADR-0015 (channels and mutexes, ABI v9)
added `chan_new`/`send`/`recv`/`close` and `mutex_new`/`lock`/`unlock` as
runtime-owned handles preserving ADR-0007's no-data-race property, **emptied
the stdlib's contract tier** (`std::sync` channels and handle-based
`lock`/`unlock` are real, pinned emptiness), gave `concurrent-worker` its
dynamically-drained shared work queue, and landed the gating `channels`
workload (whose Go peer is Go's native `chan`). ADR-0016 (the data
increment) closed the recursive-declaration compiler-hang hole with the
`T0016` recursion boundary, admitted `Float` array elements, added
`std::array::set` (the indexed write), and shipped `std::json` — decode,
navigate, render over an index arena, entirely spec-checked and natively
pinned — with the gating `json-parse` workload (whose Go peer is
`encoding/json`). That sweep took the catalog to thirteen measured
workloads. **ADR-0017** (2026-08-25) is the first ADR opened since that sweep, and takes
up three of the four items ADR-0014 listed as out of scope and additive
*"when its need is demonstrated by dogfooding"*: **timeouts** (the strongest
case — blocking `accept`/`connect`/`read_byte` are an unbounded wait in code
that already ships, so `examples/http-service` and the `networking` lab
workload can wedge with no recourse), **IPv6** (a strict widening of `connect`
plus an explicit `listen6`, since a server cannot infer a family from a port),
and **UDP** (a transport the seam cannot reach at all). **TLS and DNS stay
out** — TLS would need a crypto dependency this workspace deliberately avoids,
and DNS is properly written *in tuonelang* on the UDP primitives this ADR adds.
It landed in three stages (timeouts → IPv6 → UDP, ABI v10) and is since
**accepted**: both gating performance-lab workloads are committed and
measuring — `udp-echo` (against `sendto`/`recvfrom` C and Go's
`net.ListenPacket`) and `connect-timeout` (against non-blocking
`connect`+`poll` C and Go's `net.DialTimeout`), the latter a workload that
**could not be written before this ADR**, since a blocking `connect` has no
bounded outcome to measure. Of the runtime workloads, **all fifteen now
measure**. Two design errors were caught by the compiler and the tests rather
than by review, and both are recorded in the ADR: the timeout sentinel had to
become `-3` (`-1` and `-2` were already spent, and `read_byte_timeout` is the
call where all four outcomes are simultaneously possible), and the staged
datagram needed its own `udp_byte_at` indexer rather than reusing
`read_byte`, which calls `read(2)` directly and cannot see a runtime buffer.
ADR-0021 (secret taint tracking) and ADR-0022 (a constant-time bignum) were
both opened by ADR-0020's outstanding list, and both proposed *no
implementation* at first — they recorded the design space and the constraints
so the gaps would be reached deliberately rather than forgotten. ADR-0022 was
accepted on 2026-10-22, once ADR-0031's wrapping operations discharged its
requirement (5): `std::fe25519` is the fixed-width field X25519 needed,
`#[constant_time]` throughout its arithmetic, and Ed25519 signing moved onto
it the same day, with scalars modulo the group order in fixed 21-bit limbs,
as did Poly1305 (five 26-bit limbs), leaving no secret-dependent
`std::bignum` use in the TLS stack. ADR-0022's central finding is that `std::bignum`'s variable timing
is a property of its **algorithms** (zero-limb skipping, value-dependent
normalization) rather than of the spelling of its operations, so adopting
`std::ct` there means rewriting them, not substituting calls.

**ADR-0023 through ADR-0026** were opened together (2026-09-06) by the
`tools/py2tuo` dogfooding exercise — a compiler from a typed Python subset to
tuonelang, which surfaced four distinct boundaries between the two languages.
Two are open work and two record settled decisions.

**ADR-0023** (map value widening) takes up the item ADR-0011 listed as
"additive once the drop path (already specified) is exercised". Its Stage A is
a **soundness fix that stands alone**: `reject_unsupported_map_pair` runs
eagerly and returns early on an unsolved inference variable, so
`Map[Int, Bool]`, `Map[Int, Float]`, and `Map[Int, Str]` built through
`std::map::empty()` **pass `tuo check` and fail in codegen** — a violation of
the never-mis-compile invariant, caught only incidentally for `Map[Str, Str]`
because a string-literal key resolves immediately. **Stage A has since landed** (2026-09-06): the
check moved to a deferred re-run in `finish_body`, pinned by seven tests written
in the inferred spelling — five of which were verified to fail without the fix.
The parallel audit of `reject_unsupported_array_element` found it sound, because
it treats an unsolved element as *supported* and rejects on structure, where the
map guard treated an unsolved pair as a reason to skip the check. **Stages B and C have since landed too**, and
three of Stage B's premises turned out to be wrong — recorded in the ADR rather
than quietly corrected. Measuring first (by temporarily relaxing the guard and
running all three engines) showed the **interpreter was already value-generic**,
the **runtime C shim needed no change** (the value slot is one machine word, so
the compiler widens on the way in and narrows on the way out), and the **ABI did
not bump** (the entry strides are unchanged). The real blocker was in both
native backends: every map-shim parameter is declared pointer-width and the
result was materialized through a hardcoded `Option[Int]` writer, so a `Bool` or
`Float` was a call-signature mismatch. `Float` crosses by **bitcast, never
numeric conversion** — a conversion would turn 2.5 into 2, compiling and running
and silently wrong. Landed scope is `V ∈ {Int, Bool, Float}`, pinned by two new
three-way differential fixtures. Stage C's honest result is a **null**: the
CPython dict-shape survey is unchanged at 4/58, because no `dict[str, bool]` or
`dict[int, float]` annotation appears in that corpus — the widening's value is
correctness, not coverage, and the coverage argument rests entirely on the still
-open **Stage B2** (heap-owning values: `Str`, `String`, structs — where the
original deep-copy/drop analysis does hold). User **key** types stay deferred to
the trait system, unchanged. **Stage B2.1** (the borrowed `Str` value, ABI 13)
and the first slice of **Stage B2.2** (the owned `String` value, ABI 16) have
since landed: `get` deep-copies a `String`, `insert`'s previous value and
`remove`'s value move out to the caller, and `tuo_rt_map_drop` runs the value's
drop glue on every live entry through a `drop_value` callback, because a
`remove` hole still holds stale bytes and only the shim knows which slots are
live. Struct and enum values, `py2tuo`'s `dict[str, str]`, and the
`Map[Str, String]` `map-lookup` variant remain open.

**ADR-0024** (capturing closures) converts ADR-0008's single deferred Tier 2
item into **four separately decidable questions** — syntax, capture ownership,
representation, and the purity/concurrency interaction — and records that one
of Tier 2's stated premises has expired: it was to build on the
`Box`/allocator seam, but `Box`/`Shared`/`Weak` **values** are still refused, so
the environment should allocate directly on `tuo_rt_alloc` with no user-visible
`Box`. It recommends **move-only captures** first, because borrowed captures
would introduce a lifetime-shaped obligation the call-scoped ownership model
(ADR-0003) does not have — and notes that the obvious Rust-style `|x|` syntax
is unavailable, `|` already serving as both bitwise-or and pattern alternation
(ADR-0019). `par_map` must keep accepting only non-capturing values, or
ADR-0007's data-race-freedom-by-construction breaks.

**ADR-0025** (no exceptions) and **ADR-0026** (fixed-width integers) are
`accepted` on arrival: they document decisions the language already embodies,
which had been recorded only implicitly. ADR-0025 states that tuonelang has
exactly two failure mechanisms — `Result[T, E]` for expected failure and the
deterministic trap for programmer error — and that an exception is neither;
it leaves a `?`-style propagation operator explicitly open as sugar over
`Result`. ADR-0026 records why `Int` is `I64`-with-trapping and, more usefully,
why shipping `std::bignum` does **not** close the gap with Python: the gap is
that Python's unboundedness is *implicit*, and closing it would mean implicit
promotion — which would make `+` allocate, make every containing type
dynamically sized, and destroy the trap's meaning.

**ADR-0027** (monomorphization) was opened (2026-09-15) by probing the compiler
rather than reading it: a generic `fn` parses, type-checks, and **executes on
the reference interpreter**, while both backends refuse it because
`Ty::Param` has no layout. Generics are therefore half-implemented, and no
document recorded it. The ADR keeps the strategy to monomorphization rather
than a uniform boxed representation (one layout rule, one calling convention,
`abi::layout_of` unchanged), scopes itself to generic `fn` — `impl` stays a
parse refusal pending the trait system — and stages the work so the honesty
gap closes first: a `T0023` `check`-time advisory on the `T0022` model is
independently landable and worth landing regardless. Its payoff stage is
concrete: `std::collections` currently ships `fold`/`map_into`/`filter_into`
*twice*, once per element type, and collapsing that duplication is an oracle
with existing specs and a documented exit byte. It also records the measured
correction to **ADR-0024**'s priority argument — comprehensions and `lambda`
appear in 4.2% and 0.8% of CPython standard-library functions, against 86.6%
for method calls — and leaves six questions (instance identity in MIR, pass
placement, incrementality, recursive instantiation, function values, and
whether generic aggregates land here) explicitly gating implementation.
**Stage B landed 2026-10-22**: a post-MIR clone-and-substitute pass on the
native path only (`tuo_mir::monomorphize`), fresh symbols per instance, a
growing chain refused by name, and `T0023` retired because it had become
false. Stage C still waits on Q6 (mode polymorphism), a language decision,
and on admitting `Array[T]` in a generic body.

**ADR-0042** (nested owned containers) probes `Array[Array[T]]`,
`Array[Map[K, V]]`, `Map[K, Array[T]]`, `Map[K, Map[..]]`, `Array[Box[T]]`
and `Map[K, Box[T]]` on all three engines. Each is `T0001` in both spellings.
Behind a temporarily relaxed guard, `Array[Array[T]]` already ran three ways,
and admitting `Box` naively overflowed the checker's stack on a recursive
element. It stages the shapes one PR each, puts every map-valued shape after
ADR-0023 Stage B2.2, and makes a lending `get` the condition of acceptance,
because a nested `get` is a deep copy and turns a naive matrix multiply
O(n⁴).

**ADR-0047** (reproducible builds, Q-0007) builds five programs twice each and
compares the results byte for byte. It covers the MIR text, the object and the
executable, on Cranelift and LLVM, with the source in one directory and in two
different ones. All 60 comparisons are identical on one macOS arm64 machine,
and `tuo-cli/tests/reproducible_build.rs` now asserts every one. No path,
timestamp or hash-map order reaches an artifact. Two inputs outside the
sources do: `MACOSX_DEPLOYMENT_TARGET` and, for LLVM, the host CPU. On macOS
the executable's file name reaches it too. It proposes hashing the verified,
unoptimized MIR per function in a dedicated canonical encoding with SHA-256,
deriving spec identities from those hashes, and a declared build
configuration. The choice of hash is gated on a `lab::compiler` measurement
of what hashing costs. Cross-machine reproducibility is not probed.

**ADR-0048** (parent modules and relative imports, Q-0008) probes nested
package layouts and finds that the compiler never reads a file's name or
directory: a module's path is its `module` declaration, `mod.tuo` is an
ordinary file, and an undeclared file joins the unnamed root module rather
than the package's. That contradicts §6's "named by the file stem" and §29's
default root module. Every multi-file package in the repo relies on the
declaration, and the committed benchmark runs hold no multi-file program and
no `super::`, `self::` or `crate::` at all. It proposes making the declaration
the rule, with no parent file, one file per declared path, and a required
declaration in a package. It keeps paths absolute (§7) and improves the
`super` and `self` diagnostics, filing the `self::` one as a defect (#445).
Relative paths are reopened only if a multi-file benchmark, which the harness
cannot yet run, shows that models need them.

**ADR-0050** (deferred type-system features, Q-0010) probes 28 programs on all
three engines. Tuple structs, range and `ref` patterns, const generics and
higher-kinded parameters are all refused by the parser, never mis-compiled,
but with a `P0002` on the enclosing statement and follow-on errors. Generic
functions run everywhere. Generic structs and enums check and run on the
interpreter, but both backends refuse them, `std::collections::pair` included,
although ADR-0027's Resolution says they lower. Counted by a quoted script,
shipped code holds 33 distinct range checks and one `if` chain a range pattern
would replace, and guards already turn that chain into a `match`. ADR-0037's
lent bindings cover reading through an `in` borrow, the main use of `ref`. It
recommends that tuple structs, `ref` patterns and higher-kinded types are not
planned, that range patterns and const generics reopen on stated conditions,
and that the remaining user generic types get their own ADR, with native
generic aggregates first. The benchmark plan for that ADR compares speed on
Cranelift and LLVM and code size against hand-monomorphic twins.

**ADR-0051** (user-written destructors, Q-0011) probes what dropping does on
every engine. A struct holding a file descriptor, a socket, a channel and a
mutex releases none of them when it is dropped: every handle is a plain `Copy`
`Int`, and a struct that only wraps one is `Copy` too, so it can be closed
twice. A user can already declare `interface Drop` and `impl Drop for T` in
any receiver mode; `tuo check` accepts it and no engine ever calls it. Partial
moves drop their residue, locals drop in reverse order, a trap runs no drop,
and `Box` pointee glue is out of line, as specified, but temporaries drop at
the end of their scope rather than their statement. No probe found a bug, and
`tuo-cli/tests/drop_glue_probe.rs` pins every case. It proposes a
compiler-known `Drop` with a `take self` receiver that runs before the fields'
glue, makes its type non-`Copy` and forbids partial moves of it, counts an
effectful destructor as an effect for `R0007`, and keeps values with
destructors from crossing `par_map`, staged behind a fix to temporaries' drop
point.

**ADR-0052** (bulk reads) is the buffered read ADR-0013 left for "when its need
is demonstrated by dogfooding". `examples/moon-render` could not load its maps:
`std::fs::read` made a system call per byte, about six seconds for 10 MB. It
adds `std::rt::read_into`, one host read appended to a `mut` `String`, on which
`std::fs::read` takes about 3 ms for the same file. It is accepted and
landed; the `file-read` lab workload its benchmark plan names is still open.

**ADR-0053** (generated spec inputs) gives `given x: T;` the meaning
Constitution §27 describes and the compiler never had: §27's own example checks
and then cannot run. The probe that argues for it is a midpoint function with
binary search's classic overflow, whose three example specs pass with a
mutation score of 100%. A spec now runs 100 deterministic cases, over an
optional integer range, and prints a shrunk counterexample as source. It is
accepted and landed: Stage A for `Bool` and the integer types, Stage B for
floats, text, arrays, structs and enums. Whether models use it well is not
measured yet. ADR-0044, which would drop `given`, is narrowed to keep it without
a value.

**ADR-0054** (simulated effects in specs) proposes that the interpreter model
files, standard streams, the clock and the command line in memory, so that the
functions `R0007` shuts out of specs, 42 of the standard library's 505 among
them, can have some. Sockets, threads and randomness stay refused. A
native-versus-simulated differential suite would gate it.

**ADR-0055** (a small-block allocator) came from comparing tuonelang with Blood:
about 80% of `binary-trees` was the system's `malloc` and `free`. Blocks of up
to 256 bytes now come from per-thread free lists, which halves the time of
boxed trees and of strings built on `par_map` workers. The size passed to
`tuo_rt_dealloc` became load-bearing, and the release backend's inlinable copy
of the allocator is gone. On Linux CI `binary-trees` went from 1.2x its C peer's
time to 0.45x. It is accepted and landed.
