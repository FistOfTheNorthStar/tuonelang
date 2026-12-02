# ADR-0050: Deferred type-system features — tuple structs, range and `ref` patterns, const generics, higher-kinded types, and the rest of user generics (Q-0010)

- **Status:** proposed
- **Date:** 2026-12-01

## Context

The Constitution leaves several type-system features out of v0:

- §12 Structs: tuple (positional) structs are "deliberately excluded from v0
  (may be reconsidered)". The stated reason is that a positional literal is
  order-dependent, so a generator can swap two same-typed fields without any
  error.
- §17 Pattern matching: "Range patterns and reference/`ref` patterns are
  **not** in v0", "deliberately deferred, tracked in open questions".
- §18 Generics: "there are no const generics, no variance annotations, and no
  higher-kinded types in v0". HKT and const generics are rejected as
  "powerful but heavy; out of scope for v0".

`specification/open-questions.md` tracks them as **Q-0010**, status `open
(deferred from v0)`. Its note also parks **user-written generics** there and
says they "stay deferred". That is no longer true. Generic functions are
monomorphized natively since ADR-0027 Stage B, and ADR-0032 has landed
interfaces and non-generic impls (Stages A and B). The note was never updated.

The issue (#113) asks for one answer per feature: "not planned", "reopen when
X", or "gets its own ADR". It asks for evidence probed against the real
compiler, for a count of the committed code a range pattern would replace, and
for approval before anything is decided. This ADR records the evidence,
recommends one answer per feature, and asks the owner to approve them. It
changes no compiler behaviour. Q-0010 is resolved only once this ADR is
accepted.

### What the compiler does today

Probed against commit `07c4fb5` (`origin/main`, 2026-12-01) on macOS 27.0.1,
arm64 (Apple Silicon), rustc 1.97.0, with the debug `tuo` built from that
commit (`cargo build -p tuo-cli`). The commands, per engine:

- check: `tuo check probe.tuo`
- interpreter: `tuo spec probe.tuo`, over a spec `then main() == <expected>;`
- Cranelift: `tuo run probe.tuo; echo $?`
- LLVM: `tuo run --release probe.tuo; echo $?`

Every probe is a one-file program, `module probe;`, whose `main` returns the
value its `spec main` expects. One program per feature, verbatim:

```tuo
// Tuple struct: declaration, construction and field access
module probe;

struct Pair(Int, Int);

fn main() -> Int {
    let p = Pair(3, 4);
    p.0 + p.1
}

spec main {
    then main() == 7;
}
```

```tuo
// Range pattern over an integer byte
module probe;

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
```

```tuo
// `ref` pattern binding in a match arm
module probe;

fn len_or_zero(in o: Option[String]) -> Int {
    match o {
        Some { ref value } => std::string::len(value),
        None => 0,
    }
}

fn main() -> Int {
    let o = Some { value: std::string::from_str("abc") };
    len_or_zero(o)
}

spec main {
    then main() == 3;
}
```

```tuo
// Const generic parameter on a function
module probe;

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
```

```tuo
// Higher-kinded type parameter
module probe;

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
```

```tuo
// Generic struct
module probe;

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
```

```tuo
// Generic impl
module probe;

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
```

```tuo
// Type parameter with a bound, the member called in the generic body
module probe;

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

fn twice[T: Size](take v: T) -> Int {
    Size::size(v) * 2
}

fn main() -> Int {
    twice(Point { x: 2, y: 3 })
}

spec main {
    then main() == 12;
}
```

The other probes change one thing in one of these, as each row says. The
spec's expected value is in brackets where the program was accepted.

| # | Feature, probe | check | interp | Cranelift | LLVM |
|---|---|---|---|---|---|
| 1 | Tuple struct (above) | **P0002** "malformed item: skipped 8 token(s) starting with `struct`" at 3:1, then **R0002** "cannot find `Pair`" at the construction | not reached | not reached | not reached |
| 2 | Tuple expression: `let t = (3, 4); t.0 + t.1` | **P0002** "malformed statement … starting with `let`", then **R0002** "cannot find `t`" twice | not reached | not reached | not reached |
| 3 | Range pattern `48..=57 =>` (above) | **P0002** "malformed statement: skipped 14 token(s) starting with `match`" at 4:5, **P0002** on the function's closing `}`, **T0001** "expected `I64`, found `()`" at the body's `{` | not reached | not reached | not reached |
| 4 | Exclusive range `48..58 =>`, otherwise as 3 | as 3 | not reached | not reached | not reached |
| 5 | `'0'..='9' =>` in a `match` on `take c: Char` | as 3 | not reached | not reached | not reached |
| 6 | `ref` field pattern `Some { ref value }` (above) | **P0002** on `match`, **P0002** on the arm's `=>`, **T0001** "found `()`" | not reached | not reached | not reached |
| 7 | `ref` binding: `match s { ref t => std::string::len(t), }` on an owned local `String` | **P0002** on `match`, **P0002** on `}`, **T0001** "found `()`" | not reached | not reached | not reached |
| 8 | Probe 6 without `ref`: `Some { value } =>` through `in o` (ADR-0037 D1) | ok | ok [3] | 3 | 3 |
| 9 | An owned local `Option[String]` matched twice in `main` (no `in`) | **O0001** "use of moved value `o`" at the second `match` | not reached | not reached | not reached |
| 10 | The same local passed twice to probe 8's `in` helper | ok | ok [6] | 6 | 6 |
| 11 | Probe 8 with `mut o` instead of `in o` | **O0003** "cannot move out of `mut o`" at `value` | not reached | not reached | not reached |
| 12 | Const generic on a function (above) | **P0002** on `fn`, **P0002** on `const`, **R0002** "cannot find `first`" | not reached | not reached | not reached |
| 13 | Const generic on a struct: `struct Buf[const N: Int] { data: [Int; N] }`, `Buf { data: [7, 8, 9] }` | **P0002** on `struct`, **P0002** on `const`, **R0002** "cannot find `Buf`" | not reached | not reached | not reached |
| 14 | An array length named by a type parameter: `fn first[N: Int](in xs: [Int; N])` | **P0002** on `fn`, **R0002** "cannot find `first`" | not reached | not reached | not reached |
| 15 | HKT parameter `F[_]` (above) | **P0002** on `fn`, **R0002** "cannot find `size`" | not reached | not reached | not reached |
| 16 | A plain parameter applied: `fn size[F](in x: F[Int])` | **T0010** "wrong number of type arguments for `F`: expected 0, found 1", then **T0011** "type annotation needed" at the call | not reached | not reached | not reached |
| 17 | Generic function `fn id[T](take x: T) -> T`, `id(7)` | ok | ok [7] | 7 | 7 |
| 18 | Generic function over an array: `fn first[T](in xs: Array[T]) -> T { std::array::get(xs, 0) }` | ok | ok [7] | 7 | 7 |
| 19 | Generic struct (above) | ok | ok [7] | **refused**: "`main` uses a type the Cranelift backend does not lower yet: generic struct layout needs monomorphization, deferred in v0" | **refused**, the same with "LLVM backend" |
| 20 | Probe 19 annotated `let p: Pair[Int, Int]`, and again with `Pair[Int, Int]` only in a parameter type | ok | ok [7] | refused, as 19 | refused, as 19 |
| 21 | The standard library's pair: `std::collections::first(std::collections::pair(3, 8))` | ok | ok [3] | refused, as 19, naming `pair` | refused, as 19 |
| 22 | Generic enum `enum Maybe[T] { Just { value: T }, Nothing }`, matched in `main` | ok | ok [7] | refused: "generic enum layout needs monomorphization, deferred in v0" | refused, the same |
| 23 | Generic impl (above) | **T0035** "an `impl` of `Size` has type parameters", then **T0040** "`Wrap[_]` does not implement `Size`" | not reached | not reached | not reached |
| 24 | An impl for one instance: `impl Size for Wrap[Int]` | **T0036** "`Wrap[I64]` cannot implement an interface", then **T0040** | not reached | not reached | not reached |
| 25 | An inherent generic impl: `impl[T] Wrap[T] { fn size(in self) -> Int { 1 } }` | **P0002** on `impl`, **P0002** on `}` | not reached | not reached | not reached |
| 26 | Bounded parameter, member called in the body (above) | **T0025** "`Size::size` on a value of generic type `T` is not supported yet" | not reached | not reached | not reached |
| 27 | A bound naming no interface: `fn twice[T: Ord](take v: T) -> Int { 2 }` | **R0002** "cannot find `Ord`" | not reached | not reached | not reached |
| 28 | Probe 26 with the body `2`, called as `twice(7)`; `Int` does not implement `Size` | ok | ok [2] | 2 | 2 |

"Not reached" means `tuo spec`, `tuo run` and `tuo run --release` each print the
same errors and stop with "the program has front-end errors", exit 1. Two
diagnostics as printed:

```
error[P0002]: malformed statement: skipped 14 token(s) starting with `match`
 --> range_incl.tuo:4:5
  |
4 |     match b {
  |     ^^^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

error[P0002]: malformed item: skipped 1 token(s) starting with `}`
 --> range_incl.tuo:8:1
  |
8 | }
  | ^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued

error[T0001]: mismatched types
 --> range_incl.tuo:3:33
  |
3 | fn is_digit(take b: Int) -> Int {
  |                                 ^... expected `I64`, found `()`
  = expected: `I64`
  = actual: `()`
```

