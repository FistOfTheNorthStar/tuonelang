//! The `tuo build` and `tuo run` commands: native compilation via the backend.
//!
//! Both drive the same pipeline: run the front end, lower the accepted program
//! to **verified** MIR, hand it to a native backend behind the tuonelang-owned
//! [`CodegenBackend`](tuo_codegen::CodegenBackend) interface, then link the
//! emitted object together with the runtime's trap shim (compiled from
//! [`tuo_runtime::trap_runtime_c_source`]), effect shim (compiled from
//! [`tuo_runtime::effect::effect_runtime_c_source`], ADR-0006 Stage B),
//! allocator shim (compiled from [`tuo_runtime::alloc::alloc_runtime_c_source`],
//! ADR-0009 Stage B), and map shim (compiled from
//! [`tuo_runtime::map::map_runtime_c_source`], ADR-0011 Stage B) into a native
//! executable using the platform `cc`. The shims are compiled once, when `tuo`
//! itself is built (`build.rs`), and linked as objects; only a compiler that
//! could not precompile them compiles them per build.
//!
//! Which backend runs is a `--release` choice, and the *only* thing it changes
//! is speed: the default debug build uses the [Cranelift
//! backend](tuo_codegen_cranelift) (fast, unoptimized), and `--release` uses the
//! optimizing [LLVM backend](tuo_codegen_llvm). Both agree with the reference
//! interpreter — and each other — on every program's observable result, pinned
//! by the three-way differential suite. The CLI selects between them through the
//! shared interface and never sees a Cranelift or LLVM type.
//!
//! - `tuo build` writes the executable to disk (next to the first input, or to
//!   `-o <path>`) and stops.
//! - `tuo run` builds to a temporary executable, runs it, and propagates its
//!   exit status — which, by the v0 entry ABI, is the integer the program's
//!   entry returns. That is the same value the reference interpreter observes
//!   running the same entry, so a native run and an interpreted run agree.
//!
//! The chosen entry is the function named `main`. The backend requires it to be
//! nullary and to return an integer (its value becomes the process exit code);
//! anything else is refused with a clear message rather than mis-compiled.
//!
//! Human mode reports progress and errors on stderr; a machine format drives the
//! [`crate::protocol`] event stream on stdout (`started` → `progress` per stage
//! → `finished` with an artifact/exit summary).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::json;
use tuo_codegen::{CodegenBackend, CodegenError, EntryAbi, ObjectArtifact, TargetSpec};
use tuo_codegen_cranelift::CraneliftBackend;
use tuo_codegen_llvm::LlvmBackend;
use tuo_compiler::ast::Ast;
use tuo_compiler::source::{SourceId, SourceMap};
use tuo_compiler::{diagnostics, hir, mir, parser, types};

use crate::output::OutputMode;

// `PRECOMPILED_RUNTIME`: the C runtime shims compiled once by `build.rs`.
include!(concat!(env!("OUT_DIR"), "/runtime_objects.rs"));
use crate::protocol::{self, Emitter, Event, ProtocolCommand, Status};

/// The entry function a built program starts at.
pub(crate) const ENTRY: &str = "main";

/// `tuo build [-o out] [--release] <files>`: compile to a native executable.
pub(crate) fn build(
    output: Option<PathBuf>,
    release: bool,
    files: &[PathBuf],
    mode: OutputMode,
) -> ExitCode {
    drive(files, output, Backend::select(release), Mode::Build, mode)
}

/// `tuo run [--release] <files>`: compile to a temporary executable and run it.
pub(crate) fn run(release: bool, files: &[PathBuf], mode: OutputMode) -> ExitCode {
    drive(files, None, Backend::select(release), Mode::Run, mode)
}

/// Which native backend a build uses. The debug build favors fast compilation
/// (Cranelift, unoptimized); the release build favors fast *output* (LLVM's
/// standard optimization pipeline). Both implement the same
/// [`CodegenBackend`](tuo_codegen::CodegenBackend) and must produce a program
/// that agrees with the reference interpreter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// The default: the Cranelift backend, emitting unoptimized code quickly.
    Cranelift,
    /// `--release`: the LLVM backend, running LLVM's standard optimizer.
    Llvm,
}

