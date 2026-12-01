# ADR-0047: Reproducible builds — what already reproduces, how MIR is content-addressed, and which configuration counts

- **Status:** proposed
- **Date:** 2026-12-01

## Context

Constitution §28 freezes a requirement: compiling the same sources with the
same compiler version and the same declared configuration gives
**bit-identical** artifacts, with no dependence on wall-clock time, environment
ordering, hash-map iteration order or addresses, and "a stable,
content-addressed representation of MIR so that spec identities and build
outputs hash reproducibly". It leaves the mechanisms, the hashing scheme and
the configuration surface, **Experimental**. §27 relies on them: specs are
"addressable/hashable so tooling and agents can reference a specific spec and
detect when its meaning changed (the deterministic-build hash, §28)".

`specification/open-questions.md` tracks the gap as **Q-0007**. Until it is
answered, three things cannot be built:

- **Spec identity** (§27): there is no hash that says a spec's meaning is
  unchanged, so an agent cannot cite a spec by identity, and
  `verify --affected-by` can only select by dependency, not skip by identity.
- **Any build cache**: a cache needs a key, and the key is exactly the content
  address plus the configuration this ADR has to name.
- **A §28 regression gate**: no test compared two builds byte for byte, so
  nobody knew whether the guarantee holds today.

This ADR records what the compiler does today, sets out the options for both
mechanisms, and proposes an answer for the author to approve. It decides
nothing on its own.

### What the compiler does today

Probed against commit `28d75c5` (`origin/main`, 2026-12-01), with the debug
`tuo` built from that commit (`cargo build -p tuo-cli`). The machine:

| | |
|---|---|
| OS | macOS 27.0.1 (`26A434`), Mach-O |
| Architecture | arm64 (Apple Silicon) |
| `cc --version` | Apple clang version 21.0.0 (clang-2100.4.1.1), target `arm64-apple-darwin27.0.0`; linker `ld-27106.1` |
| LLVM | `llvm-config --version` → **22.1.3**. The Homebrew `llvm@21` prefix that `.cargo/config.toml` names is a symlink to `Cellar/llvm/22.1.3` on this machine, and inkwell's `llvm21-1` binding builds against it. LLVM is linked statically into `tuo`. |
| `rustc --version` | rustc 1.97.0 (2d8144b78 2026-07-07) |

**Programs.** Five, chosen to cover what the issue names:

| Program | Source | Covers |
|---|---|---|
| `generic_instances` | `tests/codegen/fixtures/generic_instances.tuo` | several functions; string literals; generics instantiated at scalars, a struct, `String`, `Array[Int]`, `Option[T]` and a function value |
| `fnval_fixed_table` | `tests/codegen/fixtures/fnval_fixed_table.tuo` | a `[fn(take Int) -> Int; N]` table of function values |
| `map_str_ops` | `tests/codegen/fixtures/map_str_ops.tuo` | a `Map[Str, Int]` with string-literal keys; names `std::str`, so the catalog module is loaded beside it (ADR-0038) |
| `str_builder` | `tests/codegen/fixtures/str_builder.tuo` | a growing `String` |
| `stdlib_app` | the program in `crates/tuo-cli/tests/stdlib_in_scope.rs` | calls into the catalog: `std::collections::sum`/`of2`/`of3`, `std::core::abs`, `std::io::println` |

No fixture or example calls a catalog function directly: those that need one
vendor a copy (`cli-stats`, `postgres-auth`), which disables loading. The
`stdlib_in_scope.rs` program is the existing one that does.

**Commands.** Every pair is two separate `tuo` processes, so a hash-map
iteration order reaching the output would show (Rust seeds each process's
`RandomState` differently). `<a>` and `<b>` are two directories of different
names and lengths (`…/a/src/` and `…/b-elsewhere/src/`); every path is
absolute.

- MIR text, once per program (it is backend-independent):
  `tuo debug mir <src>` and `tuo debug mir --opt <src>`, stdout compared.
