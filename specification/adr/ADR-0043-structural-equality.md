# ADR-0043: Structural `==` for arrays and aggregates — compared part by part, read in place

- **Status:** proposed
- **Date:** 2026-11-28

## Context

A spec cannot say `then evens_up_to(5) == [0, 2, 4]`. The brief says so
("`==` compares SCALARS (Int, Bool, Str)", and "Specs compare scalars: extract
an Int or Bool before `==` rather than comparing structs or enums directly"),
so a spec compares lengths and elements one at a time. ADR-0040 Stage A has
landed, which means the right-hand literal can already be an `Array[T]`, and
its Consequences named this ADR as the next step. Issue #104 asks for findings
probed against the real binary first: which types `==` accepts, the exact
diagnostic for an aggregate comparison, and how often the benchmark runs
write one.

The probes overturn the issue's premise. There is no diagnostic: `tuo check`
accepts `==` on every aggregate except `Map`, and the failure only appears
when the comparison runs. Every finding below was probed with the binary built
from `4bd88ee` (`cargo build -p tuo-cli`, then `target/debug/tuo`), each probe
saved under the name shown and run from its own directory. Spec timings in
`tuo verify` output (`42µs`) vary from run to run; everything else is quoted
as printed.

### Finding 1: the checker refuses only `Map`; scalars work on all three engines

The checker's `==`/`!=` arm (`crates/tuo-types/src/check.rs`, `binary_op`)
unifies the two operands and refuses exactly one type:

```rust
"==" | "!=" => {
    self.expect_ty(lhs, rhs, rhs_span);
    // `Map == Map` is deferred (ADR-0011) …
    let applied = self.icx.view(lhs);
    if matches!(applied, Ty::Map(..)) {
        self.unsupported_op(op, &applied, span);
    }
    Ty::Bool
}
```

The ordering operators, by contrast, list what they accept (integers, `Float`,
`Char`). For the scalars the result is what the brief promises. `scalars.tuo`:

```tuo
module probe;

fn same_i32(take a: I32, take b: I32) -> Bool {
    a == b
}

fn same_u8(take a: U8, take b: U8) -> Bool {
    a == b
}

fn same_float(take a: Float, take b: Float) -> Bool {
    a == b
}

fn same_bool(take a: Bool, take b: Bool) -> Bool {
    a == b
}

fn same_str(in a: Str, in b: Str) -> Bool {
    a == b
}

fn nan() -> Float {
    0.0 / 0.0
}

spec same_i32 {
    then same_i32(1, 1);
    then 1 != 2;
}

spec same_u8 {
    then same_u8(7, 7);
}

spec same_float {
    then same_float(1.5, 1.5);
    then nan() != nan();
    then 0.0 * -1.0 == 0.0;
}

spec same_bool {
    then same_bool(true, true);
    then true != false;
}

spec same_str {
    then same_str("ab", "ab");
    then "ab" != "ac";
}

fn main() -> Int {
    if same_float(nan(), nan()) { 1 } else { 0 }
}
```

`tuo check scalars.tuo` prints nothing and exits 0. `tuo verify scalars.tuo`:

```
ok same_i32 (scalars.tuo:27:1, 22µs)
ok same_u8 (scalars.tuo:32:1, 4µs)
ok same_float (scalars.tuo:36:1, 11µs)
ok same_bool (scalars.tuo:42:1, 6µs)
ok same_str (scalars.tuo:47:1, 7µs)

5 passed, 0 failed of 5 specs in 52µs
```

`tuo run scalars.tuo` and `tuo run --release scalars.tuo` both exit 0, so all
three engines agree that `NaN == NaN` is false. Scalar `Float` equality is
already IEEE 754: `NaN` is unequal to itself and `-0.0 == 0.0`. `Char` and
`F32` behave the same way. `char_f32.tuo` is the same shape: `same_char(take
a: Char, take b: Char)` and `same_f32(take a: F32, take b: F32)`, each `a ==
b`, with specs `then same_char('a', 'a'); then 'a' != 'b';` and `then
same_f32(1.5 as F32, 1.5 as F32);`, and a `main` that calls both. It checks,
`tuo verify` passes `2 passed, 0 failed of 2 specs`, and `tuo run` and `tuo
run --release` both exit 0.

`String` is the first exception. `string.tuo`:

```tuo
module probe;

fn same(in a: String, in b: String) -> Bool {
    a == b
}

fn make() -> String {
    std::string::from_str("ab")
}

spec same {
    then same(make(), make());
    then make() == make();
}

fn main() -> Int {
    if same(make(), make()) { 1 } else { 0 }
}
```

It checks, and `tuo verify string.tuo` passes (`1 passed, 0 failed of 1
spec`), matching `static-semantics.md`'s "byte-wise content equality". But both
native builds refuse it. `tuo run string.tuo` and `tuo run --release
string.tuo` each print:

```
error: codegen: reading a whole aggregate as a scalar (should go through the aggregate path)
```

So `String == String` is interpreter-only today. Writing it as
`std::string::as_str(a) == std::string::as_str(b)` is how the stdlib's specs
compare strings (ADR-0010 Stage C), and that form does run natively.

A type parameter is not refused either. `fn same[T](in a: T, in b: T) -> Bool
{ a == b }` checks, and a spec calling `same(1, 1)` passes, even though
ADR-0032 D5 keeps `==` on a `T: Eq` value refused.

### Finding 2: every other aggregate passes `tuo check` with no diagnostic

`aggregates.tuo` compares each aggregate twice, once directly in a spec `then`
clause and once inside an ordinary function body that a spec calls:

```tuo
module probe;

struct Point { x: Int, y: Int }

enum Shape {
    Dot,
    Line { length: Int },
}

fn same_array(in a: Array[Int], in b: Array[Int]) -> Bool {
    a == b
}

fn same_fixed(in a: [Int; 3], in b: [Int; 3]) -> Bool {
    a == b
}

fn same_point(in a: Point, in b: Point) -> Bool {
    a == b
}

fn same_shape(in a: Shape, in b: Shape) -> Bool {
    a == b
}

fn same_option(in a: Option[Int], in b: Option[Int]) -> Bool {
    a == b
}

fn same_result(in a: Result[Int, Int], in b: Result[Int, Int]) -> Bool {
    a == b
}

fn evens() -> Array[Int] {
    [0, 2, 4]
}

spec same_array {
    then evens() == [0, 2, 4];
    then evens() != [0, 2];
    then same_array(evens(), evens());
}

spec same_fixed {
    then [1, 2, 3] == [1, 2, 3];
    then same_fixed([1, 2, 3], [1, 2, 3]);
}

spec same_point {
    then Point { x: 1, y: 2 } == Point { x: 1, y: 2 };
    then same_point(Point { x: 1, y: 2 }, Point { x: 1, y: 2 });
}

spec same_shape {
    then Shape::Line { length: 3 } != Shape::Dot;
    then same_shape(Shape::Dot, Shape::Dot);
}

fn half(take n: Int) -> Option[Int] {
    if n % 2 == 0 { Some { value: n / 2 } } else { None }
}

fn checked(take n: Int) -> Result[Int, Int] {
    if n >= 0 { Ok { value: n } } else { Err { error: n } }
}

spec same_option {
    then half(4) == Some { value: 2 };
    then same_option(half(3), None);
}

spec same_result {
    then checked(1) == Ok { value: 1 };
    then same_result(checked(-1), Err { error: -1 });
}

fn main() -> Int {
    if same_point(Point { x: 1, y: 2 }, Point { x: 1, y: 2 }) { 1 } else { 0 }
}
```

`tuo check aggregates.tuo` prints nothing and exits 0. `Array[T]`, `[T; N]`,
a struct, an enum, `Option[T]` and `Result[T, E]` are all accepted, in spec
`then` clauses and function bodies alike. `evens() != [0, 2]` is accepted
too: under an `Array[Int]` context the shorter literal is an `Array[Int]`
(ADR-0040), and a growable array's length is a value rather than part of its
type.

A function value is accepted as well. `fnvalue.tuo`:

```tuo
module probe;

fn one() -> Int {
    1
}

fn two() -> Int {
    2
}

fn same_fn(in a: fn() -> Int, in b: fn() -> Int) -> Bool {
    a == b
}

spec same_fn {
    then same_fn(one, one);
    then one != two;
}

fn main() -> Int {
    if same_fn(one, two) { 1 } else { 0 }
}
```

`tuo check fnvalue.tuo` prints nothing and exits 0.

`Map` is the only aggregate with a diagnostic, and a struct that holds a map
gets around it. `map.tuo`:

```tuo
module probe;

struct Tally {
    counts: Map[Int, Int],
}

fn same_map(in a: Map[Int, Int], in b: Map[Int, Int]) -> Bool {
    a == b
}

fn same_tally(in a: Tally, in b: Tally) -> Bool {
    a == b
}

fn tally() -> Map[Int, Int] {
    std::map::empty()
}

spec same_map {
    then tally() == std::map::empty();
}

fn main() -> Int {
    0
}
```

`tuo check map.tuo` exits 1:

```
error[T0006]: operator `==` is not supported for type `Map[I64, I64]`
 --> map.tuo:8:5
  |
8 |     a == b
  |     ^^^^^^
  = actual: `Map[I64, I64]`

error[T0006]: operator `==` is not supported for type `Map[I64, I64]`
 --> map.tuo:20:10
   |
20 |     then tally() == std::map::empty();
   |          ^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  = actual: `Map[I64, I64]`
```

The diagnostic has no help line. Line 12, `Tally == Tally`, draws nothing.

Mixed array kinds and fixed arrays of different lengths are type errors,
because the operands are unified before anything else. `kinds.tuo`:

```tuo
module probe;

fn mixed(in a: [Int; 3], in b: Array[Int]) -> Bool {
    a == b
}

fn lengths(in a: [Int; 3], in b: [Int; 2]) -> Bool {
    a == b
}

fn main() -> Int {
    0
}
```

`tuo check kinds.tuo` exits 1:

```
error[T0001]: mismatched types
 --> kinds.tuo:4:10
  |
4 |     a == b
  |          ^ expected `[I64; 3]`, found `Array[I64]`
  = expected: `[I64; 3]`
  = actual: `Array[I64]`

error[T0001]: mismatched types
 --> kinds.tuo:8:10
  |
8 |     a == b
  |          ^ expected `[I64; 3]`, found `[I64; 2]`
  = expected: `[I64; 3]`
  = actual: `[I64; 2]`
```

Ordering is refused by name. `ordering.tuo` holds `fn less(in a: [Int; 3], in
b: [Int; 3]) -> Bool { a < b }` and a `main` returning 0. `tuo check
ordering.tuo` exits 1:

```
error[T0006]: operator `<` is not supported for type `[I64; 3]`
 --> ordering.tuo:4:5
  |
4 |     a < b
  |     ^^^^^
  = actual: `[I64; 3]`
```

### Finding 3: what `tuo check` accepts, no engine runs

The comparison lowers to an ordinary scalar MIR `eq`. `tuo debug mir
aggregates.tuo same_point` shows `_2 = eq(copy _0, copy _1)` over two `Point`
operands, and the MIR verifier accepts it: it checks only that the two
operands have the same type. Every engine then fails in a different way.

The interpreter traps with an internal error. `tuo verify aggregates.tuo`
exits 1:

```
FAILED same_array (aggregates.tuo:38:1, 40µs)
  then trapped: evens() == [0, 2, 4] (aggregates.tuo:39:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:39:10)
      at spec same_array (aggregates.tuo:39:10)
  then trapped: evens() != [0, 2] (aggregates.tuo:40:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:40:10)
      at spec same_array (aggregates.tuo:40:10)
  then trapped: same_array(evens(), evens()) (aggregates.tuo:41:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:10:1)
      at same_array (aggregates.tuo:10:1)
      at spec same_array (aggregates.tuo:41:10)
FAILED same_fixed (aggregates.tuo:44:1, 5µs)
  then trapped: [1, 2, 3] == [1, 2, 3] (aggregates.tuo:45:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:45:10)
      at spec same_fixed (aggregates.tuo:45:10)
  then trapped: same_fixed([1, 2, 3], [1, 2, 3]) (aggregates.tuo:46:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:14:1)
      at same_fixed (aggregates.tuo:14:1)
      at spec same_fixed (aggregates.tuo:46:10)
FAILED same_point (aggregates.tuo:49:1, 6µs)
  then trapped: Point { x: 1, y: 2 } == Point { x: 1, y: 2 } (aggregates.tuo:50:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:50:10)
      at spec same_point (aggregates.tuo:50:10)
  then trapped: same_point(Point { x: 1, y: 2 }, Point { x: 1, y: 2 }) (aggregates.tuo:51:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:18:1)
      at same_point (aggregates.tuo:18:1)
      at spec same_point (aggregates.tuo:51:10)
FAILED same_shape (aggregates.tuo:54:1, 4µs)
  then trapped: Shape::Line { length: 3 } != Shape::Dot (aggregates.tuo:55:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:55:10)
      at spec same_shape (aggregates.tuo:55:10)
  then trapped: same_shape(Shape::Dot, Shape::Dot) (aggregates.tuo:56:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:22:1)
      at same_shape (aggregates.tuo:22:1)
      at spec same_shape (aggregates.tuo:56:10)
FAILED same_option (aggregates.tuo:67:1, 8µs)
  then trapped: half(4) == Some { value: 2 } (aggregates.tuo:68:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:68:10)
      at spec same_option (aggregates.tuo:68:10)
  then trapped: same_option(half(3), None) (aggregates.tuo:69:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:26:1)
      at same_option (aggregates.tuo:26:1)
      at spec same_option (aggregates.tuo:69:10)
FAILED same_result (aggregates.tuo:72:1, 7µs)
  then trapped: checked(1) == Ok { value: 1 } (aggregates.tuo:73:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:73:10)
      at spec same_result (aggregates.tuo:73:10)
  then trapped: same_result(checked(-1), Err { error: -1 }) (aggregates.tuo:74:10)
    trap internal: the verifier should have rejected this MIR (aggregates.tuo:30:1)
      at same_result (aggregates.tuo:30:1)
      at spec same_result (aggregates.tuo:74:10)

0 passed, 6 failed of 6 specs in 72µs
```

The trap comes from `eval_binary` in `crates/tuo-mir-interp/src/interp.rs`,
whose last arm (`binary operands of mismatched class`) catches any operand
that is not an integer, float, `Bool`, `Char` or `Str`. Both native builds
refuse the program at codegen. `tuo run aggregates.tuo` and `tuo run --release
aggregates.tuo` each print the same line as for `String` and exit 1:

```
error: codegen: reading a whole aggregate as a scalar (should go through the aggregate path)
```

Function values are worse, because the three engines disagree.
`tuo verify fnvalue.tuo` exits 1 with the same internal trap:

```
FAILED same_fn (fnvalue.tuo:15:1, 23µs)
  then trapped: same_fn(one, one) (fnvalue.tuo:16:10)
    trap internal: the verifier should have rejected this MIR (fnvalue.tuo:11:1)
      at same_fn (fnvalue.tuo:11:1)
      at spec same_fn (fnvalue.tuo:16:10)
  then trapped: one != two (fnvalue.tuo:17:10)
    trap internal: the verifier should have rejected this MIR (fnvalue.tuo:17:10)
      at spec same_fn (fnvalue.tuo:17:10)

0 passed, 1 failed of 1 spec in 23µs
```

`tuo run fnvalue.tuo` (Cranelift) compiles it, compares the two code
pointers and exits 0. `tuo run --release fnvalue.tuo` (LLVM) panics inside the
compiler and exits 101:

```
thread 'main' (1980033) panicked at crates/tuo-codegen-llvm/src/lower.rs:1662:25:
Found PointerValue(PointerValue { ptr_value: Value { name: "brw_load", address: 0x5bde6904f400, is_const: false, is_null: false, is_undef: false, llvm_value: "  %brw_load = load ptr, ptr %brw_addr, align 8", llvm_type: "ptr" } }) but expected the IntValue variant
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
```

(The thread id and address change from run to run.) This is the gap
`CLAUDE.md` rules out: `check` accepts programs that no engine executes, and
one of them crashes the release compiler. The interpreter's message blames
the verifier, and it is right that this is where the program should have been
caught. The two native messages give the user nothing to act on.

### Finding 4: a spec `then` clause and a function body behave the same

In every probe above, the direct comparison in a `then` clause and the
comparison inside a function that the spec calls give the same result:
accepted by `tuo check`, refused only for `Map` (`T0006`, once in the body at
`map.tuo:8:5` and once in the spec at `map.tuo:20:10`), and the same internal
trap under `tuo verify`. The only difference is the trap's location, which is
the `then` clause for a direct comparison and the function's span otherwise.
`==` has no spec-specific rule today in either the checker or the
interpreter.

### Finding 5: the benchmark runs write it 25 times, and 5 of those first turns check

Method: for each of the seven runs in `benchmarks/llm/codegen/results/core/`,
take the first turn's recorded `output` for each of its 55 task runs. Strip
`//` comments, split the source into `then … ;` statements, and count a task
run **once** if any of its `then` statements compares with `==`/`!=` to an
array literal (`== [`, or a `then` that starts with `[`), and separately if
any compares to an aggregate literal (`Some`, `None`, `Ok`, `Err`, a
capitalized `Name {`, or a `Type::Variant` path with or without `{`). Comparisons outside `then`
statements are counted with the same patterns. The script, run as `python3
count.py benchmarks/llm/codegen/results/core` from the repository root:

```python
# Count first-turn outputs that compare an array or aggregate literal with ==/!=.
import glob, json, os, re, sys

THEN = re.compile(r'\bthen\b([^;]*);')
ARRAY = re.compile(r'(==|!=)\s*\[|\bthen\s*\[')
AGGREGATE = re.compile(r'(==|!=)\s*(Some\b|None\b|Ok\b|Err\b|[A-Z]\w*::[A-Z]\w*|[A-Z]\w*\s*\{)')

def strip_comments(src):
    return '\n'.join(line.split('//')[0] for line in src.splitlines())

for path in sorted(glob.glob(os.path.join(sys.argv[1], '*.json'))):
    runs = json.load(open(path))['runs']
    array, aggregate, body = [], [], []
    for run in runs:
        name = run['task_id'] + ('' if run['variant'] == 'default' else '/' + run['variant'])
        src = strip_comments(run['turns'][0]['output'])
        thens = THEN.findall(src)
        if any(ARRAY.search(t) for t in thens):
            array.append(name)
        if any(AGGREGATE.search(t) for t in thens):
            aggregate.append(name)
        rest = THEN.sub('', src)
        if ARRAY.search(rest) or AGGREGATE.search(rest):
            body.append(name)
    print(f'{os.path.basename(path)}: {len(runs)} runs; array {len(array)} {array}; '
          f'aggregate {len(aggregate)} {aggregate}; outside a then {len(body)} {body}')
```

| Run | Array literal in a `then` | Aggregate literal in a `then` | Outside a `then` | Of these, first turn checks today |
|---|---|---|---|---|
| qwen3:4b before, primed | 2 (`evens-up-to`, `range-sum/while-index`) | 0 | 0 | 1 (`range-sum/while-index`) |
| qwen3:4b after, primed | 1 (`grade-report`) | 2 (`first-even`, `parse-digit`) | 0 | 1 (`grade-report`) |
| gemma4 before, primed | 7 (`digits-reversed`, `evens-up-to`, `grade-report`, `prefix-sums`, `range-sum` ×3) | 5 (`first-even`, `parse-digit`, `repair-option-payload`, `safe-div`, `traffic-light`) | 0 | 2 (`safe-div`, `traffic-light`) |
| gemma4 after, primed | 4 (`digits-reversed`, `grade-report`, `prefix-sums`, `range-sum`) | 4 (the first four of gemma4 before) | 0 | 1 (`safe-div`) |
| qwen3:4b before, unprimed | 0 | 0 | 0 | 0 |
| gemma4 before, unprimed | 0 | 0 | 0 | 0 |
| gemma4 after, unprimed | 0 | 0 | 0 | 0 |

No task run hits both columns, so the per-run totals are 2, 3, 12, 8, 0, 0
and 0: 25 first turns in all, every one of them primed. The array column
matches ADR-0040 Finding 2's last column ("Spec compares to an array
literal": 2, 1, 7, 4, 0, 0, 0) run for run. The statement-level split matters
for that match: gemma4's `grade-report` spreads its `then` over several lines
(`]) == [1, 3, 5];`), and a line-by-line search undercounts both gemma4 runs
by one. Two cases the text search cannot see are left out deliberately. In
gemma4 after, `range-sum/while-index` writes `then range(1, 3) ==
std::array::filled(2, 0);`, an array-valued call rather than a literal. And a
comparison between two named locals (`then xs == ys`) is invisible without
types. `parse-digit` is counted as an aggregate comparison although it writes
`Ok(0)`, which is a parse error: the intent is clear, and the spelling is a
separate mistake.

The last column comes from running each counted first turn through `tuo check`
and `tuo verify` at `4bd88ee`. Twenty of the 25 fail `check` for other reasons
first (`P0001`/`P0002` parse errors, `R0002`/`R0003`, `T0001`, `T0004`, the `T0024`
method call). The five that check are exactly the ones that reach the gap in
Finding 3. Each fails its spec with `trap internal: the verifier should have
rejected this MIR`: gemma4's `safe-div` (both runs, four traps each),
gemma4 before's `traffic-light` (`then next(Light::Red) == Light::Green;`,
three traps),
qwen3:4b's `grade-report` (one trap; its `class_average` spec also fails on
its own arithmetic, expecting 95 for an average of 75), and qwen3:4b's
`range-sum/while-index` (two traps). So the direct comparison costs one or
two first turns per primed run today. The other twenty would only reach it
once their own errors were fixed.