impl Backend {
    /// The backend `--release` selects: LLVM when set, Cranelift otherwise.
    fn select(release: bool) -> Self {
        if release { Self::Llvm } else { Self::Cranelift }
    }

    /// Compile `program` with this backend behind the shared interface.
    fn compile(
        self,
        program: &mir::Program,
        types: &types::TypeckResult,
        target: &TargetSpec,
    ) -> Result<ObjectArtifact, CodegenError> {
        // Each backend is a distinct concrete type; both are driven only through
        // the `CodegenBackend` trait, so no Cranelift or LLVM type is named here.
        let backend: &dyn CodegenBackend = match self {
            Self::Cranelift => &CraneliftBackend::new(),
            Self::Llvm => &LlvmBackend::release(),
        };
        backend.compile(program, types, ENTRY, EntryAbi::IntReturn, target)
    }

    /// The stable backend name for the progress/summary reporting.
    fn name(self) -> &'static str {
        match self {
            Self::Cranelift => "cranelift",
            Self::Llvm => "llvm",
        }
    }
}

/// Which command is being driven.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Build,
    Run,
}

impl Mode {
    fn command(self) -> ProtocolCommand {
        match self {
            Self::Build => ProtocolCommand::Build,
            Self::Run => ProtocolCommand::Run,
        }
    }
}

/// The shared body of `build` and `run`.
fn drive(
    files: &[PathBuf],
    output: Option<PathBuf>,
    backend: Backend,
    kind: Mode,
    mode: OutputMode,
) -> ExitCode {
    let command = kind.command();
    let (map, sources) = match load(files, command, mode) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    drive_loaded(&map, &sources, files, output, backend, kind, mode)
}

/// Compile and finish an already-loaded program snapshot. Shared by `tuo build`
/// (which loads files) and the package-aware `tuo build` (which loads a
/// resolved package graph). `names` labels the inputs in machine output.
fn drive_loaded(
    map: &SourceMap,
    sources: &[SourceId],
    names: &[PathBuf],
    output: Option<PathBuf>,
    backend: Backend,
    kind: Mode,
    mode: OutputMode,
) -> ExitCode {
    let command = kind.command();
    match compile_and_finish(map, sources, names, output, backend, kind, mode) {
        Ok(code) => code,
        Err(outcome) => report_failure(map, names, command, mode, outcome),
    }
}

/// The package-aware `tuo build`: compile an already-resolved package graph to
/// a native executable. `release` selects the LLVM backend as usual.
pub(crate) fn build_loaded(
    map: &SourceMap,
    sources: &[SourceId],
    names: &[PathBuf],
    output: Option<PathBuf>,
    release: bool,
    mode: OutputMode,
) -> ExitCode {
    drive_loaded(
        map,
        sources,
        names,
        output,
        Backend::select(release),
        Mode::Build,
        mode,
    )
}

/// The package-aware `tuo run`: compile an already-resolved package graph to a
/// temporary executable and run it, exiting with the program's own status.
pub(crate) fn run_loaded(
    map: &SourceMap,
    sources: &[SourceId],
    names: &[PathBuf],
    release: bool,
    mode: OutputMode,
) -> ExitCode {
    drive_loaded(
        map,
        sources,
        names,
        None,
        Backend::select(release),
        Mode::Run,
        mode,
    )
}

/// A failure carrying enough to report through either output mode.
enum Failure {
    /// The front end rejected the program; carries its diagnostics.
    FrontEnd(Vec<diagnostics::Diagnostic>),
    /// A backend/link/run step failed; carries a category and message.
    Step {
        stage: &'static str,
        message: String,
        unsupported: bool,
        /// The located `T0022` runnable-core advisories of this program, if
        /// any. A backend refuses an unlowerable construct at
        /// storage-classification time, where it knows the function but not
        /// the span; the front end already computed exactly which written
        /// types are outside the core, so rendering them here turns a
        /// spanless refusal into a diagnostic pointing at the real cause.
        advisories: Vec<diagnostics::Diagnostic>,
    },
}