- Executable: `tuo build -o <dir>/out/<name> <src>` (Cranelift) and
  `tuo build --release -o <dir>/out/<name> <src>` (LLVM), built into two
  different directories under the same file name, then `cmp`.
- Object: `tuo build` writes `<stem>.tuo.o` beside the executable and deletes
  it after linking, so the objects are emitted in process. The source is
  interned under its absolute path with the catalog modules it names, then
  `check_sources` → `hir::lower` → `mir::lower` → `verify` →
  `retain_reachable` → `monomorphize` → `verify` → `optimize` →
  `CraneliftBackend::new()` / `LlvmBackend::release()` `.compile(…,
  TargetSpec::host())`, as `compile_and_finish` does. Two compiles in one
  process still use different hash-map keys, since every `RandomState::new()`
  takes fresh ones.
- **Same directory**: both builds read the one copy in `<a>`.
  **Different directories**: each build reads its own copy, `<a>` and `<b>`.

The probe ran once by hand (a shell script), and the same comparisons are now
`crates/tuo-cli/tests/reproducible_build.rs`, which passes.

**Results.** Each cell is *same directory / different directories*. `=` means
byte-identical.

| Artifact | Backend | `generic_instances` | `fnval_fixed_table` | `map_str_ops` | `str_builder` | `stdlib_app` |
|---|---|---|---|---|---|---|
| MIR text (`debug mir`) | — | = / = | = / = | = / = | = / = | = / = |
| MIR text (`debug mir --opt`) | — | = / = | = / = | = / = | = / = | = / = |
| Object | Cranelift | = / = | = / = | = / = | = / = | = / = |
| Object | LLVM (`--release`) | = / = | = / = | = / = | = / = | = / = |
| Executable | Cranelift | = / = | = / = | = / = | = / = | = / = |
| Executable | LLVM (`--release`) | = / = | = / = | = / = | = / = | = / = |

All 60 comparisons are identical, and every executable exits with its
documented byte (162, 151, 107, 16, 10). **No case differs, so no leak was
found and no follow-up issue was filed.** The test asserts every case.

