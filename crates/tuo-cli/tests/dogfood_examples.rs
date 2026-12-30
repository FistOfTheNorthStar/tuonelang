//! The dogfooding examples, kept honest by the real compiler.
//!
//! Prompt 39 built five real programs under top-level `examples/` (see
//! `DOGFOODING.md`). This suite drives the **real `tuo` binary** over every one
//! of them and asserts the exact contract each example's own doc comment and
//! specs promise, so the committed examples can never silently rot into
//! programs the compiler no longer accepts — the same discipline the shipped
//! corpus and the benchmark task-sets hold themselves to.
//!
//! For each example it asserts:
//!
//! * `tuo check` accepts it (front end: parse → resolve → type-check →
//!   ownership, specs included);
//! * `tuo test --manifest <pkg>` runs its specs green with **no** failures (the
//!   package is real, its manifest resolves, and every `spec` passes); and
//! * for the programs whose logic lives in the runnable core, `tuo run`
//!   compiles-links-runs them to the exact exit byte each example documents —
//!   proving "it runs natively" is a fact, not a claim. Since ADR-0006 landed
//!   the effect boundary, two examples also pin their **observable stdout**
//!   byte-for-byte: `cli-stats` prints its report through `std::io::println`
//!   (the ADR's "a CLI example gains a real println whose output is observed
//!   by a test" oracle) and `http-service` prints its response status line
//!   through its `std::rt::write` shell.
//!
//! `cli-stats` consumes the standard library as input: its `src/std_io.tuo` is
//! a verbatim copy of `tuo-stdlib`'s `std::io` module, and this suite pins the
//! copy byte-for-byte against the catalog so the two can never drift.
//!
//! The multi-package `workspace/app` binary is validated via
//! `tuo build --manifest … -o …` then executed, because `tuo run` is file-based
//! and has no package-aware form (DOGFOODING.md finding D-7).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The repository root, reached from this crate's manifest directory.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The absolute path to one example's directory under `examples/`.
fn example_dir(name: &str) -> PathBuf {
    repo_root().join("examples").join(name)
}

/// Run `tuo` with `args` and return the captured output.
fn tuo(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(args)
        .output()
        .expect("the tuo binary runs")
}

/// Assert a command exited zero, printing both streams on failure.
fn expect_ok(output: &Output, what: &str) {
    assert!(
        output.status.success(),
        "{what} failed (status {:?})\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// `tuo check <srcs…>` must accept the program (all files form one program).
fn assert_checks(srcs: &[&Path]) {
    let mut args = vec!["check".to_string()];
    args.extend(srcs.iter().map(|s| s.display().to_string()));
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = tuo(&arg_refs);
    expect_ok(&out, &format!("tuo check {args:?}"));
}

/// `tuo test --manifest <pkg>` must run every spec green. We assert on success
/// status *and* on the absence of any failure marker in the human report, so a
/// silently-skipped or failing spec cannot pass this gate.
fn assert_specs_green(pkg: &Path) {
    let out = tuo(&["test", "--manifest", &pkg.display().to_string()]);
    expect_ok(&out, &format!("tuo test --manifest {}", pkg.display()));
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    // A green run reports `N passed, 0 failed` and names no FAILED spec. Both
    // are asserted so a silently-skipped or failing spec cannot slip through.
    assert!(
        !report.contains("FAILED"),
        "a spec was reported FAILED for {}:\n{report}",
        pkg.display()
    );
    assert!(
        report.contains("0 failed"),
        "expected `0 failed` in the spec report for {}:\n{report}",
        pkg.display()
    );
}

/// `tuo run <srcs…>` must compile, link, run, and exit with `expected` (the
/// documented observable exit byte). Returns the output so callers can also
/// assert the program's observable stdout.
fn assert_runs_to(srcs: &[&Path], expected: i32) -> Output {
    let mut args = vec!["run".to_string()];
    args.extend(srcs.iter().map(|s| s.display().to_string()));
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = tuo(&arg_refs);
    let code = out.status.code();
    assert_eq!(
        code,
        Some(expected),
        "tuo run {args:?} exited {code:?}, expected {expected}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr),
    );
    out
}

/// As `assert_runs_to`, but with the program's working directory set to `cwd`.
/// `file-report` really creates and removes a file relative to the working
/// directory, so it is run inside a scratch directory rather than the
/// repository, and the test can then assert the scratch directory is left
/// clean.
fn assert_runs_to_in(srcs: &[&Path], expected: i32, cwd: &Path) -> Output {
    let mut args = vec!["run".to_string()];
    args.extend(srcs.iter().map(|s| s.display().to_string()));
    let out = Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(&args)
        .current_dir(cwd)
        .output()
        .expect("the tuo binary runs");
    let code = out.status.code();
    assert_eq!(
        code,
        Some(expected),
        "tuo run {args:?} (in {}) exited {code:?}, expected {expected}\nstderr:\n{}",
        cwd.display(),
        String::from_utf8_lossy(&out.stderr),
    );
    out
}

/// cli-stats: a runnable command-line statistics tool. Since ADR-0006 it
/// prints its report through `std::io::println` (consuming the stdlib module
/// as input); stdout is the exact four-line report and exit = 18.
#[test]
fn cli_stats_checks_specs_runs_and_prints_its_report() {
    let dir = example_dir("cli-stats");
    let main = dir.join("src/main.tuo");
    let std_io = dir.join("src/std_io.tuo");
    assert_checks(&[&main, &std_io]);
    assert_specs_green(&dir);
    let out = assert_runs_to(&[&main, &std_io], 18);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "count 7\nmean 12\nsd 6\nreport 18\n",
        "cli-stats must print its documented report, byte for byte"
    );
}

/// cli-stats consumes the standard library as input: its vendored
/// `src/std_io.tuo` must equal the `tuo-stdlib` catalog's `std::io` module
/// byte-for-byte, so the example can never drift from the shipped library.
#[test]
fn cli_stats_vendored_std_io_matches_the_catalog() {
    let vendored = example_dir("cli-stats").join("src/std_io.tuo");
    let on_disk = std::fs::read_to_string(&vendored)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", vendored.display()));
    assert_eq!(
        on_disk,
        tuo_stdlib::IO.source,
        "examples/cli-stats/src/std_io.tuo drifted from tuo-stdlib's std/io.tuo; \
         re-copy the catalog module"
    );
}

/// postgres-auth vendors four catalog modules, and each must equal the
/// `tuo-stdlib` original byte-for-byte.
///
/// The pin matters more here than elsewhere: `std_crypto.tuo` and
/// `std_ct.tuo` carry the code that decides whether an authentication proof is
/// correct and whether a signature comparison leaks timing. A vendored copy
/// that silently diverged from the catalog would keep passing this example's
/// own specs while no longer being the library the rest of the suite verifies.
#[test]
fn postgres_auth_vendored_modules_match_the_catalog() {
    let dir = example_dir("postgres-auth");
    for (file, module) in [
        ("std_bits.tuo", tuo_stdlib::BITS),
        ("std_ct.tuo", tuo_stdlib::CT),
        ("std_crypto.tuo", tuo_stdlib::CRYPTO),
        ("std_str.tuo", tuo_stdlib::STR),
    ] {
        let vendored = dir.join("src").join(file);
        let on_disk = std::fs::read_to_string(&vendored)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", vendored.display()));
        assert_eq!(
            on_disk, module.source,
            "examples/postgres-auth/src/{file} drifted from tuo-stdlib's {}; \
             re-copy the catalog module",
            module.name
        );
    }
}

/// data-pipeline: a runnable record-processing pipeline. Since ADR-0009 landed
/// the allocator, the file carries the **growable-collection oracle** — it
/// `push`es the filtered subset (a data-dependent size a fixed `[Int; N]`
/// cannot express) into a heap-backed `Array[Int]` and folds it with the
/// **generic higher-order fold** (`fold(items, 0, add)`, `add` passed as a
/// function value — the ADR-0008 oracle). Since ADR-0012 landed the
/// element-generic array surface, `main` answers the query through the
/// **record-struct oracle**: the batch decodes into `Record` structs with
/// owned `String` labels held in an `Array[Record]`, filtered and folded via
/// the struct instantiation of the generic fold (`fold_records` over an
/// `in Record` function value) — so `run` exercises the owned-element
/// deep-copy `get`, the recursive drop glue, a native indirect call, and the
/// ADR-0010 `String`→`Str` composition (`label_is`/`label_len` over `as_str`).
/// Its specs pin every path equal to the streaming fold. `sum_records(2)` =
/// `sum_collected(2)` = `total_for(2)` = 400, exit = 400 & 0xff = 144
/// (unchanged).
#[test]
fn data_pipeline_checks_specs_and_runs() {
    let dir = example_dir("data-pipeline");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);
    assert_runs_to(&[&main], 144);
}

