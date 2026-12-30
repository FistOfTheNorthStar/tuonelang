//! The ADR-0006 Stage A effect discipline: builtin signatures, the
//! transitive purity computation (`TypeckResult::is_effectful`), and the
//! spec-purity gate (`R0007`).

use tuo_ast::Ast;
use tuo_resolve::{Builtin, Resolution, SymbolId, SymbolKind};
use tuo_types::TypeckResult;

fn check(source: &str) -> (Resolution, TypeckResult) {
    let mut map = tuo_source::SourceMap::new();
    let file = map.intern_file("test.tuo");
    let id = map.add_source(file, source).expect("test source fits");
    let parse = tuo_parser::parse(map.source(id));
    assert_eq!(parse.diagnostics, vec![], "test programs must parse");
    let asts = [Ast::new(&parse.tree, source)];
    let resolution = tuo_resolve::resolve(&asts);
    assert_eq!(
        resolution.diagnostics(),
        &[],
        "test programs must resolve cleanly"
    );
    let types = tuo_types::check(&asts, &resolution);
    (resolution, types)
}

fn function(resolution: &Resolution, name: &str) -> SymbolId {
    resolution
        .symbols()
        .find(|(id, symbol)| {
            symbol.name == name
                && symbol.kind == SymbolKind::Function
                && resolution.builtin(*id).is_none()
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no declared function named `{name}`"))
}

#[test]
fn builtin_calls_type_check_like_ordinary_calls() {
    let (_, types) = check(
        "fn f() -> Int { std::rt::write(1, \"x\") }\n\
         fn g(in s: Str) -> Str { std::str::slice(s, 0, 1) }\n",
    );
    assert_eq!(
        types.diagnostics(),
        &[],
        "well-typed builtin calls are clean"
    );
}

#[test]
fn allocator_builtins_are_pure_and_write_string_is_effectful() {
    // ADR-0009: `std::string`/`std::array` are pure (allocation is not I/O),
    // so a function using only them is not effectful; `std::rt::write_string`
    // is effectful.
    let (resolution, types) = check(
        "fn build(in a: Str, in b: Str) -> Int {\n\
         \x20   var s = std::string::concat(a, b);\n\
         \x20   std::string::push_byte(s, 33);\n\
         \x20   var xs = std::array::empty();\n\
         \x20   std::array::push(xs, 1);\n\
         \x20   std::string::len(s) + std::array::len(xs)\n\
         }\n\
         fn shout(take fd: Int, in s: String) -> Int {\n\
         \x20   std::rt::write_string(fd, s)\n\
         }\n",
    );
    assert_eq!(types.diagnostics(), &[]);
    assert!(
        !types.is_effectful(function(&resolution, "build")),
        "a function using only `std::string`/`std::array` is pure"
    );
    assert!(
        types.is_effectful(function(&resolution, "shout")),
        "`std::rt::write_string` taints its caller as effectful"
    );
}

#[test]
fn a_spec_reaching_write_string_is_refused() {
    // ADR-0009: `write_string` joins the effectful set, so a spec whose
    // closure reaches it is `R0007` — exactly like the other `std::rt`
    // effects — while a spec that only builds strings/arrays is fine.
    let (_, types) = check(
        "fn emit(take fd: Int, in s: String) -> Int { std::rt::write_string(fd, s) }\n\
         spec \"pure builder\" { then std::string::len(std::string::concat(\"a\", \"b\")) == 2; }\n\
         spec \"effectful\" { then emit(1, std::string::empty()) == 0; }\n",
    );
    let codes: Vec<String> = types
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.to_string())
        .collect();
    assert_eq!(codes, vec!["R0007"], "only the effectful spec is refused");
}

#[test]
fn effect_builtins_are_effectful_and_string_builtins_are_pure() {
    let (resolution, types) = check("fn main() -> Int { 0 }\n");
    for builtin in Builtin::ALL {
        let symbol = resolution.builtin_symbol(builtin).expect("has a symbol");
        assert_eq!(
            types.is_effectful(symbol),
            builtin.is_effect(),
            "{} purity",
            builtin.qualified_name()
        );
    }
}

#[test]
fn effectfulness_propagates_transitively_and_through_cycles() {
    let (resolution, types) = check(
        "fn leaf(take fd: Int) -> Int { std::rt::write(fd, \"x\") }\n\
         fn mid() -> Int { leaf(1) }\n\
         fn top() -> Int { mid() }\n\
         fn pure_top() -> Int { pure_leaf(\"abc\") }\n\
         fn pure_leaf(in s: Str) -> Int { std::str::len(s) }\n\
         fn ping(take n: Int) -> Int { if n == 0 { std::rt::exit(0) } else { pong(n - 1) } }\n\
         fn pong(take n: Int) -> Int { ping(n) }\n",
    );
    for name in ["leaf", "mid", "top", "ping", "pong"] {
        assert!(
            types.is_effectful(function(&resolution, name)),
            "`{name}` reaches an effect"
        );
    }
    for name in ["pure_top", "pure_leaf"] {
        assert!(
            !types.is_effectful(function(&resolution, name)),
            "`{name}` is pure (std::str is not an effect)"
        );
    }
}

#[test]
fn referencing_an_effectful_function_as_a_value_taints_conservatively() {
    let (resolution, types) = check(
        "fn emit() -> Int { std::rt::write(1, \"x\") }\n\
         fn names_it() -> Int { let f = emit; 0 }\n",
    );
    assert!(types.is_effectful(function(&resolution, "names_it")));
}

#[test]
fn a_spec_reaching_an_effect_is_r0007_and_a_pure_spec_is_not() {
    let (_, types) = check(
        "fn emit() -> Int { std::rt::write(1, \"x\") }\n\
         fn measure(in s: Str) -> Int { std::str::len(s) }\n\
         spec emit { then emit() == 1; }\n\
         spec measure { then measure(\"abc\") == 3; }\n",
    );
    let codes: Vec<String> = types
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.to_string())
        .collect();
    assert_eq!(
        codes,
        vec!["R0007"],
        "exactly the effectful spec is refused"
    );
    let message = &types.diagnostics()[0].message;
    assert!(
        message.contains("spec `emit`") && message.contains("effectful function `emit`"),
        "the diagnostic names the spec and the function: {message}"
    );
    assert!(
        message.contains("pure core"),
        "the diagnostic explains the sandbox rule: {message}"
    );
}

