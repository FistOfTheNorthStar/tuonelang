//! Every block is freed with the size and alignment it was allocated with
//! (ADR-0055).
//!
//! The allocator keeps no record of a block's size: `tuo_rt_dealloc` is told
//! it, and since ADR-0055 that number picks the free list the block returns
//! to. A backend that passed the wrong one would put a small block where a
//! larger one is expected, and some later, unrelated allocation would write
//! past its end. Before the pool a wrong size was ignored, so nothing else
//! would notice one appear.
//!
//! This suite notices. It compiles programs as `tuo build` does, with each
//! backend, and links them with the real trap/effect/map runtime and a
//! **test-only checking allocator** that records what each block was asked
//! for, and stops the program when a free disagrees. It also counts: a program
//! that returns must have freed everything it allocated, which platform leak
//! checkers can no longer see, since a pooled block is never lost to them.
//!
//! The programs are every codegen fixture the backends accept, the lab's
//! allocation-heavy workloads, and [`THREADS_AND_READS`] for the two places
//! where the C runtime, not generated code, decides a size or a thread.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use tuo_codegen::{CodegenBackend, EntryAbi, TargetSpec};
use tuo_codegen_cranelift::CraneliftBackend;
use tuo_codegen_llvm::LlvmBackend;
use tuo_compiler::ast::Ast;
use tuo_compiler::source::SourceMap;
use tuo_compiler::{hir, mir, parser};
use tuo_runtime::alloc::ZERO_SIZE_SENTINEL;

/// The checking allocator's exit status for a free that does not match.
const MISMATCH: i32 = 99;

/// The fixtures both backends refuse, by design.
const UNSUPPORTED: &[&str] = &["unsupported_struct.tuo", "unsupported_wrapper.tuo"];

/// The lab workloads that allocate (the rest use none of this).
const WORKLOADS: &[&str] = &[
    "allocation.tuo",
    "arena-vs-box-box.tuo",
    "binary-trees.tuo",
    "channels.tuo",
    "fannkuch-redux.tuo",
    "json-parse.tuo",
    "map-lookup.tuo",
];

/// Results allocated on `par_map` workers and freed on the main thread, and
/// buffers grown while **partly full**, by the runtime's own `read_into` and by
/// `append`. A push grows only a full buffer, whose length and capacity are
/// equal, so a length passed as the size would go unnoticed there.
const THREADS_AND_READS: &str = r#"
fn label(take n: Int) -> String {
    var s = std::string::from_str("row-");
    var i = 0;
    while i < n % 90 {
        std::string::push_byte(s, 120);
        i = i + 1;
    }
    s
}

fn text_of(take n: Int) -> String {
    var s = std::string::empty();
    while std::string::len(s) < n {
        std::string::push_byte(s, 46);
    }
    s
}

fn main() -> Int {
    var tasks: Array[Int] = std::array::empty();
    var i = 0;
    while i < 300 {
        std::array::push(tasks, i);
        i = i + 1;
    }
    let rows = std::rt::par_map(label, tasks, 4);
    var text = std::string::from_str("seed");
    std::string::push_byte(text, 33);
    let got = std::rt::read_into(0, text, 100);
    std::string::append(text, std::string::as_str(text_of(120)));
    (std::array::len(rows) + std::string::len(text) + got) % 128
}
"#;

/// The `alloc` shim's contract, with each block's size and alignment kept in
/// front of it and compared when it is freed.
fn checking_alloc_c_source() -> String {
    format!(
        r#"#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

typedef struct {{ size_t size; size_t align; }} header;
static _Atomic long allocs, deallocs;

void *tuo_rt_alloc(size_t size, size_t align) {{
    if (size == 0) return (void *){ZERO_SIZE_SENTINEL};
    header *h = malloc(sizeof(header) + size);
    if (h == NULL || align > sizeof(header)) abort();
    h->size = size;
    h->align = align;
    allocs++;
    return h + 1;
}}

void tuo_rt_dealloc(void *ptr, size_t size, size_t align) {{
    if (ptr == NULL || ptr == (void *){ZERO_SIZE_SENTINEL}) return;
    header *h = (header *)ptr - 1;
    if (h->size != size || h->align != align) {{
        fprintf(stderr, "allocated (%zu, %zu) but freed as (%zu, %zu)\n",
                h->size, h->align, size, align);
        _exit({MISMATCH});
    }}
    h->size = (size_t)-1;
    deallocs++;
    free(h);
}}

void tuo_rt_alloc_thread_exit(void) {{}}

__attribute__((destructor)) static void report(void) {{
    fprintf(stderr, "tuo-balance %ld %ld\n", allocs, deallocs);
}}
"#
    )
}

/// Compile `text` to an object as `tuo build` does.
fn compile(name: &str, text: &str, backend: &dyn CodegenBackend) -> Vec<u8> {
    let mut map = SourceMap::new();
    let file = map.intern_file(name);
    let program_id = map.add_source(file, text).expect("the program fits");
    let mut ids = vec![program_id];
    for module in tuo_stdlib::referenced_by([text]) {
        let file = map.intern_file(module.name);
        ids.push(map.add_source(file, module.source).expect("a module fits"));
    }
    let check = tuo_compiler::check_sources(&map, &ids);
    assert!(!check.has_errors(), "{name}: {:?}", check.diagnostics);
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
        .unwrap_or_else(|error| panic!("{name}: {}", error.message));
    assert!(mir::verify(&program, &check.types).is_empty(), "{name}");
    mir::optimize(&mut program, &check.types);
    backend
        .compile(
            &program,
            &check.types,
            "main",
            EntryAbi::IntReturn,
            &TargetSpec::host(),
        )
        .unwrap_or_else(|error| panic!("{name}: {}", error.message))
        .bytes
}

