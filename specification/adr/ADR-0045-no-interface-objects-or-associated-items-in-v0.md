# ADR-0045: No interface objects or associated items in v0 — resolving Q-0002

- **Status:** proposed
- **Date:** 2026-11-28

## Context

Q-0002 in `specification/open-questions.md` reads:

> ### Q-0002: Spelling of dynamic dispatch and associated items
>
> - **Status:** open
> - **Area:** types
> - **Constitution ref:** §19
> - **Question:** How is a dynamically-dispatched interface object spelled
>   (`Box[dyn I]` vs. an alternative), and does v0 include associated
>   types/constants on interfaces?
> - **Why it matters:** Determines how erased polymorphism and interface-relative
>   types are written; affects the type checker and generics design.
> - **Blocks:** finalizing §18/§19 grammar and the type-system crate design.

Constitution §19 promises the feature in its Design bullet: "Static dispatch
is the default (via generics, §18); dynamic dispatch is available through an
explicit boxed interface object (`Box[dyn Interface]`-style; exact spelling
**Experimental**)." Its Status line marks the dynamic-dispatch spelling and
associated types/constants **Experimental**, and the Constitution's
Experimental list carries "dynamic-dispatch spelling & associated types
(§19)".

[ADR-0032](ADR-0032-traits-and-method-dispatch.md) is the interface ADR. Its
[D6 "No dynamic dispatch"](ADR-0032-traits-and-method-dispatch.md#d6--no-dynamic-dispatch)
proposes no interface objects and leaves Q-0002 open. It serves closed sets
with enums and exhaustive `match`, and open sets with tables of function values,
as `examples/router` already does (`[fn(in Request) -> Int; N]`). It adds that
a `Box[dyn I]` "would also need `Box` values, which ADR-0028 records cannot be
constructed today", and its re-entry condition is "a dogfooding program
neither an enum nor a function-value table can express". Its
["What this ADR does not propose"](ADR-0032-traits-and-method-dispatch.md#what-this-adr-does-not-propose)
list names "Interface objects or any dynamic dispatch; associated types or
constants", along with generic interfaces, blanket impls, default bodies and
members dispatched on their return type.

ADR-0032 is still `proposed`, with only Stage A landed. Stage B (interfaces,
impls, conformance and coherence, with non-generic member calls lowered) and
Stage C (bounds enforced and lowered in generic bodies) are open. So no
interface member runs on any engine today. A qualified member call
`Area::area(p)` is the error `T0025`, and an `interface` or `impl` declaration
draws the `T0026` warning because it lowers to nothing
(`specification/static-semantics.md`). Dynamic dispatch through an interface
and an interface-relative type or constant would both be built on members that
do not yet run.

Two facts from the grammar matter for the spelling. `interface_member` in
`specification/grammar.ebnf` is a function signature or a function item only,
with no `type` or `const` member. And neither `dyn` nor `type` is a keyword:
§4's keyword set is "fixed and closed" and "fully-reserved", contextual
keywords are rejected ("like Rust's `union`/`dyn` history"), and the set "may
grow in a future edition (§30)". `const` and `Box` are keywords.

### Probe findings

Every probe below was run on 2026-11-28 against the debug `tuo` built from
this worktree at `git rev-parse --short HEAD` `30c8305` (`tuo --version`
prints `tuo 0.1.0`). This branch changes only documentation:
`git diff --stat 4bd88ee HEAD -- crates` is empty, so the binary tested is the
one the base commit `4bd88ee` builds. Each
program was saved to a scratch directory outside the repository under the
file name shown and run as `tuo <command> <file>`. Exit statuses are shown as
`# exit N`. Spec timings in `µs` vary from run to run.

**P-a: `Box[dyn I]` is a parse error that skips the whole item, and never
names `dyn`.** In a parameter:

```tuo
interface Shape {
    fn area(in self) -> Int;
}

struct Square { side: Int }

impl Shape for Square {
    fn area(in self) -> Int { self.side * self.side }
}

fn measure(in s: Box[dyn Shape]) -> Int {
    0
}

fn main() -> Int {
    0
}
```

```
$ tuo check dyn_param.tuo
error[P0002]: malformed item: skipped 17 token(s) starting with `fn`
 --> dyn_param.tuo:11:1
   |
11 | fn measure(in s: Box[dyn Shape]) -> Int {
   | ^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

warning[T0026]: an `interface` declaration type-checks but lowers to nothing
 --> dyn_param.tuo:1:1
  |
1 | interface Shape {
  | ^^^^^^^^^^^^^^^^^... no engine executes this `interface`'s members
  = actual: `interface`
  = help: interfaces and impls are inert until ADR-0032 Stage B; write free functions, which every engine runs

warning[T0026]: an `impl` declaration type-checks but lowers to nothing
 --> dyn_param.tuo:7:1
  |
7 | impl Shape for Square {
  | ^^^^^^^^^^^^^^^^^^^^^^^... no engine executes this `impl`'s members
  = actual: `impl`
  = help: interfaces and impls are inert until ADR-0032 Stage B; write free functions, which every engine runs
# exit 1
```

And in a `let`:

```tuo
interface Shape {
    fn area(in self) -> Int;
}

fn main() -> Int {
    let s: Box[dyn Shape] = std::boxed::new(3);
    0
}
```

```
$ tuo check dyn_let.tuo
error[P0002]: malformed statement: skipped 17 token(s) starting with `let`
 --> dyn_let.tuo:6:5
  |
6 |     let s: Box[dyn Shape] = std::boxed::new(3);
  |     ^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

warning[T0026]: an `interface` declaration type-checks but lowers to nothing
 --> dyn_let.tuo:1:1
  |
1 | interface Shape {
  | ^^^^^^^^^^^^^^^^^... no engine executes this `interface`'s members
  = actual: `interface`
  = help: interfaces and impls are inert until ADR-0032 Stage B; write free functions, which every engine runs
# exit 1
```

The compiler refuses the spelling, which is correct. `tuo run` was not tried
because `check` rejects both programs. The diagnostic is misleading, though.
`dyn` lexes as an identifier, so `Box[dyn Shape]` is two identifiers where one
type is expected. The parser then skips the entire function (or statement) and
reports it as a "malformed item" at `fn` (or `let`). The message never points at
`dyn`, never says interface objects are not part of the language, and offers no
substitute. There is no silent acceptance.

**P-b: an associated type inside an `interface` swallows the interface, and
then a valid member signature is reported too.**

```tuo
interface Container {
    type Item;
    fn size(in self) -> Int;
}

fn main() -> Int {
    0
}
```

```
$ tuo check assoc_type.tuo
error[P0002]: malformed item: skipped 6 token(s) starting with `interface`
 --> assoc_type.tuo:1:1
  |
1 | interface Container {
  | ^^^^^^^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

error[P0002]: malformed item: skipped 10 token(s) starting with `fn`
 --> assoc_type.tuo:3:5
  |
3 |     fn size(in self) -> Int;
  |     ^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued
# exit 1
```

Refused, correctly. But the first error spans `interface Container { type Item;`
and points at `interface`, not at `type`. Judging by the spans, the parser
then appears to resume at the `fn` keyword *outside* the interface, so a
correct member signature gets a second error of its own (its 10 skipped tokens include the interface's closing `}`).
Neither message says that interfaces have no associated types.

**P-c: an associated constant cascades into three errors.**

```tuo
interface Sized {
    const N: Int;
    fn size(in self) -> Int;
}

fn main() -> Int {
    0
}
```

```
$ tuo check assoc_const.tuo
error[P0002]: malformed item: skipped 3 token(s) starting with `interface`
 --> assoc_const.tuo:1:1
  |
1 | interface Sized {
  | ^^^^^^^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

error[P0002]: malformed item: skipped 5 token(s) starting with `const`
 --> assoc_const.tuo:2:5
  |
2 |     const N: Int;
  |     ^^^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

error[P0002]: malformed item: skipped 10 token(s) starting with `fn`
 --> assoc_const.tuo:3:5
  |
3 |     fn size(in self) -> Int;
  |     ^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued
# exit 1
```

Refused, correctly. `const` is a keyword, and the spans suggest the parser
resynchronizes at it and reads `const N: Int;` as a top-level `const_item`
that lacks its required `= expression`. The user gets three errors where one is meant, and none names
the actual cause (an associated constant inside an interface).

**P-d: a closed set dispatched through an enum and an exhaustive `match`
works on every engine.**

```tuo
enum Shape {
    Square { side: Int },
    Rect { w: Int, h: Int },
}

fn area(in s: Shape) -> Int {
    match s {
        Shape::Square { side } => side * side,
        Shape::Rect { w, h } => w * h,
    }
}

spec area {
    then area(Shape::Square { side: 3 }) == 9;
    then area(Shape::Rect { w: 2, h: 5 }) == 10;
}

fn main() -> Int {
    area(Shape::Square { side: 4 }) + area(Shape::Rect { w: 2, h: 3 })
}
```

```
$ tuo check enum_dispatch.tuo
# exit 0
$ tuo spec enum_dispatch.tuo
ok area (enum_dispatch.tuo:13:1, 28µs)

1 passed, 0 failed of 1 spec in 28µs
# exit 0
$ tuo run enum_dispatch.tuo
# exit 22
```

`check` accepts it, the spec passes on the interpreter, and the native binary
exits 22 (16 + 6). Adding a variant without a `match` arm is an exhaustiveness
error, which is the property a closed set wants.

**P-e: an open set dispatched through a table of function values works on
every engine.** This is `examples/router`'s shape:

```tuo
fn double(in x: Int) -> Int {
    x * 2
}

fn square(in x: Int) -> Int {
    x * x
}

fn negate(in x: Int) -> Int {
    0 - x
}

fn handlers() -> [fn(in Int) -> Int; 3] {
    [double, square, negate]
}

fn dispatch(in op: Int, in x: Int) -> Int {
    let table = handlers();
    let f = table[op];
    f(x)
}

spec dispatch {
    then dispatch(0, 5) == 10;
    then dispatch(1, 5) == 25;
    then dispatch(2, 5) == -5;
}

fn main() -> Int {
    dispatch(0, 5) + dispatch(1, 5) + dispatch(2, 5)
}
```

```
$ tuo check fn_table.tuo
# exit 0
$ tuo spec fn_table.tuo
ok dispatch (fn_table.tuo:23:1, 44µs)

1 passed, 0 failed of 1 spec in 44µs
# exit 0
$ tuo run fn_table.tuo
# exit 30
```

The native binary exits 30 (10 + 25 − 5) through an indirect call, which is
the ADR-0008 Tier 1 calling convention the `indirect-calls` workload measures.
What this substitute cannot do is carry per-entry state: function values do
not capture (capturing closures are ADR-0008 Tier 2, deferred), so any state
has to be passed beside the table.

**P-f: `std::boxed::new` constructs a `Box` value that runs natively.**

```tuo
struct Point { x: Int, y: Int }

fn main() -> Int {
    let b: Box[Point] = std::boxed::new(Point { x: 20, y: 22 });
    let p = std::boxed::get(b);
    p.x + p.y
}
```

```
$ tuo check box_new.tuo
# exit 0
$ tuo run box_new.tuo
# exit 42
```

A heap `Box[Point]` is built, read back and dropped on the Cranelift path.
This is ADR-0028 Stage B, and it is what the correction below rests on.

**P-g: an interface name used as a type, `Box[Shape]`, passes `check` and
runs nowhere.** This is the spelling DD-2 below would give meaning to:

```tuo
interface Shape {
    fn area(in self) -> Int;
}

fn measure(in s: Box[Shape]) -> Int {
    0
}

spec measure {
    then measure(std::boxed::new(3)) == 0;
}

fn main() -> Int {
    measure(std::boxed::new(3))
}
```

```
$ tuo check iface_as_type.tuo
warning[T0026]: an `interface` declaration type-checks but lowers to nothing
 --> iface_as_type.tuo:1:1
  |
1 | interface Shape {
  | ^^^^^^^^^^^^^^^^^... no engine executes this `interface`'s members
  = actual: `interface`
  = help: interfaces and impls are inert until ADR-0032 Stage B; write free functions, which every engine runs
# exit 0
$ tuo spec iface_as_type.tuo
skip measure — body contains type errors or unresolved types (iface_as_type.tuo:9:1)

0 passed, 0 failed of 0 specs in 0µs; 1 skipped
# exit 0
$ tuo run iface_as_type.tuo
error: lowering: `main` was not lowered: body contains type errors or unresolved types
# exit 1
```

This one is silently accepted. The resolver lets an interface name stand in
type position, and the type checker accepts a `Box[Int]` where a `Box[Shape]`
is expected, with no diagnostic beyond the `T0026` warning on the declaration.
On both engines the program then stops at the same point, with a message that
blames "type errors or unresolved types" that `check` never reported. `tuo run`
fails at MIR lowering with a spanless error and exits 1. `tuo spec` does not run
the spec on the interpreter: it reports it as skipped for that reason, and the
run still exits 0 with "0 failed". So the program checks but runs on no
engine, and a spec meant to pin it passes the spec run by being skipped.

**Summary of the probes.** The spellings Q-0002 names (P-a to P-c) are all
refused at parse time, but each refusal is a generic `P0002` recovery error
that points at the wrong token, names no cause, and in P-b and P-c cascades
onto correct code. The bare interface name as a type (P-g) is silently
accepted by `check`, fails when lowered, and its spec is skipped with a
passing exit status. Both substitutes ADR-0032 D6
names (P-d, P-e) check, pass their specs and run natively.

## Options

### Dynamic dispatch

**DD-1: `Box[dyn I]`, the Constitution's placeholder.**

- *Lexer and keywords.* `dyn` is an identifier today (P-a). §4 rejects
  contextual keywords and freezes the set for the current edition, so `dyn`
  has to become a reserved word in a new edition (§30). That breaks every
  program using `dyn` as a name, and it means a `GRAMMAR-VERSION` bump, a new
  token, and updates to the cheat sheet, `training/breaks.py` and the corpus.
- *Parser.* A new type form `dyn type_path` that is legal only as the argument
  of `Box` (or of every wrapper, if `Shared[dyn I]` is wanted too).
- *Type checker.* A new `Ty` for the erased object. It needs an
  object-safety rule saying which interfaces may be erased: no generic
  members, and `Self` only in the receiver, which matches D3's deferral of
  `fn zero() -> Self`. It also needs a coercion from `Box[T]` to `Box[dyn I]`
  that looks up `impl I for T`, which is exactly the impl table Stage B
  builds. The ownership checker has to treat the erased pointee as owning.
- *Codegen and ABI.* A `Box` is one pointer-width scalar today, and
  `Option[Box[T]]` uses the null niche (ABI 15). `Box[dyn I]` would be a
  two-word `{data, vtable}` fat pointer. That is a new layout in
  `abi::layout_of`, an `ABI_VERSION` bump, and a vtable layout to specify in
  `specification/abi.md`: drop glue (today emitted out of line per pointee
  type), size and alignment, then the members in declaration order. Both
  backends and the interpreter must agree on it three-way. Calls go through
  `Callee::Indirect`, like function values.
- *Dependence.* The vtable's entries are impl members, and impl members do
  not lower before Stage B. Object safety interacts with bounds, which is
  Stage C. Nothing in DD-1 can run before both have landed.

**DD-2: a bare interface name as an object type, `Box[I]`.**

- *Lexer and keywords.* None. That is its whole appeal: no edition break.
- *Parser.* None: `Box[Shape]` already parses as a type argument.
- *Type checker.* The resolver already lets an interface name stand in type
  position, but the checker gives it no meaning and accepts any `Box` for it
  (P-g, FU-4), so DD-2 would turn a silent hole into a semantics. Static and
  dynamic uses of the same name
  then look alike: `T: Shape` is a bound, while `Box[Shape]` is an erased
  object. That weakens §19's "explicit dynamic dispatch makes the (rarer)
  erased case visible", and a generator could no longer tell the cost of a
  signature from its spelling. Object safety and the coercion are the same as
  in DD-1.
- *Codegen and ABI, and dependence.* The same as DD-1.

**DD-3: `dyn I` behind a borrow mode, `in s: dyn I`.**

- *Lexer and keywords.* The same edition break as DD-1.
- *Type checker and ownership.* tuonelang has no reference types, only
  parameter modes, so there is no `&dyn I` to borrow. A `dyn I` parameter
  would be the language's first unsized type, legal only in `in`/`mut`
  position. The ownership checker would gain a type it can never move or
  store.
- *Codegen and ABI.* Borrow-mode arguments are passed as a pointer to the
  caller's place (`specification/abi.md`). A `dyn` argument would add a
  hidden vtable word, a second calling convention for one parameter kind.
- *Dependence.* The same as DD-1. It also cannot store objects in an array,
  which is the case where an open set most needs them.

**DD-4: not in v0.**

- *Cost to the compiler.* None. P-d and P-e are what programs write
  instead, and they run today.
- *Cost to users.* An open set whose members carry different state needs
  that state passed beside the function table (P-e). A closed set must be
  edited in one place whenever a variant is added. The `indirect-calls`
  workload already measures the table's call cost.
- *Reversibility.* Adding a spelling later is additive. Choosing one now,
  before Stages B and C have shown how interfaces actually lower, would fix a
  vtable layout around members that do not run yet.

### Associated items

**AI-1: associated types (`type Item;` in an interface).**

- *Lexer and keywords.* `type` is an identifier today (P-b), so this needs a
  new reserved word in a new edition, like `dyn` in DD-1.
- *Parser.* A new `interface_member` alternative, plus a matching `type Item =
  T;` member in `impl_item`, and a projection syntax (`T::Item`) in type
  position.
- *Type checker.* Projection types and their normalization. Inside a generic
  body `T::Item` stays opaque until monomorphization, so the checker must
  reason about it through the bound alone, and possibly through equality
  constraints in `where` clauses. That is a new class of inference. The
  types crate carries none of this today.
- *Codegen.* Nothing directly: monomorphization (ADR-0027) substitutes the
  concrete type before codegen, but `tuo_mir::monomorphize` must resolve
  projections when it clones an instance.
- *Dependence.* An associated type is only observable through a bound, so it
  needs Stage C. It also overlaps the generic interfaces (`From[E]`) that
  ADR-0032 does not propose.

**AI-2: associated constants (`const N: Int;` in an interface).**

- *Lexer and keywords.* None: `const` is a keyword. But `const_item` requires
  `= expression`, so an initializer-less `const` is a new form only legal
  inside an interface (P-c shows how today's recovery handles it).
- *Parser.* A new `interface_member` alternative and its `impl` counterpart,
  plus `T::N` as a path in expression position.
- *Type checker.* A per-instance constant value. Used as an array length
  (`[Int; T::N]`), it would need const generics, which v0 does not have.
  Used only as a value, it is equivalent to a receiver-taking member
  `fn n(in self) -> Int`, which D3 already allows.
- *Codegen.* Trivial after monomorphization: a constant per instance.
- *Dependence.* Stage C, for the same reason as AI-1.

**AI-3: not in v0.**

- *Cost to the compiler.* None.
- *Cost to users.* An interface-relative constant is written as a member
  function that takes the receiver. An interface-relative type cannot be
  written, and the interface is generic over it instead or not written at all.
  Since no interface member runs today (`T0025`, `T0026`), no program
  currently loses anything that runs.

## Correction to ADR-0032 D6

ADR-0032 D6 says a `Box[dyn I]` "would also need `Box` values, which ADR-0028
records cannot be constructed today". That no longer holds.
[ADR-0028](ADR-0028-heap-wrapper-values.md) Stage B landed `std::boxed::new`,
`std::boxed::get` and `std::boxed::into`, and probe P-f constructs a
`Box[Point]` with `std::boxed::new` and runs it natively to exit 42.
`training/seeds/boxed/list_sum.tuo` builds a recursive list the same way.

The recommendation below therefore does not rely on that argument. It rests
on D6's other reasons, which still hold: enums with `match` and tables of
function values cover the closed and open cases (P-d, P-e), and interface
members do not run before ADR-0032 Stages B and C. What `Box` values change is
the cost of DD-1, not its feasibility: the one-word `Box` that landed is the
layout a fat `Box[dyn I]` would have to diverge from.

ADR-0032 keeps its text as proposed and gains only a pointer to this section.

## Decision

Q-0002 is resolved as **not in v0**, for both of its halves (DD-4 and AI-3):

1. **No interface objects in v0.** No `Box[dyn I]`, no bare-name object type,
   and no `dyn` parameter. `dyn` is not reserved. Closed sets are dispatched
   through an enum and an exhaustive `match`, and open sets through a table of
   function values.
2. **No associated types and no associated constants in v0.**
   `interface_member` stays a function signature or a function item.

Neither part is a rejection of the feature. Each is a deferral with a named
trigger:

- **Reopen dynamic dispatch when both of these hold:** ADR-0032 Stages B and C
  have landed, so interface members lower and bounds are enforced; **and** a
  dogfooding program exists that neither an enum with `match` nor a
  function-value table can express. Typically that is an open set whose
  members carry different state, which a non-capturing table cannot hold. The
  successor ADR picks among DD-1 to DD-3 with the measurement in the benchmark
  plan.
- **Reopen associated items when both of these hold:** ADR-0032 Stages B and
  C have landed; **and** either an interface in the standard library, or a
  dogfooding program, has a signature that cannot be written without an
  interface-relative type or constant. A constant usable as a receiver-taking
  member function does not count. Associated types and associated constants
  may reopen separately.

## Benchmark plan

Nothing is measured now: this decision changes no behaviour, adds no
construct and removes none, so there is no figure for it to move.

A future ADR that designs a dynamic-dispatch spelling owes one measurement
before acceptance. That is a `dyn-dispatch` runtime lab workload: the same hot
loop as the existing `indirect-calls` workload
(`crates/tuo-bench/src/lab/runtime.rs`, programs under
`benchmarks/runtime/programs/`), calling one member through an interface
object rather than through a `fn` value, with a C peer calling through a
struct of function pointers. It is reported against `indirect-calls` on the
same machine, so the cost of the vtable load over a plain indirect call is
recorded rather than assumed. The ADR also owes the allocation and drop cost
of the boxed objects, and compile time and code size for vtable emission
under ADR-0027's `generic-instantiation` entry. As in the lab's existing
rule, no target is asserted in advance.

A future associated-items ADR changes no runtime code after
monomorphization, so it owes compile-time figures only: the `generic-instantiation`
entry with projections in its bounded case.

## Consequences and follow-ups

**Easier.** Q-0002 stops blocking §18/§19 grammar work and the types crate
design. ADR-0032 Stages B and C can proceed without reserving vtable space or
projection types. Users and generators get a single answer: enums for closed
sets, function tables for open ones, both of which run today.

**Harder.** An open set with per-member state stays clumsy until capturing
closures or interface objects arrive. The Constitution's §19 text overstates
the language until it is amended.

**Follow-ups on acceptance.**

- **§19: "available" becomes "deferred".** Constitution §19's Design bullet
  says dynamic dispatch "is available through an explicit boxed interface
  object"; on acceptance it says that dynamic dispatch is deferred from v0
  (ADR-0045). Its Status line
  marks the dynamic-dispatch spelling and associated types/constants as
  deferred rather than Experimental. The Experimental list's "dynamic-dispatch
  spelling & associated types (§19)" entry moves to the "Deferred entirely
  from v0" sentence. This ADR does not edit the Constitution.
- **Q-0002** is marked resolved in `open-questions.md`, pointing here.

**Compiler defects the probes found, recorded here and not fixed:**

- **FU-1 (P-a).** `Box[dyn I]` in a parameter or a `let` is a `P0002` that
  skips the whole function or statement and points at `fn`/`let`. It should
  be a targeted error at `dyn` that says interface objects are not in v0 and
  names the two substitutes, with recovery limited to the type so the rest of
  the item is still checked.
- **FU-2 (P-b).** `type Item;` inside an interface makes the parser drop the
  interface with an error at `interface`, then report a correct member
  signature as a second `P0002`. It should be one error at `type`, saying
  interfaces have no associated types in v0, with the interface's other
  members still parsed.
- **FU-3 (P-c).** `const N: Int;` inside an interface produces three `P0002`
  errors, and the `const` line itself is reported as a malformed item.
  It should be one error at `const`, saying interfaces have no associated
  constants in v0.
- **FU-4 (P-g).** An interface name used as a type (`Box[Shape]`) passes
  `tuo check`, and any `Box` value is accepted for it. The program then fails
  at lowering with a spanless "type errors or unresolved types" message that
  `check` never reported. It should be a `check`-time error at the type,
  saying an interface is not a type and interface objects are not in v0. This
  is the same class of hole ADR-0032 Stage A closed for method calls.
- **FU-5 (P-g).** A spec whose function body cannot lower is reported as
  `skip`, and `tuo spec` still exits 0 with "0 failed". A spec that cannot run
  should fail the run, or its cause should be reported at `check` time, so
  that a passing spec run means the specs ran.
