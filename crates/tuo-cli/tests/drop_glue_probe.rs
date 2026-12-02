//! What dropping a value does today, before any user-written destructor exists
//! (the evidence behind ADR-0051, which proposes an answer to Q-0011).
//!
//! v0 drop glue is compiler-generated only (`ownership.md` §14, ADR-0003
//! item 9). Each test below pins one probed fact about it, through the real
//! `tuo` binary and, where a program is pure, the reference MIR interpreter:
//!
//! - a struct holding a file descriptor, a socket, a channel and a mutex
//!   releases none of them when it is dropped, on both backends;
//! - a handle is a plain `Copy` `Int` to the type and ownership checkers, so a
//!   struct of handles is `Copy` too, and a descriptor passes where a channel
//!   is expected;
//! - a user-declared `interface Drop` with an `impl Drop for T` is accepted in
//!   every receiver mode (`in self`, `mut self`, `take self`) and never called
//!   when a `T` is dropped, and a type with such an impl can still be `Copy`;
//! - a partially moved struct drops only its residue;
//! - locals drop in reverse declaration order, a struct is one `drop`, and a
//!   temporary is dropped at the end of its scope;
//! - a trap with owned values live runs no drop;
//! - a value dropped inside a spec, or inside the function `par_map` runs on a
//!   worker, is dropped by that function's own MIR, and runs no user code;
//! - `Box` pointee glue is emitted out of line and other glue inline.
//!
//! Every case the probe recorded in ADR-0051 has a definite outcome today, so
//! every case is asserted. A case found to crash, hang, or disagree between
//! engines would be left out here and named in a comment with its follow-up
//! issue. The `tuo debug mir` text is a developer dump with no stability
//! promise, so the drop assertions read only its `drop` lines, by local name.
//!
//! Every directory and file these tests write is named `tuo-q0011-…`, so no
//! other test touches them. Programs that open files or sockets close them and
//! remove the file themselves, and each test removes its directory when it
//! passes.

use std::collections::HashMap;
use std::fs;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tuo_compiler::source::SourceMap;
use tuo_mir_interp::{Interpreter, RunResult, TrapKind, Value};

/// The runtime's fixed trap exit status (see `tuo_runtime::TRAP_EXIT_STATUS`).
const TRAP_EXIT_STATUS: i32 = 134;

/// The observable result of running a program through one engine, as in
/// `codegen_three_way.rs`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    /// `main` returned normally with this exit byte (`value & 0xff`).
    Returned(i32),
    /// The program aborted deterministically (a trap).
    Trapped,
}

/// A fresh, empty directory `tuo-q0011-<name>` under Cargo's per-crate temp
/// directory.
fn workspace(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("tuo-q0011-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch workspace is creatable");
    dir
}

/// Write `source` to `dir/tuo-q0011-<name>.tuo` and return its path.
fn write_program(dir: &Path, name: &str, source: &str) -> PathBuf {
    let path = dir.join(format!("tuo-q0011-{name}.tuo"));
    fs::write(&path, source).expect("program is writable");
    path
}

/// Run the `tuo` binary with `args`.
fn tuo(args: &[&str], path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(args)
        .arg(path)
        .output()
        .expect("the tuo binary runs")
}

/// The backend a `release` flag selects, for names and failure messages.
fn backend_name(release: bool) -> &'static str {
    if release { "llvm" } else { "cranelift" }
}

/// Build the program at `path` with `tuo build [--release]` into
/// `dir/tuo-q0011-<name>-<backend>` and return the executable's path.
fn build_program(dir: &Path, name: &str, path: &Path, release: bool) -> PathBuf {
    let exe = dir.join(format!("tuo-q0011-{name}-{}", backend_name(release)));
    let mut command = Command::new(env!("CARGO_BIN_EXE_tuo"));
    command.arg("build");
    if release {
        command.arg("--release");
    }
    let output = command
        .arg("-o")
        .arg(&exe)
        .arg(path)
        .output()
        .expect("the tuo binary runs");
    assert!(
        output.status.success(),
        "{name}: `tuo build` ({}) succeeds; stderr:\n{}",
        backend_name(release),
        String::from_utf8_lossy(&output.stderr)
    );
    exe
}

