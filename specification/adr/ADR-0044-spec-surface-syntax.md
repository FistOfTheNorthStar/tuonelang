# ADR-0044: The surface syntax of `spec` — `then` conditions over ordinary statements

- **Status:** proposed
- **Date:** 2026-11-28
- **Narrowed by:** [ADR-0053](ADR-0053-generated-spec-inputs.md) (accepted 2026-12-30),
  which gives `given` without a value a meaning and keeps it. What is left to
  decide here is dropping `when`, `assert`, and `given` with a value

## Context

Q-0001 in `open-questions.md` asks for the exact concrete syntax of a `spec`
block. The semantics are frozen. The keywords and the shape of
`given`/`when`/`then` are not. Specs are the defining TDG surface, and agents
generate them constantly, so the question says the syntax must be "maximally
regular and unambiguous". The options it records are the illustrative
`given`/`when`/`then` of Constitution §27, an attribute-plus-function form, and
a table/example-driven form. The question blocks freezing the spec grammar in
`grammar.ebnf`.

Every finding below was measured on `4bd88ee`, with the binary built by
`cargo build -p tuo-cli` and the environment the repository's checks use
(`PATH` with `~/.cargo/bin`, `LLVM_SYS_211_PREFIX=$(llvm-config-21 --prefix)`,
`TMPDIR` inside `target/`). The scripts are given in full so a reviewer can
rerun them. Save each one outside the repository and run it from the
repository root.

### What is already frozen

ADR-0002 fixed the semantics. An identifier name is a target reference that
attaches the spec to a module-level function. A string name makes the spec
free-standing. Several specs may attach to one function, and duplicates are
distinct. `then` and `assert` both take any `Bool` expression. `given`
introduces typed bindings, `when` runs a statement, and plain
`let`/`var`/expression statements are allowed. All of them are resolved and
type-checked like function-body code. Specs are never `pub`, are checked in
every compilation, and never ship in a release binary.

Constitution §27 froze the contract. A spec runs on the MIR interpreter over
the same verified MIR the native backends compile. It passes if and only if
every `then` holds for the covered inputs and none triggers a deterministic
panic. It is pure with respect to program state, and it is addressable and
hashable. §27 also says, in its Status line, that "the surface syntax of
`given/when/then` is Experimental".

### What grammar section (I) accepts today

`grammar.ebnf` section (I) is marked `[EXPERIMENTAL §27, Q-0001]`:

```ebnf
spec_item      = "spec", spec_name, "{", { spec_statement }, "}" ;
spec_name      = IDENT | STRING_LITERAL ;
spec_statement = given_clause | when_clause | then_clause | assert_clause
               | let_statement | var_statement | expression_statement ;
given_clause   = "given", given_binding, { ",", given_binding }, ";" ;
given_binding  = IDENT, ":", type, [ "=", expression ] ;
when_clause    = "when", ( let_statement_inner | expression ), ";" ;
then_clause    = "then", expression, ";" ;
assert_clause  = "assert", expression, ";" ;
```

The keyword list reserves `spec given when then assert`. The two styles the
section documents, side by side in two columns (each column is its own spec;
probes P1 and P3 run them as files):

```tuo
// given/when/then form                  // compact assert form
spec "add is commutative" {              spec add {
    given a: Int, b: Int;                    assert add(2, 3) == 5;
    when let s1 = add(a, b);                 assert add(0, 0) == 0;
    when let s2 = add(b, a);             }
    then s1 == s2;
}
```

The other permitted statements are ordinary `let`, `var` and expression
statements, as in a function body:

```tuo
spec add {
    let s = add(2, 3);
    var t = s;
    t = t + 1;
    then s == 5;
    then t == 6;
}
```

## Options

The forms marked **hypothetical** are not accepted by the compiler today.
Probes P10 to P12 under Evidence show what it reports for them.

- **(a) The current `given`/`when`/`then` form**, as in §27. `given` names
  typed inputs, with an optional value. `when` is a step. `then` is a
  condition.

  ```tuo
  spec "add is commutative" {
      given a: Int = 2, b: Int = 3;
      when let s1 = add(a, b);
      when let s2 = add(b, a);
      then s1 == s2;
  }
  ```

- **(b) An attribute plus a function (hypothetical).** A spec is a function
  marked by an attribute, and its body is a `Bool` expression or uses ordinary
  statements. This is the Rust `#[test]` shape.

  ```tuo
  #[spec]
  fn add_is_commutative() -> Bool {
      add(2, 3) == add(3, 2)
  }
  ```

- **(c) A table form (hypothetical).** One `given` line names the columns.
  An `in { … }` block lists one row per `;`, and every `then` is evaluated once
  per row. This sketch reuses only existing tokens (`given`, `in`, braces,
  commas and semicolons). It is the form measured in Evidence E3.

  ```tuo
  spec base64_encode {
      given input: Str, expected: Str in {
          "", "";
          "f", "Zg==";
          "fo", "Zm8=";
      }
      then std::string::as_str(base64_encode(bytes_of_str(input))) == expected;
  }
  ```

- **(d) The compact `assert` form: keep it beside the chosen form, or drop
  it.** Today `assert e;` and `then e;` both mean "this `Bool` must hold".

  ```tuo
  spec add {
      assert add(2, 3) == 5;   // (d) keep: a second spelling of `then`
      then add(2, 3) == 5;     // (d) drop: only this spelling remains
  }
  ```

- **(e) `then` over ordinary statements.** Option (a) minus `given` and
  `when`, with (d) dropped. A spec body is ordinary `let`/`var`/expression
  statements plus `then` conditions. This is what 3,573 of the 3,573 shipped
  conditions already are (E1), and it is accepted today.

  ```tuo
  spec "add is commutative" {
      let a = 2;
      let b = 3;
      then add(a, b) == add(b, a);
  }
  ```

## Evidence

### E1: what the repository writes

