# ADR-0042: Nested owned containers — `Array` and `Map` inside each other, and `Box` as an element or value

- **Status:** proposed
- **Date:** 2026-11-28

## Context

A growable `Array` holds scalars, `Str`, `String` and supported structs/enums
(ADR-0012). A `Map` value is `Int`, `Bool`, `Float`, `Str` or `String`
(ADR-0023 Stages B, B2.1 and the first slice of B2.2). Neither container may
hold the other, itself, or a `Box`. Code that wants a matrix, a table of rows,
an adjacency list, a map of lists or a tree of boxed children writes an index
arena by hand instead, as `std::json` does. ADR-0012 and ADR-0023 both left
these shapes to a later decision, and ADR-0028 Stage B named "a `Box` as a
growable-array element or map value" as the one place a box still does not
lower natively. This ADR takes up all six shapes together, because they share
one predicate, one glue walk, and one recursion argument.

### What the compiler does today

Probed against commit `4bd88ee` (`origin/main`, 2026-11-28) on Linux x86-64,
with the `tuo` debug binary built from that commit. The commands, per engine:

- check: `tuo check probe.tuo`
- interpreter: `tuo spec probe.tuo`, over a spec `then main() == <expected>;`
- Cranelift: `tuo run probe.tuo; echo $?`
- LLVM: `tuo run --release probe.tuo; echo $?`

`T` is `Int` and `K` is `Str`; other instantiations add rows without adding
information. Each shape is probed in the **annotated** spelling, where a
`let`/`var` names the full type, and the **inferred** spelling, where
`std::array::empty()`/`std::map::empty()` has its element or value type solved
later by a `push` or `insert`. ADR-0023 Stage A found a soundness hole in
exactly the second spelling for maps. Two of the twelve programs, verbatim:

```tuo
// Array[Array[T]], annotated
fn main() -> Int {
    var rows: Array[Array[Int]] = std::array::empty();
    var r = std::array::empty();
    std::array::push(r, 7);
    std::array::push(rows, r);
    std::array::len(std::array::get(rows, 0))
}
```

```tuo
// Map[K, Array[T]], inferred
fn main() -> Int {
    var m = std::map::empty();
    var r = std::array::empty();
    std::array::push(r, 7);
    let _ = std::map::insert(m, "k", r);
    std::map::len(m)
}
```

The other ten follow the same pattern: build one inner value, store it with
`std::array::push` or `std::map::insert`, and read it back with
`std::array::get` or `std::map::len`. Each `spec main` expects `main() == 1`,
or `== 7` for the two `Array[Box[T]]` probes, which read the box back.

| Shape, spelling | check | interp | Cranelift | LLVM |
|---|---|---|---|---|
| `Array[Array[T]]`, annotated (`var rows: Array[Array[Int]] = std::array::empty()`, `push` a row, `get` it) | **T0001** `` `Array[Array[I64]]` is not supported in v0 `` (at the `push` and at the `get`) | not reached | not reached | not reached |
| `Array[Array[T]]`, inferred (`var rows = std::array::empty()`, `push` a row) | **T0001** `` `Array[Array[_]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Array[Map[K, V]]`, annotated (`var xs: Array[Map[Str, Int]] = …`, `push` a map) | **T0001** `` `Array[Map[Str, I64]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Array[Map[K, V]]`, inferred | **T0001** `` `Array[Map[Str, _]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Map[K, Array[T]]`, annotated (`var m: Map[Str, Array[Int]] = std::map::empty()`, `insert` a row) | **T0001** `` `Map[Str, Array[I64]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Map[K, Array[T]]`, inferred | **T0001** `` `Map[Str, Array[_]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Map[K, Map[..]]`, annotated (`var m: Map[Str, Map[Str, Int]] = …`, `insert` a map) | **T0001** `` `Map[Str, Map[Str, I64]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Map[K, Map[..]]`, inferred | **T0001** `` `Map[Str, Map[Str, _]]` is not supported in v0 `` | not reached | not reached | not reached |
| `Array[Box[T]]`, annotated (`var xs: Array[Box[Int]] = …`, `push(xs, std::boxed::new(7))`) | **T0001** `` `Array[Box[I64]]` is not supported in v0 ``, plus the **T0022** warning on the annotation | not reached | not reached | not reached |
| `Array[Box[T]]`, inferred | **T0001** `` `Array[Box[_]]` is not supported in v0 `` (no `T0022`) | not reached | not reached | not reached |
| `Map[K, Box[T]]`, annotated (`var m: Map[Str, Box[Int]] = …`, `insert` a box) | **T0001** `` `Map[Str, Box[I64]]` is not supported in v0 ``, plus the **T0022** warning on the annotation | not reached | not reached | not reached |
| `Map[K, Box[T]]`, inferred | **T0001** `` `Map[Str, Box[_]]` is not supported in v0 `` (no `T0022`) | not reached | not reached | not reached |

