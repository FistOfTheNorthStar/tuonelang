//! What the compiler does today with the type-system features Q-0010 parks:
//! tuple structs, range and `ref` patterns, const generics, higher-kinded
//! types, and the user generic types beyond generic functions (the evidence
//! behind ADR-0050, which proposes an answer to Q-0010).
//!
//! Each probe from ADR-0050's "What the compiler does today" is run through
//! the real binary: `tuo check`, then `tuo spec` (the reference interpreter),
//! `tuo run` (Cranelift) and `tuo run --release` (LLVM). A program the front
//! end refuses is asserted refused by every command, with its diagnostic code.
//! An accepted program is asserted to give its result on every engine that
//! runs it.
//!
//! Only correct outcomes are asserted. Three problems the probe found are left
//! out, each named where it applies by its name in ADR-0050 ("Problems found
//! while probing"). Their follow-up issues are not filed yet:
//!
//! - P1: the deferred spellings get a `P0002` spanned on the enclosing
//!   statement or item, followed by `T0001`/`R0002` errors about code the user
//!   did not write. Those cases assert only that the parser refuses them.
//! - P2: a generic `struct` or `enum` value checks and runs under
//!   `tuo spec`, and both backends refuse it. Those cases assert only `check`
//!   and `spec`.
//! - P3: after `T0035`/`T0036` refuse an impl, a follow-on `T0040`
//!   suggests an impl `T0036` refuses. Those cases assert only the refusal.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Write `source` to its own directory under the system temp directory.
fn write_probe(case: &str, source: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("tuo-deferred-types-{case}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("probe.tuo");
    std::fs::write(&path, source).expect("write the probe");
    path
}

fn tuo(command: &[&str], path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuo"))
        .args(command)
        .arg(path)
        .output()
        .expect("the `tuo` binary runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `check` accepts the program and its one spec passes on the interpreter.
fn assert_checks_and_specs(case: &str, source: &str) -> PathBuf {
    let path = write_probe(case, source);
    let out = tuo(&["check"], &path);
    assert!(out.status.success(), "{case}: check: {}", text(&out.stderr));
    let out = tuo(&["spec"], &path);
    let report = text(&out.stderr);
    assert!(out.status.success(), "{case}: spec: {report}");
    assert!(
        report.contains("1 passed, 0 failed of 1 spec"),
        "{case}: spec: {report}"
    );
    path
}

/// Accepted, and `main`'s result is `expected` on the interpreter (through
/// the spec `then main() == expected;`), Cranelift and LLVM.
fn assert_runs_everywhere(case: &str, source: &str, expected: i32) {
    let path = assert_checks_and_specs(case, source);
    for command in [&["run"][..], &["run", "--release"][..]] {
        let out = tuo(command, &path);
        assert_eq!(
            out.status.code(),
            Some(expected),
            "{case}: {command:?}: {}",
            text(&out.stderr)
        );
    }
}

/// Refused by the front end on every command, with `diagnostic` (an
/// `error[CODE]` prefix) among the errors.
fn assert_refused(case: &str, source: &str, diagnostic: &str) {
    let path = write_probe(case, source);
    for command in [
        &["check"][..],
        &["spec"][..],
        &["run"][..],
        &["run", "--release"][..],
    ] {
        let out = tuo(command, &path);
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{case}: {command:?}: {stderr}");
        assert!(
            stderr.contains(diagnostic),
            "{case}: {command:?}: expected {diagnostic}: {stderr}"
        );
        if command[0] != "check" {
            assert!(
                stderr.contains("the program has front-end errors"),
                "{case}: {command:?}: {stderr}"
            );
        }
    }
}

/// Refused by the parser. The code and span are ADR-0050's P1 to fix, so only
/// the stage is asserted.
fn assert_refused_by_parser(case: &str, source: &str) {
    assert_refused(case, source, "error[P");
}

// ----- tuple structs (Constitution §12) --------------------------------------

#[test]
fn a_tuple_struct_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "tuple-struct",
        "module probe;

struct Pair(Int, Int);

fn main() -> Int {
    let p = Pair(3, 4);
    p.0 + p.1
}

spec main {
    then main() == 7;
}
",
    );
}

#[test]
fn a_tuple_expression_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "tuple-expr",
        "module probe;

fn main() -> Int {
    let t = (3, 4);
    t.0 + t.1
}

spec main {
    then main() == 7;
}
",
    );
}

// ----- range patterns (Constitution §17) -------------------------------------

#[test]
fn an_inclusive_range_pattern_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "range-inclusive",
        "module probe;

fn is_digit(take b: Int) -> Int {
    match b {
        48..=57 => 1,
        _ => 0,
    }
}

fn main() -> Int {
    is_digit(53) + is_digit(65)
}

spec main {
    then main() == 1;
}
",
    );
}

#[test]
fn an_exclusive_range_pattern_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "range-exclusive",
        "module probe;

fn is_digit(take b: Int) -> Int {
    match b {
        48..58 => 1,
        _ => 0,
    }
}

fn main() -> Int {
    is_digit(53) + is_digit(65)
}

spec main {
    then main() == 1;
}
",
    );
}