**Method.** Each `.tuo` file is parsed with `tuo debug syntax`, which prints
the lossless concrete syntax tree. A statement is counted when it is a direct
child node of a top-level `SpecItem`: `GivenClause`, `WhenClause`,
`ThenClause`, `AssertClause`, or `LetStatement`/`VarStatement`/`ExpressionStatement`.
Comments and the contents of string literals are tokens or trivia, never
clause nodes, so they cannot be counted. A spec's name is the first `Ident`
or `StringLiteral` child of the `SpecItem`.

```python
import pathlib, subprocess, sys

TUO = sys.argv[1] if len(sys.argv) > 1 else "target/debug/tuo"
AREAS = ["corpus", "crates/tuo-stdlib/src/std", "examples", "tests",
         "benchmarks/llm/codegen/sources"]
CLAUSES = {"GivenClause": "given", "WhenClause": "when",
           "ThenClause": "then", "AssertClause": "assert"}

def specs(path):
    # Top-level SpecItem nodes of the lossless CST; comments and string
    # contents are never clause nodes, so they cannot be counted.
    cst = subprocess.run([TUO, "debug", "syntax", str(path)],
                         capture_output=True, text=True).stdout.splitlines()
    cur = None
    for line in cst + ["  End"]:
        if line.startswith("  ") and not line.startswith("   "):
            if cur is not None:
                yield cur
            cur = {"name": None, "kids": []} if line.strip() == "SpecItem" else None
        elif cur is not None and line.startswith("    ") and not line.startswith("     "):
            kind = line.split()[0]
            if cur["name"] is None and kind in ("Ident", "StringLiteral"):
                cur["name"] = kind
            cur["kids"].append(kind)

print("| Area | `.tuo` files | with a spec | specs | given | when | then | assert "
      "| let/var/expr | assert only | then only | given/when + then | assert + g/w/t "
      "| none | string name | ident name |")
print("|---" * 16 + "|")
for area in AREAS:
    files = sorted(pathlib.Path(area).rglob("*.tuo"))
    row = dict.fromkeys(["with", "specs", "given", "when", "then", "assert",
                         "other", "a", "t", "gwt", "mix", "none", "str", "id"], 0)
    for f in files:
        found = list(specs(f))
        row["with"] += bool(found)
        for s in found:
            row["specs"] += 1
            n = {k: s["kids"].count(c) for c, k in CLAUSES.items()}
            for k in n:
                row[k] += n[k]
            row["other"] += sum(s["kids"].count(k) for k in
                                ("LetStatement", "VarStatement", "ExpressionStatement"))
            gw = n["given"] + n["when"]
            if n["assert"]:
                row["mix" if gw + n["then"] else "a"] += 1
            else:
                row["gwt" if gw else "t" if n["then"] else "none"] += 1
            row["str" if s["name"] == "StringLiteral" else "id"] += 1
    print(f"| `{area}/` | {len(files)} | " + " | ".join(str(v) for v in row.values()) + " |")
```

```bash
cargo build -p tuo-cli && python3 count_specs.py target/debug/tuo
```

| Area | `.tuo` files | with a spec | specs | given | when | then | assert | let/var/expr | assert only | then only | given/when + then | assert + g/w/t | none | string name | ident name |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `corpus/` | 9 | 5 | 5 | 0 | 0 | 8 | 0 | 0 | 0 | 5 | 0 | 0 | 0 | 0 | 5 |
| `crates/tuo-stdlib/src/std/` | 24 | 24 | 441 | 0 | 6 | 1702 | 0 | 37 | 0 | 438 | 3 | 0 | 0 | 14 | 427 |
| `examples/` | 24 | 23 | 347 | 0 | 16 | 1611 | 0 | 111 | 0 | 339 | 8 | 0 | 0 | 51 | 296 |
| `tests/` | 483 | 49 | 131 | 58 | 62 | 182 | 66 | 18 | 14 | 54 | 8 | 50 | 5 | 71 | 60 |
| `benchmarks/llm/codegen/sources/` | 159 | 106 | 106 | 0 | 0 | 252 | 0 | 0 | 0 | 106 | 0 | 0 | 0 | 0 | 106 |

"then only" means no `given`, `when` or `assert`; ordinary statements may be
present. "given/when + then" means at least one `given` or `when` and no
`assert`. "none" is a spec with no condition at all: the five are parser
fixtures, such as `tests/parser/fixtures/invalid/105-spec-given-no-type.tuo`.

An anchored grep, `grep -rhE '^\s*(given|when|then|assert)\b' --include='*.tuo' <area> | wc -l`,
gives the same statement counts for the four shipped areas. In `tests/` it
counts fewer (34, 38, 157 and 41), because some fixtures put several clauses on
one line.

**What it shows.**

- The shipped code (corpus, standard library, examples and benchmark
  sources) has **899 specs and 3,573 conditions. All 3,573 are `then`**.
  There are **zero `given`** and **zero `assert`** statements outside `tests/`.
- `when` appears 22 times, in 11 specs. The same areas use plain
  `let`/`var`/expression statements 148 times. The 22 are steps like
  `when var b = std::string::empty();` and `when push_be32(b, 258);` in
  `examples/postgres-client/src/main.tuo`, which mean exactly what they mean
  without `when`.
- `given` and `assert` live only in `tests/`, in parser, formatter, type-checker
  and spec-runner fixtures that exist to exercise those productions.
- Both kinds of name are used: 136 string names and 894 identifier names.

### E2: what models write in the committed benchmark runs

**Method.** The run files record each turn's output and verdicts, but no
diagnostics and no spec-failure flag. So every turn of all ten committed runs
(`results/*.json` and `results/core/*.json`) is rebuilt the way the harness
builds it: the output plus the task's appended specs, joined as
`tuo-codegen-bench/src/evaluate.rs`'s `assemble` does. It is then checked with
the binary at `4bd88ee` (`tuo check`, and `tuo spec` when the check is clean),
which is what `tuo bench report` does. A diagnostic is **spec-related** when
its primary span lies inside a `spec` item the model wrote itself. A model's
spec item runs from a line that starts with `spec` to the line where its braces
balance. Errors located in the harness-appended spec are not counted, because
the model did not write that text. Each spec-related error is then given a
**shape** from its code, its label and the source line it points at. The first
matching rule wins.