"Not reached" means `tuo spec`, `tuo run` and `tuo run --release` each print the
same `T0001` and stop with "the program has front-end errors", exit 1. The
inferred and annotated spellings agree on every shape. The array guard
refuses on structure, so an inner type that is still `_` at the `push` does not
let a refusal slip, which is ADR-0023 Stage A's audit result confirmed for
these shapes. The diagnostics as printed:

```
error[T0001]: `Array[Array[I64]]` is not supported in v0
 --> aa_annot.tuo:5:5
  |
5 |     std::array::push(rows, r);
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^ the growable `Array` element type must be a scalar (`Int`/`Float`/`Bool`/`Str`/`String`) or a supported struct/enum, not `Array[I64]`
  = actual: `Array[I64]`
  = help: nested owned containers and wrapped values are outside the v0 element set (ADR-0012); use a supported element type
```

```
error[T0001]: `Map[Str, Box[_]]` is not supported in v0
 --> mb_infer.tuo:3:13
  |
3 |     let _ = std::map::insert(m, "k", std::boxed::new(7));
  |             ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ the v0 map operation surface is an `Int`/`Str` key with an `Int`/`Bool`/`Float`/`Str`/`String` value, not `Map[Str, Box[_]]`
  = actual: `Map[Str, Box[_]]`
  = help: user key types await the trait system's `Hash`/`Eq` (ADR-0011), and struct/enum and nested `Map` values are not yet supported (ADR-0023 Stage B2.2); use an `Int` or `Str` key with an `Int`/`Bool`/`Float`/`Str`/`String` value
```

The refusals come from `is_supported_array_element` (its catch-all arm) via
`reject_unsupported_array_element`, and from `is_supported_map_value` via
`check_map_pair`, all in `crates/tuo-types/src/check.rs`.

### The type alone is inhabited

As ADR-0033 found for `Array[fn(…)]`, the guard runs on the builtins that
store or read an element (`push`, `pop`, `get`, `set`, `filled`, `insert`),
not on the type. A binding that names a nested type and only ever holds the
empty container passes `check`:

| Program | check | interp | Cranelift | LLVM |
|---|---|---|---|---|
| `let rows: Array[Array[Int]] = std::array::empty()`, passed to an `in rows: Array[Array[Int]]` parameter, `len` | ok | ok (0) | 0 | 0 |
| `let m: Map[Str, Array[Int]] = std::map::empty()`, `std::map::len` | ok | ok (0) | 0 | 0 |
| `let xs: Array[Box[Int]] = std::array::empty()`, `std::array::len` | ok, **T0022** warning | ok (0) | codegen refusal | codegen refusal |
| `let m: Map[Str, Box[Int]] = std::map::empty()`, `std::map::len` | ok, **T0022** warning | ok (0) | **0** | **0** |

The two `Box` rows show what is known about the engines behind the guard:

- **The `T0022` advisory** (`crates/tuo-compiler/src/native_core.rs`) is a
  syntactic walk over *written* types. Its `first_wrapper` reports a `Box`
  under an `Array` or `Map` path, so it fires on the annotated spelling and
  never on the inferred one. Its message says `tuo build`/`tuo run` "cannot
  lower it".
- **The storage-classification refusal** is `require_native_array_element` in
  both `crates/tuo-codegen-cranelift/src/lower.rs` and
  `crates/tuo-codegen-llvm/src/lower.rs`. It refuses any growable-array
  element for which `ty_contains_wrapper` holds, at `array_empty`, at
  `filled`, and at every stride computation: "the native backend does not
  lower an array element containing a `Box`/`Shared`/`Weak` heap wrapper;
  `Array[Wrapper(Box, Int(I64))]` awaits the wrapper ADR". That is the
  `Array[Box[Int]]` row.
- **There is no native refusal for a `Box` map value.** The empty
  `Map[Str, Box[Int]]` built and ran on both backends, exit 0, although
  `T0022` says it cannot. The backends' `MapEmpty` arm skips the element check
  and says why: "a map's key/value pair is already pinned to the v0 surface by
  the type checker". So the checker's `is_supported_map_value` is the only
  thing between a map-valued shape and the backends. That matters for the
  next point.
- **The map value slot is not layout-derived.** `map_value_stride` in both
  backends maps `Str` to `STR_VALUE_STRIDE`, `String` to
  `STRING_VALUE_STRIDE`, and **everything else to `WORD_VALUE_STRIDE`**. A
  three-word `Array` or `Map` header as a map value would get a one-word slot.
  That is exactly the silent mis-compile the never-mis-compile invariant
  forbids. Today the checker makes it unreachable.