A compiler-backed pass over the same runs confirms these five and finds no
others. It takes **turns 0 and 1** of every task run (the turns Repair@1
reads), appends the task's own specs as `tuo bench report` does
(`assemble` in `crates/tuo-codegen-bench/src/evaluate.rs`), runs `tuo check`,
and on a pass runs `tuo verify` and looks for the internal trap. With the
task's specs appended, the trap is the only failure in every flagged turn
except qwen3:4b's `grade-report`. The flagged turns are:

| Run | Turn 0 | Turn 1 |
|---|---|---|
| qwen3:4b before, primed | `range-sum/while-index` | `evens-up-to` |
| qwen3:4b after, primed | `grade-report` (also fails `class_average`) | `first-even` |
| gemma4 before, primed | `safe-div`, `traffic-light` | `safe-div`, `traffic-light` |
| gemma4 after, primed | `safe-div` | `safe-div` |
| the three unprimed runs | none | none |

The task specs come from `tasks/core-tasks.json` (`tasks[].task.specs`).
Reading the flagged turns' own aggregate specs by hand, each one states the
values its function returns. So the trap is all that stands between each of
them and a pass, which is what the Benchmark plan's predictions rely on.

### Finding 6: in the committed tree, only recorded training attempts reach the gap

A text search is the wrong tool here. It counts files that do not check,
and it misses comparisons whose operand is not a literal. So this search uses
the compiler instead. For every one of the 1,265 committed `.tuo` files
(`git ls-files '*.tuo'`) that `tuo check` accepts (621 of them), the script
below reads `tuo debug mir` and reports every `eq`/`ne` whose operands are
not scalars. It types each operand from the function's parameter and `let`
declarations, follows index projections to the element type, and treats a
comparison with a bare `const` operand as scalar. MIR always puts an
aggregate literal (`Shape::Dot`, `Point { … }`, `[1, 2]`) in a typed
temporary first, so those literals are still caught. That covers every function a native
build compiles. Specs are not in that dump, so the script also runs `tuo
verify` and reports the file if the output contains Finding 3's internal
trap. Run from the repository root as `python3 tree_eq.py target/debug/tuo`.
Given file arguments after the binary, it checks only those. On
`aggregates.tuo` it reports all six functions and the trap.

