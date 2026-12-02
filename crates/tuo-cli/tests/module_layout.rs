//! End-to-end tests pinning how a package's module layout behaves today,
//! driven through the real `tuo` binary in package mode (ADR-0048).
//!
//! A module's path comes from its `module` declaration, never from its file
//! name or directory: a `mod.tuo` is an ordinary file, and moving a file does
//! not move its module. Paths are absolute, so a `super::` or `self::` prefix
//! is refused. These tests record that behaviour so a later change to it is a
//! deliberate one; they do not decide Q-0008.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A unique scratch directory per test, rooted under Cargo's per-crate temp
/// directory.
fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("module_layout")
        .join(name);
    // Start each run from a clean slate.
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch workspace is creatable");
    dir
}

/// Write a package named `p` at `dir`: a manifest with module root `src`, and
/// each `(path under src, text)` module.
fn write_package(dir: &Path, modules: &[(&str, &str)]) {
    fs::write(
        dir.join("tdg.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [modules]\nroot = \"src\"\n\n[dependencies]\n",
    )
    .expect("write manifest");
    for (rel, text) in modules {
        let path = dir.join("src").join(rel);
        fs::create_dir_all(path.parent().expect("a module file has a parent")).expect("module dir");
        fs::write(path, text).expect("write module");
    }
}

/// Run `tuo` with `args`, in working directory `cwd`.
fn run_in(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("the tuo binary runs")
}

/// Everything a command printed, both streams.
fn printed(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The root module: imports `area` from `p::shapes` by its package-qualified
/// path and returns `area(3, 3)`.
const MAIN: &str = "module p;\n\nimport p::shapes::area;\n\nfn main() -> Int {\n    area(3, 3)\n}\n\n\
                    spec main {\n    then main() == 9;\n}\n";

/// The `p::shapes` module, wherever its file lives.
const SHAPES: &str =
    "module p::shapes;\n\npub fn area(take w: Int, take h: Int) -> Int {\n    w * h\n}\n";

/// Assert the package at `dir` checks, runs to 9, and passes its spec.
fn assert_runs_to_nine(dir: &Path) {
    let check = run_in(dir, &["check"]);
    assert!(check.status.success(), "tuo check:\n{}", printed(&check));
    let run = run_in(dir, &["run"]);
    assert_eq!(run.status.code(), Some(9), "tuo run:\n{}", printed(&run));
    let test = run_in(dir, &["test"]);
    assert!(test.status.success(), "tuo test:\n{}", printed(&test));
    assert!(
        printed(&test).contains("1 passed, 0 failed"),
        "{}",
        printed(&test)
    );
}

#[test]
fn a_nested_module_is_imported_by_its_package_qualified_path() {
    let dir = workspace("nested_mod_tuo");
    write_package(
        &dir,
        &[
            ("main.tuo", MAIN),
            ("shapes/mod.tuo", SHAPES),
            (
                "shapes/circle.tuo",
                "module p::shapes::circle;\n\npub fn diameter(take r: Int) -> Int {\n    2 * r\n}\n",
            ),
        ],
    );
    assert_runs_to_nine(&dir);
}

#[test]
fn the_file_name_does_not_decide_the_module() {
    // The same `module p::shapes;` file, beside the directory instead of in
    // it, and under a name that is neither `mod.tuo` nor `shapes.tuo`.
    let beside = workspace("renamed_beside");
    write_package(&beside, &[("main.tuo", MAIN), ("shapes.tuo", SHAPES)]);
    assert_runs_to_nine(&beside);

    let elsewhere = workspace("renamed_elsewhere");
    write_package(
        &elsewhere,
        &[("main.tuo", MAIN), ("elsewhere/anything.tuo", SHAPES)],
    );
    assert_runs_to_nine(&elsewhere);
}

/// Write a package whose root module imports `area` through `path`.
fn write_importing(dir: &Path, path: &str) {
    let main = format!("module p;\n\nimport {path};\n\nfn main() -> Int {{\n    area(3, 3)\n}}\n");
    write_package(dir, &[("main.tuo", &main), ("shapes/mod.tuo", SHAPES)]);
}

#[test]
fn a_super_prefix_is_an_unresolved_import_naming_super() {
    let dir = workspace("super_prefix");
    write_importing(&dir, "super::shapes::area");
    let check = run_in(&dir, &["check"]);
    let text = printed(&check);
    assert!(!check.status.success(), "{text}");
    assert!(
        text.contains("error[R0003]: unresolved import: module `super` does not exist"),
        "{text}"
    );
}

#[test]
fn a_self_prefix_is_rejected() {
    // Only the rejection is pinned: today's diagnostic is a parser recovery
    // error that does not mention `self` (see ADR-0048's known defects).
    let dir = workspace("self_prefix");
    write_importing(&dir, "self::shapes::area");
    let check = run_in(&dir, &["check"]);
    assert!(!check.status.success(), "{}", printed(&check));
}

#[test]
fn the_same_name_in_two_declared_modules_does_not_collide() {
    let dir = workspace("same_name_two_modules");
    write_package(
        &dir,
        &[
            (
                "main.tuo",
                "module p;\n\npub fn area(take w: Int, take h: Int) -> Int {\n    w + h\n}\n\n\
                 fn main() -> Int {\n    area(3, 3) + p::shapes::area(3, 3)\n}\n",
            ),
            ("shapes/mod.tuo", SHAPES),
        ],
    );
    let run = run_in(&dir, &["run"]);
    assert_eq!(run.status.code(), Some(15), "tuo run:\n{}", printed(&run));
}

#[test]
fn the_same_name_in_one_declared_module_is_a_duplicate_definition() {
    // A subdirectory file that declares the root's own module joins it.
    let dir = workspace("same_name_one_module");
    write_package(
        &dir,
        &[
            (
                "main.tuo",
                "module p;\n\npub fn area(take w: Int, take h: Int) -> Int {\n    w + h\n}\n\n\
                 fn main() -> Int {\n    area(3, 3)\n}\n",
            ),
            (
                "shapes/mod.tuo",
                "module p;\n\npub fn area(take w: Int, take h: Int) -> Int {\n    w * h\n}\n",
            ),
        ],
    );
    let check = run_in(&dir, &["check"]);
    let text = printed(&check);
    assert!(!check.status.success(), "{text}");
    assert!(
        text.contains("error[R0001]: the name `area` is defined multiple times"),
        "{text}"
    );
}
