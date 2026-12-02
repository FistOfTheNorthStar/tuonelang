//! Filesystem-level tests for dependency resolution, over real temporary
//! package trees. These pin the resolver's graph behavior — transitive path
//! dependencies, deterministic ordering, cycle and duplicate detection,
//! checksum drift — directly, without going through the CLI.

use std::fs;
use std::path::{Path, PathBuf};

use tuo_package::{Lockfile, ResolveError, resolve, verify_against_lock};

/// A unique scratch directory per test.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("resolve")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir is creatable");
    dir
}

/// Write a minimal package at `dir`: a manifest naming `name` (with the given
/// `[dependencies]` body) and one module under `src/`.
fn write_package(dir: &Path, name: &str, deps: &str, module: &str) {
    fs::create_dir_all(dir.join("src")).expect("src dir");
    fs::write(
        dir.join("tdg.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [modules]\nroot = \"src\"\n\n[dependencies]\n{deps}"
        ),
    )
    .expect("write manifest");
    fs::write(dir.join("src/lib.tuo"), module).expect("write module");
}

#[test]
fn resolves_a_transitive_path_graph_in_name_order() {
    let root = scratch("transitive");
    // app -> util -> core
    write_package(
        &root.join("core"),
        "core",
        "",
        "module core;\n\npub fn id(take x: Int) -> Int {\n    x\n}\n",
    );
    write_package(
        &root.join("util"),
        "util",
        "core = { path = \"../core\" }\n",
        "module util;\n\npub fn u() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("app"),
        "app",
        "util = { path = \"../util\" }\n",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );

    let graph = resolve(&root.join("app")).expect("resolves");
    assert_eq!(graph.root.as_str(), "app");
    // Every package in the graph, in name order.
    let names: Vec<&str> = graph.packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["app", "core", "util"]);

    // The lockfile pins the whole graph.
    let lock = graph.to_lockfile();
    assert_eq!(lock.packages.len(), 3);
    assert_eq!(
        lock.package("app").expect("app locked").dependencies,
        vec!["util".to_string()]
    );
    assert_eq!(
        lock.package("util").expect("util locked").dependencies,
        vec!["core".to_string()]
    );

    // Every module across the graph is available to a host, in a stable order.
    let modules = graph.all_modules();
    assert_eq!(modules.len(), 3);
}

#[test]
fn detects_a_dependency_cycle() {
    let root = scratch("cycle");
    // a -> b -> a
    write_package(
        &root.join("a"),
        "a",
        "b = { path = \"../b\" }\n",
        "module a;\n\nfn f() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("b"),
        "b",
        "a = { path = \"../a\" }\n",
        "module b;\n\nfn g() -> Int {\n    0\n}\n",
    );
    let err = resolve(&root.join("a")).expect_err("cycle is rejected");
    assert!(matches!(err, ResolveError::Cycle(_)), "got {err}");
}

#[test]
fn detects_two_packages_claiming_the_same_name() {
    let root = scratch("duplicate");
    // app depends on two different directories that both call themselves `dup`.
    write_package(
        &root.join("app"),
        "app",
        "dup = { path = \"../dup1\" }\ndup2 = { path = \"../dup2\" }\n",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("dup1"),
        "dup",
        "",
        "module dup;\n\nfn a() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("dup2"),
        "dup",
        "",
        "module dup;\n\nfn b() -> Int {\n    1\n}\n",
    );
    let err = resolve(&root.join("app")).expect_err("duplicate name rejected");
    assert!(
        matches!(err, ResolveError::DuplicateName { .. }),
        "got {err}"
    );
}

#[test]
fn a_missing_dependency_directory_is_reported() {
    let root = scratch("missing_dep");
    write_package(
        &root.join("app"),
        "app",
        "ghost = { path = \"../ghost\" }\n",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );
    let err = resolve(&root.join("app")).expect_err("missing dep rejected");
    assert!(matches!(err, ResolveError::MissingManifest(_)), "got {err}");
}

#[test]
fn checksum_drift_is_detected_against_a_prior_lock() {
    let root = scratch("drift");
    write_package(
        &root.join("app"),
        "app",
        "dep = { path = \"../dep\" }\n",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("dep"),
        "dep",
        "",
        "module dep;\n\npub fn v() -> Int {\n    1\n}\n",
    );

    // Resolve once and capture the lockfile.
    let first = resolve(&root.join("app")).expect("first resolve");
    let lock = first.to_lockfile();

    // Tamper with the dependency, then re-resolve and verify against the lock.
    fs::write(
        root.join("dep/src/lib.tuo"),
        "module dep;\n\npub fn v() -> Int {\n    2\n}\n",
    )
    .expect("tamper dep");
    let second = resolve(&root.join("app")).expect("second resolve");
    let err = verify_against_lock(&second, &lock).expect_err("drift detected");
    assert!(
        matches!(err, ResolveError::ChecksumMismatch { .. }),
        "got {err}"
    );
}

#[test]
fn editing_the_root_does_not_count_as_drift() {
    let root = scratch("root_drift");
    write_package(
        &root.join("app"),
        "app",
        "",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );
    let first = resolve(&root.join("app")).expect("first resolve");
    let lock = first.to_lockfile();

    // Edit the root package's own source; its checksum changes but this is the
    // package under development, so it must not be flagged as drift.
    fs::write(
        root.join("app/src/lib.tuo"),
        "module app;\n\nfn main() -> Int {\n    1\n}\n",
    )
    .expect("edit root");
    let second = resolve(&root.join("app")).expect("second resolve");
    assert!(
        verify_against_lock(&second, &lock).is_ok(),
        "a root edit is not drift"
    );
}