```
error[T0035]: an `impl` of `Size` has type parameters
 --> generic_impl.tuo:11:5
   |
11 | impl[T] Size for Wrap[T] {
   |     ^^^ blanket and generic impls are not supported
  = actual: `Size`
  = help: write one `impl` per concrete type

error[T0040]: `Wrap[_]` does not implement `Size`
 --> generic_impl.tuo:19:16
   |
19 |     Size::size(w)
   |                ^ the first argument of `Size::size` selects the impl, and there is no `impl Size for Wrap[_]`
  = expected: `Size`
  = actual: `Wrap[_]`
  = help: no type implements `Size`; add `impl Size for Wrap[_]`
```

What this shows:

1. **The four Constitution exclusions are refused by the parser, never
   mis-compiled.** No deferred spelling reaches the checker. `..=` and `..`
   are not accepted in a pattern, `ref` is not a pattern keyword, a `struct`
   takes only a field block, and a generic parameter list takes only
   `IDENT [: bounds]` (`grammar.ebnf`, `generic_param`). The array length in
   `[T; N]` must be a literal, so even `[N: Int]` does not parse (probe 14).
   The type core has `Ty::Tuple` for `.N` access, but no surface syntax makes
   one (`crates/tuo-types/src/ty.rs`).
2. **The refusals are poor diagnostics** (problem P1 below): each is a
   recovery report on the enclosing statement or item, followed by errors
   about code the user did not write.
3. **ADR-0037's lent bindings already cover reading through a borrow** (probes
   8 and 10). What `ref` would add is reading an owned local without moving it
   (probe 9) and binding through a `mut` parameter (probe 11). Both have a
   spelling today: pass the local to an `in` helper (probe 10).
4. **Generic functions work on all three engines**, including over `Array[T]`
   (probe 18). ADR-0027's Resolution says the checker refuses `Array[T]` with
   `T` a parameter. That is no longer true.
5. **Generic structs and enums check and run on the interpreter, and both
   backends refuse them** (probes 19 to 22), even with every argument written
   out. That includes `std::collections::pair`. ADR-0027's Resolution says the
   opposite: "the stdlib's `Pair[Int, Int]` lowers today". This is problem P2
   below.