/// Run the whole pipeline; on success return the process exit code to use.
fn compile_and_finish(
    map: &SourceMap,
    sources: &[SourceId],
    files: &[PathBuf],
    output: Option<PathBuf>,
    backend: Backend,
    kind: Mode,
    mode: OutputMode,
) -> Result<ExitCode, Failure> {
    let command = kind.command();
    let mut emitter = mode.emitter(command);
    emit(&mut emitter, mode, &Event::started(&display_all(files)));

    // Front end → verified MIR. The check result owns the real `TypeckResult`
    // handed to the backend, so it stays alive for the whole compile.
    emit_progress(&mut emitter, mode, "checking", "running the front end");
    let check = tuo_compiler::check_sources(map, sources);
    if check.has_errors() {
        return Err(Failure::FrontEnd(check.diagnostics));
    }
    // Re-parse to re-derive the ASTs MIR lowering needs (the same pattern the
    // `debug mir` tool uses); the trees live for the backend call below.
    let parses: Vec<_> = sources
        .iter()
        .map(|&id| parser::parse(map.source(id)))
        .collect();
    let asts: Vec<Ast<'_>> = parses
        .iter()
        .zip(sources)
        .map(|(parse, &id)| Ast::new(&parse.tree, map.source(id).text()))
        .collect();
    let lowered_hir = hir::lower(&asts, &check.resolution);
    let mut program = mir::lower(&lowered_hir, &check.resolution, &check.types);
    // A backend must never consume unverified MIR; refuse if lowering somehow
    // produced malformed MIR (a compiler bug, not a user error).
    if !mir::verify(&program, &check.types).is_empty() {
        return Err(Failure::Step {
            stage: "codegen",
            message: "internal: lowered MIR failed verification".to_owned(),
            unsupported: false,
            advisories: Vec::new(),
        });
    }

    // Optimize the verified MIR before handing it to the backend. Every pass
    // is a meaning-preserving rewrite (the interpreter's result on the
    // *unoptimized* MIR is the reference the differential suites pin against),
    // and the driver re-verifies after each pass, so `program` remains
    // verified MIR a backend may consume. Both backends run over the optimized
    // MIR; the release backend layers LLVM's own optimizer on top.
    // A loaded standard-library module (ADR-0038) is compiled only as far as
    // the program reaches into it: an unused library function cannot change
    // the program's behavior, but it can be outside the native subset (the
    // generic `std::collections::pair`). Everything the user wrote is kept, so
    // their own unsupported code is still refused, used or not.
    mir::retain_reachable(&mut program, ENTRY, |f| {
        !crate::stdlib_input::is_library(map, f.span.source())
    });
    // A body lowering declined (a v0 limit) is absent from the program; say
    // which one the build needs and why, before a backend can only report a
    // call that leaves the program.
    // Not `unsupported`: that note promises the interpreter can still run
    // the program, and it cannot run a body that was never lowered either.
    if let Some(skipped) = mir::needed_skipped(&program, ENTRY) {
        return Err(Failure::Step {
            stage: "lowering",
            message: format!("`{}` was not lowered: {}", skipped.name, skipped.reason),
            unsupported: false,
            advisories: Vec::new(),
        });
    }
    // A generic function has no layout until it is instantiated (ADR-0027):
    // clone one copy per concrete type-argument list a call reaches, then
    // re-verify, since the instances are new MIR a backend will consume.
    if let Err(error) = mir::monomorphize(&mut program, &check.types, &check.resolution) {
        return Err(Failure::Step {
            stage: "codegen",
            message: error.message,
            unsupported: true,
            advisories: runnable_core_advisories(&check.diagnostics),
        });
    }
    if !mir::verify(&program, &check.types).is_empty() {
        return Err(Failure::Step {
            stage: "codegen",
            message: "internal: monomorphized MIR failed verification".to_owned(),
            unsupported: false,
            advisories: Vec::new(),
        });
    }
    emit_progress(
        &mut emitter,
        mode,
        "optimizing",
        "running MIR optimization passes",
    );
    let _opt = mir::optimize(&mut program, &check.types);

    // Backend → object. The backend receives the real, verified MIR and the
    // real type-check result — no leaked placeholders.
    emit_progress(
        &mut emitter,
        mode,
        "codegen",
        &format!("generating native code ({} backend)", backend.name()),
    );
    let target = TargetSpec::host();
    let artifact = backend
        .compile(&program, &check.types, &target)
        .map_err(|error| codegen_failure(error, runnable_core_advisories(&check.diagnostics)))?;

    // Link object + runtime → executable.
    emit_progress(&mut emitter, mode, "linking", "linking the executable");
    let exe_path = executable_path(files, output.as_deref(), kind);
    link(&artifact, &exe_path).map_err(|message| Failure::Step {
        stage: "linking",
        message,
        unsupported: false,
        advisories: Vec::new(),
    })?;

    match kind {
        Mode::Build => {
            let summary = json!({
                "artifact": exe_path.display().to_string(),
                "backend": backend.name(),
            });
            emit_finished(&mut emitter, mode, Status::Ok, summary);
            report_build_human(mode, &exe_path);
            Ok(ExitCode::SUCCESS)
        }
        Mode::Run => {
            emit_progress(&mut emitter, mode, "running", "running the program");
            let status = Command::new(&exe_path)
                .status()
                .map_err(|error| Failure::Step {
                    stage: "running",
                    message: format!("could not run the built executable: {error}"),
                    unsupported: false,
                    advisories: Vec::new(),
                })?;
            let code = status.code().unwrap_or_else(|| signal_exit_code(&status));
            // The tooling operation *succeeded*: the program was built, linked,
            // and ran to completion. The program's own result is data in the
            // summary (`exit_status`), not a tooling error — a program that
            // deliberately returns a non-zero code is not a `run` failure. A
            // trap is the exception: it is an abnormal termination, so the run
            // is reported as an error.
            let trapped = code == tuo_runtime::TRAP_EXIT_STATUS;
            let summary = json!({
                "exit_status": code,
                "trapped": trapped,
                "backend": backend.name(),
            });
            let overall = if trapped { Status::Error } else { Status::Ok };
            emit_finished(&mut emitter, mode, overall, summary);
            // Clean up the temporary executable; ignore removal errors.
            let _ = std::fs::remove_file(&exe_path);
            Ok(exit_code_from(code))
        }
    }
}