```python
import collections, json, pathlib, re, subprocess, sys, tempfile

TUO = sys.argv[1] if len(sys.argv) > 1 else "target/debug/tuo"
B = pathlib.Path("benchmarks/llm/codegen")
RUNS = sorted(B.glob("results/*.json")) + sorted(B.glob("results/core/*.json"))
INVENTED = {"#[test]": r"#\[\s*test", "test item": r"^\s*test\b", "expect": r"^\s*expect\b",
            "assert_eq": r"\bassert_eq\b", "assert!(": r"\bassert!\s*\(",
            "assert with a message": r"^\s*assert\b[^;\n]*,\s*\""}
SHAPES = [  # (shape, test on (code, label, line)); the first match wins
    ("then ... when <cond>", lambda c, l, s: re.match(r"then\b.*\bwhen\b", s)),
    ("when assigns to a given", lambda c, l, s: re.match(r"when\s+\w+\s*=[^=]", s)),
    ("given without a value, run", lambda c, l, s: c == "M0004"),
    ("then { block }", lambda c, l, s: re.match(r"then\s*\{\s*$", s)),
    ("method call", lambda c, l, s: c == "T0024"),
    ("closure argument fn(x) {..}", lambda c, l, s: "fn(" in s),
    ("generic call f<T>()", lambda c, l, s: re.search(r"\w<\w+>\(", s)),
    ("\\x escape in a string", lambda c, l, s: "\\x" in s),
    ("Rust-style Ok(..)/Err(..)/None {..}",
     lambda c, l, s: re.search(r"\b(Ok|Err|None)\s*[({]", s)),
    ("field access through Option", lambda c, l, s: re.search(r"\.(next|value)\b", s)),
    ("String compared with Str", lambda c, l, s: "String" in l and "Str`" in l),
    ("array lengths differ", lambda c, l, s: re.search(r"expected `\[\w+; \d+\]`", l)),
    ("[a, b; n] literal", lambda c, l, s: re.search(r"\[[^\]]*,[^\]]*;", s)),
    ("argument written as name: value", lambda c, l, s: re.search(r",\s*(take\s+)?\w+:\s*\w+\)", s)),
    ("wrong argument count", lambda c, l, s: c == "T0002"),
    ("invented library function", lambda c, l, s: c == "R0002"),
]

def tasks_of(run):
    name = "core-tasks.json" if run.parent.name == "core" else "starter-tasks.json"
    return {t["task"]["id"]: t["task"]
            for t in json.loads((B / "tasks" / name).read_text())["tasks"]}

def assemble(gen, specs):  # crates/tuo-codegen-bench/src/evaluate.rs `assemble`
    program = gen
    for s in specs:
        program += ("" if program.endswith("\n") else "\n") + "\n" + s
    return program

def spec_ranges(lines):
    """1-based line ranges of the spec items the model wrote: from a line
    starting with `spec` to the line where its braces balance."""
    out, i = [], 0
    while i < len(lines):
        if re.match(r"\s*spec\b", lines[i]):
            depth, j, seen = 0, i, False
            while j < len(lines):
                depth += lines[j].count("{") - lines[j].count("}")
                seen = seen or "{" in lines[j]
                if seen and depth <= 0:
                    break
                j += 1
            out.append((i + 1, j + 1))
            i = j
        i += 1
    return out

def errors(cmd, path):
    r = subprocess.run([TUO, "--message-format", "json", cmd, path],
                       capture_output=True, text=True)
    ev = json.loads(r.stdout)["events"]
    diags = [e["diagnostic"] for e in ev if e["event"] == "diagnostic"
             and e["status"] == "error" and e["diagnostic"]["primary_span"]["file"] == path]
    false = [e for e in ev if e.get("kind") == "spec_result" and not e["passed"]]
    return diags, false

n = collections.Counter()
by_shape = collections.Counter()          # (shape, code) -> diagnostics
shape_turns = collections.defaultdict(set)
stmts, invented, cites = collections.Counter(), collections.Counter(), {}
with tempfile.TemporaryDirectory() as tmp:
    path = f"{tmp}/gen.tuo"
    for run in RUNS:
        tasks = tasks_of(run)
        for r in json.loads(run.read_text())["runs"]:
            for t in r["turns"]:
                gen = t["output"]
                lines = gen.splitlines()
                specs = spec_ranges(lines)
                turn = f"{run.relative_to(B / 'results')} {r['task_id']} turn {t['turn']}"
                n["turns"] += 1
                n["turns with a model-written spec"] += bool(specs)
                for a, b in specs:
                    for line in lines[a - 1:b]:
                        m = re.match(r"\s*(given|when|then|assert)\b", line)
                        if m:
                            stmts[m.group(1)] += 1
                for k, rx in INVENTED.items():
                    invented[k] += bool(re.search(rx, gen, re.M))
                pathlib.Path(path).write_text(assemble(gen, tasks[r["task_id"]]["specs"]))
                diags, false = errors("check", path)
                if not diags:
                    diags, false = errors("spec", path)
                where = set()
                for d in diags:
                    ln = d["primary_span"]["start_line_col"]["line"]
                    inside = any(a <= ln <= b for a, b in specs)
                    where.add("harness spec" if ln > len(lines) else
                              "model spec" if inside else "code")
                    if inside:
                        s, label = lines[ln - 1].strip(), d.get("primary_label") or ""
                        shape = next((k for k, f in SHAPES if f(d["code"], label, s)), "other")
                        by_shape[(shape, d["code"])] += 1
                        shape_turns[shape].add(turn)
                        cites.setdefault((shape, d["code"]), turn)
                for e in false:
                    ln = e["range"]["start_line_col"]["line"]
                    where.add("model spec false" if ln <= len(lines) else "harness spec false")
                n["failing turns"] += bool(where)
                for w in where:
                    n["failing turns, " + w] += 1
                n["failing turns, only in a model-written spec"] += where == {"model spec"}

for k, v in n.items():
    print(f"{k}: {v}")