6. **Generic impls and interface calls in generic bodies are refused as
   ADR-0032 says** (`T0035`, `T0025`), and an inherent `impl` is still a parse
   refusal, as ADR-0027 records. A bound naming no interface is `R0002`.
   **Bounds are not enforced** (probe 28): `twice(7)` passes although `Int`
   does not implement `Size`. ADR-0032 Stage C will make that an error, and
   the cheat sheet already says "Bounds … are NOT enforced". The `T0040` that
   follows a refused impl gives wrong advice (problem P3).

### Problems found while probing

Each one is reproduced on `07c4fb5` with the programs above and is not
asserted by the pinning test. None is a mis-compile: every program either runs
with the same value on all engines that run it, or is refused.

**P1. Deferred spellings get a `P0002` on the enclosing statement or item, and
follow-on errors.** Probes 1 to 7 and 12 to 15. The diagnostic is the parser's
generic recovery report, spanned on `match`, `let`, `struct` or `fn` rather
than on `..=`, `..`, `ref`, the `(` after a struct name, `const` or the `[`
after a type parameter. It does not name the construct. Because the whole
statement or item is dropped, it is followed by a `T0001 … found ()` on the
function body or an `R0002 cannot find` for the dropped item. The parser does
better elsewhere: a missing `,` between match arms is a located `P0001` with a
machine-applicable fix. Reproduction: probe 1 or probe 3, verbatim above.
Follow-up issue: not filed yet (see "Follow-up issues" below).

**P2. Generic `struct` and `enum` values never build natively.** Probes 19 to
22. `require_monomorphic` in `crates/tuo-runtime/src/abi.rs` refuses any
struct or enum that declares type parameters, "whether or not `args` supplies
them". So `tuo check` and `tuo spec` accept the program and `tuo run` refuses
it, with no `check`-time advisory on the `T0022` model. ADR-0027's Resolution
(Q7) says "Nothing to do … the stdlib's `Pair[Int, Int]` lowers today", and the
cheat sheet lists `std::collections::pair`, `first`, `second` and `swap` in the
exported surface. A reproduction using only the standard library:

```tuo
module probe;

fn main() -> Int {
    std::collections::first(std::collections::pair(3, 8))
}

spec main {
    then main() == 3;
}
```

```
$ tuo spec stdlib_pair.tuo
ok main (stdlib_pair.tuo:7:1, 24µs)

1 passed, 0 failed of 1 spec in 24µs
$ tuo run stdlib_pair.tuo; echo $?
error: cannot build (codegen): `pair` uses a type the Cranelift backend does not lower yet: generic struct layout needs monomorphization, deferred in v0
note: this program is outside the native backend's current subset; `tuo spec`/`tuo verify` can still execute it on the reference interpreter
1
```

Follow-up issue: not filed yet (see "Follow-up issues" below).