```python
# For every committed .tuo that `tuo check` accepts, find MIR `eq`/`ne` whose operands are not scalars.
import re, subprocess, sys

tuo = sys.argv[1]
files = sys.argv[2:] or subprocess.run(['git', 'ls-files', '*.tuo'], capture_output=True, text=True).stdout.split()
SCALAR = re.compile(r'^(I8|I16|I32|I64|I128|U8|U16|U32|U64|U128|Usize|Isize|F32|F64|Bool|Char|Str)$')
FN = re.compile(r'^fn (\S+)\((.*)\) -> ')
LOCAL = re.compile(r'^\s*let (_\d+): (.+?);(\s*//.*)?$')
OP = re.compile(r'\b(eq|ne)\((.*)\)\s*$')
def place_ty(text, types):
    m = re.match(r'(?:copy|move) (_\d+)(.*)$', text.strip())
    if not m:
        return None  # a constant: always a scalar here
    ty, rest = types.get(m.group(1), '?'), m.group(2)
    while rest:
        idx = re.match(r'\[[^\]]*\]', rest)
        if idx and (am := re.match(r'^(?:Array\[(.*)\]|\[(.*); \d+\])$', ty)):
            ty, rest = am.group(1) or am.group(2), rest[idx.end():]
        else:
            return '? (' + text.strip() + ')'
    return ty

def operand_ty(args, types):
    # split "a, b" at the top-level comma
    depth = 0
    for i, c in enumerate(args):
        depth += c in '[(' ; depth -= c in '])'
        if c == ',' and depth == 0:
            a, b = args[:i], args[i + 1:]
            break
    else:
        return '? (' + args + ')'
    ta, tb = place_ty(a, types), place_ty(b, types)
    if ta is None or tb is None:
        return None  # compared with a constant, which is always a scalar
    for t in (ta, tb):
        if t is not None and not t.startswith('?'):
            return t
    return ta if ta is not None else tb

checked = 0
for path in files:
    if subprocess.run([tuo, 'check', path], capture_output=True).returncode != 0:
        continue
    checked += 1
    mir = subprocess.run([tuo, 'debug', 'mir', path], capture_output=True, text=True).stdout
    types, fn, hits = {}, None, []
    for line in mir.splitlines():
        m = FN.match(line)
        if m:
            fn, types = m.group(1), {}
            for p in re.finditer(r'(_\d+): (?:in |mut |take )?(.+?)(?=, _\d+:|$)', m.group(2)):
                types[p.group(1)] = p.group(2)
            continue
        m = LOCAL.match(line)
        if m:
            types[m.group(1)] = m.group(2)
            continue
        op = OP.search(line)
        if op:
            ty = operand_ty(op.group(2), types)
            if ty is not None and not SCALAR.match(ty):
                hits.append(f'{fn}: {op.group(1)} on {ty}')
    run = subprocess.run([tuo, 'verify', path], capture_output=True, text=True)
    trapped = run.stdout + run.stderr
    if 'the verifier should have rejected this MIR' in trapped:
        hits.append('verify: trap internal: the verifier should have rejected this MIR')
    if hits:
        print(path)
        for h in sorted(set(hits)):
            print('   ', h)
print(f'{checked} of {len(files)} files pass tuo check', file=sys.stderr)
```

