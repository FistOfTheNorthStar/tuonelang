//! Two builds of the same sources on the same toolchain are byte-identical
//! (Constitution §28; the evidence behind ADR-0047, which proposes an answer to
//! Q-0007).
//!
//! Each program below is built twice and the two artifacts compared byte for
//! byte: the MIR text (`tuo debug mir` and `--opt`), the object file, and the
//! linked executable, on Cranelift (`tuo build`) and LLVM (`tuo build
//! --release`). Each comparison runs twice: once from one copy of the source
//! (the *same directory*), and once from two copies in two different
//! directories, named by absolute path, so a source or output path that leaked
//! into an artifact would show up.
//!
//! The MIR text and the executables come from two separate `tuo` processes, so
//! a `HashMap` iteration order reaching the output (Rust seeds each process
//! differently) would show up as well. `tuo build` deletes its object after
//! linking, so the objects are emitted in process through the backend, along
//! the `compile_and_finish` pipeline; every `HashMap` gets fresh random keys
//! there too, so the two in-process compiles do not share an iteration order.
//!
//! Every case the probe recorded in ADR-0047 is reproducible today, so every
//! case is asserted. A case found not to be reproducible would be left out
//! here and named in a comment with its follow-up issue.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tuo_codegen::{CodegenBackend, EntryAbi, TargetSpec};
use tuo_codegen_cranelift::CraneliftBackend;
use tuo_codegen_llvm::LlvmBackend;
// The stage crates reach this test through the compiler facade, which is the
// dependency edge the CLI is allowed to have.
use tuo_compiler::ast::Ast;
use tuo_compiler::source::SourceMap;
use tuo_compiler::{hir, mir, parser};

/// The program `tuo-cli/tests/stdlib_in_scope.rs` builds: it calls into the
/// catalog's `std::collections`, `std::core` and `std::io` modules, which are
/// loaded beside it (ADR-0038).
const STDLIB_APP: &str = "\
module app;

fn total(in xs: Array[Int]) -> Int {
    std::collections::sum(xs) + std::core::abs(0 - 1)
}

spec total {
    then total(std::collections::of3(1, 2, 3)) == 7;
}

fn main() -> Int {
    let _ = std::io::println(\"hi\");
    total(std::collections::of2(4, 5))
}
";

/// The probe programs, by name. Between them: several functions with string
/// literals, generic functions instantiated at several types, a `Map[Str,
/// Int]`, a table of function values, and calls into catalog modules.
const PROGRAMS: &[(&str, &str)] = &[
    (
        "generic_instances",
        include_str!("../../../tests/codegen/fixtures/generic_instances.tuo"),
    ),
    (
        "fnval_fixed_table",
        include_str!("../../../tests/codegen/fixtures/fnval_fixed_table.tuo"),
    ),
    (
        "map_str_ops",
        include_str!("../../../tests/codegen/fixtures/map_str_ops.tuo"),
    ),
    (
        "str_builder",
        include_str!("../../../tests/codegen/fixtures/str_builder.tuo"),
    ),
    ("stdlib_app", STDLIB_APP),
];

/// Where the two builds' sources live.
#[derive(Clone, Copy)]
enum Location {
    /// One copy of the source, built twice.
    SameDir,
    /// Two copies of the source in two different directories.
    DifferentDirs,
}

impl Location {
    fn name(self) -> &'static str {
        match self {
            Self::SameDir => "same-dir",
            Self::DifferentDirs => "different-dirs",
        }
    }
}

/// The two runs of a case. The second directory's name is longer, so a leaked
/// path would also move every offset after it.
const RUNS: [&str; 2] = ["a", "b-elsewhere"];

/// A fresh, empty directory `reproducible_build/<case>/<run>`. Only this
/// suite writes under `reproducible_build`, and each case has its own name,
/// so no other test and no other case can touch it.
fn run_dir(case: &str, run: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("reproducible_build")
        .join(case)
        .join(run);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("the run directory is creatable");
    dir
}

/// Write each run's source for `case` and return the absolute source path each
/// run builds from: the first run's copy twice for [`Location::SameDir`], one
/// copy per run otherwise. Also returns the two run directories.
fn sources(
    case: &str,
    program: &str,
    source: &str,
    location: Location,
) -> ([PathBuf; 2], [PathBuf; 2]) {
    let dirs = RUNS.map(|run| run_dir(case, run));
    let write = |dir: &Path| {
        let src = dir.join("src");
        fs::create_dir_all(&src).expect("the source directory is creatable");
        let path = src.join(format!("{program}.tuo"));
        fs::write(&path, source).expect("the source is writable");
        path
    };
    let paths = match location {
        Location::SameDir => {
            let path = write(&dirs[0]);
            [path.clone(), path]
        }
        Location::DifferentDirs => [write(&dirs[0]), write(&dirs[1])],
    };
    (paths, dirs)
}

/// Assert `first == second`, naming the case and the first differing byte.
fn assert_identical(program: &str, backend: &str, artifact: &str, first: &[u8], second: &[u8]) {
    if first == second {
        return;
    }
    let offset = first
        .iter()
        .zip(second)
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| first.len().min(second.len()));
    panic!(
        "{program}, {backend}, {artifact}: the two builds differ, first at byte offset {offset} \
         (lengths {} and {})",
        first.len(),
        second.len()
    );
}