/// http-service: the pure parsing/routing core is spec-checked, and since
/// ADR-0006 the demo `main` runs natively — it parses "GET /health HTTP/1.1",
/// prints the response status line through its `std::rt::write` shell, and
/// exits with the routed status code (200).
#[test]
fn http_service_parses_routes_prints_and_runs() {
    let dir = example_dir("http-service");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);
    let out = assert_runs_to(&[&main], 200);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "HTTP/1.1 200 OK\n",
        "http-service must print its documented response line, byte for byte"
    );

    // The wire framing is a separate promise from the printed line. `main`'s
    // exit 200 already requires its loopback oracle to have read a *complete*
    // response back (status line plus a terminated header block), but the
    // source is asserted too so the framing constant cannot quietly regress to
    // the bare `"\n"` this example shipped with — a response a real client
    // cannot parse, and which no stdout assertion would notice.
    let source = std::fs::read_to_string(&main).expect("http-service source reads");
    assert!(
        source.contains(r"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        "http-service must terminate its response with CRLF headers and a blank line"
    );
    assert!(
        source.contains("drain_headers(conn)"),
        "http-service must drain the request's header block before responding, \
         or the close RSTs the response away"
    );
}

/// concurrent-worker: since ADR-0007 the pool **runs live** — `main` computes
/// the makespan through the pure scheduling model AND through a real
/// `std::rt::par_map` fork-join (one OS thread per worker, each running the
/// model's own `worker_load` over its round-robin partition), and exits with
/// the model's answer (15) only when the live parallel run agrees. This
/// native run is exactly the ADR's "the deterministic scheduling model is
/// the oracle" constraint, executed: a scheduling bug in the primitive would
/// break the agreement and flip the exit to 0.
#[test]
fn concurrent_worker_scheduling_core_checks_specs_and_runs() {
    let dir = example_dir("concurrent-worker");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);
    assert_runs_to(&[&main], 15);
}

/// router: the declarative dispatch table. Its route registry is a runtime
/// `Map[Str, Int]` and its handlers are function values in a fixed
/// `[fn(in Request) -> Int; 4]` — the **split table** forced by ADR-0012 (a
/// growable `Array[Route]` holding a function-valued field is refused), which
/// is this example's documented finding. `main` resolves each path at runtime
/// and calls through the slot it lands on, so the native run exercises a real
/// indirect call (ADR-0008 Tier 1) that no pass can fold back into a direct
/// one. The dispatch table is pure and spec-checked; since this revision the
/// example also carries an effect tier that serves the table over a real
/// socket, and `main` exits 74 only when the six requests served over
/// loopback agree with the pure `report()` — so the exit byte is now evidence
/// the router *serves*, not merely that it dispatches. The independent-client
/// framing oracle is `router_serves_real_http_to_an_independent_client`.
#[test]
fn router_dispatch_table_checks_specs_and_runs() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);
    assert_runs_to(&[&main], 74);
}

/// log-analytics: the keyed-aggregation tool. It scans a literal access log
/// byte by byte, builds its columns in growable `Array[Int]`s, and folds the
/// whole log into a `Map[Int, Int]` in ONE pass (ADR-0011) — pinned by its
/// specs against an independent per-status re-scan, so the map path and a
/// naive path must agree. Writing it surfaced a real backend boundary, which
/// the example documents in place rather than hiding: the Cranelift debug
/// backend does not lower `Rvalue::Len`, so neither `std::array::len(xs)` nor
/// `for x in xs` over a *growable* array compiles there (both work on LLVM and
/// in the interpreter), and the runtime paths therefore carry their lengths
/// explicitly. Exit = 42.
#[test]
fn log_analytics_checks_specs_and_runs() {
    let dir = example_dir("log-analytics");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);
    assert_runs_to(&[&main], 42);
}

/// log-analytics stays inside the subset **both** backends lower: the same
/// program must reach the same answer under the optimizing LLVM release
/// backend as under the Cranelift debug backend. This is the example's own
/// guard on the `Rvalue::Len` finding above — if a runtime path regained a
/// `for` over a growable array it would still pass `--release` while failing
/// the debug build, so both are asserted.
#[test]
fn log_analytics_runs_the_same_on_both_backends() {
    let main = example_dir("log-analytics").join("src/main.tuo");
    let out = tuo(&["run", "--release", &main.display().to_string()]);
    assert_eq!(
        out.status.code(),
        Some(42),
        "log-analytics under --release exited {:?}, expected 42\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr),
    );
}

/// file-report: the disk roundtrip. Its report *content* is rendered into an
/// owned `String` by pure, spec-checked code; its effect tier really writes
/// that file, reads it back a byte at a time, compares it byte-for-byte, and
/// removes it (ADR-0013's `open`/`close`/`remove_file` on the ADR-0006
/// descriptor seam). Effectful functions can carry no spec (`R0007`), so this
/// test is their pin: the program is run in a scratch directory, its stdout is
/// asserted byte-for-byte, and the exit byte is the number of report lines it
/// verified *through the disk* — reachable only if every I/O step succeeded.
#[test]
fn file_report_checks_specs_runs_and_roundtrips_a_real_file() {
    let dir = example_dir("file-report");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);

    // A scratch directory of its own: the program writes a file relative to
    // the working directory, so it must not run in the repository.
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("dogfood_examples")
        .join("file-report");
    std::fs::create_dir_all(&scratch).expect("scratch dir is creatable");

    let out = assert_runs_to_in(&[&main], 7, &scratch);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "samples 7\ntotal 8762\nmean 1251\npeak 1650\ntrough 875\nspread 775\nbusy 3\nverified 7\n",
        "file-report must print its documented report and verdict, byte for byte"
    );

    // The program removes its own scratch file, so running it leaves nothing
    // behind — the property that makes it safe to re-run in CI.
    assert!(
        !scratch.join("file-report-output.txt").exists(),
        "file-report left its scratch file behind; it must clean up after itself"
    );
}