print("statements in model-written specs:", dict(stmts))
print("turns with an invented test form:", dict(invented))
print("\n| Spec shape | Diagnostic codes (count) | Turns | One cited turn |\n|---|---|---|---|")
for shape in sorted(shape_turns, key=lambda s: -len(shape_turns[s])):
    codes = ", ".join(f"`{c}` {v}" for (s, c), v in sorted(by_shape.items()) if s == shape)
    first = next(cites[k] for k in sorted(cites) if k[0] == shape)
    print(f"| {shape} | {codes} | {len(shape_turns[shape])} | `{first}` |")
```

```bash
cargo build -p tuo-cli && python3 classify_runs.py target/debug/tuo
```

**Totals.** 920 turns. 702 fail under the current compiler. 642 of them have
an error in the model's own code, 146 an error in the appended spec, and 99 an
error in a spec the model wrote. Only 14 fail in a model-written spec and
nowhere else. In 22 more turns the program checks but the model's own spec
is false, which is a wrong expected value. 268 turns contain a spec the model
wrote. Every one of them is in a primed run. The five unprimed runs
(`qwen3-4b-plain-feedback-v1.json`, `qwen3-4b-plain.json`,
`core/gemma4-before-plain.json`, `core/gemma4-after-plain.json` and
`core/qwen3-4b-before-plain.json`, with 12, 12, 145, 145 and 148 turns) contain
no `spec` item at all.

**Statements in model-written specs:** `then` 1,502, `given` 18, `when` 17,
`assert` **0**. **Invented test forms:** zero turns contain `#[test]`, a
`test` item, `expect`, `assert_eq`, `assert!(` or an `assert` with a message
argument.

**Spec-related errors by shape and code:**

| Spec shape | Diagnostic codes (count) | Turns | One cited turn |
|---|---|---|---|
| String compared with Str | `T0001` 114 | 22 | `core/gemma4-after-primed.json caesar-shift turn 0` |
| invented library function | `R0002` 84 | 22 | `core/gemma4-after-primed.json prefix-sums turn 2` |
| method call | `T0024` 154 | 20 | `core/gemma4-after-primed.json boxed-list turn 0` |
| Rust-style Ok(..)/Err(..)/None {..} | `R0002` 6, `T0004` 18, `T0005` 9, `T0011` 22, `T0012` 11 | 16 | `core/gemma4-after-primed.json parse-digit turn 0` |
| closure argument fn(x) {..} | `P0002` 27 | 6 | `core/gemma4-after-primed.json count-if turn 0` |
| generic call f<T>() | `P0002` 6 | 3 | `core/gemma4-after-primed.json range-sum turn 0` |
| \x escape in a string | `L0009` 6, `P0002` 6 | 3 | `core/gemma4-after-primed.json str-palindrome turn 0` |
| then { block } | `P0002` 6 | 3 | `core/gemma4-before-primed.json boxed-list turn 0` |
| argument written as name: value | `P0002` 9 | 3 | `core/qwen3-4b-before-primed.json count-if turn 0` |
| array lengths differ | `T0001` 8 | 2 | `core/gemma4-after-primed.json bank-account turn 0` |
| wrong argument count | `T0002` 8 | 2 | `core/gemma4-after-primed.json digits-reversed turn 1` |
| field access through Option | `T0004` 8, `T0011` 4 | 2 | `core/qwen3-4b-after-primed.json boxed-list turn 1` |
| then ... when <cond> | `P0002` 8 | 2 | `core/qwen3-4b-before-primed.json fizzbuzz-code turn 0` |
| [a, b; n] literal | `P0002` 2 | 1 | `core/qwen3-4b-after-primed.json grade-report turn 1` |
| when assigns to a given | `O0004` 1 | 1 | `core/qwen3-4b-after-primed.json rpn-calculator turn 2` |
| given without a value, run | `M0004` 12 | 1 | `core/qwen3-4b-before-primed.json fizzbuzz-code turn 2` |

The turn columns add up to more than 99, because one turn can have errors of
several shapes.

**What it shows, and what it does not.**

- **On the expression language inside a spec, the signal is strong.** Almost
  every spec-related error sits in the `Bool` expression after `then`:
  Rust habits (`.to_string()`, `Ok(0)`, `fn(x) { … }`, `f<T>()`, `\x` escapes),
  `String` compared with `Str`, invented library calls, and arrays compared with
  `==`. These failures would be identical under every option above, because
  each one ends in a `Bool` expression. They are evidence for the brief and the
  diagnostics, not for the statement syntax.
- **On the statement syntax, the signal is small but one-sided.** Exactly
  four turns fail because of a statement's shape, and all four involve
  `given`/`when`. In `fizzbuzz-code` turns 0 and 1 the model wrote
  `then result == 15 when n == 15;` under `given n: Int;`, a conditional
  `then`, `P0002`. In turn 2 it dropped the `when`, and the spec checks but
  cannot run, because `given n: Int;` has no value (`M0004`, probe P3). In
  `rpn-calculator` turn 2 it wrote `when tokens = [ … ];` to fill a `given`
  (`O0004`, probe P13). In all, 10 turns use `given` or `when`, all of them
  qwen3:4b primed. One of the 10 passes (`core/qwen3-4b-after-primed.json
  count-byte turn 0`, `given s: Str = "a";`). Four fail on the statement
  shape, and five fail on expressions. No turn fails because of a `then`'s
  shape, apart from `then { … }` blocks, which are a block where an
  expression is expected.
- **The runs say nothing about `assert` or about a model's prior for spec
  syntax.** The brief (`tuonelang-cheat-sheet.txt`) shows `then` and the
  `given`/`when` example. It never shows `assert`. Models copy the brief, so
  zero `assert` use is what the brief predicts, not a preference. Unprimed
  runs write no specs at all. **This is a null result for the attribute and
  table forms, and for keeping `assert`.** The runs contain no attempt at
  either form and no `assert`, so they support no inference about how models
  would use them.

### E3: would a table form shorten the published-vector specs?