The result:

- **No function body anywhere in the tree** compares a non-scalar. That
  covers the stdlib, examples, benchmark programs and references, `tests/`,
  `corpus/`, `training/seeds/` and `training/live/`. The search found no
  function-value, `String`, `Map`, `Box` or type-parameter comparison either,
  so nothing native in the tree depends on today's behaviour.
- **Eleven files trap in their specs, all of them recorded model attempts
  under `training/live/`:**
  - eight from `gemma4-latest-primed`: `array-set/prefix_sums`,
    `durations/backoff_total`, `generics/swap_pair`, `int-builtins/buffer_size`,
    `option-result/checked_sub`, `option-result/first_even`,
    `option-result/safe_div`, `structs/area`;
  - three from `qwen3-coder-30b-primed`: `durations/backoff_total`,
    `option-result/checked_sub`, `option-result/parse_flag`.

  They compare `Array[Int]`, `Option`/`Result` values, a `Duration` struct, a
  generic `Pair[A, B]` struct and a `Rect` struct. In every one of them,
  each failing `then` is the internal trap. None has a `then failed` or any
  other trap.
- For comparison, the text search `git grep -lE
  '(==|!=)\s*(\[|(Some|None|Ok|Err)\b)' -- '*.tuo'` lists 35 files. One is a
  doc comment in `crates/tuo-stdlib/src/std/collections.tuo` and the other 34
  are under `training/live/`. Only 7 of those 34 check, and all 7 are among
  the eleven above. The remaining 27 fail `tuo check` for other reasons. The
  text search misses the other four of the eleven, because they compare a
  struct literal (`Pair {`, `Rect {`) or a call (`std::time::from_millis(…)`).
  That miss is why this finding uses the compiler rather than the text.

