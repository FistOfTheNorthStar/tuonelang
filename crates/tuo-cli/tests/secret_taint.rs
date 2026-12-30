//! Does a secret decide a branch or an address in the **running** program?
//!
//! `#[constant_time]` checks the source and `constant_time.rs` reads the
//! emitted instructions, but both work a function at a time, on marked
//! functions. The loops around them, over public lengths, are unmarked
//! (ADR-0020), so nothing checked a whole signature or a whole sealed message.
//!
//! Here Valgrind's Memcheck does. It tracks, bit by bit, which values come
//! from uninitialised memory, and reports any that reach a conditional jump or
//! an address. A small preloaded library marks every byte read from standard
//! input as uninitialised, so "uninitialised" means "secret", and the reports
//! are the secret-dependent branches and lookups. The idea is Adam Langley's
//! ctgrind; the program is an ordinary tuonelang build, not a special one.
//!
//! What a pass means is narrow: on these inputs, no branch or address depended
//! on the secret. It is no statement about paths not taken, or about
//! instructions whose own duration varies.
//!
//! Valgrind has no port for current macOS, so that part runs on Linux. Without
//! Valgrind the test checks only the operations' published results and prints
//! that it skipped the rest, unless `TUO_REQUIRE_VALGRIND` is set, as CI sets
//! it.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tuo_codegen::{CodegenBackend, EntryAbi, TargetSpec};
use tuo_codegen_cranelift::CraneliftBackend;
use tuo_codegen_llvm::LlvmBackend;
use tuo_compiler::ast::Ast;
use tuo_compiler::source::SourceMap;
use tuo_compiler::{hir, mir, parser};

/// Marks what the program reads from standard input as undefined.
const PRELOAD: &str = r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <unistd.h>
#include <valgrind/memcheck.h>

ssize_t read(int fd, void *buffer, size_t count) {
    ssize_t (*real)(int, void *, size_t) = dlsym(RTLD_NEXT, "read");
    ssize_t got = real(fd, buffer, count);
    if (fd == 0 && got > 0) {
        VALGRIND_MAKE_MEM_UNDEFINED(buffer, got);
    }
    return got;
}
"#;

/// `argv[1]` names an operation, and all of standard input is its secret. A
/// second argument prints the result, which is how a run without Valgrind
/// shows that the operation really happened: printing hex looks digits up by
/// value, so the checked run must not do it. The compiler cannot know there is
/// no second argument, so it cannot discard the result.
const PROGRAM: &str = r#"module taint;

fn finish(in result: Array[Int]) {
    if std::process::arg_count() > 2 {
        std::rt::write_string(1, std::crypto::to_hex(result));
    }
    std::rt::write(1, "done\n");
}

fn counting(take first: Int, take count: Int) -> Array[Int] {
    var out: Array[Int] = [];
    var i = 0;
    while i < count {
        std::array::push(out, first + i);
        i = i + 1;
    }
    out
}

fn control_branch(in secret: Array[Int]) -> Array[Int] {
    if secret[0] == 7 { counting(1, 1) } else { counting(2, 2) }
}

fn control_index(in secret: Array[Int]) -> Array[Int] {
    let table = counting(0, 256);
    [table[secret[0] & 255]]
}

fn control_early_return(in secret: Array[Int]) -> Array[Int] {
    let guess = counting(0, 32);
    var i = 0;
    while i < 32 {
        if secret[i] != guess[i] {
            return [0];
        }
        i = i + 1;
    }
    [1]
}

fn main() -> Int {
    var input = std::string::empty();
    while std::rt::read_into(0, input, 4096) > 0 {}
    let secret = std::crypto::bytes_of_str(std::string::as_str(input));
    let name = std::process::arg(1);
    let op = std::string::as_str(name);
    if op == "control-none" { finish(counting(1, 4)); }
    if op == "control-branch" { finish(control_branch(secret)); }
    if op == "control-index" { finish(control_index(secret)); }
    if op == "control-early-return" { finish(control_early_return(secret)); }
    if op == "x25519" { finish(std::x25519::public_key(secret)); }
    if op == "ed25519-sign" { finish(std::ed25519::sign(secret, [])); }
    if op == "hmac-sha256" {
        finish(std::crypto::hmac_sha256(secret, std::crypto::bytes_of_str("Hi There")));
    }
    if op == "hkdf-sha256" {
        let prk = std::hkdf::extract(counting(0, 13), secret);
        finish(std::hkdf::expand(prk, counting(240, 10), 42));
    }
    if op == "chacha20-poly1305-seal" {
        var key: Array[Int] = [];
        var message: Array[Int] = [];
        var i = 0;
        while i < std::array::len(secret) {
            if i < 32 {
                std::array::push(key, secret[i]);
            } else {
                std::array::push(message, secret[i]);
            }
            i = i + 1;
        }
        let nonce = [7, 0, 0, 0, 64, 65, 66, 67, 68, 69, 70, 71];
        let aad = [80, 81, 82, 83, 192, 193, 194, 195, 196, 197, 198, 199];
        finish(std::chacha::aead_seal(key, nonce, aad, message));
    }
    if op == "bytes-eq" { finish([std::ct::bytes_eq(secret, counting(0, 32))]); }
    0
}
"#;