#[test]
fn a_char_range_pattern_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "range-char",
        "module probe;

fn is_digit(take c: Char) -> Int {
    match c {
        '0'..='9' => 1,
        _ => 0,
    }
}

fn main() -> Int {
    is_digit('5') + is_digit('a')
}

spec main {
    then main() == 1;
}
",
    );
}

// ----- `ref` patterns (Constitution §17, ADR-0037) ---------------------------

#[test]
fn a_ref_field_pattern_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "ref-field",
        "module probe;

fn len_or_zero(in o: Option[String]) -> Int {
    match o {
        Some { ref value } => std::string::len(value),
        None => 0,
    }
}

fn main() -> Int {
    let o = Some { value: std::string::from_str(\"abc\") };
    len_or_zero(o)
}

spec main {
    then main() == 3;
}
",
    );
}

#[test]
fn a_ref_binding_pattern_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "ref-binding",
        "module probe;

fn main() -> Int {
    let s = std::string::from_str(\"abc\");
    match s {
        ref t => std::string::len(t),
    }
}

spec main {
    then main() == 3;
}
",
    );
}

/// ADR-0037 D1: a match on an `in` parameter lends its non-`Copy` payload.
const LENT_BINDING: &str = "module probe;

fn len_or_zero(in o: Option[String]) -> Int {
    match o {
        Some { value } => std::string::len(value),
        None => 0,
    }
}

fn main() -> Int {
    let o = Some { value: std::string::from_str(\"abc\") };
    len_or_zero(o)
}

spec main {
    then main() == 3;
}
";

#[test]
fn a_match_through_an_in_parameter_lends_without_ref() {
    assert_runs_everywhere("lent-binding", LENT_BINDING, 3);
}

#[test]
fn an_owned_local_is_read_twice_through_an_in_helper() {
    assert_runs_everywhere(
        "lent-helper",
        "module probe;

fn len_or_zero(in o: Option[String]) -> Int {
    match o {
        Some { value } => std::string::len(value),
        None => 0,
    }
}

fn main() -> Int {
    let o = Some { value: std::string::from_str(\"abc\") };
    let n = len_or_zero(o);
    let again = len_or_zero(o);
    n + again
}

spec main {
    then main() == 6;
}
",
        6,
    );
}

#[test]
fn a_match_on_an_owned_local_moves_it() {
    // What a `ref` pattern would change: the first match moves `o`.
    assert_refused(
        "owned-local-match",
        "module probe;

fn main() -> Int {
    let o = Some { value: std::string::from_str(\"abc\") };
    let n = match o {
        Some { value } => std::string::len(value),
        None => 0,
    };
    let again = match o {
        Some { value } => std::string::len(value),
        None => 0,
    };
    n + again
}

spec main {
    then main() == 6;
}
",
        "error[O0001]",
    );
}

#[test]
fn a_match_through_a_mut_parameter_does_not_lend() {
    assert_refused(
        "mut-param-match",
        "module probe;

fn len_or_zero(mut o: Option[String]) -> Int {
    match o {
        Some { value } => std::string::len(value),
        None => 0,
    }
}

fn main() -> Int {
    var o = Some { value: std::string::from_str(\"abc\") };
    len_or_zero(o)
}

spec main {
    then main() == 3;
}
",
        "error[O0003]",
    );
}

// ----- const generics (Constitution §18) -------------------------------------

#[test]
fn a_const_generic_function_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "const-generic-fn",
        "module probe;

fn first[const N: Int](in xs: [Int; N]) -> Int {
    xs[0]
}

fn main() -> Int {
    let xs: [Int; 3] = [7, 8, 9];
    first(xs)
}

spec main {
    then main() == 7;
}
",
    );
}

#[test]
fn a_const_generic_struct_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "const-generic-struct",
        "module probe;

struct Buf[const N: Int] {
    data: [Int; N],
}

fn main() -> Int {
    let b = Buf { data: [7, 8, 9] };
    b.data[0]
}

spec main {
    then main() == 7;
}
",
    );
}

#[test]
fn an_array_length_named_by_a_type_parameter_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "const-generic-param",
        "module probe;

fn first[N: Int](in xs: [Int; N]) -> Int {
    xs[0]
}

fn main() -> Int {
    let xs: [Int; 3] = [7, 8, 9];
    first(xs)
}

spec main {
    then main() == 7;
}
",
    );
}

// ----- higher-kinded types (Constitution §18) --------------------------------

#[test]
fn a_higher_kinded_parameter_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "hkt-param",
        "module probe;

fn size[F[_]](in x: F[Int]) -> Int {
    0
}

fn main() -> Int {
    let o = Some { value: 1 };
    size(o)
}

spec main {
    then main() == 0;
}
",
    );
}

#[test]
fn a_type_parameter_applied_to_arguments_is_t0010() {
    assert_refused(
        "hkt-applied",
        "module probe;

fn size[F](in x: F[Int]) -> Int {
    0
}

fn main() -> Int {
    let o = Some { value: 1 };
    size(o)
}

spec main {
    then main() == 0;
}
",
        "error[T0010]",
    );
}