Those eleven attempts matter beyond the count. `live_attempts.py` keeps an
attempt because the compiler has feedback on it, and `generate.py` turns it
into a repair transcript quoting that feedback. For these eleven, the
feedback is "trap internal: the verifier should have rejected this MIR",
which is a compiler bug presented as a diagnostic.
`training/dataset/stats.json` records `"live_attempts": 324` and
`"live_attempts_stale": 0`.

## Options

- **(a) Status quo, made honest.** Keep specs comparing element by element,
  and make the checker refuse every non-scalar `==` with `T0006` and a help
  line that shows the field-by-field or loop form. This closes Finding 3 at
  the lowest cost. But it turns today's silent acceptance into a refusal of
  exactly the spelling models reach for (Finding 5), and every spec of an
  array-returning function keeps paying the length-plus-index boilerplate.
- **(b) Compiler-built structural `==` on comparable aggregates.** `==`/`!=`
  is defined recursively on `Array[T]`, `[T; N]`, structs, enums, `Option`
  and `Result` whenever every part is comparable, and is refused, by name,
  for anything that contains a part that is not. It is one rule the checker
  can state and the interpreter can implement directly. Natively it is a
  compiler-emitted comparison that needs no new runtime function. The cost is
  a third family of compiler-generated code next to drop and deep-copy glue,
  and a definition of equality the language must then keep once user `Eq`
  arrives.
- **(c) Wait for ADR-0032's `Eq`.** Equality becomes `Eq::eq(a, b)` with
  compiler-provided impls. ADR-0032 itself says `==` never dispatches through
  an interface, so this does not give specs `==` at all. It gives them
  `Eq::eq(f(x), [1, 2, 3])`, which no model writes, and it waits on
  interfaces, which have not landed (ADR-0032 is `proposed`, Stage A only).
  Finding 3's gap stays open in the meantime.
- **(d) Structural `==` in specs only.** Specs run only in the interpreter, so
  this would skip native lowering entirely. But `==` would then mean two
  things depending on where it is written, and code copied from a spec into a
  function would stop compiling. That would be a second spelling of one
  operation, which the language's one-spelling rule forbids.

## Decision (proposed)

**Option (b), everywhere, preceded by Option (a)'s honesty fix for what stays
refused.**

### D1: what is comparable

A type is **comparable** when it is:

- an integer type, `Float`/`F32`, `Bool`, `Char`, `Str` or `String`, the
  scalars `==` already defines (Finding 1);
- `[T; N]` or `Array[T]` with `T` comparable;
- a struct whose fields are all comparable, after substituting its type
  arguments;
- an enum, `Option[T]` or `Result[T, E]` whose variant payload fields are all
  comparable.