/// `tuo <args>`, asserting it succeeds, returning its stdout.
fn tuo(args: &[&OsStr]) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(args)
        .output()
        .expect("the tuo binary runs");
    assert!(
        output.status.success(),
        "tuo {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// The MIR text of every program, unoptimized and `--opt`, from two `tuo`
/// processes. The MIR is backend-independent.
fn assert_mir_text(location: Location) {
    for &(program, source) in PROGRAMS {
        let case = format!("{program}-mir-{}", location.name());
        let (paths, _) = sources(&case, program, source, location);
        for (artifact, opt) in [("MIR text", false), ("--opt MIR text", true)] {
            let dump = |path: &Path| {
                let mut args: Vec<&OsStr> = vec!["debug".as_ref(), "mir".as_ref()];
                if opt {
                    args.push("--opt".as_ref());
                }
                args.push(path.as_os_str());
                tuo(&args)
            };
            let first = dump(&paths[0]);
            let second = dump(&paths[1]);
            assert!(!first.is_empty(), "{program}: the {artifact} is empty");
            assert_identical(program, "backend-independent", artifact, &first, &second);
        }
    }
}

/// Every program's executable, built by two `tuo build` processes into two
/// directories under the same file name.
fn assert_executables(backend: &str, release: bool, location: Location) {
    for &(program, source) in PROGRAMS {
        let case = format!("{program}-exe-{backend}-{}", location.name());
        let (paths, dirs) = sources(&case, program, source, location);
        let build = |source: &Path, dir: &Path| {
            let exe = dir.join("out").join(program);
            fs::create_dir_all(dir.join("out")).expect("the output directory is creatable");
            let mut args: Vec<&OsStr> = vec!["build".as_ref()];
            if release {
                args.push("--release".as_ref());
            }
            args.extend(["-o".as_ref(), exe.as_os_str(), source.as_os_str()]);
            tuo(&args);
            fs::read(&exe).expect("the executable was written")
        };
        let first = build(&paths[0], &dirs[0]);
        let second = build(&paths[1], &dirs[1]);
        assert_identical(program, backend, "executable", &first, &second);
    }
}

/// Compile the source at `path` to an object with `backend`, the way
/// `tuo build` does: the user's file, interned under the path it was given,
/// then the catalog modules it names; only what `main` reaches of the library
/// is kept, generics are monomorphized, and the MIR is optimized.
fn emit_object(path: &Path, backend: &dyn CodegenBackend) -> Vec<u8> {
    let text = fs::read_to_string(path).expect("the source is readable");
    let mut map = SourceMap::new();
    let file = map.intern_file(&path.display().to_string());
    let user = map
        .add_source(file, text.as_str())
        .expect("the program fits");
    let mut ids = vec![user];
    for module in tuo_stdlib::referenced_by([text.as_str()]) {
        let file = map.intern_file(module.name);
        ids.push(
            map.add_source(file, module.source)
                .expect("a catalog module fits"),
        );
    }
    let check = tuo_compiler::check_sources(&map, &ids);
    assert!(
        !check.has_errors(),
        "{} must compile: {:?}",
        path.display(),
        check.diagnostics
    );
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
    assert!(
        mir::verify(&program, &check.types).is_empty(),
        "lowered MIR must verify"
    );
    mir::retain_reachable(&mut program, "main", |f| f.span.source() == user);
    mir::monomorphize(&mut program, &check.types, &check.resolution)
        .expect("the program monomorphizes");
    assert!(
        mir::verify(&program, &check.types).is_empty(),
        "monomorphized MIR must verify"
    );
    mir::optimize(&mut program, &check.types);
    backend
        .compile(
            &program,
            &check.types,
            "main",
            EntryAbi::IntReturn,
            &TargetSpec::host(),
        )
        .expect("the program lowers natively")
        .bytes
}

/// Every program's object, emitted twice in process. Each object is also
/// written to its run directory, for `cmp -l` when this fails.
fn assert_objects(backend_name: &str, backend: &dyn CodegenBackend, location: Location) {
    for &(program, source) in PROGRAMS {
        let case = format!("{program}-obj-{backend_name}-{}", location.name());
        let (paths, dirs) = sources(&case, program, source, location);
        let emit = |source: &Path, dir: &Path| {
            let bytes = emit_object(source, backend);
            fs::write(dir.join(format!("{program}.o")), &bytes).expect("the object is writable");
            bytes
        };
        let first = emit(&paths[0], &dirs[0]);
        let second = emit(&paths[1], &dirs[1]);
        assert_identical(program, backend_name, "object", &first, &second);
    }
}

#[test]
fn mir_text_is_identical_from_the_same_directory() {
    assert_mir_text(Location::SameDir);
}

#[test]
fn mir_text_is_identical_from_different_directories() {
    assert_mir_text(Location::DifferentDirs);
}

#[test]
fn cranelift_objects_are_identical_from_the_same_directory() {
    assert_objects("cranelift", &CraneliftBackend::new(), Location::SameDir);
}

#[test]
fn cranelift_objects_are_identical_from_different_directories() {
    assert_objects(
        "cranelift",
        &CraneliftBackend::new(),
        Location::DifferentDirs,
    );
}

#[test]
fn llvm_objects_are_identical_from_the_same_directory() {
    assert_objects("llvm", &LlvmBackend::release(), Location::SameDir);
}

#[test]
fn llvm_objects_are_identical_from_different_directories() {
    assert_objects("llvm", &LlvmBackend::release(), Location::DifferentDirs);
}

#[test]
fn cranelift_executables_are_identical_from_the_same_directory() {
    assert_executables("cranelift", false, Location::SameDir);
}

#[test]
fn cranelift_executables_are_identical_from_different_directories() {
    assert_executables("cranelift", false, Location::DifferentDirs);
}

#[test]
fn llvm_executables_are_identical_from_the_same_directory() {
    assert_executables("llvm", true, Location::SameDir);
}

#[test]
fn llvm_executables_are_identical_from_different_directories() {
    assert_executables("llvm", true, Location::DifferentDirs);
}