- **The owned-element glue already walks nested arrays.** `ty_owns_heap` is
  true for `Array`, `Map` and `Box`. `emit_heap_glue`'s `Array` arm deep-copies
  the buffer and then loops over its elements with the same glue (ADR-0012's
  owned-element increment). Its `Box` arm copies the pointee and calls the
  pointee's out-of-line glue (ADR-0028 Stage B). Its `Map` arm hands the
  value's drop glue to `tuo_rt_map_drop` as the `drop_value` callback
  (ADR-0023 B2.2). It **refuses a deep copy of a `Map`** ("deep-copy fixup
  reached a Map value (maps are not array elements in v0)"), because only the
  shim knows which dense slots are live.

### Behind the guard (temporary relaxation, not committed)

To measure rather than read, as ADR-0023 Stage B and ADR-0033 Stage A did,
the guard was **temporarily relaxed** on the same commit:
`is_supported_array_element` gained `Ty::Array(item)` (recursive), `Ty::Map(..)`
and `Ty::Wrapper(Box, item)` (recursive) arms, and `is_supported_map_value`
gained `Array`, `Map` and `Box`. The edit was reverted afterwards and is not
part of this change. The probe programs were throwaway and are not committed.
Each returns a value that a wrong stride, a wrong element or a shallow copy
would change.

| Probe (relaxed checker) | check | interp | Cranelift | LLVM |
|---|---|---|---|---|
| `Array[Array[Int]]`, annotated: two rows of lengths 3 and 5; `get` row 1, `push` onto the copy, re-read the stored row; `set` row 0; `pop` | ok | 124 | 124 | 124 |
| `Array[Array[Int]]`, inferred: `push` a two-element row, `get(get(rows, 0), 1)` | ok | 9 | 9 | 9 |
| `Array[Map[Str, Int]]`, annotated: `get` the map, `insert` into the copy, compare lengths | ok | 32 | backend error: "deep-copy fixup reached a Map value" | same |
| `Array[Map[Str, Int]]`, inferred: `push` only, `len` | ok | 2 | 2 | 2 |
| `Map[Str, Array[Int]]`, annotated and inferred: `insert` rows, `get` one, read its length and an element | ok | 39 / 28 | backend error: "reading a whole aggregate as a scalar" | same |
| `Map[Str, Map[Str, Int]]`, annotated and inferred | ok | 27 / 2 | backend error: "reading a whole aggregate as a scalar" | same |
| `Array[Box[Int]]`, annotated and inferred: `push` two boxes, `boxed::get(array::get(…))` | ok | 39 / 32 | `require_native_array_element` refusal | same |
| `Map[Str, Box[Int]]`, annotated and inferred: `insert` two boxes, `get` one | ok | 32 / 8 | backend error: "a map value is never a box, so its Option is never niche-packed" | same |
| `struct Node { value: Int, kids: Array[Box[Node]] }`, `push` two boxed leaves | **stack overflow in `tuo check`** (abort, exit 134) | not reached | not reached | not reached |
| `struct Node { value: Int, kids: Array[Node] }` | **T0016** (unchanged) | not reached | not reached | not reached |

What this shows:

1. **The interpreter is already container-generic.** Every shape gave the
   expected value under `tuo spec`, including the deep-copy probes: the copy
   grew and the stored row or map did not. The interpreter is the reference
   each stage below is measured against, and it needs no new code.
2. **`Array[Array[T]]` already runs on both backends**, with the deep copy,
   the indexed `set` and the `pop` agreeing three ways. Only the checker arm
   is missing. A leak or double-free check was not run. Stage A's fixtures
   must add one.
3. **`Array[Map]` fails at the one missing piece of glue**, the map deep copy,
   with an honest backend error rather than a wrong answer.
4. **Every map-valued shape fails in the backends' map paths**, with internal
   `backend` errors rather than `unsupported` refusals. None mis-compiled on
   these probes, but they were caught by asserts about which shapes cannot
   occur, not by a deliberate refusal.
5. **`Array[Box[T]]` stops only at `require_native_array_element`.**
6. **Admitting `Box` naively makes the checker diverge.** With the `Box` arm
   recursing into its pointee, `is_supported_array_element` on
   `Array[Box[Node]]` descends `Node → kids → Box → Node → …` and overflows the
   stack. The "recursion terminates" comment in that predicate rests on the
   catch-all arm refusing `Wrapper`, and that comment stops being true the
   moment a `Box` is admitted. See "Interaction with `T0016`". Unrelaxed, the
   same program gets `T0001` and no `T0016`, because a `Box` already breaks the
   cycle for the recursion boundary.

## Decision

Admit the shapes in this order, one stage per PR, each gated on three-way
agreement:

1. **`Array[Array[T]]`** for any supported `T`, at any depth. The glue exists.
2. **A lending read of a nested element**, so that `get` of an inner array
   passed straight to an `in` parameter does not copy it (see "The cost model
   of `get`").
3. **`Array[Box[T]]`**, with a terminating predicate. This gives recursive
   types a container: `struct Node { kids: Array[Box[Node]] }`.
4. **`Array[Map[K, V]]`**, which needs a map deep copy in the runtime.
5. **After ADR-0023 Stage B2.2 completes:** **`Map[K, Array[T]]`**, then
   **`Map[K, Map[..]]`**.
6. **`Map[K, Box[T]]` is not admitted by this ADR.** It is deferred (see
   "Open questions"). Once B2.2's struct/enum values land, `Map[K, T]`
   already stores `T` in a heap-allocated entry, so boxing it adds an
   allocation and a pointer chase and buys nothing. The one thing it would
   add is a recursive type through a map (`struct Dir { children: Map[Str,
   Box[Dir]] }`). Whether that is wanted is the maintainer's call, and it
   should not ride in on the other shapes.

**A type may reach itself through a container only through a `Box`.** The
`T0016` rule does not change. `Array[Box[Self]]` becomes buildable, and
`Array[Self]` stays refused.

**The single predicate.** ADR-0023 Stage B's plan was for `is_supported_map_value`
to become `is_supported_array_element`, with one definition of "an element
tuonelang can hold". This ADR keeps that direction. Each stage widens
`is_supported_array_element`. The map-valued stages switch the map value
check to that predicate, which is B2.2's own remaining step, rather than
adding arms to the old list.

## The cost model of `get`

Under today's rules, **reading an inner container through `std::array::get`
or `std::map::get` is a deep copy**. `get` takes `in xs` and returns an owned
`T`. For a heap-owning `T` that is `HeapOp::ArrayGet`'s deep copy on all three
engines (the interpreter's `Value::clone`, the backends' `DeepFixup` glue). An
inner array is heap-owning, so `std::array::get(rows, i)` allocates and copies
the whole row, and `std::map::get(m, k)` does the same for its value. Indexing
(`rows[i]`) cannot help, because it moves the element, and a non-`Copy`
element cannot be moved out (ADR-0033). A `for` over the outer array deep-copies
each row once per iteration (ADR-0039 D3).

For a matrix held as `Array[Array[Float]]` with `n` columns, reading one element
`get(get(a, i), k)` costs **O(n)**: one allocation and an `n`-word copy of row
`i`, then a free. A naive `n × n` multiply reads `a[i][k]` and `b[k][j]` in its
inner loop, `2n³` reads, so it becomes **O(n⁴) time and `2n³` allocations**,
against O(n³) and none for the hand-flattened `Array[Float]` with index
arithmetic `a[i * n + k]`. Measured on the relaxed build of the probes above,
an `Int` matrix (the same code shape), `tuo build --release`, Intel i9-14900K,
three runs each:

| n | `Array[Array[Int]]` via nested `get` | flattened `Array[Int]` | ratio |
|---|---|---|---|
| 120 | 41–51 ms | 3–4 ms | ≈12× |
| 240 | 517–545 ms | 19–29 ms | ≈23× |

The ratio doubles as `n` doubles: the extra factor of `n` is visible. These are
quick timings, not the benchmark plan below. They are enough to say the nested
shape is **not usable for numeric work** until the copy goes away.

**The borrowing read can follow Stage A, but it is required before this ADR is
accepted**, and **Stage B** carries it. Stage A is a correctness slice: it
admits programs that are refused today and changes no accepted program, and a
table of rows read a few times is fine at O(cols) per read. But the matrix
case is the reason the issue exists, and the benchmark plan's gate cannot pass
without Stage B. The read follows ADR-0037 D2's pattern exactly, with no new
syntax: **a `std::array::get(xs, i)` (or `std::map::get` payload) whose result
is passed straight to an `in` parameter lends the element instead of copying
it.** That includes the `in xs` parameter of another `std::array::get`, so the
spelling users already write, `std::array::get(std::array::get(a, i), k)`,
becomes one bounds check and one load. D2's side condition carries over: the
elision applies only when no other argument of the same call is `mut` or a
non-`Copy` `take` that could replace or free the outer container during the
call. The `match` form of ADR-0037 D1 already lends the payload of a
`std::map::get` result matched on an `in`-rooted place. Whether D1 should
extend to a `match` directly on `std::map::get(m, k)` of a local is an open
question.

## Interaction with `T0016`

**The rule.** `check_recursion_boundary` refuses a struct or enum that reaches
itself without passing a `Box`/`Shared`/`Weak` (`ty_reaches` returns `false` at
`Ty::Wrapper` and descends into `Array`, `Map`, `Option`, `Result`, tuples and
fixed arrays). This ADR keeps it as it is. A type may reach itself **only
through a `Box`**: `Array[Box[Self]]` and `Map[K, Array[Box[Self]]]` pass
`T0016` today (measured above: `T0001` only), and `Array[Self]` and
`Map[K, Self]` stay `T0016`. Letting a container alone break a cycle would
require every array element's glue to be out of line whenever the element type
can recurse. That is possible, since `glue_function` already memoizes
out-of-line glue per type, but it is a second recursion boundary with its own
rule. This ADR does not propose it, and lists it as an open question.

**The termination argument of `is_supported_array_element`.** Its struct/enum
arm says: "The recursion terminates: a type cannot contain itself by value or
through a container (`T0016`), and we only descend through
already-instantiated shapes." That is true today only because the catch-all
arm refuses every `Wrapper`, so the walk never crosses the one edge `T0016`
lets a cycle close through. Stage C (admitting `Box`) breaks the argument, as
measured: a stack overflow in `tuo check`. Stage C must therefore change the
predicate's structure, not just add an arm:

- carry a set of struct/enum symbols (with their type arguments) currently being
  checked, and treat a re-entry as **supported** (a co-inductive answer). That
  is sound because a re-entry can only happen through a `Box`. `T0016` has
  already refused every cycle that does not pass one, and a `Box` adds no
  field to the element's layout beyond a pointer.
- keep `aggregate_fields_supported` and `check_generic_array_elements` on the
  same walk, so the generic instantiation check cannot diverge either.
- add the recursive `Node` program as a checker test that must terminate.

`Array` and `Map` nesting needs none of this. Without a `Box`, nesting depth
is bounded by the written type, so Stages A and D terminate under the existing
argument. The comment is updated in Stage A to say so and in Stage C to state
the new argument.

**Inline versus out-of-line glue.** Inline glue (`emit_heap_glue`) recurses at
*emission* time, once per level of the written type. That is finite for
`Array[Array[…]]` and `Array[Map[…]]`, so Stages A and D keep the inline walk
(the element loop of an element loop). Where the type can recurse, the glue
must be out of line, as ADR-0028 made it for a boxed pointee. The `Box` arm of
`emit_heap_glue` already calls `call_box_glue`, which calls one out-of-line
function per pointee type, memoized by `glue_function`. So the `Node` glue
would loop over `kids` inline, reach each `Box`, and call the out-of-line
`Node` glue: finite at emission, recursive at run time. Stage C must confirm
on both backends that the element loop's `Box` arm reaches `call_box_glue` and
never inlines the pointee. A map value's drop glue is already out of line (the
`drop_value` callback), and the map deep copy Stage D adds should take the same
shape (a `copy_value` callback).

**The `T0016` message.** The rule does not change, and the message does not
change either. Its advice, "holding it behind a `Box` (`Box[{name}]`, made
with `std::boxed::new`)", becomes followable inside a container once Stage C
lands. Whether the help should name `Array[Box[{name}]]` when the cycle runs
through an `Array` is an open question, and only a wording change.