**Specs.** Four real published-vector specs, all exactly as committed:

| Spec | Path | Vectors |
|---|---|---|
| `quarter_round` | `crates/tuo-stdlib/src/std/chacha.tuo:346` | RFC 8439 §2.1.1 |
| `base64_encode` | `crates/tuo-stdlib/src/std/crypto.tuo:928` | RFC 4648 §10 |
| `md5` | `examples/postgres-auth/src/std_crypto.tuo:1393` | RFC 1321 appendix A.5 |
| `sha256` | `examples/postgres-auth/src/std_crypto.tuo:835` | FIPS 180-4 |

**Lines and tokens.** *Lines* are non-blank lines that are not comment-only.
*Tokens* are the leaf tokens of `tuo debug syntax`'s lossless tree, which is the
`tuo` lexer's output with whitespace and comments excluded. The tree keeps a
malformed region's tokens under its `Error` node, so the hypothetical table
text, which does not parse today, is counted by the same lexer. Each spec,
current and rewritten, is saved alone in a file with the same comments.

```python
import re, subprocess, sys

TUO = sys.argv[1]
for path in sys.argv[2:]:
    src = open(path).read()
    lines = sum(1 for l in src.splitlines() if l.strip() and not l.strip().startswith("//"))
    cst = subprocess.run([TUO, "debug", "syntax", path], capture_output=True, text=True).stdout
    # A leaf is a token line: `Kind "text"`. Comments and whitespace are trivia
    # and never appear as leaves; Error nodes keep their tokens (lossless CST).
    leaves = [m.group(1) for m in re.finditer(r'^\s+\w+ (".*")$', cst, re.M)
              if not m.group(0).strip().startswith(("Comment", "DocComment"))]
    print(f"{path.rsplit('/', 1)[-1]}\t{lines} lines\t{len(leaves)} tokens")
```

```bash
sed -n 346,353p crates/tuo-stdlib/src/std/chacha.tuo > quarter_round.cur.tuo
sed -n 928,937p crates/tuo-stdlib/src/std/crypto.tuo > base64_encode.cur.tuo
sed -n 1393,1402p examples/postgres-auth/src/std_crypto.tuo > md5.cur.tuo
sed -n 835,850p examples/postgres-auth/src/std_crypto.tuo > sha256.cur.tuo
# the four *.table.tuo files hold the rewrites shown below
python3 measure.py target/debug/tuo *.cur.tuo *.table.tuo
```

| Spec | Current lines | Table lines | Current tokens | Table tokens | Tokens saved |
|---|---|---|---|---|---|
| `quarter_round` | 6 | 9 | 68 | 47 | 31% |
| `base64_encode` | 9 | 12 | 130 | 61 | 53% |
| `md5` | 8 | 10 | 79 | 50 | 37% |
| `sha256` | 13 | 16 | 118 | 104 | 12% |
| **total** | **36** | **47** | **395** | **262** | **34%** |

**The rewrites.**

```tuo
spec quarter_round {
    // RFC 8439 §2.1.1: the published (a, b, c, d) outputs for the published
    // inputs. 0xea2a92f4, 0xcb1cf8ce, 0x4581472e, 0x5881c4bb.
    given word: Int, expected: Int in {
        0, 3928658676;
        1, 3407673550;
        2, 1166100270;
        3, 1484899515;
    }
    then quarter_round(286331153, 16909060, 2609737539, 19088743, word) == expected;
}
```

```tuo
spec base64_encode {
    // RFC 4648 section 10 vectors.
    given input: Str, expected: Str in {
        "", "";
        "f", "Zg==";
        "fo", "Zm8=";
        "foo", "Zm9v";
        "foob", "Zm9vYg==";
        "fooba", "Zm9vYmE=";
        "foobar", "Zm9vYmFy";
    }
    then std::string::as_str(base64_encode(bytes_of_str(input))) == expected;
}
```

```tuo
spec md5 {
    // RFC 1321 appendix A.5's published test suite, in full. These are the
    // RFC's own vectors, not this implementation's output.
    given input: Str, expected: Str in {
        "", "d41d8cd98f00b204e9800998ecf8427e";
        "a", "0cc175b9c0f1b6a831c399e269772661";
        "abc", "900150983cd24fb0d6963f7d28e17f72";
        "message digest", "f96b697d7cb7938d525a2f31aaf161d0";
        "abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b";
    }
    then std::string::as_str(md5(input)) == expected;
}
```

`sha256` mixes four vectors with three structural checks. A `then` in a table
spec runs once per row, so the structural checks move to a second
`spec sha256`. ADR-0002 allows several specs on one function.

```tuo
spec sha256 {
    // FIPS 180-4 published vectors.
    given input: Str, expected: Str in {
        "abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        "", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
        // A two-block input, so the compression loop really iterates.
        "abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1";
    }
    then std::string::as_str(sha256(input)) == expected;
}

spec sha256 {
    // The digest is 32 bytes, hence 64 hex characters.
    then std::str::len(std::string::as_str(sha256("abc"))) == 64;
    then std::array::len(sha256_bytes("abc")) == 32;
    then std::array::get(sha256_bytes("abc"), 0) == 186;
}
```

**What it shows.** A table saves a third of the tokens when every row repeats
the same call (31% to 53%). It saves 12% when the spec also has non-tabular
checks. It costs three lines per spec: the column line, the closing brace, and
in `sha256` a second spec header. So it shortens what is typed, not what is
read. Two costs do not show in the counts. A failing row would need its own
location in the report: today a failure names the `then` and prints the
concrete call with expected and actual (probe P9), while a table `then` prints
`expected` and `input`. And no model in E2 wrote anything table-like, apart
from the conditional `then … when n == 15`.

### E4: compiler probes

Each probe is a complete file, run with `tuo check <file>` and `tuo spec <file>`
and, where noted, `tuo fmt --check <file>`. Probes P1 to P9 and P13 start with
this function:

```tuo
fn add(take a: Int, take b: Int) -> Int {
    a + b
}
```