/// The outcome of a self-contained native compile-link-run (used by the corpus
/// validator's [`NativeExecutor`] seam). Unlike the `build`/`run` commands, this
/// helper emits no protocol events and prints nothing; it just reports what
/// happened so a caller can record it.
pub(crate) enum NativeRunResult {
    /// The program compiled, linked, ran, and terminated with this exit status.
    Ran { exit_status: i32 },
    /// A compile, link, or run step failed.
    Failed { reason: String },
}

/// Compile the already-loaded program to native code with the default
/// (Cranelift) backend, link it with the runtime, run the produced binary in a
/// temporary location, and report the outcome. Never panics and never prints:
/// every failure is a [`NativeRunResult::Failed`].
///
/// This is the machinery the corpus pipeline cannot perform on its own (it needs
/// a concrete backend and `cc`), exposed as a reusable helper so the CLI can
/// inject it as the corpus validator's native-execution seam.
pub(crate) fn native_run(map: &SourceMap, sources: &[SourceId]) -> NativeRunResult {
    // Front end → verified, optimized MIR (the same path `build`/`run` take,
    // without the protocol emission).
    let check = tuo_compiler::check_sources(map, sources);
    if check.has_errors() {
        return NativeRunResult::Failed {
            reason: "the program does not pass the front end".to_owned(),
        };
    }
    let parses: Vec<_> = sources
        .iter()
        .map(|&id| parser::parse(map.source(id)))
        .collect();
    let asts: Vec<Ast<'_>> = parses
        .iter()
        .zip(sources)
        .map(|(parse, &id)| Ast::new(&parse.tree, map.source(id).text()))
        .collect();
    let lowered_hir = hir::lower(&asts, &check.resolution);
    let mut program = mir::lower(&lowered_hir, &check.resolution, &check.types);
    if !mir::verify(&program, &check.types).is_empty() {
        return NativeRunResult::Failed {
            reason: "lowered MIR failed verification".to_owned(),
        };
    }
    mir::retain_reachable(&mut program, ENTRY, |f| {
        !crate::stdlib_input::is_library(map, f.span.source())
    });
    if let Some(skipped) = mir::needed_skipped(&program, ENTRY) {
        return NativeRunResult::Failed {
            reason: format!(
                "lowering: `{}` was not lowered: {}",
                skipped.name, skipped.reason
            ),
        };
    }
    if let Err(error) = mir::monomorphize(&mut program, &check.types, &check.resolution) {
        return NativeRunResult::Failed {
            reason: format!("codegen: {}", error.message),
        };
    }
    if !mir::verify(&program, &check.types).is_empty() {
        return NativeRunResult::Failed {
            reason: "monomorphized MIR failed verification".to_owned(),
        };
    }
    let _opt = mir::optimize(&mut program, &check.types);

    let target = TargetSpec::host();
    let artifact = match Backend::Cranelift.compile(&program, &check.types, &target) {
        Ok(artifact) => artifact,
        Err(error) => {
            return NativeRunResult::Failed {
                reason: format!("codegen: {}", error.message),
            };
        }
    };

    // Link + run in a unique temp path so concurrent validations don't collide.
    let mut exe_path = std::env::temp_dir();
    exe_path.push(format!("tuo-corpus-{}", std::process::id()));
    if let Err(message) = link(&artifact, &exe_path) {
        return NativeRunResult::Failed {
            reason: format!("linking: {message}"),
        };
    }
    let status = Command::new(&exe_path).status();
    let _ = std::fs::remove_file(&exe_path);
    match status {
        Ok(status) => {
            let code = status.code().unwrap_or_else(|| signal_exit_code(&status));
            NativeRunResult::Ran { exit_status: code }
        }
        Err(error) => NativeRunResult::Failed {
            reason: format!("running the built executable: {error}"),
        },
    }
}

