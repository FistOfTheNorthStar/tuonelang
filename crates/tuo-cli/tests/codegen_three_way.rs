//! Three-way semantic differential tests: interpreter == Cranelift == LLVM.
//!
//! tuonelang has one reference meaning: what the MIR interpreter computes for a
//! program's verified MIR. It now has *two* native backends — Cranelift (the
//! default debug build) and LLVM (`--release`) — and both must agree with that
//! reference, and therefore with each other. This suite pins all three at once:
//! for every fixture it
//!
//! 1. executes `main` on the reference [`Interpreter`](tuo_mir_interp::Interpreter),
//! 2. builds and runs the program with `tuo run` (Cranelift),
//! 3. builds and runs it with `tuo run --release` (LLVM), and
//! 4. asserts the three outcomes coincide.
//!
//! An *outcome* is what the language makes observable today: either a normal
//! return (the integer `main` yields, surfaced natively as the process exit
//! status, truncated to a byte by the v0 entry ABI exactly as a C `main` return
//! becomes the exit code) or a deterministic trap (the interpreter aborts and,
//! natively, the process terminates with the runtime's fixed trap status). A
//! disagreement between *any* pair is a compiler-correctness failure — and,
//! because a release build differs only by backend, a **release blocker**.
//!
//! This file complements the two-way suite in `codegen_differential.rs` (which
//! pins the default backend against the interpreter) and the randomized suite in
//! `differential.rs`; here the emphasis is that the *release* backend never
//! drifts from the reference or the debug backend.

use std::path::{Path, PathBuf};
use std::process::Command;

use tuo_compiler::source::SourceMap;
use tuo_mir_interp::{Interpreter, RunResult, TrapKind, Value};

/// The runtime's fixed trap exit status (see `tuo_runtime::TRAP_EXIT_STATUS`).
const TRAP_EXIT_STATUS: i32 = 134;

/// The observable result of running a program through one engine, normalized so
/// the interpreter's wide integer and a native exit code compare on the same
/// footing. Equality *is* the differential comparison.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    /// `main` returned normally with this exit byte (`value & 0xff`).
    Returned(i32),
    /// The program aborted deterministically (a trap).
    Trapped,
}

/// The path to a fixture in `tests/codegen/fixtures/`.
fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/codegen/fixtures")
        .join(name)
}

/// The reference outcome of `main` for the program in `path`, from the MIR
/// interpreter.
fn interpret(path: &Path) -> Outcome {
    match run_main(path) {
        Ok(Value::Int(value, _)) => Outcome::Returned((value & 0xff) as i32),
        Ok(other) => panic!("main returned a non-integer value: {}", other.render()),
        Err(_) => Outcome::Trapped,
    }
}