/// The runtime objects every program links, the checking allocator among them.
fn runtime_objects(dir: &Path) -> Vec<PathBuf> {
    [
        ("trap", tuo_runtime::trap_runtime_c_source()),
        ("effect", tuo_runtime::effect::effect_runtime_c_source()),
        ("map", tuo_runtime::map::map_runtime_c_source()),
        ("checking_alloc", checking_alloc_c_source()),
    ]
    .into_iter()
    .map(|(name, source)| {
        let input = dir.join(format!("{name}.c"));
        let object = dir.join(format!("{name}.o"));
        std::fs::write(&input, source).expect("write a runtime source");
        let status = Command::new("cc")
            .args(["-O2", "-pthread", "-c"])
            .arg(&input)
            .arg("-o")
            .arg(&object)
            .status()
            .expect("launch cc");
        assert!(status.success(), "compiling the {name} runtime failed");
        object
    })
    .collect()
}

/// Build and run one program; `Err` describes a mismatched or missing free.
fn check(
    dir: &Path,
    runtime: &[PathBuf],
    name: &str,
    text: &str,
    backend: &dyn CodegenBackend,
) -> Result<u64, String> {
    let object = dir.join(format!("{name}.o"));
    let exe = dir.join(format!("{name}.bin"));
    std::fs::write(&object, compile(name, text, backend)).expect("write the object");
    let linked = Command::new("cc")
        .arg(&object)
        .args(runtime)
        .args(["-lm", "-pthread", "-o"])
        .arg(&exe)
        .status()
        .expect("launch cc");
    assert!(linked.success(), "{name}: linking failed");
    let input = dir.join(format!("{name}.in"));
    std::fs::write(&input, [b'z'; 300]).expect("write the program's input");
    let output = Command::new(&exe)
        .stdin(std::fs::File::open(&input).expect("open the program's input"))
        .output()
        .expect("run the program");
    for path in [&object, &exe, &input] {
        let _ = std::fs::remove_file(path);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let code = output.status.code();
    if code == Some(MISMATCH) && stderr.contains("but freed as") {
        return Err(format!("{name}: {}", stderr.trim()));
    }
    // A trap aborts with its live blocks still held, and reports no count.
    if code.is_none() || code == Some(tuo_runtime::TRAP_EXIT_STATUS) {
        return Ok(0);
    }
    let counts: Vec<u64> = stderr
        .lines()
        .find_map(|line| line.strip_prefix("tuo-balance "))
        .unwrap_or_else(|| panic!("{name}: no count reported (exit {code:?}): {stderr}"))
        .split(' ')
        .map(|count| count.parse().expect("a count"))
        .collect();
    if counts[0] != counts[1] {
        return Err(format!(
            "{name}: {} allocations but {} frees",
            counts[0], counts[1]
        ));
    }
    Ok(counts[0])
}

/// Every program under test, as `(name, source)`.
fn programs() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = root.join("tests/codegen/fixtures");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&fixtures)
        .expect("the fixtures are readable")
        .map(|entry| entry.expect("a fixture").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "tuo"))
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            !name.is_some_and(|name| UNSUPPORTED.contains(&name))
        })
        .collect();
    paths.sort();
    let workloads = root.join("benchmarks/runtime/programs/tuo");
    paths.extend(WORKLOADS.iter().map(|name| workloads.join(name)));
    let mut programs: Vec<(String, String)> = paths
        .iter()
        .map(|path| {
            let stem = path.file_stem().expect("a file name").to_string_lossy();
            let text = std::fs::read_to_string(path).expect("a readable program");
            (stem.into_owned(), text)
        })
        .collect();
    programs.push(("threads-and-reads".into(), THREADS_AND_READS.into()));
    programs
}

fn check_all(label: &str, backend: &(dyn Fn() -> Box<dyn CodegenBackend> + Sync)) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("alloc_sizes")
        .join(label);
    std::fs::create_dir_all(&dir).expect("scratch dir is creatable");
    let runtime = runtime_objects(&dir);
    let programs = programs();
    let next = AtomicUsize::new(0);
    let problems = Mutex::new(Vec::new());
    let allocating = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let backend = backend();
                while let Some((name, text)) = programs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match check(&dir, &runtime, name, text, &*backend) {
                        Ok(0) => {}
                        Ok(_) => {
                            allocating.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(problem) => problems.lock().expect("no panic").push(problem),
                    }
                }
            });
        }
    });
    let problems = problems.into_inner().expect("no panic");
    assert!(problems.is_empty(), "{label}:\n{}", problems.join("\n"));
    let allocating = allocating.into_inner();
    assert!(
        allocating >= 30,
        "{label}: only {allocating} programs allocated, so this checked little"
    );
}

#[test]
fn cranelift_frees_each_block_as_it_was_allocated() {
    check_all("cranelift", &|| Box::new(CraneliftBackend::new()));
}

#[test]
fn llvm_release_frees_each_block_as_it_was_allocated() {
    check_all("llvm-release", &|| Box::new(LlvmBackend::release()));
}