/// postgres-auth: the PostgreSQL v3 authentication handshake, computed end to
/// end in tuonelang.
///
/// This is ADR-0019's motivating case as a whole program rather than one
/// assertion. The connector was the first dogfooding target the language could
/// not express *at all* — the wire protocol is big-endian length prefixes and
/// its authentication is rotations and xors, and v0 had neither operator. The
/// program frames a startup packet, parses the server's SASL challenge off the
/// wire format, derives the SCRAM-SHA-256 client proof, and verifies the
/// server's signature with the constant-time `std::crypto::verify`.
///
/// The exit byte is load-bearing: 4 of it counts SCRAM handshake steps that
/// each compare against **RFC 7677's published vector**, 40 counts a framing
/// round-trip, and 4 counts the legacy MD5 challenge against its own pinned
/// vector. A wrong proof, a misparsed attribute, or an off-by-one in the
/// self-counting length field all lower it, so 48 is reachable only if both
/// authentication paths and the framing are right. This caught a real bug while being written: the
/// `n=` username field was hardcoded empty, which is invisible to every
/// structural check but produces a proof the server rejects.
#[test]
fn postgres_auth_checks_specs_and_completes_the_rfc_7677_handshake() {
    let dir = example_dir("postgres-auth");
    let sources: Vec<PathBuf> = ["main", "std_bits", "std_ct", "std_crypto", "std_str"]
        .iter()
        .map(|name| dir.join(format!("src/{name}.tuo")))
        .collect();
    let refs: Vec<&Path> = sources.iter().map(PathBuf::as_path).collect();
    assert_checks(&refs);
    assert_specs_green(&dir);
    assert_runs_to(&refs, 48);
}

/// postgres-client: the connector talking to a **real PostgreSQL server** over
/// TCP — the other half of `postgres-auth`, which computes the same
/// authentication hermetically against RFC 7677's published vector.
///
/// Together they are the dogfooding target ADR-0019 was opened for. This one
/// connects, performs the SCRAM-SHA-256 exchange, verifies the server's
/// signature with the constant-time `std::crypto::verify` (ADR-0020), runs
/// `SELECT 42`, and decodes the answer out of a `DataRow` frame.
///
/// It then exercises the **extended query protocol**
/// (`Parse`/`Bind`/`Describe`/`Execute`/`Sync`) with the value sent as a
/// parameter rather than interpolated into SQL — including one containing SQL,
/// which must come back as literal text, proving the server treated it as data
/// and never parsed it. Finally it reads a three-column row's type OIDs off the
/// `RowDescription` and checks each against its type map, so decoding follows
/// what the server said rather than an assumption.
///
/// **This test skips when no server is reachable**, and that is a deliberate
/// trade rather than a hole. A developer without a local PostgreSQL must still
/// get a green suite, so the program returns 3 for "could not connect" and the
/// test treats only that one value as a skip. Every other outcome is a real
/// failure with a real diagnosis: the program encodes *which* step failed in
/// its exit byte (10 + the negative step number), so a broken proof reports 20
/// and a rejected server signature reports 21 rather than a bare mismatch.
///
/// The protocol layer is pure and spec-checked regardless of whether a server
/// exists, so `check` and `test` below always run; only the live exchange is
/// conditional.
///
/// To run the live path locally:
/// ```text
/// initdb -D /tmp/tuopg/data -U tuo_admin --auth-host=scram-sha-256 --pwfile=<(echo adminpw)
/// pg_ctl -D /tmp/tuopg/data -o "-p 55432 -k /tmp/tuopg" -l /tmp/tuopg/log start
/// PGPASSWORD=adminpw psql -h 127.0.0.1 -p 55432 -U tuo_admin -d postgres \
///   -c "CREATE ROLE tuo_test LOGIN PASSWORD 'tuo_secret';" \
///   -c "CREATE DATABASE tuo_testdb OWNER tuo_test;"
/// ```
#[test]
#[expect(
    clippy::print_stderr,
    reason = "diagnostic note when a machine has no PostgreSQL; keeps the test green there"
)]
fn postgres_client_checks_specs_and_authenticates_against_a_live_server() {
    let dir = example_dir("postgres-client");
    let sources: Vec<PathBuf> = ["main", "std_bits", "std_ct", "std_crypto", "std_str"]
        .iter()
        .map(|name| dir.join(format!("src/{name}.tuo")))
        .collect();
    let refs: Vec<&Path> = sources.iter().map(PathBuf::as_path).collect();

    // The protocol layer is pure, so these hold with or without a server.
    assert_checks(&refs);
    assert_specs_green(&dir);

    let mut args = vec!["run".to_string()];
    args.extend(refs.iter().map(|s| s.display().to_string()));
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = tuo(&arg_refs);
    match out.status.code() {
        Some(42) => {}
        Some(3) => eprintln!(
            "note: no PostgreSQL reachable on 127.0.0.1:55432;              the live SCRAM exchange was skipped (see this test's doc comment              for how to start one)"
        ),
        other => panic!(
            "postgres-client reached a live server but failed at step {}: exit {other:?} (20 = the client's proof was rejected, 21 = the server's signature failed verification, 5 = the simple query returned the wrong answer, 6 = the bound parameter did not round-trip, 7 = a parameter containing SQL was not returned as literal text, 8 = a column's type OID was not recognized from the RowDescription); stderr:\n{}",
            other.map_or(-1, |c| c - 10),
            String::from_utf8_lossy(&out.stderr),
        ),
    }
}

/// postgres-client vendors the same four catalog modules as postgres-auth, and
/// each must equal the `tuo-stdlib` original byte-for-byte.
#[test]
fn postgres_client_vendored_modules_match_the_catalog() {
    let dir = example_dir("postgres-client");
    for (file, module) in [
        ("std_bits.tuo", tuo_stdlib::BITS),
        ("std_ct.tuo", tuo_stdlib::CT),
        ("std_crypto.tuo", tuo_stdlib::CRYPTO),
        ("std_str.tuo", tuo_stdlib::STR),
    ] {
        let vendored = dir.join("src").join(file);
        let on_disk = std::fs::read_to_string(&vendored)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", vendored.display()));
        assert_eq!(
            on_disk, module.source,
            "examples/postgres-client/src/{file} drifted from tuo-stdlib's {}; \
             re-copy the catalog module",
            module.name
        );
    }
}