/// `main` of the program in `path`, run on the reference interpreter.
fn run_main(path: &Path) -> RunResult {
    let text = std::fs::read_to_string(path).expect("fixture is readable");
    let mut map = SourceMap::new();
    let file = map.intern_file(&path.display().to_string());
    let id = map
        .add_source(file, text.as_str())
        .expect("fixture is valid source");

    // Front end → verified MIR (the same lowering the `build`/`run` path uses).
    let check = tuo_compiler::check_sources(&map, &[id]);
    assert!(
        !check.has_errors(),
        "fixture {} should type-check cleanly",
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

/// Build and run the fixture natively with `tuo run [--release]`, returning its
/// outcome. `release` selects the LLVM backend; otherwise the default Cranelift.
///
/// A native run either returns (an exit byte) or traps (the fixed trap status).
/// Any other exit means the program was not actually run — most likely the
/// backend *refused* it as outside the v0 subset — which is a test-precondition
/// violation, not a differential finding, so it is surfaced loudly. A refusal is
/// identified by the backend's own "subset"/"does not lower" marker on stderr,
/// never by the exit code (which a program may deliberately return).
fn run_native(path: &Path, release: bool) -> Outcome {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tuo"));
    command.arg("run");
    if release {
        command.arg("--release");
    }
    let output = command.arg(path).output().expect("the tuo binary runs");
    let code = output
        .status
        .code()
        .expect("the native process exits with a code, not a signal");

    if code == TRAP_EXIT_STATUS {
        return Outcome::Trapped;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("subset") && !stderr.contains("does not lower"),
        "`tuo run{}` refused {} as outside the backend subset (exit {code}); every fixture in \
         this suite must be inside both backends' subset. stderr:\n{stderr}",
        if release { " --release" } else { "" },
        path.display(),
    );
    Outcome::Returned(code)
}

/// Assert the interpreter, the Cranelift backend, and the LLVM backend all
/// produce the same outcome for `name`. Any mismatch is a compiler-correctness
/// failure and a release blocker.
fn assert_three_way_agreement(name: &str) {
    let path = fixture(name);
    let reference = interpret(&path);
    let cranelift = run_native(&path, false);
    let llvm = run_native(&path, true);

    assert_eq!(
        reference, cranelift,
        "{name}: the Cranelift backend disagrees with the reference interpreter \
         (interpreter {reference:?}, cranelift {cranelift:?})"
    );
    assert_eq!(
        reference, llvm,
        "{name}: the LLVM (--release) backend disagrees with the reference interpreter \
         (interpreter {reference:?}, llvm {llvm:?}) — a release blocker"
    );
    // Redundant given the two above, but stated so a failure names the backends
    // that drifted from each other directly.
    assert_eq!(
        cranelift, llvm,
        "{name}: the two native backends disagree (cranelift {cranelift:?}, llvm {llvm:?}) — \
         a release blocker"
    );
}

#[test]
fn arithmetic_agrees_across_all_three_engines() {
    assert_three_way_agreement("arithmetic.tuo");
}

#[test]
fn comparison_and_branching_agree_across_all_three_engines() {
    assert_three_way_agreement("comparison.tuo");
}

#[test]
fn recursion_agrees_across_all_three_engines() {
    assert_three_way_agreement("recursion.tuo");
}

#[test]
fn direct_calls_agree_across_all_three_engines() {
    assert_three_way_agreement("calls.tuo");
}

#[test]
fn integer_division_agrees_across_all_three_engines() {
    assert_three_way_agreement("division.tuo");
}

/// ADR-0019's bitwise operators. All six (`&`, `|`, `^`, `~`, `<<`, `>>`)
/// contribute to the exit byte, so a backend that lowered any one of them
/// differently from the interpreter fails here.
#[test]
fn bitwise_operators_agree_across_all_three_engines() {
    assert_three_way_agreement("bitwise.tuo");
}

/// Shifts on narrow types: the signedness rule (`>>` logical on `U32`,
/// arithmetic on `I32`) and the amount/value width mismatch, which each
/// engine resolves differently — LLVM converts the amount, Cranelift accepts
/// the mismatch, and the interpreter must not assert the kinds match.
#[test]
fn narrow_width_shifts_agree_across_all_three_engines() {
    assert_three_way_agreement("bitwise_narrow.tuo");
}

/// An out-of-range *unsigned* shift amount. Its top bit is set, so a guard
/// that compared it as signed would read it as negative and pass it — the
/// backend would then shift by a masked amount while the interpreter
/// trapped. Only a `U64`/`Usize` amount can reach this, so the `Int` cases
/// above cannot cover it.
#[test]
fn an_out_of_range_unsigned_shift_amount_traps_across_all_three_engines() {
    assert_three_way_agreement("bitwise_unsigned_amount.tuo");
}

/// An out-of-range shift amount traps in all three engines. This is the
/// load-bearing case for ADR-0019's bounds check: x86's shift instructions
/// mask the amount to 6 bits, so *without* the guard `1 << 64` would be `1`
/// natively and a trap in the interpreter — a silent three-way divergence.
#[test]
fn an_out_of_range_shift_traps_across_all_three_engines() {
    assert_three_way_agreement("bitwise_shift_trap.tuo");
}

/// A shift whose result is unread still traps on an out-of-range amount: the
/// native build's dead-local pass once deleted it, returning where the
/// interpreter aborted.
#[test]
fn an_unread_out_of_range_shift_traps_across_all_three_engines() {
    assert_three_way_agreement("bitwise_dead_shift_trap.tuo");
}

/// ADR-0031's `std::int` operations, which never trap: carries out of every
/// width, signed `MIN`/`MAX`, a 64-bit product beyond `i128`, and rotations
/// by 0, the width, -1, and the width + 1 with amounts wider and narrower
/// than the value. Every result feeds the exit byte.
#[test]
fn wrapping_and_rotating_operations_agree_across_all_three_engines() {
    assert_three_way_agreement("int_wrapping.tuo");
}

/// ADR-0031 Stage D's `std::int::checked_*`: `None` exactly where the trapping
/// operator traps, probed on both sides of every boundary — including a `U64`
/// product beyond `i128`, which the interpreter must report rather than panic
/// on. Each engine must agree on every `Some`/`None` and on every value.
#[test]
fn checked_operations_agree_across_all_three_engines() {
    assert_three_way_agreement("int_checked.tuo");
}

/// ADR-0031 Stage E's `std::int::saturating_*`: the exact result clamped to
/// the type's range, probed at `MIN` and `MAX` of all ten integer types in
/// every clamping direction and next to each boundary, plus the 64-bit
/// products beyond `i128` the interpreter must clamp rather than panic on.
#[test]
fn saturating_operations_agree_across_all_three_engines() {
    assert_three_way_agreement("int_saturating.tuo");
}

/// ADR-0027 Stage B: generic functions reach the native backends as one
/// monomorphized instance per type-argument list, while the interpreter runs
/// the generic MIR itself. Instances at scalars, a struct, owned `String` and
/// `Array[Int]` values, nested `Option`s, and a function value must all agree.
#[test]
fn generic_instances_agree_across_all_three_engines() {
    assert_three_way_agreement("generic_instances.tuo");
}

#[test]
fn a_deterministic_trap_agrees_across_all_three_engines() {
    // The interpreter traps on division by zero; both native backends must also
    // abort with the runtime's fixed trap status. `assert_three_way_agreement`
    // compares `Trapped` on every side.
    assert_three_way_agreement("trap_div_zero.tuo");
}

/// The ADR-0004 Stage 1 aggregate lowering: product types (struct, tuple, enum,
/// `Option`, `Result`) whose fields are all scalars, crossing call boundaries by
/// pointer/sret. Each of these agrees across all three engines by construction —
/// every offset comes from the one runtime ABI both backends consult.
#[test]
fn stage1_aggregates_agree_across_all_three_engines() {
    for name in [
        "unsupported_struct.tuo", // struct field read (now supported)
        "agg_struct_param.tuo",   // aggregate parameter by pointer + copy-in
        "agg_struct_return.tuo",  // aggregate return via sret
        "agg_struct_both.tuo",    // sret + aggregate param ordering together
        "agg_enum_match.tuo",     // enum discriminant feeding a Switch
        "agg_enum_payload.tuo",   // enum variant payload fields
        "agg_option.tuo",         // Option[Int] payload (Some = variant 0)
        "agg_result.tuo",         // Result[Int, Int] both variants
        "agg_nested.tuo",         // a struct field that is itself a struct
        "agg_move.tuo",           // whole-aggregate move through a call
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0004 Stage 2 fixed-capacity arrays `[T; N]`: inline construction (both
/// literal forms), indexing (constant and loop-counter), for-folds, nesting,
/// whole-array copy, and array parameters/returns through the by-pointer/sret
/// call ABI. Each agrees across all three engines by construction — every
/// element offset is `i × stride(T)` from the one runtime ABI both backends
/// consult, and the bounds `Assert` is in the shared MIR before every index.
#[test]
fn stage2_fixed_arrays_agree_across_all_three_engines() {
    for name in [
        "arr_literal_index.tuo", // literal construction + constant index
        "arr_repeat_fold.tuo",   // repeat construction + for-fold
        "arr_param_return.tuo",  // array parameter + array return (sret)
        "arr_nested.tuo",        // `[[Int; 2]; 3]` nesting + double index
    ] {
        assert_three_way_agreement(name);
    }
}

/// Native float support: IEEE-754 arithmetic (never trapping), `%` with C
/// `fmod` semantics (Cranelift calls libm's `fmod`/`fmodf`, LLVM emits
/// `frem`), Rust-semantics NaN comparisons, saturating float→int casts
/// (NaN → 0, via `fcvt_to_*_sat` and the `llvm.fpto*i.sat` intrinsics),
/// genuine f32 arithmetic, and floats inside aggregates. All three engines
/// must agree bit for bit on the observable exit.
#[test]
fn floats_agree_across_all_three_engines() {
    for name in [
        "flt_arith.tuo",    // f64 + - * / and unary negation
        "flt_rem.tuo",      // f64 and f32 remainder (fmod/fmodf vs frem)
        "flt_compare.tuo",  // all six comparisons, including NaN cases
        "flt_cast_sat.tuo", // float→int saturation high/low, NaN → 0
        "flt_f32.tuo",      // F32 arithmetic + F32↔F64 casts
        "flt_struct.tuo",   // a Float field in a struct, passed `take`
        "flt_sqrt.tuo",     // std::float::sqrt, correctly rounded (ADR-0029)
    ] {
        assert_three_way_agreement(name);
    }
}

/// Borrow-mode (`in`/`mut`) call arguments: both backends pass the address of
/// the caller's place and the callee works through the pointer directly (no
/// copy-in, no copy-back) — observably identical to the interpreter's
/// copy-in/copy-back because the borrow checker forbids aliasing and the
/// borrow lasts only for the call.
#[test]
fn borrow_mode_calls_agree_across_all_three_engines() {
    for name in [
        "brw_scalar_in.tuo",  // scalar read through `in`
        "brw_scalar_mut.tuo", // scalar write-back observed through `mut`
        // A *constant* store to a `mut` scalar param: nothing in the callee
        // reads it back, so dead-store elimination used to delete the write
        // and the native run silently lost it while the interpreter kept it.
        "brw_scalar_mut_const.tuo",
        "brw_agg_in.tuo",  // struct fields read through `in` (twice — no move)
        "brw_agg_mut.tuo", // struct field written through `mut`
        "brw_arr_in.tuo",  // `[Int; 4]` borrowed `in`, folded by `for`
        "brw_forward.tuo", // an `in` parameter forwarded as an `in` argument
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0030 scratch buffers: indexed assignment (fixed, growable, through a
/// `mut` parameter, into a struct field, nested) and `std::array::filled` over
/// each element kind agree on all three engines — and so do their traps: an
/// out-of-range write (`IndexOutOfBounds`) and a negative length
/// (`IntegerOverflow`).
#[test]
fn scratch_buffers_agree_across_all_three_engines() {
    for name in [
        "arr_index_write.tuo",
        "arr_filled.tuo",
        "arr_index_write_trap_oob.tuo",
        "arr_filled_trap_negative.tuo",
    ] {
        assert_three_way_agreement(name);
    }
}

/// Assert that `name` traps `IndexOutOfBounds` on every engine: the
/// interpreter's trap kind, and both native runs' trap status and stderr line.
/// `Outcome` does not tell trap kinds apart, so this pins the kind directly.
fn assert_index_out_of_bounds_trap(name: &str) {
    let path = fixture(name);
    let error = run_main(&path).expect_err("the fixture traps on the interpreter");
    assert_eq!(
        error.kind,
        TrapKind::IndexOutOfBounds,
        "{name}: interpreter trap kind"
    );
    for release in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tuo"));
        command.arg("run");
        if release {
            command.arg("--release");
        }
        let output = command.arg(&path).output().expect("the tuo binary runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(TRAP_EXIT_STATUS),
            "{name} (release: {release}): exits with the trap status. stderr:\n{stderr}"
        );
        assert!(
            stderr.contains("index out of bounds"),
            "{name} (release: {release}): stderr names the trap kind. stderr:\n{stderr}"
        );
    }
}

/// ADR-0035 Stage A: the index operand is any integer type. `Int`, `I32` and
/// `U8` indices read and write, and a negative index traps — through `xs[i]`
/// and through `std::array::get` alike — with the same trap kind everywhere.
#[test]
fn integer_index_operands_agree_across_all_three_engines() {
    for name in [
        "arr_index_int.tuo",
        "arr_index_narrow.tuo",
        "arr_index_int_trap_negative.tuo",
        "arr_get_trap_negative.tuo",
    ] {
        assert_three_way_agreement(name);
    }
    assert_index_out_of_bounds_trap("arr_index_int_trap_negative.tuo");
    assert_index_out_of_bounds_trap("arr_get_trap_negative.tuo");
}

/// Issue #102: a run of integer or `Char` literal arms lowers to one multi-way
/// `Switch`. Dense, sparse, negative and narrow-width scrutinees, `Char`,
/// or-patterns, a repeated literal (first arm wins), a guarded arm inside a
/// run, and runs ended by a binding or a wildcard agree on all three engines.
#[test]
fn integer_matches_agree_across_all_three_engines() {
    for name in [
        "match_int_dense.tuo",
        "match_int_sparse.tuo",
        "match_int_negative.tuo",
        "match_char.tuo",
        "match_int_or.tuo",
        "match_int_repeated.tuo",
        "match_int_guard.tuo",
        "match_int_binding.tuo",
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0028 Stage B: `Box[T]` values — `std::boxed::new`/`get`/`into` over
/// scalar, owned, struct, and nested pointees, boxes in fields and `Option`
/// payloads, and recursive types whose out-of-line drop and deep-copy glue
/// frees and copies every node — agree on all three engines.
#[test]
fn boxes_agree_across_all_three_engines() {
    for name in ["box_values.tuo", "box_recursive.tuo", "box_niche.tuo"] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0037: lent pattern bindings under an `in` scrutinee and a box pointee
/// lent to an `in` parameter (the `Deref` projection) agree on all three
/// engines — including the copy kept when another argument is `mut`.
#[test]
fn lending_agrees_across_all_three_engines() {
    assert_three_way_agreement("lend_bindings.tuo");
}

/// An out-of-bounds index traps identically on all three engines: the
/// interpreter aborts with `IndexOutOfBounds`, and both backends abort with the
/// runtime's fixed trap status (the bounds `Assert` is lowered before the
/// unchecked address arithmetic).
#[test]
fn a_fixed_array_out_of_bounds_trap_agrees_across_all_three_engines() {
    assert_three_way_agreement("arr_trap_oob.tuo");
}

/// ADR-0006 Stage B strings: the `Str` fat pointer over static data, the
/// `std::str` byte operations, byte-wise equality via `memcmp`, and `Str`
/// crossing every call boundary shape. Both backends must agree with the
/// interpreter's byte semantics (UTF-8 is bytes: `len("héllo") == 6`) — and
/// with each other — including the deterministic `IndexOutOfBounds` trap on
/// an out-of-range `byte_at`.
#[test]
fn strings_agree_across_all_three_engines() {
    for name in [
        "str_len.tuo",        // multi-byte literal length (bytes, not chars)
        "str_eq.tuo",         // equal / unequal / empty-string comparisons
        "str_slice_scan.tuo", // slice + byte_at folded over a while loop
        "str_param.tuo",      // Str take/in params and an sret Str return
        "str_in_struct.tuo",  // a Str field inside a struct, passed take
        "str_trap_oob.tuo",   // byte_at out of bounds traps on all three
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0009 Stage B: the owned `String` and growable `Array[Int]` as native
/// three-word `{ptr, len, cap}` headers over real heap memory. `concat`,
/// `push_byte` in a loop, `array push`/`get`/`len`, `pop` (Some/None via
/// `match`), `from_str` + `slice` + `byte_at`, and the `InvalidByte` trap. All
/// three engines must agree: the interpreter's byte/element semantics, and both
/// backends' identical alloc-new+copy+dealloc-old growth (capacity and buffer
/// identity are unobservable, so the doubling policy is invisible). Every heap
/// value is dropped at scope end, freeing its buffer exactly once.
#[test]
fn owned_heap_values_agree_across_all_three_engines() {
    for name in [
        "str_owned_concat.tuo", // concat: alloc + copy, len out
        "str_builder.tuo",      // push_byte loop: repeated growth
        "arr_grow.tuo",         // array push loop + get + len
        "arr_for_len.tuo",      // `for` over a growable array: Rvalue::Len + heap index
        "arr_for_owned.tuo",    // `for` over owned elements: deep copy + per-iteration drop
        "arr_pop.tuo",          // pop unwrapped via match (Some/None)
        "str_from_slice.tuo",   // from_str + slice (copy-out) + byte_at
        "str_as_str_view.tuo",  // as_str: zero-copy {ptr, len} view (ADR-0010)
        "str_invalid_byte.tuo", // push_byte 256 traps InvalidByte on all three
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0039 Stage A: `for` reads a place iterable where it lives instead of
/// moving it into a temporary, so an `in` array can be walked and an owned one
/// walked again and used after the loop. The array is never dropped at loop
/// exit — its owner drops it once — and each owned element is still the
/// `array_get` deep copy, dropped every iteration.
#[test]
fn for_over_a_place_agrees_across_all_three_engines() {
    for name in [
        "arr_for_in_int.tuo",    // `in Array[Int]` walked twice, index-loop oracle
        "arr_for_in_string.tuo", // `in Array[String]`: deep copy per element, no drop of the array
        "arr_for_reuse.tuo",     // owned local walked twice, then pushed onto and measured
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0012 Stage B: a growable `Array[T]` over a **no-heap** element type
/// beyond `Int` — the borrowed `Str` (a two-word fat pointer, moved by memcpy),
/// `Bool` (a 1-byte scalar whose load/store must use its own width, not `I64`),
/// and a `Copy` struct (a multi-word aggregate element). `push`/`get`/`pop` must
/// index at `i × stride(T)` and move the element the right way on all three
/// engines. Every array's buffer is freed once at scope end; the elements own
/// no heap, so no per-element drop is needed.
#[test]
fn generic_array_elements_agree_across_all_three_engines() {
    for name in [
        "array_str_elements.tuo",    // Array[Str]: fat-pointer element push/get/pop
        "array_bool_elements.tuo",   // Array[Bool]: 1-byte scalar element
        "array_struct_elements.tuo", // Array[Point]: Copy multi-word aggregate element
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0012 owned-element increment: a growable `Array[T]` over a
/// **heap-owning** element type — `Array[String]` and an array of a struct
/// carrying a `String` field. All three engines must agree that `get` is a
/// **deep copy** (the `array_owned_string_elements` fixture mutates the copy
/// and re-reads the element — a shallow copy would alias one buffer and
/// double-free on drop), that `pop` moves the element out (including a whole
/// un-matched `Some { String }` dropped through the enum-variant glue), and
/// that the recursive drop glue frees element buffers before the array's own —
/// each exactly once (a mis-freed buffer aborts, breaking the agreed exit).
#[test]
fn owned_array_elements_agree_across_all_three_engines() {
    for name in [
        "array_owned_string_elements.tuo", // Array[String]: deep-copy get + Option drop glue
        "array_owned_struct_elements.tuo", // Array[Rec{String,Int}]: per-field deep copy/drop
        "else_if_owned_result.tuo", // else-if chain producing String: scoped bare-expression arm
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0040 Stage A: a list literal takes its array type from context. Where
/// an `Array[T]` is expected it lowers to `std::array::empty` plus one `push`
/// per element, so all three engines must agree on the growable literal
/// passed to an `in` parameter, under a `let` annotation, returned, built of
/// owned `String`s (element moves and drop glue: a double free aborts), of
/// structs, and empty (`[]`) — and on an unconstrained literal, which stays
/// the fixed array it always was.
#[test]
fn array_literals_from_context_agree_across_all_three_engines() {
    for name in [
        "array_literal_in_param.tuo",      // literal for an `in Array[Int]`
        "array_literal_annotated_let.tuo", // `let xs: Array[Int] = [...]`, then push
        "array_literal_returned.tuo",      // `-> Array[Int]` returns a literal
        "array_literal_owned_strings.tuo", // Array[String]: moves, get, pop, drops
        "array_literal_structs.tuo",       // Array[Point]
        "array_literal_unconstrained.tuo", // stays `[Int; 3]`
        "array_literal_empty.tuo",         // `[]` under `Array[Int]`, then pushes
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0011 Stage B: the hash map. The interpreter's insertion-ordered
/// reference table and both backends' `tuo_rt_map_*` open-addressing table
/// must agree on every observable — insert/overwrite previous values, hit
/// and miss lookups, `len`, `keys` in insertion order, order-preserving
/// `remove`, `contains_key` — for both key kinds (`Int` mixed by the
/// splitmix64 finalizer, `Str` hashed by FNV-1a over its bytes), and the
/// churn fixture crosses the growth threshold repeatedly so every entry
/// frees exactly once (a double-free aborts, breaking the agreed exit).
#[test]
fn map_operations_agree_across_all_three_engines() {
    for name in [
        "map_int_ops.tuo", // Map[Int, Int]: the whole surface on one map
        "map_str_ops.tuo", // Map[Str, Int]: byte-hashed borrowed keys
        "map_churn.tuo",   // growth + sliding-window remove churn (leak proxy)
        // ADR-0023 Stage B widened `V` to the `Copy` scalars. Both fixtures are
        // adversarial about the narrowing each needs: the `Bool` one stores
        // both truth values and reads back a displaced one, and the `Float` one
        // uses fractional and negative values, so a numeric conversion (2.5 →
        // 2) or a lost sign bit changes the exit rather than passing by luck.
        "map_bool_values.tuo",  // Map[K, Bool]
        "map_float_values.tuo", // Map[K, Float]
        // ADR-0023 Stage B2 widened `V` to the borrowed `Str`: a two-word view
        // in the value slot, which is what made the entry stride value-
        // dependent. Every stored string has a distinct length, so a wrong
        // stride or value offset changes the answer.
        "map_str_values.tuo", // Map[Int, Str] and Map[Str, Str]
        // ADR-0023 Stage B2.2 admitted the owned `String`: `get` deep-copies,
        // `insert`/`remove` move the value out, and the map's drop frees every
        // live entry through the shim's callback. The fixture mutates a `get`
        // copy and re-reads the key, and drops each map after a removal has
        // left a hole, so an alias or a double free changes the exit.
        "map_string_values.tuo", // Map[Int, String] and Map[Str, String]
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0008 Tier 1 function values: `Const::Fn` as a pointer-width code pointer
/// and `Callee::Indirect` as an indirect call whose signature is built from the
/// callee value's `Ty::Fn` (identical ABI to the direct path). All three engines
/// must agree: the interpreter dispatches an indirect call exactly like a direct
/// one, and both backends materialize the function's address and call through
/// it. The fixtures cover a function value passed and called (`apply`), a
/// hand fold applying it repeatedly (`fold3`), a value flowing through a local
/// and a branch (`select`), an indirect call whose callee returns a struct (the
/// sret path — `aggregate_ret`), an indirect call to a `mut`-parameter
/// function whose write-back is observed by the caller (the borrow path), and
/// a `const fn` forwarded into the callee operand. ADR-0033 Stage A adds the
/// function value as data: a fixed `[fn; N]` table (literal, indexed read,
/// `for`, repeat literal, indexed write), a struct field, an `Option` payload
/// and an enum variant field, and a fixed `[Route; N]` whose element holds an
/// owned `String` beside the `fn`.
#[test]
fn function_values_agree_across_all_three_engines() {
    for name in [
        "fnval_apply.tuo",             // fn value passed as an arg + called indirectly
        "fnval_fold.tuo",              // one indirect-call site over two code pointers
        "fnval_select.tuo",            // fn value through a scalar local + a branch
        "fnval_aggregate_ret.tuo",     // indirect call, struct return via sret
        "fnval_borrow_arg.tuo",        // indirect call, `mut` borrow write-back
        "fnval_const_forwarded.tuo",   // opt forwards `const fn` into the callee
        "fnval_fixed_table.tuo",       // `[fn; N]` literal, index, `for`, `[f; N]`, `t[i] = g`
        "fnval_struct_field.tuo",      // fn struct field read and called
        "fnval_payload.tuo",           // fn in an `Option` payload and an enum variant field
        "fnval_fixed_route_table.tuo", // `[Route; N]`, a `String` beside the fn
    ] {
        assert_three_way_agreement(name);
    }
}

/// ADR-0032 Stage B: impl members lower as ordinary functions and a qualified
/// call `I::m(x)` as a direct call to the member the type checker selected.
/// One interface with impls on a struct, an enum and `Int` (so the selection
/// by the first argument's type is observable), and the three receivers:
/// `in self`, a `mut self` write the caller's `var` then shows, and a `take
/// self` consuming an owned array. Every call feeds the exit code.
#[test]
fn interface_calls_agree_across_all_three_engines() {
    for name in [
        "iface_two_impls.tuo", // one interface, three impl targets, `in self`
        "iface_receivers.tuo", // `mut self` write-back and `take self` consumption
    ] {
        assert_three_way_agreement(name);
    }
}

#[test]
fn both_backends_refuse_an_unsupported_program_rather_than_miscompile() {
    // A program still outside the native subset (a function with a heap-wrapper
    // `Shared[T]` parameter, which awaits ADR-0028 Stage C — the owned
    // `String`/`Array[Int]` are lowered since ADR-0009 Stage B, `Str` since
    // ADR-0006 Stage B) must be *refused* by both backends with a failure exit
    // and an explanatory message, never silently mis-compiled. The interpreter
    // remains the reference and can still run it. This asserts the two backends
    // agree on the *boundary* of what they lower, not just on results inside it.
    let path = fixture("unsupported_wrapper.tuo");
    for release in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tuo"));
        command.arg("build");
        if release {
            command.arg("--release");
        }
        let output = command
            .arg("-o")
            .arg(
                std::env::temp_dir()
                    .join(format!("tuo-three-way-unsupported-{}", u8::from(release))),
            )
            .arg(&path)
            .output()
            .expect("the tuo binary runs");
        let which = if release { "llvm" } else { "cranelift" };
        assert!(
            !output.status.success(),
            "the {which} backend must refuse an unsupported program, not emit a wrong binary"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("subset") || stderr.contains("does not lower"),
            "the {which} refusal should explain the program is outside the backend subset; \
             got: {stderr}"
        );
    }
}
