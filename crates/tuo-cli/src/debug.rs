//! The `tuo debug` developer tools: raw dumps of the compiler's internal
//! representations for a single file (syntax, AST, HIR, MIR).
//!
//! These are diagnostic aids for working on the compiler, **not** stable
//! language protocols — their output format may change at any time. The
//! syntax dumps tolerate malformed input (the parser is total); the MIR
//! dump requires an accepted program, since MIR is only defined once the
//! front end passes, and the lowered MIR is verified before it is printed
//! (a consumer must never accept unverified MIR). `debug mir --opt`
//! additionally runs the MIR optimization passes (the ones the native build
//! applies) before printing, so the dump shows the optimized MIR a backend
//! consumes; the passes re-verify their output, so it is still verified MIR.
//!
//! The HIR and MIR dumps resolve, so they load the standard-library modules
//! the file names (ADR-0038), as `tuo check` does. The HIR dump shows the
//! user's items only; the MIR dump shows the user's functions plus the library
//! functions they reach. The syntax dumps resolve nothing and load nothing.

use std::path::Path;
use std::process::ExitCode;

use tuo_compiler::ast::{self, Ast};
use tuo_compiler::source::{SourceId, SourceMap};
use tuo_compiler::{diagnostics, hir, mir, parser, resolve};

use crate::stdlib_input::{is_library, with_referenced_stdlib};

/// Which representation to dump.
#[derive(Clone, Debug)]
pub(crate) enum Dump {
    /// The lossless concrete syntax tree.
    Syntax,
    /// The typed AST views.
    Ast,
    /// The lowered high-level IR.
    Hir,
    /// The lowered mid-level IR, optionally restricted to one function and
    /// optionally after the MIR optimization passes.
    Mir {
        /// Restrict the dump to the function with this name.
        filter: Option<String>,
        /// Run the optimization passes before printing.
        opt: bool,
    },
}

/// Dump `file`'s syntax or AST to stdout; parse diagnostics go to stderr.
///
/// The dump itself always succeeds on parseable-with-recovery input (the
/// parser is total); the exit code is a failure only when the file cannot
/// be read at all.
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: stdout carries the dump, stderr the diagnostics"
)]
pub(crate) fn run(dump: Dump, path: &Path) -> ExitCode {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let mut map = SourceMap::new();
    let file = map.intern_file(&path.display().to_string());
    let id = match map.add_source(file, text.as_str()) {
        Ok(id) => id,
        Err(error) => {
            eprintln!("error: {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    if let Dump::Mir { filter, opt } = &dump {
        let program = with_referenced_stdlib(&mut map, &[id]);
        return run_mir(&map, &program, filter.as_deref(), *opt);
    }
    let program = match dump {
        Dump::Hir => with_referenced_stdlib(&mut map, &[id]),
        _ => vec![id],
    };
    let result = parser::parse(map.source(id));

    let rendered = match dump {
        Dump::Syntax => result.tree.render(&text),
        Dump::Ast => ast::render(Ast::new(&result.tree, &text)),
        Dump::Hir => {
            let parses: Vec<_> = program
                .iter()
                .map(|&id| parser::parse(map.source(id)))
                .collect();
            let asts: Vec<Ast<'_>> = parses
                .iter()
                .zip(&program)
                .map(|(parse, &id)| Ast::new(&parse.tree, map.source(id).text()))
                .collect();
            let resolution = resolve::resolve(&asts);
            let mut lowered = hir::lower(&asts, &resolution);
            // The loaded library is resolved against, never shown.
            lowered
                .items
                .retain(|item| !is_library(&map, item_span(item).source()));
            let rendered = hir::render(&lowered, &resolution);
            if !resolution.diagnostics().is_empty() {
                eprint!(
                    "{}",
                    diagnostics::render::render_all(resolution.diagnostics(), &map)
                );
            }
            rendered
        }
        Dump::Mir { .. } => unreachable!("handled above"),
    };
    print!("{rendered}");

    let all = result.all_diagnostics();
    if !all.is_empty() {
        eprint!("{}", diagnostics::render::render_all(&all, &map));
    }
    ExitCode::SUCCESS
}

/// Dump the lowered MIR. Unlike the syntax dumps, MIR of an erroneous
/// program is undefined, so the whole front end must pass first; any
/// front-end error is reported and the dump refused.
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "this is the CLI presentation layer: stdout carries the dump, stderr the diagnostics"
)]
fn run_mir(map: &SourceMap, program: &[SourceId], filter: Option<&str>, opt: bool) -> ExitCode {
    let check = tuo_compiler::check_sources(map, program);
    if !check.diagnostics.is_empty() {
        eprint!(
            "{}",
            diagnostics::render::render_all(&check.diagnostics, map)
        );
    }
    if check.has_errors() {
        eprintln!("error: cannot lower MIR: the program has front-end errors");
        return ExitCode::FAILURE;
    }
    let parses: Vec<_> = program
        .iter()
        .map(|&id| parser::parse(map.source(id)))
        .collect();
    let asts: Vec<Ast<'_>> = parses
        .iter()
        .zip(program)
        .map(|(parse, &id)| Ast::new(&parse.tree, map.source(id).text()))
        .collect();
    let lowered_hir = hir::lower(&asts, &check.resolution);
    let mut program = mir::lower(&lowered_hir, &check.resolution, &check.types);
    // MIR is only meaningful when it verifies; a consumer must never accept
    // unverified MIR, so refuse the dump if lowering produced malformed MIR
    // (this would be a compiler bug, not a user error).
    let problems = mir::verify(&program, &check.types);
    if !problems.is_empty() {
        eprint!("{}", diagnostics::render::render_all(&problems, map));
        eprintln!("error: internal: lowered MIR failed verification");
        return ExitCode::FAILURE;
    }
    // Drop the loaded library's functions nothing reaches, as the native path
    // does, so the dump shows the user's program and what it calls.
    mir::retain_reachable(&mut program, crate::codegen::ENTRY, |f| {
        !is_library(map, f.span.source())
    });
    // With `--opt`, apply the optimization passes the native build runs. The
    // driver re-verifies after each pass, so the printed MIR is still verified.
    // Monomorphization runs first, as it does on the native path, so generic
    // functions appear as their concrete instances.
    if opt {
        if let Err(error) = mir::monomorphize(&mut program, &check.types, &check.resolution) {
            eprintln!("error: {}", error.message);
            return ExitCode::FAILURE;
        }
        let problems = mir::verify(&program, &check.types);
        if !problems.is_empty() {
            eprint!("{}", diagnostics::render::render_all(&problems, map));
            eprintln!("error: internal: monomorphized MIR failed verification");
            return ExitCode::FAILURE;
        }
        let _ = mir::optimize(&mut program, &check.types);
    }
    if let Some(name) = filter {
        program.functions.retain(|function| function.name == name);
        program.skipped.retain(|skipped| skipped.name == name);
        if program.functions.is_empty() && program.skipped.is_empty() {
            eprintln!("error: no function named `{name}`");
            return ExitCode::FAILURE;
        }
    }
    print!("{}", mir::render(&program, &check.resolution));
    ExitCode::SUCCESS
}

/// The span of a lowered top-level item.
fn item_span(item: &hir::Item) -> tuo_compiler::source::Span {
    match item {
        hir::Item::Fn(def) => def.span,
        hir::Item::Struct(def) => def.span,
        hir::Item::Enum(def) => def.span,
        hir::Item::Interface(def) => def.span,
        hir::Item::Impl(def) => def.span,
        hir::Item::Const(def) => def.span,
        hir::Item::Spec(def) => def.span,
    }
}