/// The runnable-core advisories among `diagnostics` — the located warnings
/// naming exactly which constructs the native backends cannot lower (see
/// `tuo_compiler`'s `native_core`).
///
/// `T0022` carries them: a heap-wrapper **value** in storage position. It is
/// a warning, and exists so a backend's storage-classification refusal —
/// which knows the offending function but not the span — can be reported at
/// the construct that caused it. (`T0023`, the generic-declaration advisory,
/// retired when ADR-0027 Stage B monomorphized generic functions.)
fn runnable_core_advisories(
    diagnostics: &[diagnostics::Diagnostic],
) -> Vec<diagnostics::Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| {
            let code = diagnostic.code.to_string();
            code == "T0022"
        })
        .cloned()
        .collect()
}

/// Map a [`CodegenError`] to a reportable failure, preserving "unsupported".
///
/// `advisories` are the program's located `T0022` diagnostics. A backend
/// refuses an unlowerable construct at storage-classification time, where it
/// knows the offending function but not the span; carrying the front end's
/// advisories lets the report point at the written type instead.
fn codegen_failure(error: CodegenError, advisories: Vec<diagnostics::Diagnostic>) -> Failure {
    let unsupported = error.is_unsupported();
    Failure::Step {
        stage: "codegen",
        message: error.message,
        unsupported,
        advisories: if unsupported { advisories } else { Vec::new() },
    }
}