// ----- user generics (Constitution §18, ADR-0027, ADR-0032) ------------------

#[test]
fn a_generic_function_runs_on_every_engine() {
    assert_runs_everywhere(
        "generic-fn",
        "module probe;

fn id[T](take x: T) -> T {
    x
}

fn main() -> Int {
    id(7)
}

spec main {
    then main() == 7;
}
",
        7,
    );
}

#[test]
fn a_generic_function_over_an_array_runs_on_every_engine() {
    assert_runs_everywhere(
        "generic-fn-array",
        "module probe;

fn first[T](in xs: Array[T]) -> T {
    std::array::get(xs, 0)
}

fn main() -> Int {
    let xs: Array[Int] = [7, 8, 9];
    first(xs)
}

spec main {
    then main() == 7;
}
",
        7,
    );
}

#[test]
fn a_generic_struct_checks_and_runs_on_the_interpreter() {
    // Both backends refuse it ("generic struct layout needs
    // monomorphization"), which is ADR-0050's P2, so `run` is not asserted.
    assert_checks_and_specs(
        "generic-struct",
        "module probe;

struct Pair[A, B] {
    first: A,
    second: B,
}

fn main() -> Int {
    let p = Pair { first: 3, second: 4 };
    p.first + p.second
}

spec main {
    then main() == 7;
}
",
    );
}

#[test]
fn a_generic_enum_checks_and_runs_on_the_interpreter() {
    // Both backends refuse it ("generic enum layout needs monomorphization"),
    // which is ADR-0050's P2, so `run` is not asserted.
    assert_checks_and_specs(
        "generic-enum",
        "module probe;

enum Maybe[T] {
    Just { value: T },
    Nothing,
}

fn main() -> Int {
    let m = Maybe::Just { value: 7 };
    match m {
        Maybe::Just { value } => value,
        Maybe::Nothing => 0,
    }
}

spec main {
    then main() == 7;
}
",
    );
}

#[test]
fn a_generic_impl_is_t0035() {
    // The follow-on T0040's help is ADR-0050's P3, so only T0035 is asserted.
    assert_refused(
        "generic-impl",
        "module probe;

interface Size {
    fn size(in self) -> Int;
}

struct Wrap[T] {
    value: T,
}

impl[T] Size for Wrap[T] {
    fn size(in self) -> Int {
        1
    }
}

fn main() -> Int {
    let w = Wrap { value: 7 };
    Size::size(w)
}

spec main {
    then main() == 1;
}
",
        "error[T0035]",
    );
}

#[test]
fn an_impl_for_an_instantiated_generic_struct_is_t0036() {
    // The follow-on T0040's help is ADR-0050's P3, so only T0036 is asserted.
    assert_refused(
        "impl-for-instance",
        "module probe;

interface Size {
    fn size(in self) -> Int;
}

struct Wrap[T] {
    value: T,
}

impl Size for Wrap[Int] {
    fn size(in self) -> Int {
        self.value
    }
}

fn main() -> Int {
    let w = Wrap { value: 7 };
    Size::size(w)
}

spec main {
    then main() == 7;
}
",
        "error[T0036]",
    );
}

#[test]
fn an_inherent_generic_impl_is_refused_by_the_parser() {
    assert_refused_by_parser(
        "inherent-impl",
        "module probe;

struct Wrap[T] {
    value: T,
}

impl[T] Wrap[T] {
    fn size(in self) -> Int {
        1
    }
}

fn main() -> Int {
    1
}

spec main {
    then main() == 1;
}
",
    );
}

/// An interface `Size` and a `Point` that implements it, for the bound probes.
const SIZE_AND_POINT: &str = "module probe;

interface Size {
    fn size(in self) -> Int;
}

struct Point {
    x: Int,
    y: Int,
}

impl Size for Point {
    fn size(in self) -> Int {
        self.x * self.y
    }
}
";

#[test]
fn a_bound_member_called_in_a_generic_body_is_t0025() {
    let source = format!(
        "{SIZE_AND_POINT}
fn twice[T: Size](take v: T) -> Int {{
    Size::size(v) * 2
}}

fn main() -> Int {{
    twice(Point {{ x: 2, y: 3 }})
}}

spec main {{
    then main() == 12;
}}
"
    );
    assert_refused("bound-called", &source, "error[T0025]");
}

#[test]
fn a_bound_naming_no_interface_is_r0002() {
    assert_refused(
        "bound-unknown",
        "module probe;

fn twice[T: Ord](take v: T) -> Int {
    2
}

fn main() -> Int {
    twice(7)
}

spec main {
    then main() == 2;
}
",
        "error[R0002]",
    );
}

#[test]
fn an_unsatisfied_bound_is_not_enforced_yet() {
    // `Int` does not implement `Size`. Bounds are not enforced until ADR-0032
    // Stage C, which turns this program into an error and this test with it.
    let source = format!(
        "{SIZE_AND_POINT}
fn twice[T: Size](take v: T) -> Int {{
    2
}}

fn main() -> Int {{
    twice(7)
}}

spec main {{
    then main() == 2;
}}
"
    );
    assert_runs_everywhere("bound-unsatisfied", &source, 2);
}