| # | Probe | `check` | `spec` | Observed |
|---|---|---|---|---|
| P1 | `assert` and `given`/`when`/`then` mixed in one spec | exit 0 | exit 0 | `ok add`; `fmt --check` exit 0 |
| P2 | `given` with `= value` | exit 0 | exit 0 | runs; `given a: Int = 2` behaves as `let a: Int = 2` |
| P3 | `given` without a value | exit 0 | **exit 1** | `error[M0004]: … reads _0 which is not initialized on every path`, then `error: cannot run specs: the program has front-end errors` |
| P4 | `when let`, `when var`, and `when` with an assignment | exit 0 | exit 0 | `ok add` |
| P5 | bare `let`, `var` and an assignment in a spec | exit 0 | exit 0 | `ok add` |
| P6 | identifier name and string name | exit 0 | exit 0 | `ok add`, `ok a free-standing spec` |
| P7 | identifier name with no such function | exit 1 | exit 1 | `error[R0002]: cannot find `subtract` in this scope`, help: use a string name for a free-standing spec |
| P8 | `fmt` on every accepted form | — | — | `fmt --check` exits 0 on P1, P2, P3, P5 and P6 as written; on the unformatted P8 input it exits 1 (`would reformat`), `fmt` gives the layout shown, and a second `fmt --check` exits 0 |
| P9 | a false `then` and a false `assert` | exit 0 | exit 1 | the same report, except the word: `then failed: add(2, 3) == 6` versus `assert failed: add(2, 3) == 6`, each with `expected: 6I64`, `actual: 5I64` |
| P10 | attribute form `#[spec] fn …` | exit 1 | exit 1 | `error[P0002]: malformed item: skipped 2 token(s) starting with `#``, and again for `spec`; `fmt` rewrites `#[spec]` as `#[` and `spec]` on two lines |
| P11 | attribute form `#[test] fn …` | exit 1 | exit 1 | `error[T0021]: unknown attribute `test``, help: the only attribute in v0 is `#[constant_time]` |
| P12 | table form `given … in { rows }` | exit 1 | exit 1 | three `P0002`s: `skipped 19 token(s) starting with `given``, the second row, and `malformed item … starting with `then``; `fmt` dedents the rows and the `then` |
| P13 | `when` assigning to a valueless `given` | exit 1 | exit 1 | `error[O0004]: cannot assign to `a`: it is a `let` binding`, help: `declare it `var a`` (`given` has no `var` spelling) |
| P14 | `assert` with a message argument | exit 1 | exit 1 | `error[P0002]: malformed statement: skipped 11 token(s) starting with `assert`` |
| P15 | conditional `then … when <cond>` | exit 1 | exit 1 | `error[P0002]: malformed statement: skipped 13 token(s) starting with `then`` |
| P16 | `then` on a non-`Bool` | exit 1 | exit 1 | `error[T0001]: mismatched types`, `expected `Bool`, found `I64`` |

The probe sources, after the `add` function where one is used:

```tuo
// P1
spec add {
    assert add(1, 2) == 3;
    given a: Int = 2, b: Int = 3;
    when let s = add(a, b);
    then s == 5;
}
```

```tuo
// P2 and P4
spec add {
    given a: Int = 2;
    when let s = add(a, 1);
    when var t = add(a, 2);
    when t = t + 1;
    then s == 3;
    then t == 5;
}
```

```tuo
// P3: the example of Constitution §27, grammar (I), syntax.md and the cheat sheet
spec "add is commutative" {
    given a: Int, b: Int;
    when let s1 = add(a, b);
    when let s2 = add(b, a);
    then s1 == s2;
}
```

```tuo
// P5
spec add {
    let s = add(2, 3);
    var t = s;
    t = t + 1;
    then s == 5;
    then t == 6;
}
```

```tuo
// P6
spec add {
    then add(2, 3) == 5;
}

spec "a free-standing spec" {
    then add(2, 3) == add(3, 2);
}
```

```tuo
// P7, with no function at all
spec subtract {
    then 1 == 1;
}
```

```tuo
// P8, input
spec add{
  assert add(1,2)==3;
      given a:Int=2,b:Int=3;
  when let s=add(a,b);
    when var t =  s;
  let u = s;
    then s==5;
}
```

```tuo
// P8, after `tuo fmt`
spec add {
    assert add(1, 2) == 3;
    given a: Int = 2, b: Int = 3;
    when let s = add(a, b);
    when var t = s;
    let u = s;
    then s == 5;
}
```

```tuo
// P9, two files
spec add {
    then add(2, 3) == 6;
}

spec add {
    assert add(2, 3) == 6;
}
```

```tuo
// P10 (P11 is the same with #[test])
#[spec]
fn add_spec() -> Bool {
    add(2, 3) == 5
}
```

```tuo
// P12
spec add {
    given a: Int, b: Int, sum: Int in {
        1, 2, 3;
        2, 3, 5;
    }
    then add(a, b) == sum;
}
```

```tuo
// P13
spec add {
    given a: Int;
    when a = 2;
    then add(a, 3) == 5;
}
```

```tuo
// P14
spec add {
    assert add(2, 3) == 5, "two plus three";
}
```

```tuo
// P15
spec "conditional then" {
    given n: Int;
    then add(n, 1) == 2 when n == 1;
}
```

```tuo
// P16
spec add {
    then add(2, 3);
}
```

**What it shows.**

- **`assert` is `then` under another word.** Both type-check as `Bool` and
  produce the same report (P9). The grammar and the formatter treat them
  alike (P1, P8).
- **`given` with a value is `let` with a type** (P2, P5). **Without a value it
  checks but cannot run** (P3). §27's "for the covered inputs" has no input
  source behind it. Nothing generates values for an unbound `given`, so the
  MIR verifier refuses the read. The example that §27, grammar (I),
  `syntax.md` and `tuonelang-cheat-sheet.txt` all show is this case: it passes
  `tuo check` and fails `tuo spec` and `tuo verify`.
- **`when let`, `when var` and `when e` are `let`, `var` and `e;`** (P4, P5).
- **The attribute and table forms are parse errors today** (P10 to P12), so
  either one would be new syntax. `#[test]` is caught precisely by `T0021`.
  `#[spec]` is not, because `spec` is a keyword.