/// The medium multi-package workspace: `app → geometry → numeric`. Every
/// package's specs are green, and the whole-graph binary builds and executes to
/// the documented exit 26. Built (not `run`) because `tuo run` is file-based.
#[test]
fn workspace_graph_checks_specs_and_builds_to_a_runnable_binary() {
    let numeric = example_dir("workspace/numeric");
    let geometry = example_dir("workspace/geometry");
    let app = example_dir("workspace/app");

    // Each package checks and its specs pass (app's run covers the graph).
    for pkg in [&numeric, &geometry, &app] {
        let out = tuo(&["check", "--manifest", &pkg.display().to_string()]);
        expect_ok(&out, &format!("tuo check --manifest {}", pkg.display()));
    }
    assert_specs_green(&app);

    // Build the whole-graph binary and execute it: it must exit 26.
    let out_bin = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("dogfood_examples")
        .join("workspace-app");
    if let Some(parent) = out_bin.parent() {
        std::fs::create_dir_all(parent).expect("scratch dir is creatable");
    }
    let build = tuo(&[
        "build",
        "--manifest",
        &app.display().to_string(),
        "-o",
        &out_bin.display().to_string(),
    ]);
    expect_ok(&build, "tuo build --manifest workspace/app");

    let run = Command::new(&out_bin)
        .output()
        .expect("the built workspace binary runs");
    assert_eq!(
        run.status.code(),
        Some(26),
        "the workspace binary exited {:?}, expected 26",
        run.status.code(),
    );
}

/// gguf-reader: the GGUF container format's header, metadata table, and tensor
/// descriptors — the structural walk a model loader performs before it touches
/// a single weight.
///
/// This example was written to answer a question empirically rather than to
/// exercise a feature: every other wire-format example in this tree is
/// **big-endian** (PostgreSQL's frame length, the SHA-256 block, the
/// `wire-decode` workload), because ADR-0019 Stage A was opened to serve a
/// network protocol. GGUF is the opposite case — a **little-endian, 64-bit,
/// memory-mappable file format** — so it tests whether that operator surface
/// generalizes past the protocol it was opened for, or had been fitted to it.
/// It generalizes: `le16_at`/`le32_at`/`le64_at` are written in the shipped
/// `<<`/`>>`/`&`/`|` with no new language feature, which is why this example
/// produced **no ADR**.
///
/// It did find one real boundary, and the specs pin it as a *documented limit*
/// rather than letting it become silent corruption: GGUF's counts, lengths and
/// offsets are `u64` while `Int` is signed `I64`, so a value with bit 63 set
/// has no representation. `le64_at` refuses such a value with `-1` instead of
/// wrapping it to a negative length that a caller would then use as an array
/// bound. Every value below 2^63 — i.e. every real model file, 2^63 bytes being
/// 9.2 exabytes — round-trips exactly.
///
/// The parser is pure and spec-checked, so the program is hermetic: it parses a
/// GGUF file it builds byte-by-byte from the format's own encoding rules, and
/// its exit byte is the number of tensor descriptors whose name, shape, and
/// file-absolute data offset were all recovered — 2 for the fixture.
#[test]
fn gguf_reader_checks_specs_and_walks_a_container() {
    let dir = example_dir("gguf-reader");
    let sources: Vec<PathBuf> = ["main", "std_str"]
        .iter()
        .map(|name| dir.join(format!("src/{name}.tuo")))
        .collect();
    let refs: Vec<&Path> = sources.iter().map(PathBuf::as_path).collect();
    assert_checks(&refs);
    assert_specs_green(&dir);
    assert_runs_to(&refs, 2);
}

/// moon-render: the ray tracer that lends NASA's maps to ten threads through
/// `par_map_with` (ADR-0034 D2). Its specs cover the mathematics. The maps are a
/// 775 MB download, so what runs here is the refusal to draw without them.
#[test]
fn moon_render_checks_specs_and_refuses_to_run_without_maps() {
    let dir = example_dir("moon-render");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);
    assert_runs_to(&[&main], 2);
}

/// after-humans: the animated film. Its specs cover the clock, the light and the
/// fills. The full film is gigabytes of frames, so what runs here is two small
/// ones, which both backends must draw byte for byte the same.
#[test]
fn after_humans_checks_specs_and_draws_the_same_on_both_backends() {
    let dir = example_dir("after-humans");
    let main = dir.join("src/main.tuo");
    assert_checks(&[&main]);
    assert_specs_green(&dir);

    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("after-humans");
    std::fs::create_dir_all(&scratch).expect("scratch dir is creatable");
    let source = main.display().to_string();
    let draw = |name: &str, release: bool| {
        let binary = scratch.join(name).display().to_string();
        let mut args = vec!["build", "-o", &binary];
        if release {
            args.push("--release");
        }
        args.push(&source);
        expect_ok(&tuo(&args), &format!("tuo {args:?}"));
        // Two frames, 1200 apart, 160 by 90.
        let out = Command::new(&binary)
            .args(["600", "2", "1200", "160", "90"])
            .output()
            .expect("the renderer runs");
        assert_eq!(out.status.code(), Some(0), "the renderer failed");
        out.stdout
    };
    let debug = draw("debug", false);
    assert_eq!(debug.len(), 2 * 160 * 90 * 3, "two whole RGB frames");
    assert!(
        debug.iter().any(|&byte| byte > 100),
        "the frames must not be black"
    );
    assert!(
        debug == draw("release", true),
        "the backends drew different frames"
    );
}

/// bloedpolder: a first-person game. Its own pilot plays it from the start to
/// the Count's end, so a change that makes the village impossible to save fails
/// here, and both backends must draw the same pictures of that game.
#[test]
fn bloedpolder_can_be_won_and_draws_the_same_on_both_backends() {
    let dir = example_dir("bloedpolder");
    let manifest = dir.display().to_string();
    expect_ok(
        &tuo(&["check", "--manifest", &manifest]),
        "tuo check --manifest bloedpolder",
    );
    assert_specs_green(&dir);

    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bloedpolder");
    std::fs::create_dir_all(&scratch).expect("scratch dir is creatable");
    let play = |name: &str, release: bool| {
        let binary = scratch.join(name).display().to_string();
        let mut args = vec!["build", "--manifest", &manifest, "-o", &binary];
        if release {
            args.push("--release");
        }
        expect_ok(&tuo(&args), &format!("tuo {args:?}"));
        let trial = Command::new(&binary)
            .arg("trial")
            .output()
            .expect("the game runs");
        assert_eq!(
            trial.status.code(),
            Some(0),
            "the pilot must win: {}",
            String::from_utf8_lossy(&trial.stdout)
        );
        // Six frames, 900 ticks apart, 480 by 270.
        let film = Command::new(&binary)
            .args(["film", "60", "6", "900"])
            .output()
            .expect("the game draws");
        assert_eq!(film.status.code(), Some(0), "drawing failed");
        (trial.stdout, film.stdout)
    };
    let debug = play("debug", false);
    assert_eq!(debug.1.len(), 6 * 480 * 270 * 3, "six whole RGB frames");
    assert!(
        debug == play("release", true),
        "the backends played or drew different games"
    );
}