The definition is recursive and terminates, because `T0016` already rejects
any struct or enum that reaches itself without a `Box`/`Shared`/`Weak`
indirection, and those wrappers are not comparable (Open question 2).

`==`/`!=` on a comparable type is **structural**:

- two arrays are equal when they have the same length and are equal element
  by element;
- two structs are equal when each field is equal;
- two enum values (including `Option` and `Result`) are equal when they are
  **the same variant** and that variant's payload fields are equal; a unit
  variant equals itself;
- `a != b` is exactly `!(a == b)`, at every level.

### D2: everywhere, not only in specs

The rule applies in function bodies and in spec `then` clauses alike, as
today's acceptance already does (Finding 4). One operator with one meaning is
the language's rule, and a spec is an ordinary expression run by the
reference interpreter. A spec-only `==` (Option (d)) would make code copied
out of a spec stop compiling, and it would still leave Finding 3's native
failures for every body that is already accepted.

### D3: `Float` parts use IEEE equality

A `Float` element or field compares with the scalar `==` of Finding 1, so
equality is IEEE 754 at every depth. `[nan] == [nan]` is `false`, an
aggregate holding `NaN` is not equal to itself, and `[-0.0] == [0.0]` is
`true`. No total-order or bitwise equality is introduced. A spec that needs
to find a `NaN` tests the element with `x != x`, which is `true` only for
`NaN`. The consequence
is deliberate: structural `==` is not reflexive on `Float` data, exactly as
scalar `==` is not.

### D4: what stays refused, and with which diagnostic

- `Map[K, V]` stays refused as today (ADR-0011: no canonical order is
  defined). Code **`T0006`**, reused, with its existing message.
- **Function values** become refused. Today they are accepted, and the
  engines disagree (Finding 3: interpreter trap, Cranelift pointer
  comparison, LLVM panic). Code-pointer identity is not a meaning the
  language wants to promise, since monomorphization (ADR-0027) and
  `retain_reachable` already decide which symbols exist. Code **`T0006`**,
  reused.
- **Any aggregate that contains a `Map`, a function value or a heap wrapper
  at any depth** is refused with **`T0006`**, reused, naming the outer type
  in the message as today. It gets one new **note** line that names the path
  to the offending part, so a model can see why: `= note: field `counts` has
  type `Map[I64, I64]`, which `==` does not compare`. No new code is
  proposed. `T0006` already means "operation not supported for a type", and a
  second code would split one condition in two.
- **A bare type parameter** becomes refused. `==` on an unbounded `T` is
  accepted today (Finding 1), but D1 cannot say whether `T` is comparable.
  Its meaning would depend on the instantiation, and an instantiation at
  `Map` or at a function type would get past the checker. Stage A refuses it
  with **`T0006`**, reused, plus one new help line: `= help: comparing
  generic values waits on ADR-0032's `T: Eq` bound`. Nothing is added for
  `T: Eq` (D8). No committed stdlib or example generic function uses `==` on
  its parameter (`crates/tuo-stdlib/src/std/*.tuo`, `examples/`), and
  Finding 6 found no such comparison in any `.tuo` that checks, so nothing in
  the tree breaks.

### D5: different types are a type error; different lengths are `false`

- `[T; N] == Array[T]` stays **`T0001`**, as today (Finding 2). Type equality
  is exact, as `String` versus `Str` is, and ADR-0040 already ruled out
  implicit conversion between the two array kinds.
- `[T; N] == [T; M]` with `N ≠ M` stays **`T0001`**. The length is part of
  the type.
- Two `Array[T]` of different lengths compare **`false`**, because a
  growable array's length is a value. That includes a literal typed
  `Array[T]` from context (`evens() != [0, 2]` is `true`).

### D6: operands are read, not moved

Neither operand is consumed and nothing is deep-copied, matching `String ==`
("consumes neither operand"). An operand that is a place (a local, an `in`
parameter, a field path, a lent binding) is read in place, the way ADR-0039
reads a `for` iterable. An operand that is a temporary (`f(x) == [1, 2]`) is
dropped after the comparison, as any temporary is. `xs == ys` therefore leaves
both `xs` and `ys` usable afterwards, and the ownership checker treats the
comparison as two shared reads for its duration.

### D7: evaluation order, and whether it is observable

Both operand expressions are evaluated first, left then right, as for every
binary operator today. The comparison then proceeds as follows:

- arrays: lengths first, then elements from index 0 upward;
- structs: fields in declaration order;
- enums: the discriminant first, then the payload fields in declaration
  order;

and it stops at the first difference.

The order is **not observable** in a program's result. Every step is a
scalar comparison or a bounds-safe read (the index never exceeds the shorter
length, which is checked first), so the comparison cannot trap, allocate,
perform an effect or diverge. It is observable only in **timing**:
short-circuiting makes the cost data-dependent. Two things follow from that.
First, structural `==` is refused inside a `#[constant_time]` function. It is
data-dependent control flow, so it gets **`T0017`**, reused. Today
`#[constant_time] fn same(in a: [Int; 2], in b: [Int; 2]) -> Bool { a == b }`
checks clean.
Second, `std::ct::bytes_eq` and `std::crypto::verify` stay the spelling for
comparing secrets, and the brief keeps saying so. The interpreter, as the
reference, follows the order above. A native lowering may compare in any
order, because no program can tell the difference.

### D8: coexistence with ADR-0032's `Eq`

This ADR adds **no interface, no `derive`, no operator dispatch, and no
`==` on a `T: Eq` type parameter**. Structural `==` is a built-in meaning of
the operator on the comparable types, as scalar `==` is. ADR-0032 D5 already
plans compiler-provided `Eq` impls for the scalars whose `==` the language
defines. When interfaces land, the same reasoning extends: a comparable
aggregate gets a compiler-provided `Eq` impl whose `eq` **is** structural
`==`, so `Eq::eq(a, b)` and `a == b` cannot disagree. A **user** `impl Eq for
Point`, as ADR-0032 sketches it, is where the two could diverge. Open
question 1 settles what happens then.

### Open questions

1. **A user `impl Eq` on a structurally comparable type.** Either the user
   impl is refused (structural equality is the only equality), or `==` keeps
   its structural meaning while `Eq::eq` follows the user. The other choice,
   `==` becoming the user's `eq`, is ruled out by ADR-0032 D5 (no operator
   dispatches through an interface). The recommendation is to **refuse a user
   `impl Eq` for a type the compiler already compares structurally**, as a
   coherence error under ADR-0032 D4. Two equalities on one type would be the
   two-spelling problem in its worst form. A type that needs a different
   equality (case-insensitive keys, say) wraps its data in a type the compiler
   does not compare, such as one holding a `Map` or a function value, or
   names the function something else. That decision belongs to ADR-0032's
   `Eq` stage. This ADR only commits not to pre-empt it.