- **The formatter is canonical on every accepted form** (P8). On the
  unaccepted forms it reproduces the malformed text without indentation
  (P10, P12).

## Decision (recommended)

**Freeze option (e): a spec is `spec <name> { … }`, and its body is ordinary
`let`/`var`/expression statements plus `then <Bool>;` conditions. Drop
`assert`, `given` and `when` from the spec grammar, and keep all three as
reserved keywords. Keep both kinds of name. Adopt neither the attribute form
nor the table form now.**

```ebnf
spec_item      = "spec", spec_name, "{", { spec_statement }, "}" ;   (* [FROZEN §27, ADR-0044] *)
spec_name      = IDENT | STRING_LITERAL ;
spec_statement = then_clause | let_statement | var_statement | expression_statement ;
then_clause    = "then", expression, ";" ;
```

Why, tied to the evidence:

1. **`then` is the form everything uses.** It is all 3,573 shipped conditions
   (E1) and 1,502 of the 1,537 statements models wrote in specs (E2).
   Freezing it changes nothing for any shipped spec.
2. **`assert` is a second spelling of `then`.** It is identical in type and
   report (P9) and absent from every shipped spec (E1) and every model output
   (E2). The brief already calls its syntax skeleton "the one spelling of each
   construct". The E2 null result means no measurement argues for keeping it.
3. **`given` and `when` add no meaning, and `given` promises one that does not
   exist.** With a value, `given` is `let` (P2). Without one it cannot run (P3),
   and no input generator stands behind §27's "covered inputs". The only
   statement-shape failures in ten runs come from models taking that promise
   at face value (E2: the conditional `then … when`, filling a `given` with
   `when x = …`, and an unbound `given`). The compiler's own help for the
   second case is wrong for a `given` (P13). `when` duplicates `let`, `var`
   and `e;` (P4, P5), and shipped code already prefers those 148 to 22 (E1).
4. **Two names stay.** Both are used (136 string, 894 identifier, E1), and
   ADR-0002's attachment rule depends on the difference.
5. **The table form is deferred, not rejected.** It saves 34% of tokens on
   vector specs (E3), but it adds lines and needs per-row failure reporting
   and a formatter layout. The runs show no demand for it (E2, null result).
   It is purely additive: `given … in {` is a parse error today (P12), so a
   later ADR can add it without breaking anything. Keeping `given` reserved
   keeps that word free for it.
6. **The attribute form is rejected.** It would make a spec a function, which
   ADR-0002 rules out: spec names bind nothing and specs never ship. It would
   also turn the closed attribute set (`T0021`) into a second way to declare a
   spec. No model wrote it (E2: zero `#[test]`).

A spec that starts a statement with `assert`, `given` or `when` gets a
dedicated parse error with a machine-applicable fix:

- `assert e;` becomes `then e;`
- `given x: T = v;` becomes `let x: T = v;`
- `when let …;` becomes `let …;`, and `when e;` becomes `e;`

A `given` with no value has no mechanical fix. Its error says that a spec
binds concrete values.

## Consequences

This recommendation **changes accepted syntax**: programs that use `assert`,
`given` or `when` in a spec stop parsing. No program in the four shipped areas
uses `assert` or `given`. Eleven specs use `when` (E1), and the follow-up
rewrites them mechanically.

- **`grammar.ebnf`.** Section (I) loses its `[EXPERIMENTAL §27, Q-0001]` tag
  and the per-production `[EXPERIMENTAL §27]` tags on `spec_item` and
  `assert_clause`, and becomes `[FROZEN §27, ADR-0044]`. `spec_statement`
  shrinks to the four alternatives above. `given_clause`, `given_binding`,
  `when_clause`, `let_statement_inner` (used only by `when_clause`) and
  `assert_clause` are deleted. The section comment's two-style example becomes
  a single `then` example. The keyword-list comment on `"assert"` stops
  pointing at a spec form, and `given`/`when`/`assert` are listed as reserved
  and unused. **The changelog at the top gains an entry.** This is the first
  entry that removes productions. No token is added or removed, because the
  keywords stay reserved. But previously valid programs stop parsing, so the
  recommendation is to move `GRAMMAR-VERSION` from 0.3 to 0.4. No `[FROZEN]`
  production changed (section (I) was experimental), so `EDITION` stays 2024
  and no edition bump is owed under §30.
- **`RELEASE-0.1-GATE.md` G1.** It stays MET. Its prose records the 0.3 → 0.4
  move, and `GATE_GRAMMAR_VERSION` in `crates/tuo-cli/tests/release_gate.rs`
  moves with the marker, as the test requires.
- **`syntax.md`.** `## Specifications (spec)` drops "Two statement styles
  coexist" and the `Experimental` wording, and shows one example.
- **`lexical-grammar.md`.** The `assert` bullet (keyword list notes) says the
  word is reserved and unused since ADR-0044. `given` and `when` get the same
  note. The keyword table itself is unchanged.
- **`CONSTITUTION.md` §27 and ADR-0002.** §27's example uses an unbound
  `given` (P3) and must change. Its bullet "`given` introduces inputs; `when`
  performs steps/bindings" becomes "ordinary statements bind values". Its
  Status line no longer calls the surface syntax Experimental. ADR-0002's
  "Allowed assertions" section names `assert`, `given` and `when`. It gets a
  note that ADR-0044 removed them, and ADR-0002 is not superseded. None of the
  frozen semantics change: execution on shared MIR, purity, determinism,
  addressability, naming and attachment.
- **The formatter (`tuo-fmt`).** Its `given`/`when`/`assert` layouts go, and
  its spec golden files (`tests/fmt/fixtures/specs.tuo`,
  `tests/fmt/golden/specs.tuo`, `showcase.tuo`, `large.tuo`) are rewritten.
  The canonical form of `then` and of ordinary statements is unchanged (P8).