To check that the test can fail, a copy of the test was changed so that the
second run's source had one literal changed (`16` → `17`). Each
different-directories test then failed on `str_builder`, naming the program,
backend, artifact and offset (for example "str_builder, cranelift, object: the
two builds differ, first at byte offset 401"). The copy was then restored.

**Not probed.** Reproducibility **across machines, across operating systems,
across architectures and across toolchain versions** (another `rustc`, LLVM,
`cc` or `tuo`) was not probed. Every result above is for one machine and one
toolchain. Package-mode builds (`tdg.toml`) and spec/interpreter results were
not probed either.

### Where something could leak in, and whether it does

Each candidate was checked by reading the code and by probing the artifacts
(`strings -a`, `nm -ap`, `otool -l`, `codesign -dvv`, `cmp -l`).

| Candidate | Verdict | Evidence |
|---|---|---|
| **Absolute source paths** | **does not reach an artifact** | `load` interns the path as given into the `SourceMap`, where only diagnostics read it. Neither backend emits debug info. The different-directories case is identical for all five programs, and the two paths differ in length, which would shift every later offset. `strings -a` finds no path in any object or executable. |
| **Output directory** | **does not reach an artifact** | The executables built into `<a>/out/` and `<b>/out/` are identical. |
| **Output file name** | **reaches the executable, by design of the platform** | `tuo build -o alpha` and `-o beta` of one program differ in 590 bytes. On macOS, `ld64` derives `LC_UUID` from the output and writes the file name as the ad-hoc code signature's `Identifier` (`codesign -dvv`: `Identifier=alpha`). The file name is something the user declares, not a leak, so it belongs in the configuration surface below. That is why every comparison here uses the same file name. |
| **Object file name passed to `cc`** | **does not reach an artifact** | One Cranelift object, linked by hand with the four precompiled shims as `p/first.tuo.o` + `p/x.tuo_rt_*.o` and as `q/a-much-longer-object-name.tuo.o` + `q/other-name.tuo_rt_*.o`, into the same output name `prog`, gives identical executables. Without debug info, `ld64` writes no `N_OSO` stab, which is the entry that would record an object's path. |
| **Timestamps** | **does not reach an artifact** | Mach-O objects carry no timestamp. `nm -ap` finds no stab entries (`N_OSO` would carry the object's mtime) in any executable. Builds made seconds apart are identical. |
| **`HashMap`/`HashSet` iteration order** | **does not reach an artifact** | Reading: in `tuo-mir` (`print`, `reach`, `mono`, `lower`, `opt/copy_prop`) and both backends' `lower.rs`, every map and set is used for lookups. `copy_prop`'s `known.retain(…)` does not depend on order. The one iteration that reaches output, `ids.iter()` in the LLVM backend's `keep_inspectable_bodies`, is sorted by symbol before it is emitted ("Deterministic module contents"). Probing: separate processes agree on every artifact, and so do in-process compiles, which use fresh keys. The front end (`tuo-resolve`, `tuo-types`) was not read in full; for it, the evidence is the probe alone. |
| **LLVM version** | **does not reach an artifact as text, but decides the code** | No producer string or `.comment` appears in the LLVM objects (`strings -a` is empty). The machine code is LLVM's output, though, so another LLVM can produce different bytes. Since `tuo` links LLVM statically, and the LLVM it links is whatever the build machine's prefix holds (here 22.1.3 behind an `llvm@21` name), two `tuo` binaries built from one commit can embed different LLVMs. Not probed (cross-toolchain). |
| **LLVM module name** (`"tuo_program"`, `tuo-codegen-llvm/src/lib.rs`) and the Cranelift `ObjectBuilder` name (`tuo-codegen-cranelift/src/lib.rs`) | **does not reach an artifact** | Both are constants, and neither appears in the Mach-O objects (`strings -a` finds no `tuo_program`). |
| **Linker and runtime shims** | **reach the executable as inputs, constant per machine** | The shims are compiled once when `tuo` is built (`tuo-cli/build.rs`, `cc -O2 -pthread -c`) and embedded as `PRECOMPILED_RUNTIME`, so they are fixed for one `tuo` binary. A cross-built `tuo` compiles them from C at link time instead, with whatever `cc` is on `PATH`. The linker is the `cc` on `PATH`, and it writes its SDK version (`LC_BUILD_VERSION` `sdk 27.2`) and a minimum OS version (`minos 27.0`, the host's default) into the executable. They are the same for both builds of a pair, which is why the pairs match, but they are inputs that a declared configuration has to name. |

The probe found two more inputs that the issue did not list, both outside the
sources and the compiler version:

- **`MACOSX_DEPLOYMENT_TARGET`.** The LLVM backend reads it to version the
  Apple triple (`apple_versioned_triple`), and `cc` reads it for the
  executable's `minos`. Building `str_builder` with the variable unset and with
  `MACOSX_DEPLOYMENT_TARGET=13.0` gives different executables on **both**
  backends (first difference at byte 1529 for Cranelift and 1609 for LLVM,
  `minos 13.0`). It is an environment variable that changes artifacts, which
  §28's "declared configuration" has to cover.
- **The host CPU.** The LLVM backend's `target_machine` passes
  `get_host_cpu_name()` and `get_host_cpu_features()` for the host triple, so
  an LLVM object depends on the machine's CPU, not just on its triple.
  Cranelift uses the baseline ISA for the triple (`isa::lookup`, no native
  detection). This was not probed, since it is cross-machine.

Neither is a defect: both are deliberate, and each is commented in the code.
Both belong in the configuration surface below.

## Options for content-addressing MIR

### What is hashed

- **(a) The verified, unoptimized MIR**, after `mir::lower` and `verify` and
  before `retain_reachable`. This is what the interpreter runs, so it is what a
  spec means (§27). It is backend-independent and does not change when an
  optimization pass changes.
- **(b) The optimized, monomorphized MIR** the backends consume. It is closer
  to the object code, but its hash changes whenever a pass changes, even when
  no program's meaning did, and it does not exist for the interpreter, which
  keeps generic MIR.
- **Granularity: per function or whole program.** A per-function hash matches
  how the incremental engine already works: it stores a per-function rendered
  MIR string and a body fingerprint. It also lets a spec identity cover just
  the spec's dependency closure. A whole-program hash is one value and is
  simpler for a build artifact, but an edit anywhere changes it, so it cannot
  identify a spec.

### How it is serialized

- **(a) The printed `debug mir` text** (`tuo_mir::print::render`). It exists,
  it is deterministic (this probe and `tests/mir/golden` show it), and it
  omits spans. But it is declared unstable developer output, so a cosmetic
  change to the printer would change every hash. It prints debug local names
  as comments (`let _1: I64; // a`), and it names a function constant by its
  number (`const fn sym99`).
- **(b) A dedicated canonical encoding**: a versioned, tagged byte encoding
  of the MIR data structures, with symbols named by canonical path (and
  instance type arguments, `ident[I64]`) and debug names left out. It is more
  code, but its stability is a contract with an explicit format version, so a
  change to it invalidates identities on purpose, and a change to the printer
  invalidates nothing.

### Which hash

- **(a) FNV-1a, 64-bit**, as `fingerprint` in
  `crates/tuo-compiler/src/incremental.rs` and `BenchTask::digest` in
  `crates/tuo-codegen-bench/src/task.rs`. It is tiny and fast, but it is not
  collision-resistant: a 64-bit digest gives a birthday bound near 2³²
  values, and collisions can be constructed on purpose. That is acceptable
  inside one process, where a collision only means a stale result in one
  session.
- **(b) The in-tree SHA-256** (`crates/tuo-package/src/sha256.rs`, `digest`,
  pinned to the FIPS 180-4 vectors and already trusted for `tdg.lock`
  checksums). It is collision-resistant, so it is safe for identities that
  are persisted, shared between machines, or compared by agents and CI. It is
  slower; the benchmark plan measures by how much. `tuo-package` is at layer
  110, above `tuo-mir`, so using it from MIR means moving the implementation
  to a lower crate, which the dependency-policy guard has to allow.

### What is excluded

- **Spans**: excluded. Moving code or editing a comment must not change an
  identity. Trap messages carry no source location, so spans are not
  observable.
- **Source paths**: excluded. They do not reach any artifact today, and a
  content address must not depend on where a checkout lives.
- **`SymbolId` numbering versus symbol names**: the numbers are excluded and
  the canonical names are hashed. A `SymbolId` is an index the resolver
  assigns, so adding an unrelated item shifts the numbers of everything after
  it. Monomorphized instances get freshly minted IDs (`_tuo_fn_4294967286` in
  an object). Hashing numbers would make every identity depend on unrelated
  code. The object files keep their `tuo_fn_<id>` symbols. That is
  deterministic for the same sources, which is all §28 asks of an artifact.
- **Local naming**: the debug names of locals are excluded, and the local
  indices (`_N`), which lowering assigns structurally, are hashed. Renaming a
  variable does not change what a function means.

### How a spec identity derives from it

A spec's identity is a hash over the encoding version, the hash of the spec's
own lowered MIR, and the hashes of every function in its dependency closure.
The closure is the one the incremental session already computes per spec
(`IncrementalSession::affected_specs`), and the hashes are listed in
canonical-name order. Backend and optimization level do not take part: a spec
runs on the interpreter over unoptimized MIR (§27). The identity changes
exactly when something the spec can execute changes, and an agent can cite a
spec by it.

## Options for the build-configuration surface

What, besides the sources, must be the same for §28 to promise bit-identical
artifacts:

| Input | In or out | Why |
|---|---|---|
| **Compiler version** | **in**, as the identity of the `tuo` binary (its version plus the commit it was built from), not just `0.1.0` | `CARGO_PKG_VERSION` is `0.1.0` for every commit. Every pass, both lowerings, the embedded catalog and the embedded shims come from the binary. |
| **Backend** | **in** | Cranelift and LLVM emit different code for the same MIR. |
| **Optimisation level** | **in**, as its own field | Today `--release` implies LLVM at `default<O2>` and the debug build Cranelift at `opt_level=none`, so it is implied by the backend. A separate field keeps the record right if a backend ever gains a second level. |
| **Target triple** | **in**, together with the **target CPU and features** (LLVM) and the **OS deployment version** (`MACOSX_DEPLOYMENT_TARGET`) | The probe found the last two change artifacts. The CPU is in only for the LLVM backend, which detects it. Cranelift uses the triple's baseline. |
| **`ABI_VERSION`** (`tuo-runtime`, currently 16) | **in** | It is implied by the compiler version, but it is one integer, and it explains a mismatch between two compilers at a glance. |
| **LLVM version** | **in for LLVM artifacts, out for Cranelift and MIR** | It is linked statically, but it is chosen by the machine that built `tuo`, not by the commit, as this probe's 22.1.3-behind-`llvm@21` shows. Cranelift is pinned by `Cargo.lock`, so the compiler version covers it. |
| **Standard-library catalog version** | **out as a field, in through the content** | The catalog is embedded in `tuo` (`include_str!`), and the library functions a program reaches are part of the MIR being hashed. A separate version would only duplicate them. |
| **Package lock (`tdg.lock`)** | **in for package builds**, as the digest of the lock | It names the dependency set and pins each dependency's SHA-256. Hashing the loaded sources covers the content as well, but the lock digest is a cheap identity for the source set. |
| **Linker (`cc`) and runtime shims** | **in for executables, out for objects and MIR** | `cc` is an external tool. Its version and SDK reach the executable (`LC_BUILD_VERSION`). The precompiled shims are covered by the compiler identity. A cross-built `tuo` compiles them at link time, which makes `cc` an input for them too. |
| **Output file name** | **in for executables** | On macOS, `ld64` writes it into `LC_UUID` and the signature identifier. |
| Source paths, output directory, time, hash seeds, other environment variables | **out** | None of them reach an artifact today (above), and §28 forbids them. |

## Recommendation

1. **Content address:** per-function hashes of the **verified, unoptimized
   MIR**, in a **dedicated, versioned canonical encoding** (not the `debug mir`
   text). Symbols are named by canonical path, and spans, source paths,
   `SymbolId` numbers and debug local names are left out. A whole-program
   hash is the hash of the per-function hashes in canonical-name order. The
   optimized MIR is never the identity. A build cache keys on the identity
   plus the configuration, because the configuration fixes the passes.
2. **Hash:** **SHA-256**, using the in-tree implementation moved to a crate
   below `tuo-mir`, for every identity that is persisted or compared outside
   one process. FNV-1a stays where it is, for in-process change detection.
   This holds unless the benchmark plan's gate says otherwise.
3. **Spec identity:** SHA-256 over the encoding version, the spec's own MIR
   hash and its dependency closure's function hashes, in canonical-name order.
4. **Configuration surface:** a recorded **build configuration** with the
   fields marked *in* above: the `tuo` binary's identity, the MIR encoding
   version, `ABI_VERSION`, the backend, the optimisation level, the target
   triple, the target CPU and features (LLVM), the OS deployment version, the
   LLVM version (LLVM artifacts), the linker identity and output file name
   (executables), and the lock digest (package builds). Nothing else may
   change an artifact. A new input is a bug or an amendment to this list.
5. **Regression gate:** `crates/tuo-cli/tests/reproducible_build.rs` stays as
   the on-one-machine §28 gate, and grows a case whenever a new artifact kind
   or input appears.

## Benchmark plan

The cost to measure is hashing against compile time. The place to measure it
is the performance lab's compiler suite, `tuo-bench`'s `lab::compiler`, beside
its cold stages (`measure_cold`, `ColdStage::Check` and the host-injected
`ColdStage::Build`).

1. **Workloads.** `lab::compiler::COLD_AGGREGATE`, the program the cold
   stages already measure. The largest single program in the repository,
   `examples/router/src/main.tuo` (about 1,900 lines). The deepest catalog
   closure, a one-line program calling `std::tls`, which loads the TLS stack
   and the eight catalog modules it depends on.
2. **What is compared.** For each workload, the fastest of nine runs after a
   warm-up, of:
   - cold `check` plus `hir::lower` and `mir::lower`, the work an identity
     needs anyway;
   - the canonical encoding alone, then encoding plus SHA-256, then encoding
     plus FNV-1a, per function and whole program;
   - the printed `debug mir` text plus SHA-256, to see what the dedicated
     encoding costs over the printer;
   - the whole cold `build` on both backends, for scale.
3. **What would change the recommendation.**
   - If encoding plus SHA-256 adds **more than 5% to cold `build`**, or
     **more than 15% to cold `check` + lowering**, on any workload, then the
     identity is computed lazily (only when a spec identity or a cache key is
     asked for), not on every build. If it still costs more than that when
     asked for, SHA-256 gives way to a faster hash with a 128-bit digest.
   - If the dedicated encoding costs **more than twice** the printed text,
     the encoding is simplified before it lands.
   - If per-function hashing costs **more than 1.5×** whole-program hashing,
     the per-function hashes are computed only for spec identities.

Adding these measurements to the lab is follow-up work. This ADR only
describes them.

## Consequences

- §28's guarantee is backed by evidence on one machine and one toolchain, and
  `reproducible_build.rs` keeps it from regressing there. Every artifact,
  backend and location case is asserted, so a leak that appears later fails
  a named case at a byte offset.
- The configuration surface makes two inputs explicit that were implicit:
  `MACOSX_DEPLOYMENT_TARGET` and the LLVM backend's host CPU. Builds that
  must match across machines have to fix both. Whether the LLVM backend
  should default to a baseline CPU, trading speed for cross-machine
  reproducibility, is a separate decision this ADR does not make.
- Follow-up work if the recommendation is accepted:
  1. A canonical, versioned MIR encoding in `tuo-mir`, with golden tests.
  2. Moving SHA-256 from `tuo-package` to a low-layer crate, with the
     dependency-policy guard updated.
  3. Spec identities in `tuo-spec`, exposed through the agent protocol and
     the machine output (an additive protocol change).
  4. Recording the build configuration in `tuo build`'s summary (additive).
  5. The benchmark plan's measurements in `lab::compiler`.
  6. Probes this ADR did not run: cross-machine (Linux CI against macOS),
     package-mode builds, and spec and interpreter results.
  7. On acceptance: `CONSTITUTION.md` §28's mechanisms move from
     Experimental, and Q-0007 is marked resolved.
- Nothing changes for users until those land. This ADR adds a test and no
  behaviour.

## Decisions to approve

1. The MIR content address is a set of **per-function hashes of the verified,
   unoptimized MIR** in a **dedicated, versioned canonical encoding**, not the
   `debug mir` text and not the optimized MIR.
2. The encoding **excludes** spans, source paths, `SymbolId` numbers (symbols
   are named by canonical path) and debug local names.
3. Identities use **SHA-256** (the in-tree implementation, moved below
   `tuo-mir`). FNV-1a stays for in-process change detection. This holds
   unless the benchmark plan's gate fails.
4. A **spec identity** is SHA-256 over the encoding version, the spec's MIR
   hash and its dependency closure's function hashes.
5. The **build configuration** is the list under Recommendation item 4. It
   includes the two inputs this probe found (`MACOSX_DEPLOYMENT_TARGET` and
   the LLVM backend's host CPU) and, for executables, the linker and the
   output file name.
6. `crates/tuo-cli/tests/reproducible_build.rs` is the on-one-machine
   regression gate for §28.