#[test]
fn resolution_is_deterministic() {
    let root = scratch("deterministic");
    write_package(
        &root.join("app"),
        "app",
        "util = { path = \"../util\" }\n",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("util"),
        "util",
        "",
        "module util;\n\npub fn u() -> Int {\n    0\n}\n",
    );
    let a = resolve(&root.join("app"))
        .expect("a")
        .to_lockfile()
        .to_toml();
    let b = resolve(&root.join("app"))
        .expect("b")
        .to_lockfile()
        .to_toml();
    assert_eq!(a, b, "the same workspace resolves identically");
    // And the emitted lockfile round-trips through the parser.
    assert!(Lockfile::parse(&a).is_ok(), "lockfile re-parses");
}

/// Build the three-package `app -> util -> core` workspace under `root`, with
/// `core` nested a level deeper so the relative spellings differ in shape.
fn write_workspace(root: &Path) {
    write_package(
        &root.join("libs/core"),
        "core",
        "",
        "module core;\n\npub fn id(take x: Int) -> Int {\n    x\n}\n",
    );
    write_package(
        &root.join("util"),
        "util",
        "core = { path = \"../libs/core\" }\n",
        "module util;\n\npub fn u() -> Int {\n    0\n}\n",
    );
    write_package(
        &root.join("app"),
        "app",
        "util = { path = \"../util\" }\n",
        "module app;\n\nfn main() -> Int {\n    0\n}\n",
    );
}

#[test]
fn the_lockfile_records_dependency_paths_relative_to_the_root_package() {
    let root = scratch("relative-source");
    write_workspace(&root);

    let lock = resolve(&root.join("app")).expect("resolves").to_lockfile();
    let text = lock.to_toml();
    // A direct dependency, and a transitive one reached through `util`: both
    // are spelled from the *root* package, the one directory a reader of this
    // lockfile is known to be standing in.
    assert!(text.contains("source = \"path+../util\""), "{text}");
    assert!(text.contains("source = \"path+../libs/core\""), "{text}");
    // Nothing about where the workspace happens to live may reach the file.
    let scratch_dir = root.canonicalize().expect("scratch dir exists");
    assert!(
        !text.contains(&scratch_dir.display().to_string()),
        "the lockfile embeds the resolving machine's path:\n{text}"
    );
}

#[test]
fn the_lockfile_is_byte_identical_wherever_the_workspace_lives() {
    // The same workspace at two different absolute locations — two checkouts,
    // or two machines — must resolve to the same bytes, or the lockfile cannot
    // be committed.
    let first = scratch("portable-first");
    let second = scratch("portable-second").join("nested/deeper");
    write_workspace(&first);
    write_workspace(&second);

    let a = resolve(&first.join("app")).expect("resolves").to_lockfile();
    let b = resolve(&second.join("app"))
        .expect("resolves")
        .to_lockfile();
    assert_eq!(a.to_toml(), b.to_toml());
}

/// Write `text` to `rel` under the package at `dir`, creating its directory.
fn write_module(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().expect("a module file has a parent")).expect("module dir");
    fs::write(path, text).expect("write module");
}

/// The loaded module names and texts of the root package at `dir`.
fn loaded_modules(dir: &Path) -> Vec<(String, String)> {
    resolve(dir)
        .expect("resolves")
        .all_modules()
        .into_iter()
        .map(|m| (m.name.clone(), m.text.clone()))
        .collect()
}

#[test]
fn module_layout_a_nested_module_root_is_loaded_whole_in_path_order() {
    // `shapes/` has a `mod.tuo`; `geo/` has none and a `geo.tuo` beside it.
    let dir = scratch("module_layout_nested");
    write_package(&dir, "p", "", "module p;\n");
    write_module(&dir, "src/shapes/mod.tuo", "module p::shapes;\n");
    write_module(&dir, "src/shapes/circle.tuo", "module p::shapes::circle;\n");
    write_module(&dir, "src/geo.tuo", "module p::geo;\n");
    write_module(&dir, "src/geo/line.tuo", "module p::geo::line;\n");
    write_module(&dir, "src/notes.txt", "not a module\n");

    let names: Vec<String> = loaded_modules(&dir).into_iter().map(|(n, _)| n).collect();
    // Every `.tuo` file at any depth, named `<package>/<path under the module
    // root>`. Paths compare component by component, so `geo/` sorts before
    // the `geo.tuo` beside it.
    assert_eq!(
        names,
        vec![
            "p/geo/line.tuo",
            "p/geo.tuo",
            "p/lib.tuo",
            "p/shapes/circle.tuo",
            "p/shapes/mod.tuo",
        ]
    );
}

#[test]
fn module_layout_mod_tuo_is_loaded_like_any_other_file() {
    let text =
        "module p::shapes;\n\npub fn area(take w: Int, take h: Int) -> Int {\n    w * h\n}\n";
    let with_mod = scratch("module_layout_mod_tuo");
    write_package(&with_mod, "p", "", "module p;\n");
    write_module(&with_mod, "src/shapes/mod.tuo", text);
    let renamed = scratch("module_layout_renamed");
    write_package(&renamed, "p", "", "module p;\n");
    write_module(&renamed, "src/shapes/area.tuo", text);

    // The same text under the same name scheme: nothing about `mod.tuo`
    // changes what is loaded, only the file name in the module's name.
    assert_eq!(
        loaded_modules(&with_mod),
        vec![
            ("p/lib.tuo".to_owned(), "module p;\n".to_owned()),
            ("p/shapes/mod.tuo".to_owned(), text.to_owned()),
        ]
    );
    assert_eq!(
        loaded_modules(&renamed),
        vec![
            ("p/lib.tuo".to_owned(), "module p;\n".to_owned()),
            ("p/shapes/area.tuo".to_owned(), text.to_owned()),
        ]
    );
}