/// An operation, its secret input, and the start of its published result.
struct Operation {
    name: &'static str,
    secret: Vec<u8>,
    result: &'static str,
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

fn operations() -> Vec<Operation> {
    let sunscreen = b"Ladies and Gentlemen of the class of '99: If I could offer you only one \
tip for the future, sunscreen would be it.";
    vec![
        // RFC 7748 §6.1, Alice's key pair.
        Operation {
            name: "x25519",
            secret: unhex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"),
            result: "8520f0098930a754748b7ddcb43ef75a",
        },
        // RFC 8032 §7.1, test 1.
        Operation {
            name: "ed25519-sign",
            secret: unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"),
            result: "e5564300c360ac729086e2cc806e828a",
        },
        // RFC 4231 §4.2.
        Operation {
            name: "hmac-sha256",
            secret: vec![0x0b; 20],
            result: "b0344c61d8db38535ca8afceaf0bf12b",
        },
        // RFC 5869 §A.1.
        Operation {
            name: "hkdf-sha256",
            secret: vec![0x0b; 22],
            result: "3cb25f25faacd57a90434f64d0362f2a",
        },
        // RFC 8439 §2.8.2: the key, then the plaintext, both secret.
        Operation {
            name: "chacha20-poly1305-seal",
            secret: (0x80..0xa0).chain(sunscreen.iter().copied()).collect(),
            result: "d31a8d34648e60db7b86afbc53ef7ec2",
        },
        Operation {
            name: "bytes-eq",
            secret: (0..32).collect(),
            result: "01",
        },
    ]
}

/// Programs that do leak, which the check must notice.
const LEAKS: &[&str] = &["control-branch", "control-index", "control-early-return"];

/// The exit status Valgrind is told to use when it reported anything.
const REPORTED: i32 = 99;

fn feed(command: &mut Command, input: &[u8]) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input)
        .expect("stdin is writable");
    child.wait_with_output().expect("the program finishes")
}

fn under_valgrind(binary: &Path, preload: &Path, op: &str, secret: &[u8]) -> Output {
    feed(
        Command::new("valgrind")
            .arg("--quiet")
            .arg(format!("--error-exitcode={REPORTED}"))
            .arg("--num-callers=20")
            .arg(binary)
            .arg(op)
            .env("LD_PRELOAD", preload),
        secret,
    )
}

/// The host, spelled so that the LLVM backend takes it for another machine and
/// emits baseline instructions. `tuo build --release` uses whatever the host's
/// CPU has, and Valgrind cannot run AVX-512, which some CI machines have.
fn baseline_target() -> TargetSpec {
    let mut target = TargetSpec::host();
    target.triple = target.triple.replace("-unknown-linux-", "-pc-linux-");
    target
}