## Staging

Every stage lands as one PR, with interpreter == Cranelift == LLVM fixtures
under `tests/codegen/fixtures/` listed in both
`crates/tuo-cli/tests/codegen_three_way.rs` and
`crates/tuo-cli/tests/codegen_differential.rs`, and ok/err checker cases in
`tests/types/fixtures/{ok,err}/array_elements.tuo` (or `map.tuo`) with their
snapshots. Each stage writes the annotated and the inferred spelling, as
ADR-0023 Stage A requires. Each stage's fixtures must be adversarial in the
way `map_string_values.tuo` is: distinct lengths per element, a `get` copy
mutated and the original re-read, an overwrite and a removal read, and drops
with live elements. Each stage also runs under the allocation-counting harness
ADR-0023 B2.2 used, so a leak or a double free fails the build.

### Stage A — `Array[Array[T]]`

- **Predicate:** `is_supported_array_element` gains
  `Ty::Array(item) => self.is_supported_array_element(item)`. The
  `reject_unsupported_array_element` label and help, and the
  `check_generic_array_elements` label, list "a supported growable `Array`".
- **Glue:** none new. The inline `Array` arm of `emit_heap_glue` already
  deep-copies and drops nested arrays on both backends (measured above).
- **Interpreter:** none new. It is the reference.
- **Cranelift and LLVM:** no new lowering expected. Element stride is
  `layout_of(Array)`, the three-word header.