- **The cheat sheet.** `crates/tuo-cli/src/cheatsheet.rs` replaces the
  `given`/`when` example with a `let` step, and `tuonelang-cheat-sheet.txt` is
  regenerated with `tuo cheatsheet`. The drift test then passes again. This is
  the change models see.
- **`corpus/`.** Nothing changes. All five corpus specs are `then`-only (E1).
- **Elsewhere.** The 11 specs with `when` in `examples/postgres-auth`,
  `examples/postgres-client` and `crates/tuo-stdlib/src/std/crypto.tuo` drop
  the word. `benchmarks/compiler/parser/clean.tuo` uses `given`/`when` and is
  rewritten. The parser, AST, HIR, type, ownership and MIR code that handles
  `GivenClause`/`WhenClause`/`AssertClause` loses those cases.

### Benchmark plan

The predictions are fixed before implementation.

1. **Rescore.** Run `tuo bench report` over the ten committed runs with the
   changed compiler. The replies were written against the old brief, so this
   measures only what removal breaks. Prediction: only the 10 turns that use
   `given`/`when` (all qwen3:4b primed: `boxed-list`, `count-byte`,
   `grade-report`, `rpn-calculator`, `fizzbuzz-code`) change verdict. At most
   one of them changes from pass to fail (`core/qwen3-4b-after-primed.json
   count-byte turn 0`), which is SpecPass@1 −1 run of 55 on that run file and
   no change on the other nine.
2. **Fresh runs.** Use `tasks/core-tasks.json` (53 tasks, 55 runs), primed,
   with the settings in `results/README.md`: temperature 0, seed 7, up to two
   repair turns, gemma4 with `--reasoning-effort none` and qwen3:4b with
   `--max-tokens 8192`. There are two variants, both run fresh. **A** is the
   compiler and brief at the commit the change branches from. **B** is that
   commit plus the change, with the regenerated brief. A and B therefore differ
   only by this ADR. The committed `gemma4-after-primed.json` and
   `qwen3-4b-after-primed.json` are not used as A: they were recorded on the
   earlier ADR-0038 compiler and brief, so a comparison with them would mix in
   every change made since. Give extra attention to the tasks whose prompt
   carries a spec (`spec-first-clamp`, `spec-first-gcd`, `repair-off-by-one`)
   and to the five tasks above where a model used `given`/`when`.
3. **Metrics.** Parse@1, Check@1, SpecPass@1 and Repair@1 from
   `tuo bench report`, plus the E2 classifier's counts for each run: turns
   with an error in a model-written spec, and the statement-shape rows.
4. **What changes the answer.** The rule is decided on each model's
   SpecPass@1 and Check@1, and it covers every result:
   - **Accept B** if, on both models, both metrics are no more than **1 run
     of 55 (1.8 points)** below A. That is the noise floor
     `results/README.md` states.
   - **Reject B** if either model loses 2 or more runs on either metric,
     whatever the E2 classifier says the cause is. If the classifier
     attributes the lost runs to spec statements (a parse error at a dropped
     keyword, or a new statement shape), the cause is the change itself. If
     it does not, the loss is still outside the noise floor, so B is not
     accepted on this evidence.

   On rejection the answer becomes the fallback, the narrower freeze: drop
   `assert` only, and keep `given x: T = v` (with a value required) and
   `when`. The fallback changes accepted syntax only for `assert`, which no
   model wrote (E2).

## Follow-up on approval

The exact edits once the author accepts:

1. `specification/open-questions.md`: set Q-0001's status to
   `- **Status:** resolved (→ [ADR-0044](adr/ADR-0044-spec-surface-syntax.md))`.
2. This ADR: `- **Status:** accepted`. In `specification/adr/README.md`, the
   ADR-0044 row's status becomes `accepted`.
3. `specification/grammar.ebnf`: remove `[EXPERIMENTAL §27, Q-0001]` from
   section (I)'s header and `[EXPERIMENTAL §27]` from `spec_item` and
   `assert_clause`, and tag the section `[FROZEN §27, ADR-0044]`. Replace
   `spec_statement` with
   `then_clause | let_statement | var_statement | expression_statement`.
   Delete `given_clause`, `given_binding`, `when_clause`,
   `let_statement_inner` and `assert_clause`. Rewrite the section comment's
   example. Update the keyword-list comment for `assert`, `given` and `when`.
   Add the changelog entry, and move `GRAMMAR-VERSION` to 0.4.
4. `crates/tuo-cli/tests/release_gate.rs`: `GATE_GRAMMAR_VERSION = "0.4"`.
   `specification/RELEASE-0.1-GATE.md` G1: record the move.
5. `specification/syntax.md`, `specification/lexical-grammar.md`,
   `specification/CONSTITUTION.md` §27 and a note in ADR-0002, as listed
   under Consequences.
6. The parser (`tuo-parser` `grammar.rs`, `handwritten.rs`, `stream.rs`): the
   three keywords at spec-statement position produce the dedicated diagnostic
   with its fix. `tuo-syntax`, `tuo-ast`, `tuo-hir`, `tuo-resolve`,
   `tuo-types`, `tuo-ownership` and `tuo-mir` lose the `Given`/`When`/`Assert`
   cases.
7. The formatter (`tuo-fmt` `engine.rs`) and its spec goldens.
8. The cheat sheet: `crates/tuo-cli/src/cheatsheet.rs`, then regenerate
   `tuonelang-cheat-sheet.txt`.
9. Sources: drop `when` from the 11 shipped specs that use it. Rewrite
   `benchmarks/compiler/parser/clean.tuo`. Turn the parser fixtures
   `tests/parser/fixtures/valid/116`, `117`, `120`, `121` and `122` into
   invalid fixtures that pin the new diagnostic and its fix. Rewrite the other
   `tests/` fixtures that use the three words (19 files in all, E1's method).
   No `corpus/` change.
10. `REFERENCE.md` and `crates/tuo-bench/src/tokenizer/adapters.rs`, which
    quote the `"add is commutative"` example.
11. The benchmark plan's runs, recorded under `benchmarks/llm/codegen/results/`
    with a README entry.