2. **`Box[T]`.** A box could compare its pointees, which is what a reader of
   `next: Option[Box[Node]]` expects, but it is the one recursive case: the
   comparison needs out-of-line glue that calls itself, as ADR-0028's
   drop and deep-copy glue do. The recommendation is to **refuse it in this
   ADR** (`T0006`, as in D4) and admit it in a later stage, once Stage B's
   glue exists and can be given the out-of-line form. `Shared`/`Weak` values
   are not lowered at all yet (ADR-0028 Stage C), so they stay refused.

## Staging

This builds on **ADR-0040 Stage A, which has landed**: a literal under an
`Array[T]` context is already an `Array[T]`, so `then evens_up_to(5) == [0, 2,
4]` type-checks today and only fails when it runs (Finding 3). No stage here
touches literal typing.

**Stage A: the rule, in the checker and the reference interpreter**
(`tuo-types`, `tuo-mir`'s verifier, `tuo-mir-interp`).

- `binary_op`'s `==`/`!=` arm checks D1 instead of refusing `Map` alone. It
  refuses functions, heap wrappers, type parameters and anything containing
  them with `T0006` and the D4 note. `#[constant_time]` adds `T0017` for a
  non-scalar `==`.
- The MIR verifier accepts `eq`/`ne` on a comparable aggregate and rejects
  any other non-scalar operand, so the interpreter's "the verifier should have
  rejected this MIR" can no longer be reached from accepted source.
- The interpreter compares aggregate `Value`s structurally in D7's order.
- Until Stage B, the native path refuses an aggregate `==` with a located
  refusal that names the type and points to the interpreter, the existing
  model for what `build` cannot lower. It replaces today's "reading a whole
  aggregate as a scalar", and it covers `String == String` too (Finding 1).
- Checker fixtures in `tests/types/` for every row of D1, D4 and D5,
  including the nested `Tally { counts: Map[…] }` refusal and the function
  value refusal. Interpreter conformance tests cover each shape, `NaN`,
  `-0.0`, and both operands still usable afterwards (D6).

Gate: re-run Finding 6's script with the Stage A compiler, and re-run
`tuo check`/`tuo verify` over every committed `.tuo`.

- **Compiler-owned sources keep their `check` and `verify` verdicts and
  their exit bytes.** That covers `crates/`, `examples/`, `benchmarks/`,
  `tests/`, `corpus/` and `training/seeds/`. Finding 6 found no comparison in
  them that Stage A newly refuses (function value, `Map`-holding aggregate,
  `Box`, bare type parameter) or newly admits, so any change here is a
  defect.
- **The eleven `training/live/` attempts of Finding 6** must no longer report
  the internal trap. Each one either passes its own specs, so `generate.py`
  drops it and counts it in `live_attempts_stale`, or fails them with an
  ordinary `then failed`, so its repair transcript quotes a real spec
  failure. The stage lists which, file by file. Regenerating
  `training/dataset/` with the new counts is part of the stage. That makes it
  a change to training material, which `PROJECT.md` reserves for a human, and
  the stage's PR says so.
- **The other 313 `training/live/` attempts** keep their verdicts. Of the
  1,265 committed `.tuo` files, 644 fail `tuo check` today. None of them may
  start checking, and none may change its first diagnostic, unless that
  diagnostic was on an aggregate `==` that Stage A newly refuses. Finding 6
  found no such comparison in a checking file, but it did not inspect the
  failing ones. The stage reports every first diagnostic that changes, by
  file.
- `aggregates.tuo` passes `tuo verify`.

**Stage B: native lowering as compiler-emitted comparison glue**
(`tuo-mir`, `tuo-codegen-cranelift`, `tuo-codegen-llvm`).

A native-path MIR pass, placed like `tuo_mir::monomorphize` (after
`retain_reachable`, before the optimizer, then re-verified), rewrites each
aggregate `eq`/`ne` into a call to a synthesized comparison function, one per
compared type. These sit next to the drop and deep-copy glue. They are built
only from MIR the backends already lower: field and index projections through
a borrow, discriminant reads, `std::array::len`, scalar `eq`, and
`std::string::as_str` for `String` parts, so `String == String` becomes the
zero-copy `Str` comparison ADR-0010 lowers. After the pass the verifier
requires every `eq` to be scalar, so the backends receive nothing new. Their
change is to delete the aggregate refusal from Stage A, and to turn LLVM's
panic into an error should any non-scalar `eq` ever reach it. The interpreter
keeps evaluating the unexpanded comparison, which makes it an independent
reference for the pass. Three-way fixtures go in
`tests/codegen/fixtures/structural_eq_*.tuo`, pinned in
`tuo-cli/tests/codegen_three_way.rs`.

Gate: interpreter == Cranelift == LLVM on every fixture (Benchmark plan item
3), and the existing three-way and differential suites unchanged.

**Stage C: the brief, the documents, and the rescore** (no compiler crate).

`tuo cheatsheet` and the committed `tuonelang-cheat-sheet.txt` drop "`==`
compares SCALARS" and the "extract an Int or Bool before `==`" anti-pattern,
and show `then evens_up_to(5) == [0, 2, 4]`. `static-semantics.md` gains the
D1–D7 rules next to "String equality" and the `Map` deferral, `CLAUDE.md`
records the landing, and the committed core runs are rescored (Benchmark plan
item 1).

Gate: `cheatsheet_command.rs` compiles the new sample and confirms that the
anti-pattern's correction is accepted, and the rescore meets item 1's
prediction.

## Benchmark plan

The predictions below are fixed before implementation.

1. **LLM rescore.** Rescore the seven committed core runs with each stage's
   compiler, from `benchmarks/llm/codegen/`, through

   ```
   tuo bench report tasks/core-tasks.json results/core/<run>.json
   ```

   The outputs are
   fixed, so any delta comes from the rule alone. The baseline is the rescore
   at `4bd88ee`, as task runs out of 55:

   | Run | Check@1 | SpecPass@1 | Repair@1 | Predicted SpecPass@1 | Predicted Repair@1 |
   |---|---|---|---|---|---|
   | qwen3:4b before, primed | 28 (50.9%) | 27 (49.1%) | 33 (60.0%) | **28** (`range-sum/while-index`) | **35** (`range-sum/while-index`, `evens-up-to`) |
   | qwen3:4b after, primed | 39 (70.9%) | 38 (69.1%) | 43 (78.2%) | 38 (`grade-report` still fails `class_average`) | **44** (`first-even`) |
   | gemma4 before, primed | 24 (43.6%) | 20 (36.4%) | 26 (47.3%) | **22** (`safe-div`, `traffic-light`) | **28** (`safe-div`, `traffic-light`) |
   | gemma4 after, primed | 24 (43.6%) | 22 (40.0%) | 25 (45.5%) | **23** (`safe-div`) | **26** (`safe-div`) |
   | qwen3:4b before, unprimed | 7 (12.7%) | 7 (12.7%) | 10 (18.2%) | 7 | 10 |
   | gemma4 before, unprimed | 5 (9.1%) | 5 (9.1%) | 17 (30.9%) | 5 | 17 |
   | gemma4 after, unprimed | 5 (9.1%) | 5 (9.1%) | 17 (30.9%) | 5 | 17 |

   Predicted delta:
   - **SpecPass@1: +1, +0, +2 and +1 in the four primed runs, and 0 in the
     unprimed ones.** That is the five first turns of Finding 5 that check
     today, minus `grade-report`, whose own `class_average` spec is wrong.
   - **Repair@1: +2, +1, +2 and +1 in the primed runs, and 0 in the unprimed
     ones.** These are the flagged turn-0 and turn-1 task runs of Finding 5's
     compiler-backed pass, again without `grade-report`. Repair@1 is "fully
     passed within one repair turn" (`passed_within_repairs(1)` in
     `crates/tuo-codegen-bench/src/harness.rs`). None of these task runs
     passes turn 0 or turn 1 today, so each one is a gain.
   - **Check@1 does not move** in any run. The five checking first turns
     already check, and the other 20 fail for unrelated reasons. Check@1
     could fall only if a first turn that checks today compares a function
     value, a box, a map-holding aggregate or a bare type parameter, which
     Stage A newly refuses. Finding 5's search does not look for those, so
     the rescore names any such turn, and each one counts against the
     prediction.

   Stage B changes no rescore, because `bench report`
   runs specs in the interpreter. Stage C's brief changes no recorded output.
   So the rescore after Stage C must equal the one after Stage A, and a
   difference means the brief or a later change moved something.
   Then take one fresh primed run of each model with the Stage C brief, and
   report how many `then` aggregate comparisons it writes and how many of them
   pass. That figure is reported as measured, with no target.