- **Fixtures:** `array_nested_push_get`, `array_nested_set_pop`,
  an err case for `std::array::filled(n, row)` (ADR-0030's `filled` takes a
  `Copy` value, and a row is not one, so it is expected to stay refused with
  `O0010`; not probed here), a three-level
  `Array[Array[Array[Int]]]`, an `Array[Array[String]]`, and an out-of-bounds
  trap on the inner index.
- **ABI:** **no bump.** No layout changes. The header and its stride are the
  v4 growable-array layout, and the element-set paragraph of
  `specification/abi.md` gains the nested array as documentation.
- **`T0022` and native refusals:** unchanged (no wrapper involved).
- **Documents:** `CLAUDE.md` (the runnable-core and element-set lines),
  `specification/static-semantics.md` (the element set),
  `specification/abi.md` (element-set paragraph), the brief in
  `crates/tuo-cli/src/cheatsheet.rs` with the committed
  `tuonelang-cheat-sheet.txt` regenerated (pinned by `cheatsheet_command.rs`),
  and `tests/types/snapshots/array_elements.snap`.

### Stage B — the lending read

- **Predicate:** none.
- **Ownership and MIR:** `tuo-ownership` and `tuo-mir/src/lower.rs` treat
  `std::array::get(xs, i)` whose result is an argument to an `in` parameter
  exactly as ADR-0037 D2 treats `std::boxed::get(b)`. The element is lent, and
  no `ArrayGet` deep copy is emitted. The side condition about other `mut` or
  non-`Copy` `take` arguments of the same call carries over. MIR gains an
  element-place projection, or reuses the existing indexed place that
  ADR-0030's indexed write and ADR-0039's `for` already use, with the bounds
  check kept.