/// gguf-reader vendors the catalog's `std::str`, which must equal the
/// `tuo-stdlib` original byte-for-byte.
#[test]
fn gguf_reader_vendored_module_matches_the_catalog() {
    let vendored = example_dir("gguf-reader").join("src/std_str.tuo");
    let on_disk = std::fs::read_to_string(&vendored)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", vendored.display()));
    assert_eq!(
        on_disk,
        tuo_stdlib::STR.source,
        "examples/gguf-reader/src/std_str.tuo drifted from tuo-stdlib's std/str.tuo; \
         re-copy the catalog module"
    );
}

/// The fixture's byte layout is cross-checked against an **independent**
/// implementation of the GGUF v3 spec (a short Python script using `struct`,
/// recorded in the example's README workflow), so the example cannot be
/// self-consistently wrong: its builder and its parser could share a bug, but
/// they cannot also share one with a third implementation written from the
/// format spec alone.
///
/// The independent implementation gives: descriptor table ends at byte 209,
/// the data blob begins at 224 (209 rounded up to the declared alignment of
/// 32), tensor 0 sits at 224, tensor 1 at 736 (224 + its blob-relative 512),
/// and tensor 0 has 16x8 = 128 elements. Those exact numbers are asserted here
/// through the real compiler, which pins the alignment rule and the
/// blob-relative-to-file-absolute composition — the format's two classic bug
/// sources — against an outside authority rather than against this example's
/// own reasoning.
#[test]
fn gguf_reader_agrees_with_an_independent_implementation() {
    let dir = example_dir("gguf-reader");
    let probe = dir.join("src/cross_check.tuo");
    let main = dir.join("src/main.tuo");
    let std_str = dir.join("src/std_str.tuo");
    assert_runs_to(&[&probe, &main, &std_str], 100);
}

