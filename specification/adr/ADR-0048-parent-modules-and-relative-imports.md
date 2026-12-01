# ADR-0048: Parent modules and relative imports — the `module` declaration names the module, and paths stay absolute

- **Status:** proposed
- **Date:** 2026-12-01

## Context

Q-0008 in `open-questions.md` asks two things: what the parent-module file of
a directory is called (`mod.tuo` or something else), and whether import paths
gain the relative prefixes `super` and `self`. It blocks finalizing the module
design in `tuo-resolve`.

The Constitution answers both provisionally:

- **§6 Modules:** "Each `.tuo` file is a **module**; the module's name is the
  file stem. A directory with a `mod.tuo` file forms a parent module whose
  submodules are the other files/directories beside it." The status is
  Frozen for "file = module" and private-by-default, and **Experimental** for
  the directory/`mod.tuo` convention ("the exact parent-module filename may
  change").
- **§7 Imports:** "All paths are absolute from a package root or the current
  package; there are no relative `super`/`self` path prefixes in v0 (a module
  refers to a sibling by its package-qualified path)." Absolute-only is
  **Experimental** ("relative paths may be added if ergonomics demand").
- **§29 Package naming:** the package is "the root of an absolute module
  path", and "the package name is also the default root module name".

`grammar.ebnf` agrees with §7: `path` is "absolute, no super/self prefix", and
`path_segment = IDENT`. It describes the header `module_decl = "module", path,
";"` as optional, and says that "when present, [it] only names the file's own
module for documentation/tooling".

**The implementation does not do what §6 says.** The compiler never looks at
a file's name or directory. In `tuo-resolve`, `collect_file` takes a module's
path only from the file's `module a::b;` declaration. A file without one joins
the unnamed root module, and `ensure_module` creates any missing prefix
modules. In `tuo-package`, `load_modules` reads every `.tuo` file under the
module root at any depth and gives `mod.tuo` no special treatment. The file
name ends up only in the source's display name and the package checksum. So
the declaration that `grammar.ebnf` calls documentation is in fact the only
thing that names a module, and the file stem that §6 says names it has no
effect. The probes below show this. Any answer to Q-0008 has to start from
it: the question "which file is the parent?" assumes files are named by
location, and today they are not.

### What the compiler does today

Probed against commit `07c4fb5` (`origin/main`, 2026-12-01) on macOS arm64,
with the `tuo` debug binary built from that commit (`cargo build -p tuo-cli`).
Every probe is a package `p` with this manifest:

```toml
[package]
name = "p"
version = "0.1.0"
edition = "2024"

[modules]
root = "src"

[dependencies]
```

The commands, per engine, run in the package directory:

- check: `tuo check`
- interpreter (spec engine): `tuo test` and `tuo verify`. `tuo spec` needs
  file arguments and has no package mode.
- Cranelift: `tuo run; echo $?`
- LLVM: `tuo run --release; echo $?`

Most probes share two files. `MAIN` imports `area` by its package-qualified
path:

```tuo
module p;

import p::shapes::area;

fn main() -> Int {
    area(3, 3)
}

spec main {
    then main() == 9;
}
```

`SHAPES` declares `p::shapes`:

```tuo
module p::shapes;

pub fn area(take w: Int, take h: Int) -> Int {
    w * h
}
```

Where a probe gives `circle.tuo`, it is:

```tuo
module p::shapes::circle;

pub fn diameter(take r: Int) -> Int {
    2 * r
}
```

No probe crashed or hung, and no two engines disagreed. Wherever `check`
accepted a program, `tuo run` and `tuo run --release` exited with the same
status and the spec engine passed its spec.

#### (i) A subdirectory under the module root

| Probe | Files under `src/` | check | spec engine (`test`, `verify`) | Cranelift | LLVM |
|---|---|---|---|---|---|
| 1a, with `mod.tuo` | `main.tuo` = MAIN, `shapes/mod.tuo` = SHAPES, `shapes/circle.tuo` | exit 0 | `ok main (p/main.tuo:9:1)`, 1 passed | 9 | 9 |
| 1b, no `mod.tuo` | `main.tuo` = MAIN, `shapes/area.tuo` = SHAPES | exit 0 | 1 passed | 9 | 9 |
| 1c, `shapes.tuo` beside `shapes/` | `main.tuo` = MAIN, `shapes.tuo` = SHAPES, `shapes/circle.tuo` | exit 0 | 1 passed | 9 | 9 |
| 1d, no parent file at all | `main.tuo` imports `p::shapes::circle::diameter` and returns `diameter(4)`, `shapes/circle.tuo` | exit 0 | 0 specs | 8 | 8 |

The same 1a files in file mode (`tuo check|spec|run|run --release
src/main.tuo src/shapes/mod.tuo src/shapes/circle.tuo`) give the same results:
exit 0, `ok main (src/main.tuo:9:1)`, 9 and 9.

What each part does:

- **Which files the loader reads.** Every `.tuo` file under the module root,
  at any depth. Other files are ignored. The files are sorted by path, and
  paths compare component by component, so a directory `geo/` sorts before a
  `geo.tuo` beside it.
- **Each file's `ModuleSource` name.** `<package>/<path under the module
  root>`: `p/main.tuo`, `p/shapes/mod.tuo`, `p/shapes/circle.tuo`. This is
  the name diagnostics and spec reports print (`p/main.tuo:9:1` above).
  `crates/tuo-package/tests/resolve.rs` pins the list for a nested layout
  containing a `mod.tuo` and a `geo.tuo` beside `geo/`:
  `p/geo/line.tuo`, `p/geo.tuo`, `p/lib.tuo`, `p/shapes/circle.tuo`,
  `p/shapes/mod.tuo`. The doc comment on `ModuleSource::name` gives
  `"util/src/lib.tuo"` as its example, which is wrong; see Known defects.
- **Each file's module path.** The path comes from the file's `module`
  declaration: `p`, `p::shapes`, `p::shapes::circle`. The file name and
  directory play no part. In 1d there is no file for `p::shapes`, and the
  resolver creates it as an empty prefix module.
- **Whether one file can import from another, and by what path.** Yes, by
  the declared, package-qualified path (`import p::shapes::area;`,
  `import p::shapes::circle::diameter;`), from any file to any other.

#### (ii) `mod.tuo` compared with another name

Probe 2 puts SHAPES at `src/elsewhere/mod.tuo`, a directory whose name
matches nothing, beside `src/main.tuo` = MAIN. It behaves exactly like 1a and
1b: check exit 0, 1 spec passed, 9 on both backends. In 1a, 1b, 1c and 2 the
same `module p::shapes;` file sits at `shapes/mod.tuo`, `shapes/area.tuo`,
`shapes.tuo` and `elsewhere/mod.tuo`, with identical results.
`resolve.rs`'s `module_layout_mod_tuo_is_loaded_like_any_other_file` shows
that the loader treats `mod.tuo` and `area.tuo` the same way. Nothing
anywhere treats `mod.tuo` specially.

#### (iii) A subdirectory file with no `module` declaration

It joins the **unnamed root module**, whose path is empty. That module is not
`p`.

Probe 3a: `src/main.tuo` declares `module p;` and calls `area(3, 3)`, and
`src/shapes/mod.tuo` holds `area` with no `module` line. Every engine stops
at check:

```
error[R0002]: cannot find `area` in this scope
 --> p/main.tuo:4:5
  |
4 |     area(3, 3)
  |     ^^^^ not found
  = actual: `area`
```

With `import p::shapes::area;` (MAIN) instead:

```
error[R0003]: unresolved import: no module `shapes` in `p`
 --> p/main.tuo:3:11
  |
3 | import p::shapes::area;
  |           ^^^^^^ no such module
  = actual: `shapes`
```

That is followed by `R0002` for `area`. Each `tuo run`, `run --release`,
`test` and `verify` prints the same diagnostics and then "the program has
front-end errors", exit 1.

Probe 3b: neither file declares a module. Both join the unnamed root module,
so `main` calls `area` unqualified: check exit 0, 1 spec passed, 9 on both
backends.

§29 says "the package name is also the default root module name". The
compiler doesn't do this: an undeclared file in package `p` is not in `p`.

#### (iv) The same name defined in two files

Probe 4a, **different declared modules**. `src/main.tuo`:

```tuo
module p;

pub fn area(take w: Int, take h: Int) -> Int {
    w + h
}

fn main() -> Int {
    area(3, 3) + p::shapes::area(3, 3)
}
```

`src/shapes/mod.tuo` = SHAPES. The two `area`s coexist: check exit 0,
Cranelift 15 and LLVM 15 (6 + 9).

Probe 4b, **the same declared module**. `src/shapes/mod.tuo` also declares
`module p;` and defines `area` (as `w * h`). The two files share one module
scope, and every engine stops at:

```
error[R0001]: the name `area` is defined multiple times
 --> p/shapes/mod.tuo:3:8
  |
3 | pub fn area(take w: Int, take h: Int) -> Int {
  |        ^^^^ redefined here
 --> p/main.tuo:3:8
  |
3 | pub fn area(take w: Int, take h: Int) -> Int {
  |        ---- first defined here
  = actual: `area`
```

So "file = module", which §6 marks Frozen, is not what the compiler does
either: two files that declare the same path are **one** module. The
resolver documents this ("Files of the same declared `module` path share one
module scope"). No package in the repo has two files declaring one path (see
the survey).

A related probe, 4c: `src/shapes/mod.tuo` declares `module other;` inside
package `p`, and `main` imports `other::area`. It is accepted: check exit 0,
9 on both backends. A package may declare modules outside its own name,
although §29 calls the package the root of an absolute path. The repo's own
examples rely on this (see the survey).

#### (v) `super` and `self` in an import path

Each probe is `src/main.tuo`:

```tuo
module p;

import <path>;

fn main() -> Int {
    area(3, 3)
}
```

with SHAPES at `src/shapes/mod.tuo`, run through `tuo check`. All four exit 1.

`import super::shapes::area;`:

```
error[R0003]: unresolved import: module `super` does not exist
 --> p/main.tuo:3:8
  |
3 | import super::shapes::area;
  |        ^^^^^ no such module
  = actual: `super`
```

`import p::super::area;`:

```
error[R0003]: unresolved import: no module `super` in `p`
 --> p/main.tuo:3:11
  |
3 | import p::super::area;
  |           ^^^^^ no such module
  = actual: `super`
```

`import self::shapes::area;`:

```
error[P0002]: malformed item: skipped 7 token(s) starting with `import`
 --> p/main.tuo:3:1
  |
3 | import self::shapes::area;
  | ^^^^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued
```

`import p::self::area;`:

```
error[P0002]: malformed item: skipped 7 token(s) starting with `import`
 --> p/main.tuo:3:1
  |
3 | import p::self::area;
  | ^^^^^^ skipped during error recovery
  = note: the parser resynchronized at the next `;`, `}`, or item keyword and continued
```

Each is followed by ``error[R0002]: cannot find `area` in this scope`` at
`p/main.tuo:6:5`.

The two prefixes are reported differently because they are lexed
differently. `super` is an ordinary identifier, so the path parses, and the
resolver looks for a module named `super`. Its `R0003` is spanned on `super`
and names it, and it is correct as far as it goes. `self` is a reserved word
(`KwSelfValue` in `tuo-lexer`, and `"self" | "Self"` in the grammar), so the
path parser stops at it and the whole item is discarded by error recovery.
The `P0002` is spanned on `import` and does not mention `self`. That
diagnostic is a defect (#445).

**None of the four diagnostics tells the reader that relative paths do not
exist in tuonelang, or suggests the package-qualified spelling.** For `super`
that is a missing hint and a cost of the current design. For `self` it is
part of the defect.

`crates/tuo-cli/tests/module_layout.rs` pins the outcomes that are correct
today. Those are 1a, 1c with a variant of probe 2, the `super` `R0003`, the
rejection of `self` (not its text), and 4a and 4b.

#### The repo's own packages

Every `tdg.toml` outside `target/`
(`find . -name tdg.toml -not -path './target/*'`), its files under `src/`,
each file's `module` declaration, and its `import` lines:

| Package | Files: declared module | Imports |
|---|---|---|
| `examples/cli-stats` (`cli_stats`) | `main.tuo`: `cli_stats`; `std_io.tuo`: `std::io` | `import std::io;` |
| `examples/concurrent-worker` | `main.tuo`: `concurrent_worker` | none |
| `examples/data-pipeline` | `main.tuo`: `data_pipeline` | none |
| `examples/file-report` | `main.tuo`: `file_report` | none |
| `examples/gguf-reader` (`gguf_reader`) | `main.tuo`: `gguf_reader`; `cross_check.tuo`: `cross_check`; `std_str.tuo`: `std::str` | `import std::str;` (main), `import gguf_reader;` (cross_check) |
| `examples/http-service` | `main.tuo`: `http_service` | none |
| `examples/log-analytics` | `main.tuo`: `log_analytics` | none |
| `examples/postgres-auth` | `main.tuo`: `postgres_auth`; `std_bits.tuo`: `std::bits`; `std_crypto.tuo`: `std::crypto`; `std_ct.tuo`: `std::ct`; `std_str.tuo`: `std::str` | `import std::crypto;`, `import std::str;` |
| `examples/postgres-client` | the same five-file layout as `postgres-auth`, `main.tuo`: `postgres_client` | the same |
| `examples/router` | `main.tuo`: `router` | none |
| `examples/workspace/app` | `main.tuo`: `app` | `import geometry::Point;`, `geometry::point`, `geometry::manhattan`, `geometry::dist_floor`, `import numeric::max;` |
| `examples/workspace/geometry` | `lib.tuo`: `geometry` | `import numeric::abs;`, `numeric::max`, `numeric::isqrt` |
| `examples/workspace/numeric` | `lib.tuo`: `numeric` | none |

- No package has a subdirectory under its module root, and none has a
  `mod.tuo`. Every file declares its module.
- Every entry file is `main.tuo` or `lib.tuo` and declares the package's
  name. Under §6's literal "the module's name is the file stem", all 13 would
  be modules `main` or `lib`.
- Ten files declare a module path that differs from their stem: the vendored
  standard-library copies `std_io.tuo`, `std_str.tuo` (three packages),
  `std_bits.tuo`, `std_crypto.tuo` and `std_ct.tuo` (two each), all of which
  declare `std::<name>`.
- Those ten files and `cross_check.tuo` (eleven in all) declare a path that
  is not rooted at their package's name.
- Every import is package-qualified and absolute. There is no `super`,
  `self` or `crate`.
- The vendored copies are kept deliberately. `dogfood_examples.rs` pins
  `cli-stats/src/std_io.tuo` byte-equal to the catalog's `std::io`. Since
  ADR-0038 the host loads the standard-library modules a program names, and
  at least `cli-stats`'s copy is no longer needed to compile: a copy of
  `cli-stats` with `src/std_io.tuo` deleted still passes `tuo check` and
  exits 18 under `tuo run`, its documented exit. The other copies were not
  probed this way.

The standard library, `crates/tuo-stdlib/src/std/`, is flat: 24 files,
`bignum.tuo` to `x25519.tuo`. Each declares `module std::<stem>;`, so here
the stem and the declaration agree. No file has an `import` line. Code that
uses another module calls it by its full path, as in `std::ct::bytes_eq(…)`.
Running `grep -rhE '^\s*[^/ ].*std::[a-z0-9_]+::[a-z_0-9]+\(' crates/tuo-stdlib/src/std/*.tuo | wc -l`
counts 2,400 such lines.

#### What models wrote in the committed benchmark runs

The files searched:

- `benchmarks/llm/codegen/results/*.json` (3 runs);
- `benchmarks/llm/codegen/results/core/*.json` (7 runs);
- `benchmarks/llm/results/example-run.json`;
- `training/live/*/run.json` (3 runs).

Also searched, because each `training/live/<run>/run.json` describes the
sources kept beside it: `training/live/*/*/*.tuo` (324 files).

A model output is one `turns[].output` string of a `tuo bench run` file, one
per turn, repair turns included. The search was this script, run from the
repo root with `python3 -I`:

```python
import glob, json, re
P = {"super::": r"super::", "self::": r"self::", "crate::": r"crate::",
     "mod <ident>;": r"\bmod\s+[A-Za-z_]\w*\s*;", "mod.tuo": r"mod\.tuo",
     "use (import position)": r"^\s*(pub\s+)?use\s",
     "import": r"^\s*(pub\s+)?import\s", "module decl": r"^\s*module\s+[A-Za-z_][\w:]*\s*;"}
P = {k: re.compile(v, re.M) for k, v in P.items()}
files = sorted(glob.glob("benchmarks/llm/codegen/results/*.json")
               + glob.glob("benchmarks/llm/codegen/results/core/*.json")) \
        + ["benchmarks/llm/results/example-run.json"] + sorted(glob.glob("training/live/*/run.json"))
for f in files:
    outs = [t["output"] for r in json.load(open(f)).get("runs", []) for t in r["turns"]]
    multi = sum(1 for o in outs if len(P["module decl"].findall(o)) > 1)
    print(f, len(outs), multi, {k: (sum(1 for o in outs if p.search(o)),
                                    sum(len(p.findall(o)) for o in outs)) for k, p in P.items()})
```

The same patterns were applied to the text of each
`training/live/*/*/*.tuo` file.

| File | Outputs | > 1 `module` | `super::` | `self::` | `crate::` | `mod x;` | `mod.tuo` | `use` | outputs with `import` (lines) | outputs with a `module` line |
|---|---|---|---|---|---|---|---|---|---|---|
| `codegen/results/qwen3-4b-plain.json` | 12 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 (0) | 0 |
| `codegen/results/qwen3-4b-plain-feedback-v1.json` | 12 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 (0) | 0 |
| `codegen/results/qwen3-4b-primed.json` | 4 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 (0) | 4 |
| `core/gemma4-before-plain.json` | 145 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 (3) | 20 |
| `core/gemma4-after-plain.json` | 145 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 (3) | 20 |
| `core/gemma4-before-primed.json` | 131 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 73 (111) | 128 |
| `core/gemma4-after-primed.json` | 120 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 53 (108) | 116 |
| `core/qwen3-4b-before-plain.json` | 148 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 (3) | 17 |
| `core/qwen3-4b-before-primed.json` | 112 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 28 (35) | 97 |
| `core/qwen3-4b-after-primed.json` | 91 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 12 (12) | 82 |
| `benchmarks/llm/results/example-run.json` | 0 | — | — | — | — | — | — | — | — | — |
| `training/live/*/run.json` (3 files) | 0 | — | — | — | — | — | — | — | — | — |
| **Run files, total** | **920** | **0** | **0** | **0** | **0** | **0** | **0** | **0** | 175 (275) | 484 |
| `training/live/*/*/*.tuo` | 324 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 181 (336) | 154 |

In plain words:

- **The committed runs contain no multi-file program.** Every benchmark task
  asks for one program in one reply, and no output has more than one `module`
  declaration or more than one fenced block.
- **No output uses a relative prefix or Rust's module syntax.** There is no
  `super::`, `self::`, `crate::`, `mod x;`, `mod.tuo` or `use` import in any
  of the 920 recorded outputs or the 324 kept sources.
- `example-run.json` records outcomes only, and the three
  `training/live/*/run.json` files record the model configuration and counts
  only. None of the four holds any source.
- Of the 275 import lines in the run files, 267 import from `std`. The other
  8 are `import util::helpers;`, all in the two primed `qwen3-4b` core runs.
  That is the brief's sample line (`import util::helpers;`) copied into
  programs that have no `util` package.

Because no task needed a second module, these runs carry **no evidence either
way** about what models write for parent modules or relative imports. The
zero counts mean the question was never posed. They don't show that models
would not write `super::`. Two things can be measured: primed models copy
the brief's module and import lines verbatim, and most primed outputs start
with a `module` declaration (82 to 128 per primed core run, against 17 to 20
per plain run).

## Options for the parent module

How a directory relates to a module has two parts: which file, if any, is a
directory's parent, and what the `module` declaration then does. The
declaration has three possible roles:

- **D1, it decides:** the declaration names the module, and the location is
  free. This is the behaviour today.
- **D2, it is checked:** the location names the module, and the declaration
  must agree, or a diagnostic fires.
- **D3, it is removed:** the location names the module, and the declaration
  goes away (or becomes an error).

### P1 — `mod.tuo` inside the directory (§6 as written)

`foo/mod.tuo` is module `pkg::foo`, and `foo/bar.tuo` is `pkg::foo::bar`.

- **Loader:** must pass each file's path relative to the module root through
  to the compiler, which it already computes for the display name. It must
  decide what the entry file is: `lib.tuo`/`main.tuo` at the root would have
  to be special, mapping to `pkg` and not `pkg::lib`.
- **Resolver:** derives a module's path from the location (with D2 or D3)
  instead of from `collect_file`'s declaration. Two files can no longer
  claim one path.
- **Diagnostics:** under D2, a new code for "declared `p::x`, but the file
  at `p/y/mod.tuo` is `p::y`", with a fix to move or rename the file or the
  declaration. Under D3, a code for a leftover declaration.
- **Generators:** the location is predictable ("`foo::bar` is in
  `foo/bar.tuo` or `foo/bar/mod.tuo`"). But a repository full of `mod.tuo`
  files makes file names useless in diagnostics, editor tabs and a model's
  context: `p/shapes/mod.tuo:3:8` says less than `p/shapes.tuo:3:8`. Rust
  moved away from it for that reason.
- **Reading a path from a location:** two places to look per path.
- **The `module` declaration:** D2 or D3. With D1, P1 means nothing, because
  the name `mod.tuo` would carry no information.

### P2 — `foo.tuo` beside `foo/`

`foo.tuo` is `pkg::foo`, and `foo/bar.tuo` is `pkg::foo::bar` (Rust 2018).

- **Loader and resolver:** as P1, with a different parent rule. A `foo.tuo`
  and a `foo/mod.tuo` together must be an error if both forms are allowed.
  The loader's order already puts `foo/` before `foo.tuo`.
- **Diagnostics:** as P1. Every file name is distinct and says which module
  it is.
- **Generators:** one place to look per path (`foo/bar.tuo`). Adding a child
  to a leaf module means creating a directory beside the file and leaving the
  file where it is, which is a common source of confusion in Rust.
- **The `module` declaration:** D2 or D3, as P1.

### P3 — a directory has no parent file

A directory is only a prefix. `foo/bar.tuo` is `pkg::foo::bar`, and
`pkg::foo` exists only as a namespace with no items of its own, unless some
file names it.

- **Loader:** unchanged.
- **Resolver:** unchanged under D1. This is what `ensure_module` does today
  (probe 1d). Under D2 it would check each file against its location, as P1.
- **Diagnostics:** under D1, none needed. Under D2, as P1.
- **Generators:** under D1, the path is in the file's first line, and the
  layout is the author's choice. A tool finds `foo::bar` by reading
  declarations, which `tuo package symbols` and the agent's
  `imports_for_symbol` already do, not by guessing a file name.
- **The `module` declaration:** D1 keeps it as the single source of the
  name. P3 with D2 is P2 without the beside-file, and has the same costs.

### P4 — one flat module per package, for now

Subdirectories under a module root are refused, or ignored, and a package is
one module or a flat set of sibling modules.

- **Loader:** stops recursing in `collect_tuo_files` and refuses a nested
  `.tuo` file with a clear error. That breaks nothing in the repo: no package
  has a subdirectory today.
- **Resolver:** unchanged.
- **Diagnostics:** one new loader error.
- **Generators:** nothing to learn. Large packages must be split into
  several packages (as `examples/workspace` does) or use long flat file names.
- **The `module` declaration:** unaffected. It still names the module.
- It postpones Q-0008 rather than answering it. A later choice of P1 to P3
  can be added without breaking anything, because nested files are refused
  until then.

## Options for relative paths

### R1 — none: paths are absolute and package-qualified (§7 today)

- **Grammar and parser:** unchanged. `path_segment = IDENT`.
- **Diagnostics:** `super` already gets an `R0003` that names it. `self`
  gets the defective `P0002` (#445). Both should say that paths are absolute
  and suggest the package-qualified path, which can be computed: the
  importing module's declared path is known.
- **Cost:** imports in a deep package repeat the package and parent names,
  and moving a subtree means rewriting the imports that point into it.
  Snippets keep their meaning wherever they are pasted, which is §7's own
  rationale.

### R2 — `self::` only

`self::x` means "`x` in the current module" or "the child module `x`".

- **Lexer and grammar:** `self` is already a reserved word (`KwSelfValue`),
  so the grammar gains `path = [ "self", "::" ], path_segment, …` with no new
  keyword. The parser already stops at `self` in a path. Today it then
  discards the item. It would accept it instead.
- **Resolver:** resolves `self::` against the importing file's *declared*
  module (D1) or its location (D2/D3). Under D1 the "current module" is
  whatever the first line says, which a reader moving a file may not expect.
- **Diagnostics:** `self` in a non-initial position stays an error and needs
  a precise one (#445 either way).
- **Cost:** small, but it only saves the package prefix for children.
  Siblings, the common case in a flat package, still need the full path. It
  also gives `self` a third meaning beside the receiver parameter
  (`in self`, §19) and `Self`.

### R3 — `super::` and `self::`

- **Lexer and grammar:** `super` is lexed as an ordinary identifier today,
  so a package may name a module or item `super`. Making it a keyword is a
  breaking change; no `.tuo` file in the repo uses the word. Treating it as
  contextual (a keyword only as the first path segment) avoids the break,
  but adds the only contextual keyword in the grammar, against the
  one-token-of-lookahead design of `grammar.ebnf`.
- **Resolver:** as R2, plus walking up. Under D1, `super` is the parent of
  the *declared* path, which may have nothing to do with the directory
  above. A file at `src/a/b.tuo` declaring `module p::x::y;` has `super` =
  `p::x`.
- **Diagnostics:** new codes for `super` above the package root, and for
  `super` used where a module was not declared.
- **Cost:** the largest. Every snippet's meaning depends on where it lives,
  which §7 rejected on purpose, and a model's habit from Rust (`super::`,
  `crate::`) would become half-valid (`crate::` would still fail).

## Recommendation

These are recommendations for the owner to decide, argued from the evidence
above. They are not settled.

### The parent module: P3 with D1 — no parent file, and the declaration names the module

Make what the compiler already does the rule:

- a module's path is its `module` declaration;
- a file's name and directory are the author's choice;
- a directory is only organisation, so there is no `mod.tuo` and no parent
  file.

Q-0008's first question then has the answer "none".

Three further decisions keep the rule honest. Each is listed separately for
approval:

1. **One file per declared path, in package mode.** A second file declaring
   a path already declared becomes an error, where today the two files merge
   (probe 4b). This is what keeps §6's Frozen "file = module" true under D1.
   No package in the repo has two files declaring one path, so it costs no
   migration.
2. **A file in a package must declare its module.** Today an undeclared file
   joins the unnamed root module, not the package's module (probe 3a). That
   is a quiet trap, and it contradicts §29. Every package file in the repo
   already declares one. File mode, single files and snippets keep today's
   behaviour, so the plain benchmark outputs (most of which have no `module`
   line) are unaffected.
3. **A package's declared paths start with the package's name** (§29), as a
   warning first. Eleven example files declare outside their package root.
   Ten of those are vendored `std::` copies, which ADR-0038 appears to have
   made unnecessary (`cli-stats` checks and runs without its copy; the others
   were not probed). Whether to delete
   them, exempt `std::`, or keep the warning permanently is the owner's call.

Reasons:

- **It is the implementation.** The loader and resolver need no change for
  the core rule. The tests added with this ADR already pin it.
- **Every package in the repo depends on it.** Under §6's file-stem rule,
  all 13 entry files and the ten vendored copies would be misnamed. Under P1
  or P2 with D2 or D3, each needs moving or a special case.
- **Models already write it.** The brief's first line is
  `module app; // every file declares its module, first`, and 82 to 128
  outputs per primed core run contain a `module` line. The declaration is the
  thing models learn. A location rule is something they cannot see in a
  single-file reply.
- **It removes a choice.** No `mod.tuo` against `foo.tuo` question, and no
  "is it `foo/mod.tuo` or `foo.tuo`" lookup.

Costs:

- §6's rationale that "to find `foo::bar` you look in `foo/bar.tuo`" no
  longer holds by rule. A reader or a tool finds a module by its declaration.
  The compiler's tools answer that (`tuo package symbols`, the agent's
  `imports_for_symbol`), but a person with only a file browser does not get
  it for free. A layout convention (`foo/bar.tuo` for `p::foo::bar`) can
  still be recommended in `REFERENCE.md` without being enforced.
- §6's text must be rewritten. Its Frozen part keeps its meaning (one file is
  one module), and the Experimental `mod.tuo` sentence goes.
- `grammar.ebnf`'s comment that the declaration is "only … for
  documentation/tooling" becomes false, and must say the opposite.
- Decision 2 makes a currently accepted package program an error. No program
  in the repo is affected.

### Relative paths: R1 — none

Keep §7: paths are absolute and package-qualified. Improve both diagnostics
so a reader learns this.

- Fix `self` (#445).
- Give `super`'s `R0003` a help line: "paths are absolute; `super`/`self`
  prefixes do not exist; write `p::shapes::area`". The importing module's
  declared path makes the suggestion computable.

Reasons:

- **Under D1, a relative path would be relative to a declaration**, not to
  where the file is. `super` in a file at `src/a/b.tuo` that declares
  `p::x::y` means `p::x`, which is surprising, and the recommended parent
  rule makes that the normal case.
- **There is no evidence of demand.** No committed run has a multi-file
  program (920 outputs and 324 kept sources, all zero for `super::`,
  `self::`, `crate::`). That is absence of evidence, not evidence of absence,
  so the benchmark plan below measures it before anything changes.
- **It can be added later, almost without breaking anything.** `self` is
  already reserved, so R2 breaks nothing. R3 needs `super` reserved, and no
  `.tuo` file in the repo uses it today. Removing relative paths later would
  be the breaking direction.
- **Snippets keep their meaning anywhere.** This is §7's own rationale, and
  it matters for a language whose code is pasted between model contexts.

Costs:

- Long imports in deep packages, and imports to rewrite when a subtree is
  renamed.
- Models trained on Rust may write `super::`/`crate::` in multi-file code.
  The improved diagnostic turns that into a one-turn repair rather than a
  dead end, and the benchmark plan measures how often it happens.

## What a later implementation would have to change

Staged. Each stage is one pull request and lands only once this ADR is
accepted, except Stage 0.

- **Stage 0 — defects, independent of this decision.**
  - #445: the `self` diagnostic, in `tuo-parser` (path parsing and recovery)
    or `tuo-resolve`, with a regression test.
  - #446: the `ModuleSource::name` doc comment in `tuo-package`.
- **Stage 1 — the specification text (no behaviour change).**
  - `CONSTITUTION.md` §6: a module is named by its `module` declaration; one
    file per module; directories are organisation; remove the `mod.tuo`
    sentence. §7: unchanged in substance; record that the absolute-only
    status was reviewed by this ADR. §29: state what the default root module
    is once decision 2 lands.
  - `grammar.ebnf`: the `module_decl` comment says the declaration names the
    module (and, after Stage 2, that it is required in a package). The
    `path` comment stays. No `GRAMMAR-VERSION` bump, since no production
    changes.
  - `REFERENCE.md` §13: replace "optionally self-named by a header" with the
    rule; show a nested layout with its declarations; recommend the
    `foo/bar.tuo` convention without enforcing it.
  - `tuonelang-cheat-sheet.txt` / `tuo cheatsheet` (generated from
    `crates/tuo-cli/src/cheatsheet.rs`): the skeleton's
    `// every file declares its module, first` already states the rule. Add
    "paths are absolute; no `super`/`self`/`crate`" to the import comment,
    and replace the sample `import util::helpers;`, which primed models copy
    into programs with no `util` package, with a `std` import. Regenerate the
    committed copy (the `cheatsheet_command.rs` byte pin).
- **Stage 2 — the loader and resolver (decisions 1 to 3).**
  - `tuo-package`: nothing for decisions 1 and 2. The loader already reads
    every file, and the rule belongs in the resolver, so the loader stays
    filesystem-only.
  - `tuo-resolve` (`collect_file`, `ensure_one`): an error for a second file
    declaring an already-declared path (decision 1). The error needs a code:
    either a new appended `R00xx`, or `R0001` with a second label. An error
    for a package file with no declaration (decision 2). This needs to know
    it is in package mode, which the CLI's package commands already know
    when they call `check_sources`. A warning for a declared path outside the
    package's name (decision 3).
  - Diagnostics: each new code is registered in the resolver's code list
    and `REFERENCE.md`'s diagnostic table, with a fix-it where one is
    computable (insert `module p::<path>;` from the file's location; rename
    the declaration).
  - Tests: `crates/tuo-cli/tests/module_layout.rs` changes deliberately. The
    4b `R0001` becomes the new one-file-per-path error, and a new test pins
    the 3a layout's missing-declaration error.
  - Examples: if decision 3 is an error, remove or exempt the vendored
    `std_*.tuo` copies and move `cross_check.tuo` under `gguf_reader::`.
- **Stage 3 — diagnostics for relative prefixes (R1).** The `super` `R0003`
  help line with the computed package-qualified path. `#445`'s fix covers
  `self`. Pin both in `module_layout.rs`.
- **Not planned unless the benchmark says otherwise:** R2/R3 (`tuo-lexer`
  for `super`, `tuo-parser`'s path production, `tuo-resolve` relative
  lookup, new grammar productions and a `GRAMMAR-VERSION` bump, the brief).

## Benchmark plan

The question is whether models writing multi-file tuonelang reach for
relative paths or Rust's module syntax, and whether the recommended rules and
diagnostics let them recover. No committed run can answer it, because none
is multi-file.

1. **Harness prerequisite.** `BenchTask` is one prompt and one program, and
   `bench run`'s `extract_source` keeps only the first fenced block. A
   multi-file task needs:
   - a reply format of one fenced block per file, each headed by its path
     under `src/`;
   - rescoring that writes those files into a scratch package and runs the
     package-mode `check`/`test`.

   That is a `tuo-codegen-bench` and `tuo-cli/src/bench.rs` change, pinned
   like the existing harness tests, and it lands before any measurement.
2. **Task set `tasks/module-layout-tasks.json`**, authored under
   `benchmarks/llm/codegen/sources/module-layout/` like the core set, each
   with a `reference.tuo` layout that passes its specs. About 12 tasks, L2 to
   L4:
   - split a given one-file program into a root module and two submodules;
   - add a function to a nested module and call it from a sibling and from
     the root;
   - write a package whose two submodules call each other;
   - repair tasks that hand the model a package with a wrong import:
     `super::`, `self::`, `crate::`, a `mod x;` line, a missing
     `module` line, or two files declaring one path.
3. **Models:** `gemma4:latest` (`--reasoning-effort none`) and `qwen3:4b`
   (`--max-tokens 8192`), as in the committed core runs, plus
   `qwen3-coder:30b`, which `training/live` already uses. Temperature 0 and
   seed 7. Local Ollama.
4. **Arms:** plain and primed (`--prime`), for each model.
5. **Metrics:**
   - Check@1, SpecPass@1 and Repair@1, from `tuo bench report`;
   - per reply, the count of `super::`, `self::`, `crate::`, `mod x;`,
     `use` and `mod.tuo`, with the search script above, extended to the
     per-file blocks;
   - the count of `R0003`, `P0002` and the new Stage 2 codes in the
     recorded turns.
6. **Before and after.** Run every arm on the compiler before Stage 2 and
   again after Stages 2 and 3:

   ```
   tuo bench run tasks/module-layout-tasks.json --model <m> [--prime] -o results/module-layout/<m>-<before|after>-<plain|primed>.json
   tuo bench report tasks/module-layout-tasks.json results/module-layout/<run>.json
   ```

   Commit the runs beside the core ones, with a README row each.
7. **What the numbers decide:**
   - Stages 2 and 3 are kept only if Repair@1 on the repair tasks does not
     fall, and Check@1 on the authoring tasks does not fall by more than
     one task per arm.
   - Relative paths (R2/R3) are reopened only if relative prefixes appear in
     at least 10% of plain-arm first replies **and** the after-compiler's
     diagnostics fail to repair at least half of them within the two repair
     turns. A spelling that the brief and one diagnostic fix is not worth a
     grammar change.

## Known defects found by the probes

- **#445: `import self::…` is reported as `P0002` "malformed item" on
  `import`.** The diagnostic does not mention `self` or relative paths. It
  also covers `import p::self::x;`. Reproduction: probe (v) above, or the
  one-file program in the issue. `module_layout.rs` pins only the rejection,
  until the fix pins the text.
- **#446: `ModuleSource::name`'s doc comment gives `"util/src/lib.tuo"`.**
  The loader names it `util/lib.tuo` (the module root is stripped), as every
  package-mode diagnostic shows. `resolve.rs`'s new loader test pins the real
  names.

These are not defects but the design gap this ADR is about: §6's file stem,
§29's default root module, and `grammar.ebnf`'s "only … for
documentation/tooling" all disagree with the implementation. They are
recorded in Context and the probes, and the decisions below resolve them. No
issue was filed for them, because they wait for this ADR's approval.

## Decisions the owner is asked to approve

1. **Parent module: P3 with D1.** A module is named by its `module`
   declaration. File names and directories carry no meaning. There is no
   `mod.tuo` and no parent file.
2. **One file per declared path** in package mode. A second file declaring
   the same path is an error.
3. **A file in a package must declare its module.** File mode is unchanged.
4. **A package's declared paths start with its name**, enforced first as a
   warning. Also decide what happens to the ten vendored `std::` copies and
   `cross_check.tuo`.
5. **Relative paths: R1.** No `super::` or `self::`. The `self` diagnostic is
   fixed (#445), and `super`'s `R0003` gains a help line that suggests the
   package-qualified path.
6. **The benchmark plan**, including its harness prerequisite, is the gate
   for Stages 2 and 3 and the only route to reopening relative paths.
7. **Q-0008 becomes `resolved (→ ADR-0048)`** once 1 to 5 are approved, and
   Stage 1 rewrites §6, `grammar.ebnf`'s `module_decl` comment and
   `REFERENCE.md` §13 to match.

## What this ADR does not propose

- Any change in this PR to the loader, the resolver, the lexer, the parser
  or any diagnostic. The probes' behaviour stays as it is, and the new tests
  pin it.
- Edits to `CONSTITUTION.md`, `grammar.ebnf`, `REFERENCE.md` or the brief.
  Those are Stage 1, after approval.
- Visibility between parent and child modules beyond §6's
  private-by-default, and re-exports (`pub import`).
- New benchmark tasks or runs. The plan above describes them.