/// Link the backend's object together with the runtime trap shim, the runtime
/// effect shim, the runtime allocator shim, and the runtime map shim into an
/// executable at `exe_path`, using the platform `cc`. The effect shim
/// (ADR-0006 Stage B: `tuo_rt_write`/`tuo_rt_read_byte`/`tuo_rt_exit`), the
/// allocator shim (ADR-0009 Stage B: `tuo_rt_alloc`/`tuo_rt_dealloc`), and the
/// map shim (ADR-0011 Stage B: the `tuo_rt_map_*` table) are linked
/// unconditionally, like `-lm` — harmless for a program that never allocates or
/// performs an effect, required the moment one builds a `String`/`Array`/`Map`
/// or writes to a descriptor.
fn link(artifact: &ObjectArtifact, exe_path: &Path) -> Result<(), String> {
    let dir = exe_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("tuo_program");

    // Write the object next to the target executable.
    let object_path = dir.join(format!("{stem}.tuo.o"));
    std::fs::write(&object_path, &artifact.bytes)
        .map_err(|error| format!("writing the object file: {error}"))?;

    // The runtime shims: the objects `build.rs` precompiled when `tuo` was
    // built, or — when it could not (a cross-built compiler, no `cc` at build
    // time) — their C sources, compiled here. Either way the linker resolves
    // the runtime symbols without dragging in a Rust runtime.
    let mut shims = Vec::new();
    match PRECOMPILED_RUNTIME {
        Some(objects) => {
            for (name, bytes) in objects {
                let path = dir.join(format!("{stem}.tuo_rt_{name}.o"));
                std::fs::write(&path, bytes)
                    .map_err(|error| format!("writing the {name} runtime object: {error}"))?;
                shims.push(path);
            }
        }
        None => {
            let sources = [
                ("trap", tuo_runtime::trap_runtime_c_source()),
                ("effect", tuo_runtime::effect::effect_runtime_c_source()),
                ("alloc", tuo_runtime::alloc::alloc_runtime_c_source()),
                ("map", tuo_runtime::map::map_runtime_c_source()),
            ];
            for (name, source) in sources {
                let path = dir.join(format!("{stem}.tuo_rt_{name}.c"));
                std::fs::write(&path, source)
                    .map_err(|error| format!("writing the {name} runtime shim: {error}"))?;
                shims.push(path);
            }
        }
    }

    // `cc object shims… -lm -o exe` — the platform driver picks the linker and
    // the correct startup files, so the produced binary has a real `main`
    // entry point and a working C ABI on every supported host. `-lm` resolves
    // the C math library's `fmod`/`fmodf`, which the Cranelift backend calls
    // for float remainder (Cranelift has no `frem` instruction) — harmless on
    // macOS (libm is part of libSystem), required on Linux. The shims are
    // optimized (`-O2`, in `build.rs` or here) in every build, the way a
    // language's runtime library ships optimized even under a debug profile:
    // the debug/release choice governs the *program's* code, which the
    // backend has already compiled into the object, and `cc` hands that
    // object to the linker untouched.
    let status = Command::new("cc")
        .arg("-O2")
        .arg(&object_path)
        .args(&shims)
        .arg("-lm")
        .arg("-pthread")
        .arg("-o")
        .arg(exe_path)
        .status()
        .map_err(|error| format!("could not launch the linker (cc): {error}"))?;

    // Clean up the intermediates regardless of link outcome.
    let _ = std::fs::remove_file(&object_path);
    for shim in &shims {
        let _ = std::fs::remove_file(shim);
    }

    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "the linker (cc) failed with status {}",
            status.code().unwrap_or(-1)
        ))
    }
}

/// Where to write the built executable.
///
/// `build` honors `-o`, else names it after the first input's stem (dropping
/// the `.tuo` extension) in the current directory. `run` always builds to a
/// unique temporary path.
fn executable_path(files: &[PathBuf], output: Option<&Path>, kind: Mode) -> PathBuf {
    if let (Mode::Build, Some(path)) = (kind, output) {
        return path.to_path_buf();
    }
    let stem = files
        .first()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("a")
        .to_owned();
    match kind {
        Mode::Build => PathBuf::from(stem),
        Mode::Run => {
            // A per-process temp path in the system temp dir; the pid keeps
            // concurrent runs from colliding.
            let mut path = std::env::temp_dir();
            path.push(format!("tuo-run-{}-{stem}", std::process::id()));
            path
        }
    }
}

/// Convert an exit code integer to an [`ExitCode`], clamping to a byte (the
/// portable exit-status width).
fn exit_code_from(code: i32) -> ExitCode {
    ExitCode::from((code & 0xff) as u8)
}

/// A synthetic exit code for a process killed by a signal (no natural
/// `status.code()`), following the `128 + signal` Unix convention where
/// available; falls back to a generic failure otherwise.
fn signal_exit_code(status: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    let _ = status;
    1
}

// ---- loading & reporting ----

/// Load `files` into one program snapshot, reporting a read error through
/// `mode`.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: in human mode read errors go to stderr"
)]
fn load(
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
) -> Result<(SourceMap, Vec<SourceId>), ExitCode> {
    let mut map = SourceMap::new();
    let mut sources = Vec::new();
    for path in files {
        let display = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if mode.is_machine() {
                    protocol::io_error(command, mode, &display, &error.to_string());
                } else {
                    eprintln!("error: cannot read {display}: {error}");
                }
                return Err(ExitCode::FAILURE);
            }
        };
        let file = map.intern_file(&display);
        match map.add_source(file, text.as_str()) {
            Ok(id) => sources.push(id),
            Err(error) => {
                if mode.is_machine() {
                    protocol::io_error(command, mode, &display, &error.to_string());
                } else {
                    eprintln!("error: {display}: {error}");
                }
                return Err(ExitCode::FAILURE);
            }
        }
    }
    let program = crate::stdlib_input::with_referenced_stdlib(&mut map, &sources);
    Ok((map, program))
}