**P3. `T0040`'s help suggests an impl that `T0036` always refuses.** Probes
23 and 24. When an interface member is called on a value of a generic struct,
the help says "no type implements `Size`; add `impl Size for Wrap[I64]`", or
`Wrap[_]` with the inference hole printed while the argument is unsolved.
`T0036` refuses exactly that target ("an impl target is a non-generic struct or
enum, or a builtin scalar type"). After `T0035` or `T0036` has refused the
user's own impl, the help still says that no type implements `Size`. The
smallest reproduction is probe 23 without its `impl` block. Follow-up issue:
not filed yet (see "Follow-up issues" below).

### Follow-up issues

The follow-up issues for P1, P2 and P3 are not filed yet. Each is to be filed
as a `bug` with its reproduction above, and linked here, before this ADR
leaves review.

### The range-pattern measurement

The issue names range patterns as the likely near-term candidate, for "byte
classification in the parsers", and asks how many committed `match`/`if`
chains they would replace.

**What counts.** The count covers `crates/tuo-stdlib/src/std/` (24 files),
`examples/` (24), `benchmarks/` (192) and `corpus/` (9), every `*.tuo` file.
`training/` and the test fixtures are left out, so the count reflects shipped
code. Before matching, each line has its string literals emptied and its `//`
comment (doc comments included) removed. Matching is per line. Only one
Boolean expression in these locations spans lines, a `then` in a spec at
`ed25519.tuo:2032`, and it holds no range check.

- A **range check** is a Boolean subexpression, on one line, that tests one
  operand against two bounds. The operand `x` is a name, a field path or one
  call, and is textually the same on both sides. A bound is an integer
  literal (decimal or hex), a character literal, or an upper-case constant
  name. Two shapes count:
  - **inside**: `x >= lo && x <= hi`, with `>` or `>=` and `<` or `<=` in
    either order, or `lo <= x && x <= hi`. A range pattern `lo..=hi`
    replaces it directly.
  - **outside**: `x < lo || x > hi`, the complement. A range pattern replaces
    it as the arm that does *not* take the exit.

  Each occurrence counts once.
- A **chain** is two or more consecutive `if` conditions that test the same
  operand and nothing else, at least one of them through a range check. Each
  condition is a range check of the inside shape or `x == literal`, or several
  of those joined by `||`. "Consecutive" means the next condition is either
  an `} else if` of the previous one, or an `if` at the same indentation that
  starts on the line right after the previous `if`'s closing `}`. That is the
  early-`return` ladder. A chain is what one `match` with range-pattern arms
  replaces.

**The script.** Run from the repository root:

```sh
python3 - <<'EOF'
import collections, pathlib, re

X = r"[A-Za-z_][\w.]*(?:::\w+)*(?:\([^()]*\))?"  # operand: a name, field path or one call
L = r"(?:0x[0-9A-Fa-f_]+|[0-9][0-9_]*|'[^']'|[A-Z][A-Z0-9_]*)"  # bound: literal or CONST
LO, HI = r"(?:>=|>)", r"(?:<=|<)"
INSIDE = [rf"(?P<x>{X})\s*{LO}\s*{L}\s*&&\s*(?P=x)\s*{HI}\s*{L}",
          rf"(?P<x>{X})\s*{HI}\s*{L}\s*&&\s*(?P=x)\s*{LO}\s*{L}",
          rf"{L}\s*{HI}\s*(?P<x>{X})\s*&&\s*(?P=x)\s*{HI}\s*{L}"]
OUTSIDE = [rf"(?P<x>{X})\s*{HI}\s*{L}\s*\|\|\s*(?P=x)\s*{LO}\s*{L}"]
EQ = rf"(?P<x>{X})\s*==\s*{L}"
HEAD = re.compile(r"^(?P<ind>\s*)(?:\}\s*else\s+)?if\s+(?P<c>.*?)\s*\{\s*$")

def where(p):
    if p.parts[0] == "examples":
        return "examples (vendored std_*.tuo)" if p.name.startswith("std_") else "examples (own)"
    return "stdlib" if p.parts[0] == "crates" else p.parts[0]

def operand(cond):  # the one operand a condition tests, and whether a range check is among the tests
    xs, rng = set(), False
    for part in (p.strip().strip("()") for p in cond.split("||")):
        m = next(filter(None, (re.fullmatch(f, part) for f in INSIDE)), None)
        rng |= m is not None
        m = m or re.fullmatch(EQ, part)
        if not m:
            return None, False
        xs.add(m["x"])
    return (xs.pop(), rng) if len(xs) == 1 else (None, False)

checks, chains = [], []
for root in ["crates/tuo-stdlib/src/std", "examples", "benchmarks", "corpus"]:
    for path in sorted(pathlib.Path(root).rglob("*.tuo")):
        lines = [re.sub(r'"(?:[^"\\]|\\.)*"', '""', l).split("//")[0] for l in path.read_text().splitlines()]
        for n, line in enumerate(lines, 1):
            for kind, forms in (("inside", INSIDE), ("outside", OUTSIDE)):
                checks += [(where(path), f"{path}:{n}", kind, m[0]) for f in forms for m in re.finditer(f, line)]
        chain, closed = [], {}
        for n, line in enumerate(lines + ["}"], 1):
            ind, h = len(line) - len(line.lstrip()), HEAD.match(line)
            x, rng = operand(h["c"]) if h else (None, False)
            linked = h and chain and chain[-1][1:3] == (ind, x) and (line.lstrip().startswith("}") or closed.get(ind) == n - 1)
            if linked:
                chain.append((n, ind, x, rng))
                continue
            if h or (chain and line.strip() and ind <= chain[-1][1] and not line.strip().startswith("}")):
                if len(chain) >= 2 and any(c[3] for c in chain):
                    chains.append((where(path), f"{path}:{chain[0][0]}", len(chain)))
                chain = [(n, ind, x, rng)] if x else []
            if line.strip() == "}" or line.strip().startswith("} else"):
                closed[ind] = n

print("range checks:", len(checks), dict(collections.Counter(c[0] for c in checks)))
print("  inside (&&):", sum(c[2] == "inside" for c in checks), " outside (||):", sum(c[2] == "outside" for c in checks))
print("chains:", len(chains), dict(collections.Counter(c[0] for c in chains)))
for c in checks: print(" ", c[1], c[2], c[3])
for c in chains: print("  chain", c[1], f"{c[2]} links")
EOF
```

**The count**, on `07c4fb5`:

```
range checks: 72 {'stdlib': 22, 'examples (vendored std_*.tuo)': 39, 'examples (own)': 7, 'benchmarks': 4}
  inside (&&): 31  outside (||): 41
chains: 3 {'stdlib': 1, 'examples (vendored std_*.tuo)': 2}
```

| Location | Range checks | inside | outside | Chains |
|---|---|---|---|---|
| `tuo-stdlib` modules | 22 | 7 | 15 | 1 |
| `examples/`, the examples' own code | 7 | 5 | 2 | 0 |
| `examples/`, vendored copies of stdlib modules (`std_*.tuo`) | 39 | 15 | 24 | 2 |
| `benchmarks/` | 4 | 4 | 0 | 0 |
| `corpus/` | 0 | 0 | 0 | 0 |
| **Total** | **72** | **31** | **41** | **3** |

Three examples (`gguf-reader`, `postgres-auth`, `postgres-client`) vendor
copies of `std::str`, `std::crypto` and `std::bits`, so 39 of the 72 are the
stdlib's lines again, at the same line numbers, and both vendored chains are
copies of the stdlib's one. Without the copies there are **33 distinct range
checks and 1 distinct chain**. By what they do:

- **Byte classification, 20.** Digits, `48..=57`, are 14 of them. The rest are
  lower-case letters, `97..=122` (3), and upper-case letters, `65..=90` (3).
- **Integer classification, 3.** HTTP status classes in `log-analytics`.
- **Argument validation, 10.** All of the outside shape: an index, limb or
  length outside its valid range returns a default or an error early
  (`std::bits`, `std::bignum`, `std::crypto`, `std::tls`).

The 33 distinct matches:

- `crates/tuo-stdlib/src/std/`: `str.tuo:385` (`is_digit`), `str.tuo:400`
  (`to_upper`), `str.tuo:422` (`to_lower`), `str.tuo:533`, `str.tuo:638`,
  `str.tuo:654`, `str.tuo:687` (the digit loops of `parse_int` and
  `parse_float`), `json.tuo:385`
  (`is_digit`), `crypto.tuo:588`, `crypto.tuo:591`, `crypto.tuo:594`
  (`base64_value`, the one chain), `bignum.tuo:612` (`from_decimal`),
  `bignum.tuo:417`, `bignum.tuo:517`, `bignum.tuo:548`, `bits.tuo:235`,
  `bits.tuo:248`, `bits.tuo:293`, `bits.tuo:315`, `crypto.tuo:402`,
  `crypto.tuo:559`, `tls.tuo:633` (argument validation).
- `examples/`: `log-analytics/src/main.tuo:88` (`is_digit`), `:185`, `:190`,
  `:195` (status classes), `router/src/main.tuo:804` (`lower_byte`), `:884`,
  `:1606` (digits).
- `benchmarks/`: `llm/codegen/sources/core/caesar-shift/reference.tuo:8`,
  `llm/codegen/sources/core/parse-digit/reference.tuo:4`,
  `runtime/programs/tuo/json-parse.tuo:20`,
  `runtime/programs/tuo/string-processing.tuo:22`.
- The vendored copies: `examples/{gguf-reader,postgres-auth,postgres-client}/src/std_str.tuo`
  at 385, 400, 422, 533, 638, 654 and 687, and
  `examples/{postgres-auth,postgres-client}/src/std_crypto.tuo` at 402, 559,
  588, 591 and 594 and `std_bits.tuo` at 235, 248, 293 and 315.

Two shapes are excluded by the definition and were looked for separately.
Threshold ladders on one side only (`if points >= 90 … else if points >= 80`)
appear once, in `benchmarks/llm/codegen/sources/core/grade-report/reference.tuo:9`.
Parser classification is mostly behind helpers: `std::json` calls its
`is_digit` at ten sites, and it is one range check. Equality chains such as
`b == 32 || b == 9 || b == 10` are already a `match` with or-patterns (§17),
so a range pattern adds nothing to them.

**Before and after.** Three sketches from committed code. The "after" is
illustration only. It does not parse today.

`std::crypto::base64_value` (`crypto.tuo:587`), the one chain:

```tuo
// before
pub fn base64_value(take c: Int) -> Int {
    if c >= 65 && c <= 90 {
        return c - 65;
    }
    if c >= 97 && c <= 122 {
        return (c - 97) + 26;
    }
    if c >= 48 && c <= 57 {
        return (c - 48) + 52;
    }
    if c == 43 {
        return 62;
    }
    if c == 47 {
        return 63;
    }
    0 - 1
}

// after, with range patterns
pub fn base64_value(take c: Int) -> Int {
    match c {
        65..=90 => c - 65,
        97..=122 => (c - 97) + 26,
        48..=57 => (c - 48) + 52,
        43 => 62,
        47 => 63,
        _ => 0 - 1,
    }
}
```

The same `match` can be written **today** with guards, which §17 already has.
It checks, and gives the same values on all three engines (probed: 174 for
`base64_value(65) + base64_value(122) + base64_value(57) + base64_value(47) +
base64_value(33)`):

```tuo
pub fn base64_value(take c: Int) -> Int {
    match c {
        43 => 62,
        47 => 63,
        _ if c >= 65 && c <= 90 => c - 65,
        _ if c >= 97 && c <= 122 => (c - 97) + 26,
        _ if c >= 48 && c <= 57 => (c - 48) + 52,
        _ => 0 - 1,
    }
}
```

`std::str::to_upper` (`str.tuo:400`), a predicate inside a loop:

```tuo
// before
if b >= 97 && b <= 122 {
    std::string::push_byte(out, b - 32);
} else {
    std::string::push_byte(out, b);
}

// after
match b {
    97..=122 => std::string::push_byte(out, b - 32),
    _ => std::string::push_byte(out, b),
}
```

`log-analytics`'s `is_success` (`examples/log-analytics/src/main.tuo:184`), a
whole-function predicate:

```tuo
// before
fn is_success(take status: Int) -> Bool {
    status >= 200 && status < 300
}

// after
fn is_success(take status: Int) -> Bool {
    match status {
        200..=299 => true,
        _ => false,
    }
}
```

The second and third get no shorter. The bounds stay decimal numbers: a byte
is an `Int`, there is no byte literal, and casting a `Char` with `as Int` is
`T0008` ("`as` converts only between numeric types"). So `97..=122` is no easier to read than
`b >= 97 && b <= 122`. Exhaustiveness does not help either: the checker treats
an integer literal as one of unboundedly many values (`Pat::Lit` in
`crates/tuo-types/src/check/exhaustive.rs`), and every match above still needs
its `_` arm.

The recorded model outputs under `benchmarks/llm/codegen/results/core/` (seven
runs of two models) contain no range pattern. The models do write `for i in
0..n`, which is a different construct.

## The three answers

Each section below picks one of:

- **Not planned.** The exclusion stands. The open question stops tracking the
  feature. Reopening it would need a new ADR that argues against this one.
- **Reopen when X.** The exclusion stands for now. X is a condition someone
  can check on `main` without a judgement call. When X holds, the feature
  gets its own ADR.
- **Gets its own ADR.** The feature is worth designing now. This ADR gives
  the staged list of what an implementation changes and a benchmark plan, and
  a successor ADR makes the design decisions.

## Tuple structs

**Evidence.** Probes 1 and 2: refused by the parser (P1 for the diagnostic).
No committed code works around their absence in any way that the absence
makes worse: a function that returns two values returns a named struct, and
`std::collections::Pair` exists for exactly that (its comment: "there are no
tuples-as-return in the executable subset"). The type core's `Ty::Tuple`
needs no surface syntax to keep existing.

**Against what is decided.** §12 rejects tuple structs on a design principle,
not for lack of time. A positional literal is order-dependent, and a
generator can swap two same-typed fields without any error. Named-field
construction is what makes every struct literal self-documenting. Nothing
since v0 has weakened that argument. tuonelang's users include coding agents,
and the argument is about them.

**Options.**

- Not planned: keeps §12's rule as the permanent answer.
- Reopen when X, for example when interop needs positional layout. But the
  layout question is a `repr` question (§12 already names a future `repr`
  attribute), not a syntax question.
- Own ADR: nothing in the evidence calls for one.

**Recommendation: not planned.** The reason for the exclusion is a property
of the language's audience, and it still holds. Named structs already cover
the use, at the cost of a field name.

## Range patterns

**Evidence.** Probes 3 to 5: refused by the parser (P1). The measurement
above: 33 distinct range checks in shipped code, 20 of them byte
classification, and **one** distinct chain (`base64_value`). Most
classification sits behind one-line helpers such as `is_digit`, where a
`match` is longer than the comparison it replaces. Without a byte literal the
bounds stay decimal. Guards already express the one chain as a `match`, on
all three engines. No recorded model output reaches for the syntax.

**Speed.** A range check is two comparisons. Probed on the same commit with
`fn is_digit(take b: Int) -> Bool { b >= 48 && b <= 57 }` called in a loop:
`tuo build --release` (LLVM) inlines it and folds it into one subtraction and
one unsigned compare (`sub`, `cmn x, #0xa`, `b.lo` on arm64), and `tuo build`
(Cranelift) emits two signed compares with a branch between them. A range
pattern lowered to the same two comparisons in MIR would change nothing. A
pattern could lower to the single-compare form on Cranelift, but a MIR
optimization could do the same for the existing `&&` spelling, so this is not
an argument for new syntax.

**Against what is decided.** §17 defers range patterns with no stated
objection. It is the cheapest feature here. But it is a second spelling of
something guards already say, against the Constitution's guidance to
"prefer **one obvious way** to express a thing".

**Options.**

- Not planned: drops a feature with no objection against it, which the
  measurement does not justify either.
- Reopen when X: see below.
- Own ADR now: a grammar bump, a new pattern form, interval exhaustiveness,
  and a second spelling, for one chain.

**Recommendation: reopen when X**, where X is either:

1. a byte value can be written as the character it means (a byte literal, or
   a `Char`-to-integer conversion that `tuo check` accepts), so a pattern
   could say `'0'..='9'` over an `Int` byte; or
2. the script above, run on `main`, reports **at least 5 distinct chains**
   outside the vendored `std_*.tuo` copies (1 today).

The first makes the readability argument real. The second makes the
replacement argument real. The successor ADR would cover: a `..=` token
(`..` exists) and `range_pattern = literal, "..=", literal` in `grammar.ebnf`
with a GRAMMAR-VERSION bump, the parser and HIR pattern kind, the checker (the
bounds' type is the scrutinee's, `lo <= hi`, unreachable arms), interval
coverage in `exhaustive.rs` for the fixed-width integer types, MIR lowering as
two comparisons (no backend change), the cheat sheet, and §17. Its benchmark
would be `base64_value` and `std::str::parse_int` with patterns against the
current code, on both backends, with a gate of no slowdown and no code-size
growth.

## `ref` patterns

**Evidence.** Probes 6 and 7: refused by the parser (P1). Probes 8 to 11 show
what ADR-0037's lent bindings already cover:

- reading a non-`Copy` payload through an `in` parameter (probe 8), on all
  three engines;
- reading an owned local more than once, by passing it to an `in` helper
  (probe 10).

What they do not cover:

- a `match` on an owned local still moves it (probe 9, `O0001`);
- a `match` through a `mut` parameter cannot bind its non-`Copy` parts
  (probe 11, `O0003`).

**Against what is decided.** ADR-0037 chose "no new syntax — no reference
type, no `ref` pattern, no dereference operator", because each of its
decisions changes what an existing spelling means without changing any
accepted program. Its "What this ADR does not propose" names the gaps
above: lending from a `mut` parameter or from an owned local, and mutation
through a lent binding. A `ref` keyword would put back, as syntax, the choice
ADR-0037 made the compiler take. A `ref mut` would bring a mutable alias
through a binding into the ownership checker, whose borrows are call-scoped
parameter modes (ADR-0003, §22).

**Options.**

- Not planned: the remaining gaps are handled, if ever, by extending the
  lending rule to more places, as ADR-0037 did.
- Reopen when X: X would be "ADR-0037's lending rule cannot be extended to an
  owned local". But that is a design argument, not a condition anyone can
  check.
- Own ADR: would reopen ADR-0037's central decision.

**Recommendation: not planned.** The need behind `ref`, reading without
moving, is met by ADR-0037 where it matters most (borrowed structures). The
owned-local case already has a spelling (an `in` helper, probe 10). If
lending from an owned local is ever wanted, it is an extension of ADR-0037 D1
under the existing spelling, with no keyword.

## Const generics

**Evidence.** Probes 12 to 14: refused by the parser (P1). The array length
must be a literal. No shipped code is duplicated per array length. The
stdlib's fixed-array parameters are four SHA-256 helpers in `std::crypto`,
all at `[Int; 8]` and `[Int; 64]`. Across `examples/` and `benchmarks/`, each
fixed-array parameter belongs to one program at one length. Variable-length
code uses the growable `Array[T]` with a runtime length, which generic
functions already take (probe 18).

**Against what is decided.** §18 rejects const generics as heavy for v0. They
would need a value kind in `generic_params`, unification over values,
monomorphization per value, and a rule for which expressions may stand for
`N`.

**Options.**

- Not planned: possible, but the feature has a clear trigger, so there is no
  need to close it for good.
- Reopen when X: see below.
- Own ADR now: there is no code for it to improve.

**Recommendation: reopen when** the shipped code (the four locations
measured above) holds two or more functions whose bodies are the same except
for a fixed-array length, or a stdlib module needs a fixed-size array type
whose size the caller chooses. Neither holds today.

## Higher-kinded types

**Evidence.** Probes 15 and 16: `F[_]` does not parse, and a plain parameter
applied to arguments is `T0010`. Before HKT could mean anything, an interface
would have to take type parameters (refused, `T0031`, by ADR-0032 Stage B),
impls would have to be generic (`T0035`), and bounds would have to be
enforced (ADR-0032 Stage C, probe 28). None of those has landed.

**Against what is decided.** §18 rejects HKT as "powerful but heavy". ADR-0032
D1 makes interfaces bounds with static dispatch and leaves generic interfaces
out. HKT is the abstraction that needs both generic interfaces and
abstraction over type constructors, so it sits at least two decisions beyond
what is planned.

**Options.**

- Not planned.
- Reopen when generic interfaces land. That is checkable, but it would only
  make HKT *expressible*, not wanted.
- Own ADR: there is nothing for it to build on.

**Recommendation: not planned.** The language's abstraction model is
interfaces as bounds over concrete types, with free functions and no
methods. HKT is the heaviest generic feature for a reader, human or model, to
follow, and no committed code needs it.

## The remaining user generic types

**Evidence.** What has landed and what has not, from probes 17 to 28:

| Piece | Today | Where it is decided |
|---|---|---|
| Generic functions | run on all three engines, also over `Array[T]` | ADR-0027 Stage B (landed) |
| Generic structs and enums | check and run on the interpreter, refused by both backends (P2) | ADR-0027 Q7, whose Resolution says they lower |
| Generic impls (`impl[T] I for S[T]`) | `T0035` | ADR-0032 D4: "Generic impls wait on ADR-0027 Q7 and conditional bounds" |
| Impls for one instance (`impl I for S[Int]`) | `T0036` | ADR-0032 Stage B |
| Inherent impls (`impl[T] S[T] { … }`) | parse refusal | ADR-0027 (`impl T { … }` without `for` is `P0002`); ADR-0032 keeps free functions |
| Bounds | resolved (`R0002` for an unknown name), not enforced | ADR-0032 Stage C |
| Interface calls in generic bodies | `T0025` | ADR-0032 Stage C |
| Generic interfaces | `T0031` | ADR-0032 Stage B, out of scope |

**Against what is decided.** §18 freezes bracketed generics, interface bounds
and monomorphization, and its own examples are a generic struct (`Pair[A, B]`)
and a generic enum (`Option[T]`). So generic types are in the language. What
is missing is their native lowering. ADR-0027 kept to generic `fn` and left
generic aggregates to its Q7, which its Resolution closed on a wrong premise.
ADR-0032 owns bounds and interface calls in generic bodies (its Stage C), and
it ties generic impls to Q7.

**Options.**

- Not planned: contradicts §18, which is Frozen.
- Reopen when X: there is no condition left to wait for. The standard
  library already ships a generic struct that `tuo run` refuses.
- Own ADR: one ADR for the two pieces nobody owns now, native generic
  aggregates and then generic impls, leaving bounds to ADR-0032 Stage C.

**Recommendation: gets its own ADR**, "user generic types", scoped to native
generic aggregates and generic impls. Bounds and interface calls in generic
bodies stay with ADR-0032 Stage C and are cited, not duplicated. Generic
interfaces, inherent impls and HKT stay out. When this ADR is accepted, user
generics leave Q-0010 for that ADR.

### What an implementation changes, by stage

**Stage A — native layout of generic struct and enum instances.** Fixes P2.

- Grammar, lexer, parser: none. `generic_params` already appear on `struct`
  and `enum`.
- Checker: none. Instances are already concrete at every use (`Ty::Struct`
  carries its `args`), and the interpreter already runs them.
- Exhaustiveness: none. `exhaustive.rs` substitutes a generic enum's arguments
  today (probe 22 checks).
- MIR lowering: `tuo_mir::monomorphize` substitutes type parameters inside
  struct and enum arguments in each instance, so `fn wrap[T](take v: T) ->
  Wrap[T]` becomes `Wrap[I64]`-typed code.
- Both backends: no backend-specific change. `abi::layout_of` replaces
  `require_monomorphic`'s refusal with substitution of `args` into the field
  types, and both backends already take their layouts from it. Drop and
  deep-copy glue are keyed by type, so each instance gets its own. A recursive
  generic type (`struct List[T] { head: T, next: Option[Box[List[T]]] }`) uses
  the out-of-line box glue ADR-0028 Stage B built, one function per instance.
- Fixtures: three-way (`tests/codegen/fixtures/`, listed in
  `codegen_three_way.rs` and `codegen_differential.rs`): `Pair[Int, Int]`,
  `Pair[String, Int]` (drop glue), `Maybe[T]` matched, a generic function
  returning `Wrap[T]` at two types, and the recursive `List[T]`. The
  `stdlib_in_scope.rs` doc comment and the cases in `deferred_type_features.rs`
  are updated.
- Cheat sheet: section 3, "What runs", gains generic structs and enums, and
  the `tuonelang-cheat-sheet.txt` copy is regenerated.
- Docs: `CLAUDE.md`'s runnable-core paragraph, `specification/abi.md` (the
  layout of an instance is the layout of its substituted fields), and an
  amendment note on ADR-0027's Resolution (Q7).

**Stage B — generic impls.** After ADR-0032 Stage C, which enforces bounds and
dispatches interface calls in generic bodies per instance.

- Grammar, parser: none. `impl_item` already takes `generic_params`.
- Checker: `T0035` admits an impl whose target is a user generic struct or
  enum applied to exactly the impl's own parameters (`impl[T] I for Wrap[T]`).
  Blanket impls (`impl[T] I for T`) stay refused. Coherence stays ADR-0032
  D4's duplicate check, keyed on `(I, Wrap)`. Selection unifies the receiver
  type with `Wrap[T]`, and the member body is checked with `T`'s bounds in
  scope. `T0036` keeps refusing `impl I for Wrap[Int]`, so one generic type
  has one impl per interface. `T0040`'s help is corrected (P3).
- Exhaustiveness: none.
- MIR lowering: the member is a generic function. Its instances are named
  `Size::size[Wrap[I64]]`, as ADR-0032 Stage B names non-generic members.
- Both backends: none beyond Stage A.
- Interpreter: impl selection per instance, which is ADR-0032's Q1, decided
  there.
- Fixtures: `impl_generic` type fixtures (ok and err), a three-way fixture
  calling one generic impl at two instances.
- Cheat sheet and docs: the "no generic interfaces or impls" line narrows to
  "no generic interfaces or blanket impls". `static-semantics.md` and ADR-0032
  D4 get a cross-reference.

### Benchmark plan

Monomorphization should make a generic instance cost exactly what the
hand-written monomorphic type costs. The plan checks that claim, and measures
what the extra instances cost in code size. It is written here and not run.

1. **Workloads.** `benchmarks/runtime/programs/tuo/generic-aggregates.tuo`
   uses `Pair[Int, Int]`, `Pair[Float, Int]` and `Maybe[Int]` in a hot loop:
   10⁷ iterations of build, match, swap and accumulate. Its twin,
   `generic-aggregates-mono.tuo`, is identical except that the same types are
   written by hand as `IntPair`, `FloatIntPair` and `MaybeInt`. Both exit
   with the same checksum. Both are registered in
   `crates/tuo-bench/src/lab/runtime.rs`, the generic one being unwritable
   before Stage A, which is the catalog's re-entry mechanism.
2. **Speed.** Each built with `tuo build` (Cranelift) and `tuo build
   --release` (LLVM), fastest of 9 runs after a warm-up. **Gate:** the
   generic build is within 1.05× of the monomorphic one on each backend.
3. **Code size.** The `__text` section (`size -m` on macOS, `size -A` on
   Linux) of both executables, on both backends. **Gate:** the generic build's
   text is within 2% of the monomorphic build's. A third program instantiates
   one generic helper `fn wrap[T]` and `Wrap[T]` at 1, 4 and 16 types, and
   records text size and compile time against the count. That gives the cost
   per instance, recorded with no gate. Compile time joins ADR-0027 Stage C's
   planned `generic-instantiation` entry in `crates/tuo-bench/src/lab/compiler.rs`.
4. **No regression.** The full lab and the Benchmarks Game table before and
   after each stage. `binary-trees` is watched in Stage A, since it exercises
   box glue.
5. **Stage B** adds a generic `impl Size for Wrap[T]` called at two instances,
   against two hand-written impls on `IntWrap` and `FloatWrap`, with the same
   speed and size gates.

## Decision

Proposed, for the owner to approve:

| Feature | Answer |
|---|---|
| Tuple structs | **Not planned** |
| Range patterns | **Reopen when** a byte can be written as its character, or the quoted script finds at least 5 distinct chains outside the vendored copies |
| `ref` patterns | **Not planned**; ADR-0037's lending rule is the mechanism, extended without a keyword if ever |
| Const generics | **Reopen when** shipped code has two functions differing only in a fixed-array length, or a stdlib module needs a caller-sized fixed array |
| Higher-kinded types | **Not planned** |
| Remaining user generic types | **Gets its own ADR**: native generic aggregates (Stage A, which fixes P2), then generic impls (Stage B, after ADR-0032 Stage C) |

## Consequences

- Q-0010 stops being a list of deferrals with no answer. Each feature has a
  status that says what would change it. Two of the reopen conditions are
  measured by a script quoted here, so they can be checked again on any
  commit.
- The note in `open-questions.md` and the sentence in `adr/README.md` that
  said user generics "stay deferred" are corrected in this change.
- `crates/tuo-cli/tests/deferred_type_features.rs` pins every probe with a
  correct outcome. A change to any of them, such as range patterns landing,
  bounds being enforced, or P2's fix, fails a named case and must update it,
  with this ADR's table.
- Nothing changes for users. This ADR adds a test and no behaviour.
- Follow-up work if the recommendation is accepted:
  1. File the three problems as issues and link them here.
  2. A successor ADR for user generic types, Stages A and B above.
  3. On acceptance: Q-0010 is marked resolved, §12, §17 and §18's status
     lines cite this ADR, and the Constitution's summary of deferred items is
     updated.

## What this ADR does not propose

- Implementing any feature, or any change to the grammar, the parser, the
  checkers, MIR, either backend, the runtime, the cheat sheet or the training
  material.
- Fixing P1, P2 or P3. Each is its own issue.
- Writing the successor ADR for user generic types.
- Changes to the Constitution, `CLAUDE.md`, `REFERENCE.md`, or the text of
  ADR-0012, ADR-0027, ADR-0032 or ADR-0037. This ADR cites them and amends
  none. ADR-0027's Resolution is wrong on Q7 and on `Array[T]`. Its correction
  belongs to the fix for P2.
- Bounds enforcement, generic interfaces or variance, which ADR-0032 and §18
  own.

## Decisions to approve

Q-0010 is resolved only once this ADR is accepted. The owner is asked to
approve:

1. **Tuple structs: not planned.** §12's exclusion becomes permanent.
2. **Range patterns: reopen when** a byte can be written as its character,
   or the quoted script reports at least 5 distinct chains outside the
   vendored `std_*.tuo` copies.
3. **`ref` patterns: not planned.** Reading without moving goes through
   ADR-0037's lending rule.
4. **Const generics: reopen when** shipped code has two functions that differ
   only in a fixed-array length, or a stdlib module needs a caller-sized fixed
   array.
5. **Higher-kinded types: not planned.**
6. **Remaining user generic types: gets its own ADR**, with Stage A (native
   generic aggregates) and Stage B (generic impls, after ADR-0032 Stage C) as
   staged here, gated by the benchmark plan. User generics leave Q-0010 when
   this ADR is accepted.