/// Build the program at `path` and run it in `dir`, returning its outcome and
/// what it wrote to stdout.
fn run_native(dir: &Path, name: &str, path: &Path, release: bool) -> (Outcome, String) {
    let exe = build_program(dir, name, path, release);
    let output = Command::new(&exe)
        .current_dir(dir)
        .output()
        .expect("the built executable runs");
    // A trap is `abort()`, so the process is killed by `SIGABRT`; its
    // shell-visible status is `128 + signal`, the trap status.
    let code = output
        .status
        .code()
        .or_else(|| output.status.signal().map(|signal| 128 + signal))
        .expect("the native process exits or is killed by a signal");
    let outcome = if code == TRAP_EXIT_STATUS {
        Outcome::Trapped
    } else {
        Outcome::Returned(code)
    };
    (
        outcome,
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// `main` of the program in `path`, run on the reference interpreter.
fn run_main(path: &Path) -> RunResult {
    let text = fs::read_to_string(path).expect("program is readable");
    let mut map = SourceMap::new();
    let file = map.intern_file(&path.display().to_string());
    let id = map
        .add_source(file, text.as_str())
        .expect("program is valid source");
    let check = tuo_compiler::check_sources(&map, &[id]);
    assert!(
        !check.has_errors(),
        "{} should type-check cleanly",
        path.display()
    );
    let parse = tuo_compiler::parser::parse(map.source(id));
    let asts = [tuo_compiler::ast::Ast::new(
        &parse.tree,
        map.source(id).text(),
    )];
    let lowered_hir = tuo_compiler::hir::lower(&asts, &check.resolution);
    let program = tuo_compiler::mir::lower(&lowered_hir, &check.resolution, &check.types);
    let interpreter =
        Interpreter::new(&program, &check.types).expect("lowered MIR verifies for the interpreter");
    interpreter.run("main", Vec::new())
}

/// The reference outcome of `main` for the program in `path`.
fn interpret(path: &Path) -> Outcome {
    match run_main(path) {
        Ok(Value::Int(value, _)) => Outcome::Returned((value & 0xff) as i32),
        Ok(other) => panic!("main returned a non-integer value: {}", other.render()),
        Err(error) => {
            assert!(
                !matches!(error.kind, TrapKind::Internal(_)),
                "the interpreter could not run {}: {}",
                path.display(),
                error.message
            );
            Outcome::Trapped
        }
    }
}

/// Assert the interpreter, Cranelift and LLVM all give `expected` for the
/// program in `path`, and return what the two native runs wrote to stdout.
fn assert_three_way(dir: &Path, name: &str, path: &Path, expected: Outcome) -> [String; 2] {
    assert_eq!(interpret(path), expected, "{name}: the interpreter");
    [false, true].map(|release| {
        let (outcome, stdout) = run_native(dir, name, path, release);
        assert_eq!(outcome, expected, "{name}: {}", backend_name(release));
        stdout
    })
}

/// `tuo debug mir <path> <function>`.
fn mir(path: &Path, function: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(["debug", "mir"])
        .arg(path)
        .arg(function)
        .output()
        .expect("the tuo binary runs");
    assert!(
        output.status.success(),
        "`tuo debug mir` of {function} succeeds; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The places of the `drop` statements in a function's MIR text, in order,
/// each named by its local's source name (`p.2` for field 2 of `p`), or
/// `<temp>` for a compiler temporary. Parameters have no source name in the
/// dump and keep their local (`_0`).
fn drops(mir: &str) -> Vec<String> {
    let mut names: HashMap<&str, &str> = mir
        .lines()
        .filter_map(|line| {
            let decl = line.trim().strip_prefix("let ")?;
            let (local, rest) = decl.split_once(':')?;
            let (_, name) = rest.split_once("; // ")?;
            Some((local, name))
        })
        .collect();
    if let Some(params) = mir
        .lines()
        .next()
        .and_then(|header| header.split_once('(')?.1.split_once(')'))
    {
        for param in params.0.split(", ") {
            if let Some((local, _)) = param.split_once(':') {
                names.insert(local, local);
            }
        }
    }
    mir.lines()
        .filter_map(|line| line.trim().strip_prefix("drop "))
        .map(|place| {
            let (local, fields) = place.split_once('.').unwrap_or((place, ""));
            let name = names.get(local).copied().unwrap_or("<temp>");
            if fields.is_empty() {
                name.to_owned()
            } else {
                format!("{name}.{fields}")
            }
        })
        .collect()
}

/// A struct holding a file descriptor, a listening socket, a channel and a
/// mutex is dropped without any `close`. Afterwards the program sees that none
/// of them was released: the next `open` gets a different descriptor number
/// (POSIX hands out the lowest free one, and the control at the top shows a
/// closed number is reused), the socket is still bound and accepts a
/// connection, the channel still holds the value sent on it, and the mutex is
/// still locked. Exit 0 means every observation held; any other status names
/// the step that failed. The interpreter performs no effects, so it does not
/// run this program (see the next test).
const UNRELEASED_HANDLES: &str = "\
module app;

struct Holder { name: String, fd: Int, sock: Int, ch: Int, m: Int }

struct Seen { fd: Int, sock: Int, port: Int, ch: Int, m: Int }

fn opened_then_closed() -> Int {
    let fd = std::rt::open(\"tuo-q0011-scratch.tmp\", 1);
    let _ = std::rt::close(fd);
    fd
}

fn hold_and_drop() -> Seen {
    let h = Holder {
        name: std::string::from_str(\"holder\"),
        fd: std::rt::open(\"tuo-q0011-scratch.tmp\", 1),
        sock: std::rt::listen(0),
        ch: std::rt::chan_new(),
        m: std::rt::mutex_new(),
    };
    let _ = std::rt::chan_send(h.ch, 5);
    let _ = std::rt::mutex_lock(h.m);
    Seen { fd: h.fd, sock: h.sock, port: std::rt::bound_port(h.sock), ch: h.ch, m: h.m }
}

fn main() -> Int {
    let closed = opened_then_closed();
    let reused = std::rt::open(\"tuo-q0011-scratch.tmp\", 0);
    if reused != closed { return 10; }
    let _ = std::rt::close(reused);
    let seen = hold_and_drop();
    if seen.fd < 0 || seen.sock < 0 || seen.port <= 0 || seen.ch < 0 || seen.m < 0 { return 11; }
    let next = std::rt::open(\"tuo-q0011-scratch.tmp\", 0);
    if next == seen.fd { return 20; }
    if std::rt::bound_port(seen.sock) != seen.port { return 21; }
    let client = std::rt::connect(\"127.0.0.1\", seen.port);
    if client < 0 { return 22; }
    if std::rt::chan_recv(seen.ch) != 5 { return 23; }
    if std::rt::mutex_unlock(seen.m) != 0 { return 24; }
    let _ = std::rt::close(client);
    let _ = std::rt::close(next);
    let _ = std::rt::close(seen.sock);
    let _ = std::rt::close(seen.fd);
    let _ = std::rt::chan_close(seen.ch);
    if std::rt::remove_file(\"tuo-q0011-scratch.tmp\") != 0 { return 30; }
    0
}
";

#[test]
fn a_dropped_struct_releases_none_of_the_handles_it_holds() {
    let dir = workspace("unreleased");
    let path = write_program(&dir, "unreleased", UNRELEASED_HANDLES);
    // The holder is a real owned value with a drop: its `String` field makes it
    // non-`Copy`, and its MIR drops it once at the end of its scope.
    assert_eq!(drops(&mir(&path, "hold_and_drop")), ["h"]);
    for release in [false, true] {
        let (outcome, _) = run_native(&dir, "unreleased", &path, release);
        assert_eq!(
            outcome,
            Outcome::Returned(0),
            "{}: nothing the dropped holder held was released (a nonzero status names \
             the observation that failed)",
            backend_name(release)
        );
    }
    assert!(
        !dir.join("tuo-q0011-scratch.tmp").exists(),
        "the program removes its scratch file"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_interpreter_does_not_run_an_effectful_program() {
    let dir = workspace("unreleased_interp");
    let path = write_program(&dir, "unreleased", UNRELEASED_HANDLES);
    let error = run_main(&path).expect_err("the interpreter performs no effects");
    assert!(
        matches!(&error.kind, TrapKind::Internal(why) if why.contains("open")),
        "the first effect, `open`, stops the interpreter: {error:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// `open`, `chan_new` and `mutex_new` return `Int`, and a struct that wraps a
/// descriptor is itself `Copy`: `let g = f;` copies it, so the descriptor is
/// closed twice and the second `close` fails. A descriptor also passes where a
/// channel is expected and a channel where a descriptor is expected, since
/// there is one type for both.
const HANDLES_ARE_INTS: &str = "\
module app;

struct File { fd: Int }

fn close_it(take f: File) -> Int {
    std::rt::close(f.fd)
}

fn main() -> Int {
    let fd: Int = std::rt::open(\"tuo-q0011-twice.tmp\", 1);
    let ch: Int = std::rt::chan_new();
    let m: Int = std::rt::mutex_new();
    let f = File { fd: fd };
    let g = f;
    let first = close_it(f);
    let second = close_it(g);
    let _ = std::rt::remove_file(\"tuo-q0011-twice.tmp\");
    if first != 0 { return 10; }
    if second == 0 { return 11; }
    if ch < 0 || m < 0 { return 12; }
    0
}

fn mixed() -> Int {
    std::rt::chan_send(std::rt::open(\"tuo-q0011-never.tmp\", 0), 1) + std::rt::close(std::rt::chan_new())
}
";

#[test]
fn handles_are_plain_copy_ints_to_the_checkers() {
    let dir = workspace("handles_are_ints");
    let path = write_program(&dir, "handles_are_ints", HANDLES_ARE_INTS);
    let check = tuo(&["check"], &path);
    assert!(
        check.status.success(),
        "`tuo check` accepts a copied handle struct and a descriptor used as a channel; \
         stderr:\n{}",
        String::from_utf8_lossy(&check.stderr)
    );
    // A struct of `Copy` fields is `Copy`, so nothing of it is ever dropped.
    assert_eq!(drops(&mir(&path, "main")), Vec::<String>::new());
    for release in [false, true] {
        let (outcome, _) = run_native(&dir, "handles_are_ints", &path, release);
        assert_eq!(
            outcome,
            Outcome::Returned(0),
            "{}: the copied descriptor is closed twice, and the second close fails",
            backend_name(release)
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

/// A user-declared `Drop` interface and its impl for `Guard`, with the
/// receiver mode `MODE`. The destructor divides by zero, so if any engine
/// called it when `g` is dropped, `make` would trap instead of returning 7.
const USER_DROP_TRAPS: &str = "\
module app;

struct Guard { id: Int, name: String }

interface Drop {
    fn drop(MODE self);
}

impl Drop for Guard {
    fn drop(MODE self) {
        let _ = 1 / (self.id - self.id);
    }
}

fn make(take id: Int) -> Int {
    let g = Guard { id: id, name: std::string::from_str(\"g\") };
    g.id
}

spec make {
    then make(7) == 7;
}

fn main() -> Int {
    make(7)
}
";

/// The same, with a destructor that writes to stdout, and `explicit` calling
/// it by its path once as a control: the output is that one line.
const USER_DROP_WRITES: &str = "\
module app;

struct Guard { id: Int, name: String }

interface Drop {
    fn drop(MODE self);
}

impl Drop for Guard {
    fn drop(MODE self) {
        let _ = std::rt::write(1, \"dropped\\n\");
    }
}

fn make(take id: Int) -> Int {
    let g = Guard { id: id, name: std::string::from_str(\"g\") };
    g.id
}

fn explicit() -> Int {
    var g = Guard { id: 3, name: std::string::from_str(\"e\") };
    Drop::drop(g);
    3
}

fn main() -> Int {
    make(7) + explicit()
}
";

#[test]
fn a_user_drop_impl_is_accepted_in_every_receiver_mode_and_never_called() {
    for mode in ["in", "mut", "take"] {
        let dir = workspace(&format!("user_drop_{mode}"));

        let traps = write_program(&dir, "traps", &USER_DROP_TRAPS.replace("MODE", mode));
        let check = tuo(&["check"], &traps);
        assert!(
            check.status.success(),
            "`{mode} self`: `tuo check` accepts the user `Drop`; stderr:\n{}",
            String::from_utf8_lossy(&check.stderr)
        );
        // `g` is dropped by compiler glue alone: one `drop`, no call.
        let make = mir(&traps, "make");
        assert_eq!(drops(&make), ["g"], "`{mode} self`");
        assert!(!make.contains("call "), "`{mode} self`: no call in\n{make}");
        let spec = tuo(&["spec"], &traps);
        assert!(
            spec.status.success(),
            "`{mode} self`: the spec dropping a `Guard` passes; stdout:\n{}",
            String::from_utf8_lossy(&spec.stdout)
        );
        assert_three_way(&dir, "traps", &traps, Outcome::Returned(7));

        let writes = write_program(&dir, "writes", &USER_DROP_WRITES.replace("MODE", mode));
        for release in [false, true] {
            let (outcome, stdout) = run_native(&dir, "writes", &writes, release);
            assert_eq!(outcome, Outcome::Returned(10), "`{mode} self`");
            assert_eq!(
                stdout,
                "dropped\n",
                "`{mode} self` on {}: only the explicit call writes",
                backend_name(release)
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

/// A user `Drop` on a type whose fields are all `Copy`: the type stays `Copy`,
/// so `let b = a;` copies it, the `take self` destructor can be called on both
/// copies, and `a` is still readable afterwards.
const USER_DROP_ON_COPY: &str = "\
module app;

struct Fd { fd: Int }

interface Drop {
    fn drop(take self);
}

impl Drop for Fd {
    fn drop(take self) {
        let _ = std::rt::write(1, \"closed\\n\");
    }
}

fn main() -> Int {
    let a = Fd { fd: 3 };
    let b = a;
    Drop::drop(a);
    Drop::drop(b);
    a.fd + b.fd
}
";

#[test]
fn a_type_with_a_user_drop_can_still_be_copy() {
    let dir = workspace("user_drop_copy");
    let path = write_program(&dir, "user_drop_copy", USER_DROP_ON_COPY);
    for release in [false, true] {
        let (outcome, stdout) = run_native(&dir, "user_drop_copy", &path, release);
        assert_eq!(outcome, Outcome::Returned(6), "{}", backend_name(release));
        assert_eq!(
            stdout,
            "closed\nclosed\n",
            "{}: the destructor ran once per copy",
            backend_name(release)
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

/// `keep_left` moves `left` out of its parameter, and `split` moves `right`
/// out of a local. `mid` is an `Int`.
const PARTIAL_MOVE: &str = "\
module app;

struct Pair { left: String, mid: Int, right: String }

fn keep_left(take p: Pair) -> String {
    let l = p.left;
    l
}

fn split() -> Int {
    let p = Pair { left: std::string::from_str(\"ab\"), mid: 1, right: std::string::from_str(\"xyz\") };
    let r = p.right;
    std::string::len(r) * 10 + p.mid
}

fn main() -> Int {
    let a = keep_left(Pair { left: std::string::from_str(\"abcd\"), mid: 2, right: std::string::from_str(\"z\") });
    split() + std::string::len(a)
}
";

#[test]
fn a_partially_moved_struct_drops_only_its_residue() {
    let dir = workspace("partial_move");
    let path = write_program(&dir, "partial_move", PARTIAL_MOVE);
    // Only the unmoved owned field of the parameter `p` (`_0`) is dropped; the
    // `Int` needs no drop.
    assert_eq!(drops(&mir(&path, "keep_left")), ["_0.2"]);
    // `r` was declared after `p`, so it drops first.
    assert_eq!(drops(&mir(&path, "split")), ["r", "p.0"]);
    // 3 * 10 + 1 from `split`, plus 4 for "abcd".
    assert_three_way(&dir, "partial_move", &path, Outcome::Returned(35));
    let _ = fs::remove_dir_all(&dir);
}

const DROP_ORDER: &str = "\
module app;

struct Three { a: String, b: Array[Int], c: String }

fn locals() -> Int {
    let first = std::string::from_str(\"1\");
    let second = std::string::from_str(\"22\");
    let third = std::string::from_str(\"333\");
    std::string::len(first) + std::string::len(second) + std::string::len(third)
}

fn fields() -> Int {
    let t = Three { a: std::string::from_str(\"a\"), b: std::array::empty(), c: std::string::from_str(\"c\") };
    std::string::len(t.a)
}

fn temps() -> Int {
    let n = std::string::len(std::string::from_str(\"abc\"));
    let keep = std::string::from_str(\"k\");
    n + std::string::len(keep)
}

fn main() -> Int {
    locals() + fields() + temps()
}
";

#[test]
fn drop_order_in_the_mir() {
    let dir = workspace("drop_order");
    let path = write_program(&dir, "drop_order", DROP_ORDER);
    // Locals: reverse declaration order.
    assert_eq!(drops(&mir(&path, "locals")), ["third", "second", "first"]);
    // A struct is one `drop`; its fields' order is inside the backends' glue.
    assert_eq!(drops(&mir(&path, "fields")), ["t"]);
    // The temporary `String` of the first statement is dropped at the end of
    // the scope, after `keep`, not at the end of its statement as
    // `ownership.md` §11 states. No engine can observe the difference today;
    // ADR-0051 records it.
    assert_eq!(drops(&mir(&path, "temps")), ["keep", "<temp>"]);
    // 6 + 1 + 4.
    assert_three_way(&dir, "drop_order", &path, Outcome::Returned(11));
    let _ = fs::remove_dir_all(&dir);
}

const TRAP_WITH_OWNED_VALUES: &str = "\
module app;

struct Owner { name: String, items: Array[Int] }

fn boom(take d: Int) -> Int {
    let o = Owner { name: std::string::from_str(\"live\"), items: std::array::empty() };
    let s = std::string::from_str(\"also live\");
    let q = 10 / d;
    q + std::string::len(o.name) + std::string::len(s)
}

fn main() -> Int {
    boom(0)
}
";

#[test]
fn a_trap_with_owned_values_live_runs_no_drop() {
    let dir = workspace("trap");
    let path = write_program(&dir, "trap", TRAP_WITH_OWNED_VALUES);
    let text = mir(&path, "boom");
    assert_eq!(drops(&text), ["s", "o"]);
    // The division is the only trapping operation, and both drops come after
    // it: there is no drop on the path that traps.
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let div = lines
        .iter()
        .position(|line| line.contains("= div("))
        .expect("boom divides");
    let first_drop = lines
        .iter()
        .position(|line| line.starts_with("drop "))
        .expect("boom drops");
    assert!(div < first_drop, "no drop precedes the trap:\n{text}");
    assert_three_way(&dir, "trap", &path, Outcome::Trapped);
    let _ = fs::remove_dir_all(&dir);
}

/// `build` drops a `Guard` and a `String` inside a spec; `worker` does the same
/// on a `par_map` worker thread. `Guard` has an effectful user `Drop`, which
/// nothing calls.
const PURITY: &str = "\
module app;

struct Guard { id: Int, name: String }

interface Drop {
    fn drop(take self);
}

impl Drop for Guard {
    fn drop(take self) {
        let _ = std::rt::write(1, \"dropped\\n\");
    }
}

fn build(take n: Int) -> Int {
    let g = Guard { id: n, name: std::string::from_str(\"spec\") };
    let words = std::string::from_str(\"owned\");
    g.id + std::string::len(words)
}

spec build {
    then build(1) == 6;
}

fn worker(take x: Int) -> Int {
    let g = Guard { id: x, name: std::string::from_str(\"worker\") };
    let label = std::string::from_str(\"abc\");
    g.id + std::string::len(label)
}

fn main() -> Int {
    let tasks: Array[Int] = [1, 2, 3];
    let out = std::rt::par_map(worker, tasks, 3);
    std::array::get(out, 0) + std::array::get(out, 1) + std::array::get(out, 2)
}
";

/// A spec that calls the effectful `Drop::drop` explicitly.
const SPEC_CALLS_DROP: &str = "\
module app;

struct Guard { id: Int }

interface Drop {
    fn drop(take self);
}

impl Drop for Guard {
    fn drop(take self) {
        let _ = std::rt::write(1, \"dropped\\n\");
    }
}

fn release(take n: Int) -> Int {
    let g = Guard { id: n };
    Drop::drop(g);
    n
}

spec release {
    then release(1) == 1;
}

fn main() -> Int {
    release(2)
}
";

#[test]
fn values_dropped_in_a_spec_and_on_a_par_map_worker_run_no_user_code() {
    let dir = workspace("purity");
    let path = write_program(&dir, "purity", PURITY);
    let spec = tuo(&["spec"], &path);
    assert!(
        spec.status.success(),
        "the spec dropping a `Guard` passes, with no R0007; stderr:\n{}",
        String::from_utf8_lossy(&spec.stderr)
    );
    // Each function drops its own values, so a worker's drops run on the
    // worker's thread.
    assert_eq!(drops(&mir(&path, "build")), ["words", "g"]);
    assert_eq!(drops(&mir(&path, "worker")), ["label", "g"]);
    for release in [false, true] {
        let (outcome, stdout) = run_native(&dir, "purity", &path, release);
        // (1 + 3) + (2 + 3) + (3 + 3).
        assert_eq!(outcome, Outcome::Returned(15), "{}", backend_name(release));
        assert_eq!(stdout, "", "{}: no destructor ran", backend_name(release));
    }

    // Calling the same destructor by its path is an effect the spec gate sees.
    let explicit = write_program(&dir, "spec_calls_drop", SPEC_CALLS_DROP);
    let check = tuo(&["check"], &explicit);
    assert!(!check.status.success(), "the spec reaches an effect");
    assert!(
        String::from_utf8_lossy(&check.stderr).contains("R0007"),
        "refused with R0007; stderr:\n{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A recursive `Box` list and a flat struct of owned fields.
const BOXED: &str = "\
module app;

struct Node { value: Int, label: String, next: Option[Box[Node]] }

fn chain(take n: Int) -> Option[Box[Node]] {
    var head: Option[Box[Node]] = None;
    var i = 0;
    while i < n {
        head = Some { value: std::boxed::new(Node { value: i, label: std::string::from_str(\"n\"), next: head }) };
        i = i + 1;
    }
    head
}

fn main() -> Int {
    let list = chain(5);
    match list {
        Some { value } => std::boxed::get(value).value,
        None => 0,
    }
}
";

const FLAT: &str = "\
module app;

struct Flat { label: String, items: Array[Int] }

fn main() -> Int {
    let f = Flat { label: std::string::from_str(\"flat\"), items: std::array::empty() };
    std::string::len(f.label)
}
";

/// The names of the symbols in `exe` that look like compiler drop glue: the
/// Cranelift backend names its out-of-line glue `tuo_glue_drop_<n>` and the
/// LLVM backend `tuo.glue.drop.<type>`.
fn drop_glue_symbols(exe: &Path) -> Vec<String> {
    let output = Command::new("nm")
        .arg(exe)
        .output()
        .expect("`nm` lists the executable's symbols");
    assert!(output.status.success(), "`nm` succeeds");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains("tuo_glue_drop") || line.contains("tuo.glue.drop"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn box_pointee_glue_is_out_of_line_and_other_glue_inline() {
    let dir = workspace("glue");
    let boxed = write_program(&dir, "boxed", BOXED);
    let flat = write_program(&dir, "flat", FLAT);
    // The list's head is the last node built, whose value is 4.
    assert_three_way(&dir, "boxed", &boxed, Outcome::Returned(4));
    assert_three_way(&dir, "flat", &flat, Outcome::Returned(4));
    for release in [false, true] {
        let which = backend_name(release);
        let boxed_exe = dir.join(format!("tuo-q0011-boxed-{which}"));
        assert_eq!(
            drop_glue_symbols(&boxed_exe).len(),
            1,
            "{which}: one out-of-line drop function, for the pointee type `Node`"
        );
        let flat_exe = dir.join(format!("tuo-q0011-flat-{which}"));
        assert_eq!(
            drop_glue_symbols(&flat_exe),
            Vec::<String>::new(),
            "{which}: a struct with no `Box` gets its glue inline"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