2. **What counts as success.** Every predicted gain in item 1 appears, and **no
   task gets worse**: no (task, variant) in any of the seven runs loses
   Parse@1, Check@1, SpecPass@1 or Repair@1 against the `4bd88ee` baseline,
   and the fresh primed runs lose no task their predecessors passed. A
   predicted gain that does not appear is investigated before Stage C lands,
   not explained away.
3. **Three-way agreement** on the Stage B fixtures (interpreter == Cranelift
   == LLVM, exit byte and output). The fixtures cover equal and unequal
   `Array[Int]`, arrays of different lengths, empty arrays, `[T; N]`, a
   struct, a struct nested in a struct, an enum with the same variant and a
   different payload, different variants, `Option`/`Result`, `Array[String]`
   and a struct holding a `String` (so a `String` part goes through the
   `as_str` path), a `Float` array holding `NaN` (unequal to itself) and
   `-0.0` against `0.0` (equal), and a drop-count fixture showing that both
   operands are dropped exactly once and afterwards, not by the comparison.

## Consequences

- `then evens_up_to(5) == [0, 2, 4]` and `then safe_div(10, 2) == Some {
  value: 5 }` work in specs and in code, which is what the benchmark runs
  already write.
- `tuo check` stops accepting programs that no engine can run (Finding 3).
  The interpreter's internal trap becomes unreachable from accepted source,
  and the LLVM panic on function values goes away.
- A program that compared function values now fails to check where Cranelift
  used to run it. That is a narrowing, and deliberate: the three engines
  never agreed on it.
- `==` on a bare type parameter (`fn same[T](in a: T, in b: T) -> Bool { a
  == b }`) is refused with `T0006` (D4), although it checks today and runs in
  the interpreter at `Int`. This is a second deliberate narrowing. Generic
  code compares concrete instantiations or waits for ADR-0032's `T: Eq`.
- A third kind of compiler-emitted glue joins drop and deep copy. It is built
  from existing MIR only, so the runtime and ABI do not change and no ABI
  version bump is needed.
- Eleven recorded training attempts (Finding 6) stop teaching a compiler
  bug as a diagnostic. Each one either leaves the dataset as stale or gets a
  real spec failure as its feedback, so Stage A regenerates
  `training/dataset/`, which needs a human's review.
- Equality on `Float` data is not reflexive at any depth. That is IEEE, and
  the same as the scalar rule, but a spec over float arrays can fail on `NaN`
  where a reader expects it to pass.
- The comparison's timing depends on the data. `#[constant_time]` code is
  refused it, and the secret-comparison spellings (`std::ct::bytes_eq`,
  `std::crypto::verify`) stay the only ones.
- ADR-0032's future `Eq` inherits structural equality as its compiler-provided
  impl for comparable aggregates, and must settle Open question 1 when user
  impls arrive.

## What this ADR does not propose

- **Ordering operators** (`<`, `<=`, `>`, `>=`) on arrays or any aggregate.
  They stay `T0006` (Finding 2). Lexicographic order is a separate decision,
  and it belongs with ADR-0032's `Ord`.
- **`Map == Map`**, at the top level or nested. It stays `T0006` (ADR-0011).
- **User `Eq` impls, a `derive`, or any interface.** `==` on a `T: Eq` type
  parameter stays refused, per ADR-0032 D5.
- **Equality between different types**: `[T; N]` against `Array[T]`, fixed
  arrays of different lengths, `String` against `Str`, or an integer against
  a different integer type. All stay `T0001`.
- **Function-value identity**, and equality through `Box`, `Shared` or
  `Weak` (Open question 2).
- **Constant-time equality.** Structural `==` short-circuits. `std::ct` stays
  the constant-time surface.
- **A custom comparison in specs**, such as an approximate `Float`
  equality or an order-insensitive array equality.
