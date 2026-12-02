//! How `match` lowers integer literal arms (issue #102): a run of unguarded
//! literal arms becomes one multi-way `Switch` on the scrutinee, not a chain
//! of single-arm switches, and a literal repeated in a later arm of the run is
//! emitted once, for its first arm.

use tuo_ast::Ast;
use tuo_mir::{Function, Program, Terminator};
use tuo_source::SourceMap;

/// Run the same front end as the golden suite, lower to MIR, and verify it;
/// panics on any front-end error or verification problem.
fn lower(text: &str) -> Program {
    let mut map = SourceMap::new();
    let file = map.intern_file("match.tuo");
    let id = map.add_source(file, text).expect("fixture fits");
    let parse = tuo_parser::parse(map.source(id));
    assert_eq!(parse.diagnostics, vec![], "parse errors");
    let asts = [Ast::new(&parse.tree, text)];
    let resolution = tuo_resolve::resolve(&asts);
    assert_eq!(resolution.diagnostics(), &[], "resolution errors");
    let types = tuo_types::check(&asts, &resolution);
    assert_eq!(types.diagnostics(), &[], "type errors");
    let ownership = tuo_ownership::check(&asts, &resolution, &types);
    assert_eq!(ownership.diagnostics(), &[], "ownership errors");
    let hir = tuo_hir::lower(&asts, &resolution);
    let program = tuo_mir::lower(&hir, &resolution, &types);
    let problems = tuo_mir::verify(&program, &types);
    assert!(
        problems.is_empty(),
        "lowered MIR failed verification: {}",
        problems
            .iter()
            .map(|d| format!("{}: {}", d.code, d.message))
            .collect::<Vec<_>>()
            .join("; ")
    );
    program
}

/// The arm values of every `Switch` terminator in `name`'s lowered body.
fn switches(program: &Program, name: &str) -> Vec<Vec<i128>> {
    let function: &Function = program
        .functions
        .iter()
        .find(|function| function.name == name)
        .unwrap_or_else(|| panic!("`{name}` was lowered"));
    function
        .blocks
        .iter()
        .filter_map(|block| match &block.terminator {
            Terminator::Switch { arms, .. } => Some(arms.iter().map(|(value, _)| *value).collect()),
            _ => None,
        })
        .collect()
}

#[test]
fn integer_literal_arms_lower_to_one_switch() {
    let program = lower(concat!(
        "fn pick(take n: Int) -> Int {\n",
        "    match n {\n",
        "        0 => 3,\n",
        "        1 => 1,\n",
        "        2 => 4,\n",
        "        3 => 1,\n",
        "        4 => 5,\n",
        "        5 => 9,\n",
        "        6 => 2,\n",
        "        7 => 6,\n",
        "        _ => 0,\n",
        "    }\n",
        "}\n",
    ));
    let found = switches(&program, "pick");
    assert_eq!(found.len(), 1, "exactly one switch: {found:?}");
    assert_eq!(found[0], (0..8).collect::<Vec<i128>>(), "eight arms");

    // A literal repeated in a later arm of the run keeps its first arm: the
    // program verifies (no duplicate `M0008`) and the value appears once.
    let program = lower(concat!(
        "fn pick(take n: Int) -> Int {\n",
        "    match n {\n",
        "        1 => 10,\n",
        "        2 | 1 => 20,\n",
        "        3 | 3 => 30,\n",
        "        _ => 0,\n",
        "    }\n",
        "}\n",
    ));
    let found = switches(&program, "pick");
    assert_eq!(found, vec![vec![1, 2, 3]], "each value once: {found:?}");
}