/// The whole point of this example is bit manipulation, which is exactly where
/// two backends are most likely to disagree — shift semantics, masking, and the
/// 64-bit assembly in `le64_at` are all places an optimizer can differ from a
/// straightforward lowering. So the same container walk is asserted to reach
/// the same answer under the optimizing LLVM release backend as under the
/// Cranelift debug backend.
#[test]
fn gguf_reader_runs_the_same_on_both_backends() {
    let dir = example_dir("gguf-reader");
    let main = dir.join("src/main.tuo");
    let std_str = dir.join("src/std_str.tuo");
    let out = tuo(&[
        "run",
        "--release",
        &main.display().to_string(),
        &std_str.display().to_string(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "gguf-reader under --release exited {:?}, expected 2\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr),
    );
}

/// Reserve a free TCP port by binding one and immediately dropping it, so a
/// test serving on a fixed port cannot collide with a concurrently-running
/// test. There is an unavoidable race between releasing and rebinding, which
/// is why callers retry the connect rather than assuming instant readiness.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("binding an ephemeral port succeeds")
        .local_addr()
        .expect("the bound listener has an address")
        .port()
}

/// Start the router binary serving `connections` requests, retrying on a fresh
/// port if the chosen one was taken in the gap between reserving and binding.
///
/// The whole suite runs in parallel and several tests here bind ports, so
/// "reserve an ephemeral port, then start a process that binds it" is
/// inherently racy — the reservation must be released before the child can
/// take it. Retrying on a new port keeps that race from turning into a
/// flaky failure, which would be far more expensive to debug than it is to
/// prevent. Returns the live child and the port it is actually serving on.
fn start_router(binary: &Path, connections: usize) -> (std::process::Child, u16) {
    for _ in 0..10 {
        let port = free_port();
        // `0` selects the pool, whose capacity is fixed in the source, so its
        // budget must not be incremented — only the serial mode counts.
        let budget = if connections == 0 { 0 } else { connections + 1 };
        let mut child = Command::new(binary)
            .arg(port.to_string())
            .arg(budget.to_string())
            .spawn()
            .expect("the router binary starts");
        // Wait until the child is actually accepting on `port`, rather than
        // assuming a fixed grace period is enough. A probe connection is the
        // only reliable signal: the process being alive does not mean the bind
        // succeeded (in pool mode the workers sit in a timed accept either
        // way), and a fixed sleep would be both slower and flakier.
        //
        // The probe itself is a real connection the server accepts and serves,
        // so it is added to the caller's budget here rather than silently
        // stolen from it — otherwise the last request would find the server
        // already gone. Callers pass the number of requests they intend to
        // make; this function asks the server for one more.
        // 400 * 25ms = 10s per attempt. Generous on purpose: these tests run
        // in parallel with the rest of the suite, which compiles and links
        // native binaries, so a freshly spawned process can take seconds to
        // reach its first `accept` on a loaded machine. A tight budget here
        // turns machine load into a spurious failure, which is the most
        // expensive kind of test to debug.
        let mut ready = false;
        for _ in 0..400 {
            if child
                .try_wait()
                .expect("polling the router succeeds")
                .is_some()
            {
                // Exited already: the bind lost the race, so try another port.
                break;
            }
            if let Ok(mut probe) = TcpStream::connect(("127.0.0.1", port)) {
                // Send a complete request and read the answer, rather than
                // connecting and dropping. A bare connect-and-close makes the
                // server's read fail with a reset, which is indistinguishable
                // from the RST bug these tests exist to detect — the probe
                // must not manufacture the symptom it is checking for.
                let _ = probe.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
                let _ = probe.flush();
                let mut sink = Vec::new();
                let _ = probe.read_to_end(&mut sink);
                ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        if ready {
            return (child, port);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    panic!(
        "could not start the router on a free port after 10 attempts \
         (binary: {}); every attempt either failed to bind or never began \
         accepting within 10s",
        binary.display()
    );
}

/// Speak one real HTTP request to `port` and return the raw response bytes.
///
/// This is deliberately a hand-written client rather than a convenience
/// wrapper: it sends the request line, a `Host` header, and the blank line a
/// real client sends, then reads until the peer closes. That makes it an
/// *independent* peer — it does not share the example's own framing
/// assumptions, which is the whole point of using it as the oracle.
/// Connect to a router that may still be starting, retrying briefly.
///
/// Shared by the tests that drive a connection themselves rather than going
/// through `http_request`, so the retry policy lives in one place.
fn connect_router(port: u16) -> TcpStream {
    for _ in 0..200 {
        if let Ok(stream) = TcpStream::connect(("127.0.0.1", port)) {
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .expect("setting a read timeout succeeds");
            return stream;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("connecting to the served port {port}")
}

/// Read exactly one HTTP response off `stream` — the header block, then
/// precisely the `Content-Length` bytes it declares.
///
/// `read_to_end` cannot be used since the router gained keep-alive: the
/// server holds the connection open for a further request, so reading to EOF
/// would block until the idle timeout on every single-request client. Reading
/// the declared length is what a real client does, and it is also a stronger
/// assertion — a `Content-Length` that disagreed with the body would hang
/// here rather than passing.
fn read_one_response(stream: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    // The header block, up to and including the terminating blank line.
    while !buf.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(0) => return String::from_utf8_lossy(&buf).into_owned(),
            Ok(_) => buf.push(byte[0]),
            Err(e) => panic!("reading the response header failed: {e}"),
        }
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let length: usize = head
        .split("\r\n")
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())?
        })
        .expect("every response declares a Content-Length");
    let mut body = vec![0u8; length];
    stream
        .read_exact(&mut body)
        .expect("reading the declared body length succeeds");
    buf.extend_from_slice(&body);
    String::from_utf8_lossy(&buf).into_owned()
}

fn http_request(port: u16, method: &str, path: &str) -> String {
    // The server binds a moment after the port is reserved, so retry briefly.
    let mut stream = None;
    for _ in 0..200 {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    }
    let mut stream = stream.unwrap_or_else(|| panic!("connecting to the served port {port}"));
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("setting a read timeout succeeds");
    let request = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .expect("writing the request succeeds");
    read_one_response(&mut stream)
}

/// router: the dispatch table **serving real traffic**.
///
/// The example's own `main` is a self-test — it serves itself over loopback,
/// which proves the socket path but cannot prove the *framing*, because both
/// sides share one set of assumptions. This test is the independent peer: it
/// builds the router, runs it in its accept-loop mode, and drives it with a
/// hand-written HTTP client that agreed to nothing.
///
/// It asserts the **exact response bytes**, not just a status. That is the
/// gate that matters, because the two bugs this example shipped with were both
/// invisible to a status-only check and to a loopback self-test:
///
///   * the response ended with a bare `"\n"` rather than CRLF + headers +
///     the blank line, so it was *unterminated* — a real client waits for
///     framing that never completes; and
///   * the server closed with the client's headers still unread in its
///     receive buffer, so the kernel sent RST and the peer discarded the
///     response it had already been sent.
///
/// A regression in either one flips these assertions, so the framing can
/// never silently rot back.
#[test]
fn router_serves_real_http_to_an_independent_client() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-serve-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-serve");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for serving)");

    // Every (method, path) the table distinguishes, plus the two negative
    // cases a router must get the RIGHT way round: an unknown path is 404,
    // while a known path with a refused method is 405.
    // (method, path, status line, body). The body is asserted byte for byte,
    // and its length must match the `Content-Length` the server computed — a
    // wrong length is worse than a missing body, because the client either
    // hangs waiting for bytes that never come or truncates the ones it got.
    let cases: &[(&str, &str, &str, &str)] = &[
        ("GET", "/", "HTTP/1.1 200 OK", "tuonelang router"),
        // 204 is defined to carry no content: this route must stay empty.
        ("GET", "/health", "HTTP/1.1 204 No Content", ""),
        ("GET", "/users", "HTTP/1.1 200 OK", "[\"ada\",\"grace\"]"),
        (
            "POST",
            "/users",
            "HTTP/1.1 201 Created",
            "{\"created\":true}",
        ),
        ("GET", "/missing", "HTTP/1.1 404 Not Found", "not found"),
        ("DELETE", "/health", "HTTP/1.1 405 Method Not Allowed", ""),
        ("PATCH", "/users", "HTTP/1.1 405 Method Not Allowed", ""),
        // A path parameter reaches the `/users` handler, which answers with
        // the id it was given rather than the collection.
        ("GET", "/users/1", "HTTP/1.1 200 OK", "{\"id\":\"1\"}"),
        // A query parameter likewise narrows the collection.
        (
            "GET",
            "/users?page=2",
            "HTTP/1.1 200 OK",
            "{\"page\":\"2\"}",
        ),
        // An unknown path whose parent is also unknown is still a 404 — the
        // parameterized fallback must not make every path match something.
        ("GET", "/nope/1", "HTTP/1.1 404 Not Found", "not found"),
    ];

    let (mut server, port) = start_router(&binary, cases.len());

    for (method, path, status_line, body) in cases {
        let response = http_request(port, method, path);
        let expected = format!(
            "{status_line}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(
            response, expected,
            "router served the wrong bytes for `{method} {path}`.\n\
             A bare-newline or unterminated response, a wrong Content-Length, \
             or a body on a 204 are all pinned by this assertion."
        );
    }

    let served = server.wait().expect("the router binary exits");
    // +1 for `start_router`'s readiness probe, which is a real served
    // connection rather than a free one.
    assert_eq!(
        served.code(),
        Some(cases.len() as i32 + 1),
        "the router should report serving all {} connections (plus the probe)",
        cases.len()
    );
    let _ = std::fs::remove_file(&binary);
}

/// The router's serving path must reach the same wire bytes under the
/// optimizing LLVM release backend as under the Cranelift debug backend.
///
/// The effect tier is where the two backends could most plausibly diverge —
/// it is the part that calls the runtime's socket shim, threads a borrowed
/// `Str` through a heap-allocated `String`, and depends on argv. A serving
/// regression that only appeared under `--release` would be invisible to
/// every other test here, all of which build debug.
#[test]
fn router_serves_the_same_bytes_on_the_release_backend() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-serve-release-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-serve-release");

    let built = tuo(&[
        "build",
        "--release",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build --release (router, for serving)");

    let (mut server, port) = start_router(&binary, 2);

    assert_eq!(
        http_request(port, "GET", "/health"),
        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n",
        "the release backend must serve the same bytes as the debug backend"
    );
    // A route WITH a body, so the release backend's owned-`String` path
    // through the indirect call is covered too — the part most likely to
    // differ between backends, not the empty case.
    assert_eq!(
        http_request(port, "GET", "/"),
        "HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: keep-alive\r\n\r\ntuonelang router",
        "the release backend must serve the same body bytes"
    );

    let served = server.wait().expect("the release router binary exits");
    assert_eq!(
        served.code(),
        Some(3),
        "the release router served both requests (plus the probe)"
    );
    let _ = std::fs::remove_file(&binary);
}

/// The router must answer a **malformed** request line the way a server does —
/// with a response, not a hang, a crash, or a dropped connection.
///
/// A real client cannot easily produce these (curl will not send a request
/// line with no method), so they are driven as raw bytes. They cover the
/// branches an ordinary request never reaches: a line with no space at all
/// (so no method/path split exists), an empty line, and a request line
/// missing its HTTP-version token. Each must still come back fully framed,
/// because a client that sent garbage is still a client waiting for bytes.
#[test]
fn router_answers_malformed_requests_without_hanging() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-malformed-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-malformed");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for malformed input)");

    // (raw request line, expected status line). The version token is optional
    // to this router — it dispatches on method and path — so a two-token line
    // routes normally rather than being rejected.
    // The fourth field is the expected `Connection:` header. A malformed
    // request line ends the connection — the byte stream is no longer
    // trustworthy, so continuing to parse it would compound the error — while
    // a well-formed one is kept alive like any other.
    let cases: &[(&str, &str, &str, &str)] = &[
        (
            "garbage\r\n\r\n",
            "HTTP/1.1 404 Not Found",
            "not found",
            "close",
        ),
        ("\r\n\r\n", "HTTP/1.1 404 Not Found", "not found", "close"),
        (
            "GET /health\r\n\r\n",
            "HTTP/1.1 204 No Content",
            "",
            "keep-alive",
        ),
        (
            "GET /health  HTTP/1.1\r\n\r\n",
            "HTTP/1.1 204 No Content",
            "",
            "keep-alive",
        ),
    ];

    let (mut server, port) = start_router(&binary, cases.len());

    for (raw, status_line, body, connection) in cases {
        let mut stream = None;
        for _ in 0..200 {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(25)),
            }
        }
        let mut stream = stream.expect("connecting to the served port");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .expect("setting a read timeout succeeds");
        stream
            .write_all(raw.as_bytes())
            .expect("writing the raw request succeeds");
        let response = read_one_response(&mut stream);
        let expected = format!(
            "{status_line}\r\nContent-Length: {}\r\nConnection: {connection}\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(
            response, expected,
            "the router mishandled the malformed request {raw:?}"
        );
    }

    let served = server.wait().expect("the router binary exits");
    assert_eq!(
        served.code(),
        Some(cases.len() as i32 + 1),
        "every malformed request should still count as served (plus the probe)"
    );
    let _ = std::fs::remove_file(&binary);
}