/// Compile [`PROGRAM`] as `tuo build` does, with one backend, and link it.
fn build(dir: &Path, release: bool) -> PathBuf {
    let mut map = SourceMap::new();
    let mut ids = Vec::new();
    let file = map.intern_file("taint.tuo");
    let program_id = map.add_source(file, PROGRAM).expect("the program fits");
    ids.push(program_id);
    for module in tuo_stdlib::referenced_by([PROGRAM]) {
        let file = map.intern_file(module.name);
        ids.push(map.add_source(file, module.source).expect("a module fits"));
    }
    let check = tuo_compiler::check_sources(&map, &ids);
    assert!(!check.has_errors(), "{:?}", check.diagnostics);
    let parses: Vec<_> = ids
        .iter()
        .map(|&id| parser::parse(map.source(id)))
        .collect();
    let asts: Vec<Ast<'_>> = parses
        .iter()
        .zip(&ids)
        .map(|(parse, &id)| Ast::new(&parse.tree, map.source(id).text()))
        .collect();
    let lowered = hir::lower(&asts, &check.resolution);
    let mut program = mir::lower(&lowered, &check.resolution, &check.types);
    mir::retain_reachable(&mut program, "main", |f| f.span.source() == program_id);
    mir::monomorphize(&mut program, &check.types, &check.resolution)
        .expect("the program monomorphizes");
    assert!(mir::verify(&program, &check.types).is_empty());
    mir::optimize(&mut program, &check.types);
    let object = if release {
        LlvmBackend::release().compile(
            &program,
            &check.types,
            "main",
            EntryAbi::IntReturn,
            &baseline_target(),
        )
    } else {
        CraneliftBackend::new().compile(
            &program,
            &check.types,
            "main",
            EntryAbi::IntReturn,
            &TargetSpec::host(),
        )
    }
    .expect("the program compiles");

    let name = backend_name(release);
    let object_path = dir.join(format!("{name}.o"));
    std::fs::write(&object_path, &object.bytes).expect("the object is writable");
    let binary = dir.join(name);
    let mut link = Command::new("cc");
    link.arg("-O2").arg(&object_path);
    for (shim, source) in [
        ("trap", tuo_runtime::trap_runtime_c_source()),
        ("effect", tuo_runtime::effect::effect_runtime_c_source()),
        ("alloc", tuo_runtime::alloc::alloc_runtime_c_source()),
        ("map", tuo_runtime::map::map_runtime_c_source()),
    ] {
        let path = dir.join(format!("{name}_{shim}.c"));
        std::fs::write(&path, source).expect("the shim is writable");
        link.arg(path);
    }
    run_tool(link.args(["-lm", "-pthread", "-o"]).arg(&binary));
    binary
}

/// Run a build tool, which must succeed.
fn run_tool(command: &mut Command) {
    let output = command.output().expect("the tool starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn backend_name(release: bool) -> &'static str {
    if release { "llvm" } else { "cranelift" }
}

/// Whether to run the Valgrind half.
#[allow(clippy::print_stderr)] // A skip has to be visible in the test's output.
fn valgrind_available() -> bool {
    if Command::new("valgrind").arg("--version").output().is_ok() {
        return true;
    }
    assert!(
        std::env::var_os("TUO_REQUIRE_VALGRIND").is_none(),
        "TUO_REQUIRE_VALGRIND is set and valgrind is not installed"
    );
    eprintln!("valgrind is not installed: only the published results were checked");
    false
}

#[test]
fn no_branch_or_address_depends_on_a_secret() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("secret_taint");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory is creatable");
    let binaries = [false, true].map(|release| (backend_name(release), build(&dir, release)));

    for (backend, binary) in &binaries {
        for operation in operations() {
            let plain = feed(
                Command::new(binary).arg(operation.name).arg("show"),
                &operation.secret,
            );
            let shown = String::from_utf8_lossy(&plain.stdout);
            assert!(
                shown.starts_with(operation.result),
                "{backend}: {} answered {shown}",
                operation.name
            );
        }
    }
    if !valgrind_available() {
        return;
    }

    let library = dir.join("taint.c");
    std::fs::write(&library, PRELOAD).expect("source is writable");
    let preload = dir.join("taint.so");
    run_tool(
        Command::new("cc")
            .args(["-shared", "-fPIC", "-O1", "-o"])
            .arg(&preload)
            .arg(&library)
            .arg("-ldl"),
    );
    let mut problems = Vec::new();
    for (backend, binary) in &binaries {
        // The controls first: a check that cannot see a leak, or that sees
        // one in reading the input, says nothing about the rest.
        let secret: Vec<u8> = (0..32).collect();
        let clean = under_valgrind(binary, &preload, "control-none", &secret);
        assert_eq!(
            clean.status.code(),
            Some(0),
            "{backend}: reading the secret was itself reported:\n{}",
            String::from_utf8_lossy(&clean.stderr)
        );
        for leak in LEAKS {
            let output = under_valgrind(binary, &preload, leak, &secret);
            assert_eq!(
                output.status.code(),
                Some(REPORTED),
                "{backend}: {leak} leaks and was not reported"
            );
        }
        for operation in operations() {
            let output = under_valgrind(binary, &preload, operation.name, &operation.secret);
            if output.status.code() != Some(0) || output.stdout != b"done\n" {
                problems.push(format!(
                    "{backend}: {}: {:?}\n{}",
                    operation.name,
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