/// Report a failure through the active output mode and return a failure exit.
fn report_failure(
    map: &SourceMap,
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
    failure: Failure,
) -> ExitCode {
    if mode.is_machine() {
        report_failure_machine(map, files, command, mode, &failure);
    } else {
        report_failure_human(map, &failure);
    }
    ExitCode::FAILURE
}

/// Machine mode: emit a well-formed, terminated error stream.
fn report_failure_machine(
    map: &SourceMap,
    files: &[PathBuf],
    command: ProtocolCommand,
    mode: OutputMode,
    failure: &Failure,
) {
    let Some(mut emitter) = mode.emitter(command) else {
        return;
    };
    let write = (|| -> std::io::Result<()> {
        emitter.emit(&Event::started(&display_all(files)))?;
        let summary = match failure {
            Failure::FrontEnd(problems) => {
                for problem in problems {
                    emitter.emit(&Event::diagnostic(problem, map))?;
                }
                json!({ "reason": "front-end errors" })
            }
            // `advisories` are a human-presentation aid: in a machine format
            // the located `T0022` warnings already travel as their own
            // diagnostic events, so the payload does not repeat them.
            Failure::Step {
                stage,
                message,
                unsupported,
                advisories: _,
            } => json!({ "stage": stage, "message": message, "unsupported": unsupported }),
        };
        emitter.emit(&Event::finished(Status::Error, summary))?;
        emitter.finish()
    })();
    if write.is_err() {
        mode.log("protocol: stdout write failed");
    }
}

/// Human mode: render the failure to stderr.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: diagnostics and errors go to stderr"
)]
fn report_failure_human(map: &SourceMap, failure: &Failure) {
    match failure {
        Failure::FrontEnd(problems) => {
            if !problems.is_empty() {
                eprint!("{}", diagnostics::render::render_all(problems, map));
            }
            eprintln!("error: cannot build: the program has front-end errors");
        }
        Failure::Step {
            stage,
            message,
            unsupported,
            advisories,
        } => {
            if *unsupported {
                // The backend's message names the function but carries no
                // span. The front end already located the cause, so render
                // those advisories first: the user sees the offending type
                // before the refusal that follows from it.
                if !advisories.is_empty() {
                    eprint!("{}", diagnostics::render::render_all(advisories, map));
                }
                eprintln!(
                    "error: cannot build ({stage}): {message}\n\
                     note: this program is outside the native backend's current subset; \
                     `tuo spec`/`tuo verify` can still execute it on the reference interpreter"
                );
            } else {
                eprintln!("error: {stage}: {message}");
            }
        }
    }
}

/// Human mode: announce a successful build.
#[expect(
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: status goes to stderr"
)]
fn report_build_human(mode: OutputMode, exe_path: &Path) {
    if !mode.is_machine() {
        eprintln!("built {}", exe_path.display());
    }
}

// ---- protocol emission helpers ----

/// Emit an event through the optional emitter, logging a write failure.
fn emit(emitter: &mut Option<Emitter<std::io::Stdout>>, mode: OutputMode, event: &Event) {
    if let Some(emitter) = emitter {
        if emitter.emit(event).is_err() {
            mode.log("protocol: stdout write failed");
        }
    }
}

/// Emit a `progress` event (machine mode only).
fn emit_progress(
    emitter: &mut Option<Emitter<std::io::Stdout>>,
    mode: OutputMode,
    stage: &str,
    message: &str,
) {
    emit(emitter, mode, &Event::progress(stage, message));
}

/// Emit the terminal `finished` event and flush the stream.
fn emit_finished(
    emitter: &mut Option<Emitter<std::io::Stdout>>,
    mode: OutputMode,
    status: Status,
    summary: serde_json::Value,
) {
    if let Some(emitter) = emitter {
        let write = (|| -> std::io::Result<()> {
            emitter.emit(&Event::finished(status, summary))?;
            emitter.finish()
        })();
        if write.is_err() {
            mode.log("protocol: stdout write failed");
        }
    }
}

/// The display strings of every input path.
fn display_all(files: &[PathBuf]) -> Vec<String> {
    files.iter().map(|p| p.display().to_string()).collect()
}