#[test]
fn a_spec_reaching_an_effect_directly_names_the_builtin() {
    let (_, types) = check("spec \"direct\" { then std::rt::read_byte(0) == -1; }\n");
    let codes: Vec<String> = types
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.to_string())
        .collect();
    assert_eq!(codes, vec!["R0007"]);
    assert!(
        types.diagnostics()[0]
            .message
            .contains("`std::rt::read_byte`"),
        "a direct effect use names the qualified builtin: {}",
        types.diagnostics()[0].message
    );
}

#[test]
fn main_may_be_effectful_without_any_diagnostic() {
    let (resolution, types) = check("fn main() -> Int { std::rt::exit(0) }\n");
    assert_eq!(types.diagnostics(), &[]);
    assert!(types.is_effectful(function(&resolution, "main")));
    assert_eq!(
        types.effectful_functions().count(),
        36,
        "the thirty-five `std::rt` effect builtins (ADR-0006's three plus \
         ADR-0009's `write_string` plus ADR-0007's `par_map` plus ADR-0013's \
         six OS-boundary primitives plus ADR-0014's four socket primitives \
         plus ADR-0015's seven channel/mutex primitives plus ADR-0017's three \
         bounded-wait, two IPv6, and five UDP primitives, plus ADR-0019 Stage B's entropy primitive, plus ADR-0052's bulk read, plus ADR-0034's `par_map_with`) plus `main`"
    );
}