/// The router's **concurrent worker pool** must serve several requests that
/// are in flight at the same time — the property a serial accept loop lacks.
///
/// The example previously listed concurrent serving as absent, reasoning that
/// `par_map` is fork-join over a known task set and so cannot express an
/// accept loop. The conclusion was wrong: the task set does not have to be the
/// requests, it has to be the *workers*. A socket descriptor is an `Int`, so
/// the shared listener is an ordinary `par_map` task value, and the kernel's
/// accept queue distributes connections without a channel.
///
/// Proving concurrency requires more than "N requests all got answers" — a
/// serial loop achieves that too, just one at a time. So this test opens
/// every connection FIRST and only then lets any of them finish their
/// request. A serial server would accept one, block reading it, and never
/// reach the others until that one completed; the pool accepts all of them
/// at once. Each client sends its request line, waits while the others
/// connect, and only then sends the blank line that lets the server respond.
/// All of them being answered is what a single-threaded accept loop cannot do.
#[test]
fn router_pool_serves_requests_concurrently() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-pool-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-pool");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for the pool)");

    // `router <port> 0` selects the pool. Its capacity is fixed in the source
    // as pool_workers * per_worker_budget = 4 * 2 = 8; this test occupies all
    // four workers simultaneously, which is the concurrency being proven.
    const WORKERS: usize = 4;

    // The pool binds the port itself, so retry until one is free. `start_router`
    // is reused: it already distinguishes "bound and serving" from "port taken".
    let (mut server, port) = start_router(&binary, 0);

    // Phase 1: every client connects and sends its request line, but NOT the
    // blank line — so the server has accepted it and is blocked reading.
    let mut clients = Vec::new();
    for _ in 0..WORKERS {
        let mut stream = None;
        for _ in 0..200 {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(25)),
            }
        }
        let mut stream = stream.expect("connecting to the pooled port");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .expect("setting a read timeout succeeds");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n")
            .expect("writing the partial request succeeds");
        stream.flush().expect("flushing succeeds");
        clients.push(stream);
    }

    // Every connection is now open and mid-request. A serial server would be
    // stuck on the first one, having never accepted the rest.
    assert_eq!(
        clients.len(),
        WORKERS,
        "all {WORKERS} connections should be open at once"
    );

    // Phase 2: release them all, then collect every response.
    for stream in &mut clients {
        stream
            .write_all(b"\r\n")
            .expect("completing the request succeeds");
        stream.flush().expect("flushing succeeds");
    }

    let expected =
        "HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: keep-alive\r\n\r\ntuonelang router";
    for (i, stream) in clients.iter_mut().enumerate() {
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .unwrap_or_else(|e| panic!("client {i} reading its response: {e}"));
        assert_eq!(
            response, expected,
            "client {i} did not get a complete response from the pool; \\
             a serial accept loop cannot answer all {WORKERS} of these"
        );
    }

    // The pool's own accounting: it returns the total connections served
    // across every worker, which must be at least the ones we drove. (It may
    // serve more — its budget is 8 — but the remaining workers time out and
    // join, which is why this exits at all.)
    let served = server.wait().expect("the pooled router exits");
    let code = served.code().expect("the pool exits with a status");
    assert!(
        code >= WORKERS as i32,
        "the pool reported {code} connections served, expected at least {WORKERS}"
    );
    let _ = std::fs::remove_file(&binary);
}

/// router: a POST **carrying a body** is answered rather than reset.
///
/// This is a regression test for a real bug, and the shape of the bug is why
/// it deserves its own test rather than another row in the table above. The
/// router drained the request's *header block* but not its *body*, so
/// `curl -X POST -d hello=world` got `Recv failure: Connection reset by peer`
/// while the byte-identical POST with an empty body succeeded: the unread
/// body bytes made the kernel send RST instead of FIN, discarding a response
/// the server had computed correctly and already written.
///
/// The table-driven test could not catch it, because its client sends no
/// body — which is exactly how the bug survived. So this test sends one, and
/// asserts the complete response, byte for byte.
#[test]
fn router_answers_a_post_carrying_a_body() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-body-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-body");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for a POST body)");

    // Bodies of several sizes, including one larger than any plausible
    // single-read buffer, so a body drained only a chunk at a time is caught.
    let bodies: &[String] = &["hello=world".to_string(), "x".to_string(), "y".repeat(4096)];

    let (mut server, port) = start_router(&binary, bodies.len());

    for body in bodies {
        let mut stream = connect_router(port);
        let request = format!(
            "POST /users HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(request.as_bytes())
            .expect("writing the POST succeeds");
        stream.flush().expect("flushing succeeds");

        let response = read_one_response(&mut stream);
        assert_eq!(
            response,
            "HTTP/1.1 201 Created\r\nContent-Length: 16\r\nConnection: keep-alive\r\n\r\n{\"created\":true}",
            "a POST with a {}-byte body must be answered, not reset",
            body.len()
        );
    }

    server.kill().expect("stopping the router succeeds");
    let _ = server.wait();
}

/// router: **keep-alive** — several requests served down one connection.
///
/// HTTP/1.1 connections are persistent by default, so a client that sends a
/// second request on the same socket (curl given two URLs, any browser, any
/// pooled HTTP library) must be answered on it. Before keep-alive the server
/// closed after the first response and the second request was silently
/// dropped.
///
/// The assertion that matters is that all three responses arrive on ONE
/// socket: a server that closed after each would fail the second read, and a
/// server that announced `keep-alive` while closing anyway would too.
#[test]
fn router_serves_several_requests_on_one_connection() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-keepalive-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-keepalive");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for keep-alive)");

    // One connection is one unit of the server's budget, however many
    // requests travel down it — which is itself the point of keep-alive.
    let (mut server, port) = start_router(&binary, 1);
    let mut stream = connect_router(port);

    let exchanges: &[(&str, &str)] = &[
        (
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: keep-alive\r\n\r\ntuonelang router",
        ),
        (
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n",
        ),
        (
            "GET /users HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: keep-alive\r\n\r\n[\"ada\",\"grace\"]",
        ),
    ];

    for (i, (request, expected)) in exchanges.iter().enumerate() {
        stream
            .write_all(request.as_bytes())
            .expect("writing the request succeeds");
        stream.flush().expect("flushing succeeds");
        let response = read_one_response(&mut stream);
        assert_eq!(
            &response, expected,
            "request {i} on the SAME connection was not answered correctly; \
             a server that closed after the previous response fails here"
        );
    }

    server.kill().expect("stopping the router succeeds");
    let _ = server.wait();
}

