//! What `unsafe` does today, through the real binary: the evidence behind
//! ADR-0049 (`specification/adr/ADR-0049-the-unsafe-boundary-and-ffi.md`),
//! which proposes an answer to Q-0009.
//!
//! Constitution §26 freezes that `unsafe { … }` exists and relaxes no check;
//! the operations it would unlock do not exist yet. So an `unsafe` block is
//! accepted around ordinary safe code, is typed and ownership-checked like any
//! block, runs the same on the interpreter, Cranelift and LLVM, and is gone by
//! MIR. `unsafe fn` is named by §26 but is not in `grammar.ebnf`, and the
//! parser refuses it. Each test pins one of those outcomes as it is today; a
//! later implementation of the ADR changes them on purpose.

use std::path::PathBuf;
use std::process::{Command, Output};

/// Write `source` as `<name>.tuo` into a fresh directory of its own, so the
/// tests of this file can run in parallel threads.
fn write_program(name: &str, source: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("tuo-unsafe-boundary-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}.tuo"));
    std::fs::write(&path, source).expect("write the program");
    path
}

fn tuo(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(args)
        .output()
        .expect("the `tuo` binary runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `tuo <command> <path>` on a fresh copy of `source`.
fn tuo_on(name: &str, command: &[&str], source: &str) -> Output {
    let path = write_program(name, source);
    let mut args = command.to_vec();
    args.push(path.to_str().expect("UTF-8 path"));
    tuo(&args)
}

/// The exit status of `main` on Cranelift (`tuo run`) and on LLVM
/// (`tuo run --release`).
fn native_exits(name: &str, source: &str) -> [Option<i32>; 2] {
    let debug = tuo_on(&format!("{name}-debug"), &["run"], source);
    let release = tuo_on(&format!("{name}-release"), &["run", "--release"], source);
    [debug.status.code(), release.status.code()]
}

const VALUE_BLOCK: &str = "\
module app;

fn add(take a: Int, take b: Int) -> Int {
    unsafe { a + b }
}

spec main {
    then main() == 42;
}

fn main() -> Int {
    add(40, 2)
}
";

#[test]
fn a_value_producing_unsafe_block_agrees_on_all_three_engines() {
    let spec = tuo_on("value-spec", &["spec"], VALUE_BLOCK);
    let report = text(&spec.stderr);
    assert!(spec.status.success(), "{report}");
    assert!(
        report.contains("1 passed, 0 failed of 1 spec"),
        "the interpreter computes main() == 42: {report}"
    );
    assert_eq!(native_exits("value", VALUE_BLOCK), [Some(42), Some(42)]);
}

#[test]
fn a_statement_unsafe_block_is_accepted_by_check() {
    let out = tuo_on(
        "statement",
        &["check"],
        "module app;\n\nfn main() -> Int {\n    var x = 40;\n    unsafe {\n        let y = 2;\n        x = x + y;\n    }\n    x\n}\n",
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn mir_lowering_erases_the_unsafe_block() {
    let out = tuo_on("mir", &["debug", "mir"], VALUE_BLOCK);
    let mir = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(mir.contains("fn add("), "the MIR has `add`: {mir}");
    assert!(!mir.contains("unsafe"), "no trace of the block: {mir}");
}

#[test]
fn an_unsafe_fn_is_refused_by_the_parser() {
    // §26 names `unsafe fn`, but `function_item` in grammar.ebnf starts with
    // `"fn"`: the parser skips the keyword as a malformed item (ADR-0049).
    for (name, main_body) in [
        ("unsafe-fn", "0"),
        ("unsafe-fn-call-inside", "unsafe { f() }"),
        ("unsafe-fn-call-outside", "f()"),
    ] {
        let source = format!(
            "module app;\n\nunsafe fn f() -> Int {{\n    1\n}}\n\nfn main() -> Int {{\n    {main_body}\n}}\n"
        );
        let out = tuo_on(name, &["check"], &source);
        let stderr = text(&out.stderr);
        assert!(!out.status.success(), "{name}: {stderr}");
        assert!(
            stderr.contains(
                "error[P0002]: malformed item: skipped 1 token(s) starting with `unsafe`"
            ),
            "{name}: {stderr}"
        );
        assert!(stderr.contains(":3:1"), "{name}, at the keyword: {stderr}");
    }
}

/// `main`'s body with `statements` either wrapped in an `unsafe` block or not.
fn with_and_without_unsafe(items: &str, statements: &str, tail: &str) -> [String; 2] {
    let inside = format!(
        "module app;\n\n{items}\nfn main() -> Int {{\n    unsafe {{\n{statements}    }}\n    {tail}\n}}\n"
    );
    let outside =
        format!("module app;\n\n{items}\nfn main() -> Int {{\n{statements}    {tail}\n}}\n");
    [inside, outside]
}

#[test]
fn a_use_after_move_inside_unsafe_is_the_same_o0001_as_outside() {
    let [inside, outside] = with_and_without_unsafe(
        "fn consume(take s: String) -> Int {\n    std::string::len(s)\n}\n",
        "        let s = std::string::from_str(\"abc\");\n        let a = consume(s);\n        let b = consume(s);\n",
        "0",
    );
    for (name, source) in [("move-inside", inside), ("move-outside", outside)] {
        let out = tuo_on(name, &["check"], &source);
        let stderr = text(&out.stderr);
        assert!(!out.status.success(), "{name}: {stderr}");
        assert!(
            stderr.contains("error[O0001]: use of moved value `s`"),
            "{name}: {stderr}"
        );
    }
}

#[test]
fn a_conflicting_borrow_inside_unsafe_is_the_same_o0005_as_outside() {
    let [inside, outside] = with_and_without_unsafe(
        "fn bump(mut a: Int, in b: Int) {\n    a = a + b;\n}\n",
        "        var x = 1;\n        bump(x, x);\n",
        "0",
    );
    for (name, source) in [("borrow-inside", inside), ("borrow-outside", outside)] {
        let out = tuo_on(name, &["check"], &source);
        let stderr = text(&out.stderr);
        assert!(!out.status.success(), "{name}: {stderr}");
        assert!(
            stderr.contains("error[O0005]: conflicting borrows of `x` and `x` in one call"),
            "{name}: {stderr}"
        );
    }
}

#[test]
fn a_spec_reaching_an_effect_through_unsafe_is_r0007() {
    // Through a function whose body is the `unsafe` block, and with the block
    // written in the spec itself: `unsafe` hides nothing from the purity gate.
    let callee = "module app;\n\nfn shout() -> Int {\n    unsafe { std::rt::write(1, \"x\") }\n}\n\nspec shout {\n    then shout() == 1;\n}\n\nfn main() -> Int {\n    shout()\n}\n";
    let in_spec = "module app;\n\nfn one() -> Int {\n    1\n}\n\nspec one {\n    then unsafe { std::rt::write(1, \"x\") } == one();\n}\n\nfn main() -> Int {\n    one()\n}\n";
    for (name, source, reached) in [
        ("effect-callee", callee, "`app::shout`"),
        ("effect-in-spec", in_spec, "`std::rt::write`"),
    ] {
        for command in ["check", "spec", "verify"] {
            let out = tuo_on(&format!("{name}-{command}"), &[command], source);
            let stderr = text(&out.stderr);
            assert!(!out.status.success(), "{name} {command}: {stderr}");
            assert!(
                stderr.contains("error[R0007]: spec `"),
                "{name} {command}: {stderr}"
            );
            assert!(
                stderr.contains(&format!("reaches the effectful function {reached}")),
                "{name} {command}: {stderr}"
            );
        }
    }
}

#[test]
fn a_pure_unsafe_block_runs_in_the_spec_sandbox() {
    // In the spec's own `when`/`then`, and in a function the spec calls.
    let in_spec = "module app;\n\nfn add(take a: Int, take b: Int) -> Int {\n    a + b\n}\n\nspec add {\n    when let x = unsafe { add(1, 2) };\n    then x == 3;\n    then unsafe { add(2, 2) } == 4;\n}\n\nfn main() -> Int {\n    add(1, 2)\n}\n";
    let callee = "module app;\n\nfn add(take a: Int, take b: Int) -> Int {\n    unsafe { a + b }\n}\n\nspec add {\n    then add(1, 2) == 3;\n}\n\nfn main() -> Int {\n    add(1, 2)\n}\n";
    for (name, source) in [("pure-in-spec", in_spec), ("pure-callee", callee)] {
        let out = tuo_on(name, &["verify"], source);
        let report = text(&out.stderr);
        assert!(out.status.success(), "{name}: {report}");
        assert!(
            report.contains("1 passed, 0 failed of 1 spec"),
            "{name}: {report}"
        );
    }
}

#[test]
fn unsafe_in_a_constant_time_function_keeps_the_constant_time_rules() {
    let accepted = "module app;\n\n#[constant_time]\nfn mix(take a: U64, take b: U64) -> U64 {\n    unsafe { a ^ b }\n}\n\nspec mix {\n    then mix(5, 3) == 6;\n}\n\nfn main() -> Int {\n    let r = mix(40, 2);\n    if r == 42 { 42 } else { 0 }\n}\n";
    let spec = tuo_on("ct-spec", &["verify"], accepted);
    assert!(spec.status.success(), "{}", text(&spec.stderr));
    assert_eq!(native_exits("ct", accepted), [Some(42), Some(42)]);

    // A branch is still `T0017` inside the block, pointed at the `if`.
    let branch = "module app;\n\n#[constant_time]\nfn pick(take a: U64, take b: U64) -> U64 {\n    unsafe { if a == 0 { b } else { a } }\n}\n\nfn main() -> Int {\n    0\n}\n";
    let out = tuo_on("ct-branch", &["check"], branch);
    let stderr = text(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.contains("error[T0017]: `if` is not allowed in a `#[constant_time]` function"),
        "{stderr}"
    );
    assert!(stderr.contains(":5:14"), "at the `if`: {stderr}");
}

#[test]
fn a_function_with_unsafe_passed_to_par_map_agrees_on_all_three_engines() {
    let source = "module app;\n\nfn square(take x: Int) -> Int {\n    unsafe { x * x }\n}\n\nspec square {\n    then square(6) == 36;\n}\n\nfn main() -> Int {\n    var tasks: Array[Int] = [1, 2, 3, 4, 5];\n    let out = std::rt::par_map(square, tasks, 2);\n    var total = 0;\n    for v in out {\n        total = total + v;\n    }\n    total\n}\n";
    let spec = tuo_on("par-spec", &["verify"], source);
    let report = text(&spec.stderr);
    assert!(spec.status.success(), "{report}");
    assert!(report.contains("1 passed, 0 failed of 1 spec"), "{report}");
    // 1 + 4 + 9 + 16 + 25
    assert_eq!(native_exits("par", source), [Some(55), Some(55)]);
}

#[test]
fn fmt_lays_out_an_unsafe_block_like_any_block() {
    let path = write_program("fmt", VALUE_BLOCK);
    let file = path.to_str().expect("UTF-8 path");
    let check = tuo(&["fmt", "--check", file]);
    assert_eq!(check.status.code(), Some(1), "{}", text(&check.stderr));
    let fmt = tuo(&["fmt", file]);
    assert!(fmt.status.success(), "{}", text(&fmt.stderr));
    let formatted = std::fs::read_to_string(&path).expect("read back");
    assert!(
        formatted.contains("    unsafe {\n        a + b\n    }\n"),
        "{formatted}"
    );
    let again = tuo(&["fmt", "--check", file]);
    assert!(
        again.status.success(),
        "idempotent: {}",
        text(&again.stderr)
    );
}