/// ADR-0034 D2: the fork-join primitives take any task and result an array
/// holds, lend the context and tasks `in`, and tell a mismatched function the
/// type it should have had — once, with no follow-on inference error.
#[test]
fn par_map_calls_are_generic_and_refuse_a_mismatched_task_function() {
    let program = |call: &str| {
        format!(
            "struct Job {{ n: Int }}\n\
             fn run(in bias: Int, in j: Job) -> String {{ std::string::empty() }}\n\
             fn alone(in j: Job) -> Bool {{ true }}\n\
             fn owned(take x: Int) -> Int {{ x }}\n\
             fn bump(mut bias: Int, in j: Job) -> Int {{ 0 }}\n\
             fn nothing(in x: Int) {{ }}\n\
             fn main() -> Int {{\n    let jobs = [Job {{ n: 1 }}];\n    \
             var js = std::array::empty();\n    std::array::push(js, Job {{ n: 1 }});\n    \
             let xs: Array[Int] = [1];\n    let out = {call};\n    std::array::len(out)\n}}\n"
        )
    };
    for accepted in [
        "std::rt::par_map_with(run, 1, js, 2)",
        "std::rt::par_map(alone, js, 2)",
        "std::rt::par_map(owned, xs, 2)",
    ] {
        let (_, types) = check(&program(accepted));
        assert_eq!(types.diagnostics(), &[], "{accepted}");
    }
    for (refused, code, text) in [
        (
            "std::rt::par_map_with(bump, 1, js, 2)",
            "T0001",
            "mismatched",
        ),
        ("std::rt::par_map(run, js, 2)", "T0001", "mismatched"),
        ("std::rt::par_map(alone, xs, 2)", "T0001", "mismatched"),
        ("std::rt::par_map(nothing, xs, 2)", "T0001", "`Array[()]`"),
        ("std::rt::par_map(owned, xs)", "T0002", "3 arguments"),
    ] {
        let (_, types) = check(&program(refused));
        let found: Vec<_> = types
            .diagnostics()
            .iter()
            .map(|d| (d.code.to_string(), d.message.clone()))
            .collect();
        assert_eq!(found.len(), 1, "{refused}: {found:?}");
        assert_eq!(found[0].0, code, "{refused}: {found:?}");
        assert!(found[0].1.contains(text), "{refused}: {found:?}");
    }
}

/// ADR-0032 Stage B: a spec that calls an impl member by its interface path
/// reaches that member, so an effectful member is `R0007` whether the spec
/// calls it in an assertion or in a `given` initializer — and a pure member is
/// not. Resolution sees only the interface's name here, so the gate must read
/// the type checker's selection.
#[test]
fn a_spec_calling_an_effectful_impl_member_is_refused() {
    let program = |member_body: &str, spec_body: &str| {
        format!(
            "struct Point {{ x: Int, y: Int }}\n\
             interface Area {{ fn area(in self) -> Int; }}\n\
             impl Area for Point {{\n\
                 fn area(in self) -> Int {{ {member_body} }}\n\
             }}\n\
             spec \"s\" {{ {spec_body} }}\n"
        )
    };
    let effect = "let r = std::rt::write(1, \"hi\"); self.x * self.y + r - r";
    let pure = "self.x * self.y";
    let in_then = "given p: Point = Point { x: 2, y: 5 }; then Area::area(p) == 10;";
    let in_given = "given a: Int = Area::area(Point { x: 2, y: 5 }); then a == 10;";
    for (member, spec, expected) in [
        (effect, in_then, vec!["R0007"]),
        (effect, in_given, vec!["R0007"]),
        (pure, in_then, vec![]),
        (pure, in_given, vec![]),
    ] {
        let (_, types) = check(&program(member, spec));
        let codes: Vec<String> = types
            .diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.code.to_string())
            .collect();
        assert_eq!(codes, expected, "member `{member}`, spec `{spec}`");
        if let Some(diagnostic) = types.diagnostics().first() {
            assert!(
                diagnostic.message.contains("effectful function `area`"),
                "the diagnostic names the impl member: {}",
                diagnostic.message
            );
        }
    }
}