- **Glue:** none. The lent element is never dropped.
- **Interpreter:** reads in place. It must give the same results as the copy,
  because a copy and the element are observationally identical to an `in`
  callee (ADR-0037's argument: no destructors, no address comparison).
- **Cranelift and LLVM:** lower the lent element as an address into the outer
  buffer.
- **Fixtures:** a matrix multiply over `Array[Array[Int]]` and
  `Array[Array[Float]]`, a helper `fn dot(in row: Array[Float], …)` called with
  `std::array::get(a, i)`, and the side-condition case where the copy must be
  kept (pinned by its result, not by its cost).
- **ABI:** **no bump.** No layout or runtime symbol changes.
- **`T0022` and native refusals:** unchanged.
- **Documents:** `specification/static-semantics.md` and
  `specification/mir.md` (the lending rule), `CLAUDE.md`, the cheat sheet
  (the "how to read a row" guidance), and ADR-0039's Stage C is cited as the
  `for` counterpart, though not amended here.

### Stage C — `Array[Box[T]]`

- **Predicate:** the `Ty::Wrapper(WrapperKind::Box, item)` arm, recursing into
  `item`, and the co-inductive in-progress set described under
  "Interaction with `T0016`". `Shared`/`Weak` stay refused (ADR-0028 Stage C).
- **Glue:** the element loop reaches `emit_heap_glue`'s existing `Box` arm,
  which calls the out-of-line pointee glue. Confirmed, not added.
- **Interpreter:** none new.
- **Cranelift and LLVM:** `require_native_array_element` stops refusing a
  `Box` and keeps refusing `Shared`/`Weak`. `ty_contains_wrapper` gains a
  `Box`-excluding variant for that call.
- **Fixtures:** `array_box_push_get`, `array_box_set_pop`, the recursive
  `Node { kids: Array[Box[Node]] }` tree built, walked (with Stage B's lending
  through `std::boxed::get` and `std::array::get`) and dropped, and an
  `Array[Box[String]]`.
- **ABI:** **no bump.** `Box[T]` has been a pointer-width scalar with
  out-of-line glue since v14. No layout changes.
- **`T0022` and native refusals:** `first_wrapper` stops reporting a `Box`
  under an `Array` path. It keeps reporting under `Map` until a map stage
  admits it, and it keeps reporting `Shared`/`Weak`. Its help text drops
  "as a growable `Array` element". `crates/tuo-compiler/tests/native_core.rs`
  is updated to pin both.
- **Documents:** `CLAUDE.md` (the "a `Box` as a growable-array element or map
  value" refusal becomes "map value" only), `specification/static-semantics.md`
  (element set, and the recursion boundary's note that `Array[Box[Self]]` now
  builds), `specification/abi.md`, the cheat sheet and
  `tuonelang-cheat-sheet.txt`, and `tests/types/snapshots/array_elements.snap`.

### Stage D — `Array[Map[K, V]]`

- **Predicate:** the `Ty::Map(key, value)` arm, true when `check_map_pair`
  would accept the pair, so an element map is exactly a map the language can
  already build.
- **Glue:** a map deep copy. `emit_heap_glue`'s `Map` arm gets a `DeepFixup`
  case that calls a new shim `tuo_rt_map_clone(hdr, key_size, vs,
  copy_value)`. Only the shim knows which dense slots are live, the same reason
  `tuo_rt_map_drop` takes `drop_value`. `copy_value` is the value's
  out-of-line `DeepFixup` glue, or null when the value owns nothing.
- **Interpreter:** none new (measured).
- **Cranelift and LLVM:** declare and call the clone shim from the `get`
  deep-copy path.
- **Fixtures:** `array_of_maps` on both key kinds, with a `get` copy
  mutated and the original re-read, a `String`-valued inner map, and drops
  with live entries after a `remove` hole.
- **ABI:** **bumps**, because a runtime symbol is added and backends rely on
  it, which is the precedent of versions 7, 10 and 12. The new
  `tuo_rt_map_clone` is documented in `specification/abi.md`.
- **`T0022` and native refusals:** unchanged.
- **Documents:** as Stage A, plus the runtime symbol in `specification/abi.md`.

### Stage E — map-valued shapes, after ADR-0023 Stage B2.2

**ADR-0023 Stage B2.2 is still open** for struct and enum values, and its
remaining step is to move the map value check onto the single
`is_supported_array_element` predicate (ADR-0023, "Still open in B2.2"). Every
map-valued shape is sequenced after that work and must not work around it. The
reasons are the measurements above: the value slot stride is a hard-coded
table that defaults to one word, the `Option` out-buffer writer assumes a
fixed set of value shapes, and the checker is the only guard. B2.2's struct
values are the first value that is neither one word nor a known header. They
force the slot stride to become `layout_of(V)`, and that is the fix every
stage below needs.

**E1 — `Map[K, Array[T]]`.**

- **Predicate:** none of its own. Once B2.2 has moved the value check to
  `is_supported_array_element`, Stage A's arm admits it.
- **Glue:** the existing inline `Array` `DeepFixup` on `get`, and
  `drop_value` for the map drop.
- **Interpreter:** none new (measured).
- **Cranelift and LLVM:** `map_value_stride` derived from layout (B2.2's
  change), and the `get`/`insert`/`remove` out-buffer path taught that a
  three-word header is an aggregate payload. That path is the one that failed
  above with "reading a whole aggregate as a scalar".
- **Fixtures:** `map_array_values` on both key kinds, in the
  `map_string_values` pattern.
- **ABI:** **no bump expected.** The 24-byte slot and four-word out buffer have
  existed since v16. It bumps if the layout-derived stride changes the slot of
  any type that already lowers.
- **`T0022` and native refusals:** unchanged.
- **Documents:** as Stage A, plus the map value set in `CLAUDE.md`,
  `specification/static-semantics.md` and `specification/abi.md`.

**E2 — `Map[K, Map[..]]`.**

- **Predicate:** none of its own, after E1 and Stage D.
- **Glue:** Stage D's `tuo_rt_map_clone` on `get`, and a nested
  `drop_value` callback whose glue itself calls `tuo_rt_map_drop`.
- **Interpreter:** none new (measured).
- **Cranelift and LLVM:** as E1.
- **Fixtures:** `map_map_values`, including dropping an outer map whose inner
  maps have holes.
- **ABI:** **no bump** beyond Stage D's.
- **`T0022` and native refusals:** unchanged.
- **Documents:** as E1.

**E3 — `Map[K, Box[T]]`: deferred, not part of this ADR's plan.** If the
maintainer admits it, it is a Stage E stage with these deliverables:

- **Predicate:** the `Box` arm already in the single predicate from Stage C.
- **Glue:** out-of-line pointee glue through `drop_value`.
- **Cranelift and LLVM:** the `Option[Box[T]]` niche (ADR-0028) on the
  `get`/`insert`/`remove` result. That is the measured "a map value is never a
  box" error.
- **ABI:** **no bump.** The slot is one word.
- **`T0022` and native refusals:** `T0022` stops reporting a `Box` under
  `Map`. A native refusal in the `MapEmpty` path would have to be *added*
  first if E3 is rejected, so that the advisory and the backends agree.
- **Documents:** as E1.

## Benchmark plan

1. **Workload `matrix-multiply`**: a naive `n × n` `Float` multiply, with `n`
   chosen so the flattened version runs for about 100 ms on the lab machine. It
   lives in `benchmarks/runtime/programs/tuo/` in two variants:
   `matrix-multiply-nested.tuo` (`Array[Array[Float]]`, read with nested
   `std::array::get`) and `matrix-multiply-flat.tuo` (one `Array[Float]`,
   `a[i * n + k]`). Peers are `benchmarks/runtime/programs/c/matrix-multiply.c`
   (`double[n][n]` and a `double **` of rows) and
   `go/matrix-multiply.go` (`[][]float64`). It is registered in
   `crates/tuo-bench/src/lab/runtime.rs` and `crates/tuo-bench/src/lab/compare.rs`.
   The nested variant is unwritable before Stage A, which is the catalog's
   documented re-entry mechanism. Both variants exit with the same checksum.
2. **Comparison:** the nested variant against the flat one, both
   `tuo build --release`, fastest of 9 runs after a warm-up, at two sizes `n`
   and `2n`, so the growth exponent is visible and not just a constant.
3. **The gate.** The ADR is accepted only when, after Stage B, the nested
   variant is **within 1.5× of the flat one at both sizes, and the ratio does
   not grow from `n` to `2n`**. A growing ratio means a copy is still on the
   inner loop. Before Stage B the same measurement is recorded, expected to
   be about 12× and growing (the quick timings above), and it gates nothing.
   It is the evidence Stage B is measured against.
4. **No regression:** the full lab and the Benchmarks Game speed table, before
   and after each stage. `binary-trees` and `arena-vs-box-*` are watched
   especially in Stage C, because they exercise box glue.

## Open questions

These are left to the maintainer, not settled here:

1. **`Map[K, Box[T]]`.** Admit it (E3), or refuse it for good and add a native
   refusal so `T0022` and the backends agree? This ADR recommends deferring:
   it is useful only for a recursive type through a map.
2. **Containers as a cycle breaker.** Should `Array[Self]` (no `Box`) ever pass
   `T0016`, with out-of-line element glue for recursive element types? This
   ADR keeps the `Box` as the only cycle breaker.
3. **Is Stage B a precondition of Stage A landing, or only of acceptance?**
   This ADR says acceptance. A maintainer who does not want a known O(n⁴)
   spelling advertised, even briefly, may prefer to land A and B together.
4. **The lending rule's reach.** Should the lending read cover
   `std::map::get(m, k)` matched directly on a local (an extension of ADR-0037
   D1), or only `get` passed to an `in` parameter (D2's shape)?
5. **The `T0016` help text.** Should it suggest `Array[Box[Name]]` when the
   cycle runs through an `Array`, once Stage C lands?
6. **`T0022`'s claim about an empty `Map[_, Box[T]]`.** It says the program
   cannot be lowered, and the backends lower it (measured). Correct the
   advisory's wording now, independently of this ADR, or leave it until a map
   stage changes the surface?

## Consequences

- Matrices, tables of rows, adjacency lists and maps of lists become ordinary
  types, and the index arena becomes a choice rather than the only option.
  Recursive trees get a container (`Array[Box[Node]]`) without hand-written
  arenas.
- Most of the native work already exists. `Array[Array[T]]` runs three ways
  with the checker arm alone, and the remaining work is concentrated in two
  places: the map deep copy (Stage D) and the map value slot (Stage E, which
  is ADR-0023 B2.2's work anyway).
- The checker's element predicate becomes co-inductive in Stage C. That is the
  one place this ADR changes an argument the type checker's soundness rests on,
  and a human must review it.
- Until Stage B, the nested spelling is quadratically slower per element than
  the flat one for row-at-a-time numeric code. The cheat sheet must say so
  for as long as that is true.
- One more runtime symbol and one ABI bump (Stage D).

## What this ADR does not propose

- Any change in this PR to the type checker, the ownership checker, the
  interpreter, either backend or the runtime. The `T0001` refusals and the
  `T0022` advisory stay exactly as they are.
- Completing ADR-0023 Stage B2.2 (struct, enum and nested `Map` values). This
  ADR waits for it.
- `Shared`/`Weak` as elements or values (ADR-0028 Stage C), user key types
  (the trait system, ADR-0011), and `Option`/`Result`/tuple/`Fn` elements
  (`Fn` is ADR-0033's).
- A multi-dimensional array type, a slice or view type, or new syntax for
  borrowing. The lending read is an elision under the existing spelling, as in
  ADR-0037.
- Changes to ADR-0012, ADR-0016, ADR-0023, ADR-0028, ADR-0037 or ADR-0039.
  This ADR cites them and amends none.