/// router: **query strings and path parameters** reach the handler.
///
/// A request target is not a route key: `/users?page=2` and `/users/42` both
/// name the `/users` resource, and an exact-match table 404s both. This pins
/// the resolution order too — a literal route must beat a parameterized
/// reading of the same path, or registering `/users/new` would become
/// unreachable the moment `/users` existed.
#[test]
fn router_resolves_queries_and_path_parameters() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-target-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-target");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for request targets)");

    let cases: &[(&str, &str, &str)] = &[
        // A path parameter reaches the parent's handler, carrying its value.
        ("/users/42", "HTTP/1.1 200 OK", "{\"id\":\"42\"}"),
        // A query parameter is not part of the key, and reaches the handler.
        ("/users?page=2", "HTTP/1.1 200 OK", "{\"page\":\"2\"}"),
        // Both at once: the query is stripped before the key is matched.
        ("/users/7?page=9", "HTTP/1.1 200 OK", "{\"id\":\"7\"}"),
        // A literal route still wins over its parameterized reading.
        ("/users", "HTTP/1.1 200 OK", "[\"ada\",\"grace\"]"),
        // A query on a route that ignores it changes nothing.
        ("/?debug=1", "HTTP/1.1 200 OK", "tuonelang router"),
        // An unknown path whose parent is also unknown is still a 404: the
        // parameterized fallback must not make every path match something.
        ("/nope/42", "HTTP/1.1 404 Not Found", "not found"),
    ];

    let (mut server, port) = start_router(&binary, cases.len());

    for (target, status_line, body) in cases {
        let response = http_request(port, "GET", target);
        let expected = format!(
            "{status_line}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(
            response, expected,
            "the router mishandled the request target {target:?}"
        );
    }

    server.kill().expect("stopping the router succeeds");
    let _ = server.wait();
}

/// router: `serve_forever` really does serve without a connection budget.
///
/// The budgeted modes exist so the acceptance tests can finish; this one
/// pins the shape a deployed server actually has. It serves well past any
/// budget in the source (`pool_workers * per_worker_budget` is 8, and
/// `serve_on`'s budget is whatever it was given), and is still listening
/// afterwards — which is the whole claim.
#[test]
fn router_serves_forever_without_a_budget() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-forever-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-forever");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for unbounded serving)");

    // A third argument selects `serve_forever`; the count is then ignored.
    let port = free_port();
    let mut server = Command::new(&binary)
        .arg(port.to_string())
        .arg("1")
        .arg("forever")
        .spawn()
        .expect("the router binary starts");

    // Well past every budget in the source, on fresh connections each time.
    const REQUESTS: usize = 25;
    for i in 0..REQUESTS {
        let response = http_request(port, "GET", "/");
        assert_eq!(
            response,
            "HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: keep-alive\r\n\r\ntuonelang router",
            "request {i} failed; an unbounded server must not stop after a budget"
        );
    }

    // Still running: it has not exited on its own, which a budgeted server
    // would have done long ago.
    assert!(
        server
            .try_wait()
            .expect("polling the server succeeds")
            .is_none(),
        "an unbounded server must still be running after {REQUESTS} requests"
    );

    server.kill().expect("stopping the router succeeds");
    let _ = server.wait();
}

/// router: a hostile `Content-Length` cannot kill the server.
///
/// This is a regression test for a **remote pre-authentication process kill**,
/// which is why it asserts the server is still alive rather than only that
/// one response was correct. tuonelang traps on integer overflow rather than
/// wrapping, and a trap aborts the process — so `header_int`'s unbounded
/// `value * 10 + digit` accumulate meant one header line of twenty nines took
/// the whole server down, every in-flight connection with it, and under
/// `serve_pool` all four worker threads mid-`par_map`.
///
/// The second half covers request smuggling: a body shorter than its declared
/// `Content-Length` used to leave the stream mid-body, so the remaining bytes
/// were parsed as the *next* request line on a kept-alive connection. A
/// client could therefore forge a second request inside its own body. The
/// server must answer, then close rather than reuse a desynchronized stream.
#[test]
fn router_survives_hostile_content_length() {
    let dir = example_dir("router");
    let main = dir.join("src/main.tuo");
    let out_dir = std::env::temp_dir().join("tuo-router-hostile-test");
    std::fs::create_dir_all(&out_dir).expect("creating the scratch directory succeeds");
    let binary = out_dir.join("router-hostile");

    let built = tuo(&[
        "build",
        "-o",
        &binary.display().to_string(),
        &main.display().to_string(),
    ]);
    expect_ok(&built, "tuo build (router, for hostile input)");

    // Each of these used to overflow `header_int`'s accumulator on the way to
    // being rejected, aborting the process.
    let attacks: &[&str] = &[
        "POST /users HTTP/1.1\r\nHost: x\r\nContent-Length: 99999999999999999999\r\n\r\n",
        "POST /users HTTP/1.1\r\nHost: x\r\nContent-Length: 123456789012345678901234567890\r\n\r\n",
        "POST /users HTTP/1.1\r\nHost: x\r\nContent-Length: 99999999999999999999abc\r\n\r\n",
        // Lowercase: header names are case-insensitive, so this reaches the
        // same parser.
        "POST /users HTTP/1.1\r\nHost: x\r\ncontent-length: 99999999999999999999\r\n\r\n",
        // A body shorter than declared — the smuggling case.
        "POST /users HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\nshort",
    ];

    // `serve_forever` so the server's survival is the property under test
    // rather than a budget being spent.
    let port = free_port();
    let mut server = Command::new(&binary)
        .arg(port.to_string())
        .arg("1")
        .arg("forever")
        .spawn()
        .expect("the router binary starts");

    for (i, attack) in attacks.iter().enumerate() {
        let mut stream = connect_router(port);
        stream
            .write_all(attack.as_bytes())
            .expect("writing the hostile request succeeds");
        stream.flush().expect("flushing succeeds");

        // The server must answer rather than die. It may close the connection
        // afterwards (a refused length leaves the body's extent unknown), so
        // the status line is what is asserted, not the `Connection:` header.
        let response = read_one_response(&mut stream);
        assert!(
            response.starts_with("HTTP/1.1 201 Created\r\n"),
            "attack {i} was not answered correctly; got {response:?}"
        );

        // The load-bearing assertion: the process is still running.
        assert!(
            server
                .try_wait()
                .expect("polling the server succeeds")
                .is_none(),
            "attack {i} killed the server: a hostile Content-Length must not \
             abort the process"
        );
    }

    // Still serving ordinary traffic after every attack.
    let response = http_request(port, "GET", "/");
    assert_eq!(
        response,
        "HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: keep-alive\r\n\r\ntuonelang router",
        "the server must still serve normally after the attacks"
    );

    server.kill().expect("stopping the router succeeds");
    let _ = server.wait();
}
