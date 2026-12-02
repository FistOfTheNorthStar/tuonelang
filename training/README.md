# Training a tuonelang programmer model

Material for fine-tuning a language model into a professional **tuonelang**
programmer — one that writes code the real compiler accepts, runs, and
spec-verifies, and that repairs its own mistakes against genuine compiler
feedback (the **TDG — Test Driven Generation** loop tuonelang is built for).

The governing rule of everything here is the project's own rule: **nothing is
trusted on assertion.** Every training example is produced by compiling real
tuonelang source through the real `tuo` compiler. A program that does not
`check`, whose specs do not pass, or that does not run to its stated exit byte is
*refused* by the generator — it never reaches the dataset. This mirrors how
`tuo-corpus`, `tuo-codegen-bench`, and `tuo-bench` refuse to record a metric the
compiler did not produce.

## What's here

```
training/
  seeds/           The seed library: one directory per concept, one seed per
                   group of files (below), authored against the v0 runnable core
                   (see ../REFERENCE.md).
  seeds.py         The seed loader: reads seeds/ into `Seed` records, refusing
                   an unknown metadata key or a file that belongs to no seed.
  breaks.py        Break rules: deterministic edits that inject the cross-language
                   mistakes a model actually makes (use-for-import, <>-generics,
                   Some(x), += , missing param mode, chained comparison, ...).
  harvest.py       Bulk harvester: mines additional examples from the repository's
                   already-green tuonelang (stdlib modules, dogfooding examples,
                   the validated corpus). Volume, on top of the seed skeleton.
  generate.py      Compiler-validated generator. Validates every seed and every
                   harvested example, then emits the datasets. Refuses to emit
                   while any seed fails to compile or overlaps (below).
  similarity.py    Near-duplicate detection: programs compared by shape (names
                   and literals normalized), tasks by wording.
  overlap.py       The overlap rules generate.py and CI enforce; run it to
                   review the closest pairs before adding seeds.
  test_overlap.py  Their tests (python3 -m unittest discover -s training).
  test_overlap_scale.py  The indexed comparison against the all-pairs one,
                   on a synthetic corpus of 2,043 items.
  volume.py        Volume counts: lines, bytes, spec blocks and `then` assertions
                   of the material, for stats.json and the volume report (below).
  test_volume.py   Their tests, which need no compiler.
  live_attempts.py Asks a model for every training task and records the attempts
                   the compiler has feedback on, under live/ (below).
  live/            Those attempts, one directory per model run (committed).
  run_eval.py      Asks a model (any OpenAI-compatible endpoint) for a completion
                   of every held-out task; writes them to the private eval repo.
  score_eval.py    Honest scorer: compiles a model's held-out completions through
                   the real compiler and reports Compile@1 / SpecPass@1 / Run@1.
  publish.py       Checks generated files against the manifest and publishes
                   them as a GitHub release.
  dataset/         Generated output (see below). Only stats.json and
                   manifest.json are committed; regenerate with generate.py.
```

Three rules decide where each thing lives: **sources live with the
compiler, generated outputs are published, and held-out tasks stay
private.** The seeds are here so a language change that breaks one fails in
the same PR. The datasets are deterministic outputs of the seeds and the
compiler, so committing them would make every regeneration a large, noisy
diff. And this repository is public: anything committed may end up in a
scraped training set, which is what training examples are for and exactly
what an eval task must avoid.

## The datasets

Regenerate everything (fast path uses a prebuilt binary):

```bash
cargo build --release -p tuo-cli
TUO_BIN="$(pwd)/target/release/tuo" python3 training/generate.py
```

The generator makes about 2,000 compiler calls and runs one per CPU at a
time (`--jobs N` to change it; the output is the same for any `N`). On a
10-core Mac a full run takes about 10 s with the release binary and 20 s with
`target/debug/tuo`; one job at a time with the debug binary, as it ran
before, took two minutes.

This writes, under `training/dataset/`:

| File | Purpose | Format | Committed |
|------|---------|--------|-----------|
| `sft_oneshot.jsonl` | Supervised fine-tuning for **fluency**: task → correct program. | Chat: `system`, `user`, `assistant`. | no, published |
| `sft_repair.jsonl` | SFT for the **feedback loop**: task → buggy attempt → *real* compiler diagnostic → corrected program. | Chat with a `tool` (name `tuo_compiler`) turn between the two `assistant` turns. | no, published |
| `stats.json` | Coverage: seed/example counts, per-concept and per-break breakdown, harvest kept/dropped counts, seeds per difficulty, and volume: lines, bytes, spec blocks and `then` assertions per origin and per concept (see [Volume](#volume)). | JSON. | yes |
| `manifest.json` | The source commit, whether the tree was clean, the compiler version, and a SHA-256 per file above; for the eval set, only its hash and size. | JSON. | yes |

Every public seed is a training seed. Generation is byte-reproducible, so
anyone can check a published dataset: check out the manifest's
`source_commit`, build `tuo` there, regenerate, and run
`python3 training/publish.py verify` (or `verify --dir <downloads>` against
the release's files).

### Publishing

```bash
# after the seeds and code are merged to main, from a clean checkout of it:
TUO_BIN="$(pwd)/target/release/tuo" TUO_EVAL_DIR=../tuonelang-eval python3 training/generate.py
git commit -m "Regenerate the training datasets" training/dataset   # stats + manifest
python3 training/publish.py release --dry-run
python3 training/publish.py release   # gh release create dataset-<commit> ...
```

`release` refuses unless the files match the committed manifest, the
manifest came from a clean tree, and its commit is on `origin/main`, so every
published dataset names a commit anyone can check out. It uploads the two
JSONL files, `stats.json`, and the manifest, and never the eval set.

### The held-out eval set is private

The eval tasks live in a **separate private repository** (`tuonelang-eval`)
using the same seed layout, plus a `<name>.heldout.tuo` of specs the model
is never shown. A model trained on scraped GitHub may have seen anything
public, so a score on public tasks would measure memorisation. The 16 tasks
that used to be committed here as `eval_heldout.jsonl` are treated as burned
and were replaced by a fresh private set on 2026-10-23.

Point `TUO_EVAL_DIR` at a checkout of it. `generate.py` then validates its
seeds too (held-out specs must pass; mutants are refused, since an eval seed
emits no transcripts), refuses to emit if any eval task resembles the
training material, a benchmark task, or another eval task (see
[Overlap](#overlap)), writes
`$TUO_EVAL_DIR/dataset/eval_heldout.jsonl` (records of `{task, concept,
system, reference_solution, runnable, run_exit, tier, difficulty,
heldout_specs}`), and records only that file's hash and task count in the
public manifest. Without the variable the training sets are generated
exactly as before and the manifest's `eval` is `null`. In this repository a
`.heldout.tuo` file is an error: published, its specs are not held out.

### Live model attempts

The breaks in `breaks.py` are mistakes a person predicted. `live_attempts.py`
records the ones a model actually makes: it asks a model (any
OpenAI-compatible endpoint, local Ollama by default, the same request as
`run_eval.py`) for every training seed's task, and keeps each attempt the
compiler has feedback on, one that does not check or whose own specs fail.
`generate.py` emits each as a repair transcript: the attempt, the real
`tuo check` or `tuo spec` output, then the seed's reference solution.

```bash
TUO_BIN="$(pwd)/target/release/tuo" python3 training/live_attempts.py --model qwen3-coder:30b --prime
```

An attempt is kept as source, `live/<run>/<concept>/<name>.tuo`, next to
`live/<run>/run.json` (model, sampling, system prompt hash, counts). Model
output cannot be regenerated from a commit, but the attempts are in the
commit, so the dataset still is. `generate.py` recompiles every attempt and
drops, counting it as `live_attempts_stale`, one the compiler no longer
objects to; an attempt at a seed that no longer exists is refused, as a
stray seed file is. Only training tasks are asked: an attempt at an eval
task would teach the eval set.

The feedback is what the model would see in a real loop, the compiler on
the attempt as written: a spec failure comes from the attempt's own specs,
so an attempt that passes the specs it wrote has no transcript.

The committed runs (2026-10-29, temperature 0, seed 7, 139 training tasks,
the release compiler):

| Run | Kept | Passed | Errors | First diagnostics of the kept attempts |
|-----|------|--------|--------|-----------------------------------------|
| `qwen3-coder-30b` | 134 | 5 | 0 | parse 132, spec 1, ownership 1 |
| `qwen3-coder-30b-primed` | 82 | 56 | 1 | parse 34, type 27, spec 9, resolve 9, ownership 3 |
| `gemma4-latest-primed` (`--reasoning-effort none`) | 108 | 31 | 0 | parse 68, resolve 16, spec 12, type 11, ownership 1 |

None duplicates a break or another run, so the 324 attempts add 324 repair
transcripts. Without the brief the model writes another language: 98 of
qwen3-coder's 134 attempts stop at an `import` with no `;`, often a dotted
`import std.array`. The parser reported those only as a malformed item; it
now names each slip with its own error and fix ("expected `;` after the
import", "import paths separate segments with `::`, not `.`"), which is the
first diagnostic of 84 transcripts.

### Harvested examples

Beyond the hand-authored seeds, `generate.py` mines `sft_oneshot.jsonl` from
source the repository already keeps green (`harvest.py`):

| Origin | What | Kept green by |
|--------|------|---------------|
| `crates/tuo-stdlib/src/std/*.tuo` | every documented, specced `pub fn` as a **call site**: the task names the function and its declaration, the solution is the library's own spec moved into a user module and written with full paths (`std::core::min(2, 5)`) | `tuo-cli/tests/stdlib.rs` |
| `examples/**/src/*.tuo` | whole multi-function programs | `tuo-cli/tests/dogfood_examples.rs` |
| `corpus/correct/*.tuo` | compiler-validated correct programs | `tuo-corpus/tests/shipped_corpus.rs` |

Every harvested item is compiled **and** spec-run through the real `tuo` before
it is emitted, exactly like a seed. One that does not stand alone is *dropped*,
not shipped with hidden context: a library spec that reaches a module-private
type or helper cannot compile from a user module, and an example only teaches
if the target program compiles as shown.

The stdlib harvest used to copy each function's *body*, which taught a model to
re-implement the library — the opposite of the brief's "one obvious API, call
it". Since ADR-0038 a program calls the library directly (the toolchain loads
the modules it names), so the harvest shows the call instead. `stats.json` records
`harvested_kept`, `harvested_dropped`, and the per-origin breakdown, so the drop
rate is visible rather than silent.

Harvested records join the **one-shot set only**. The contamination check
compares every eval task and solution against them as well as the seeds.
A harvested program that copies a seed or an earlier harvested example (the
`std_*.tuo` modules several examples vendor, say) is dropped and counted as
`harvested_duplicates`.

### Overlap

An exact-match test misses the duplicates that matter: two seeds written
apart converge on the same program under different names, and tasks are
easily reworded. `similarity.py` compares programs by **shape**, with specs,
comments and `pub` dropped, local names renamed by first occurrence and
literals replaced by their kind, as the Jaccard index of their 5-token
shingles. It compares tasks by their word trigrams. `overlap.py` then refuses:

| Pair | Refused at | Why |
|------|-----------|-----|
| an eval task and training material, a benchmark task, or another eval task | program ≥ 0.7 or task ≥ 0.5, or the same function name as a benchmark task or a training seed of its concept | a held-out score on it measures recall |
| a training program and a public codegen-benchmark reference | program ≥ 0.8 or task ≥ 0.5 | a fine-tuned model would score on the benchmark by recall |
| two training seeds | program ≥ 0.9 | the copy adds nothing and doubles one solution's weight |

Renamed copies score 0.9 to 1.0. The closest pairs of different programs,
such as two loops over an array, score up to about 0.76. CI runs
`python3 training/overlap.py` on the public material. Run it with `--top 10`
to see the closest pairs before adding seeds, and with `TUO_EVAL_DIR` set to
check the eval seeds (keep that output private).

Pairs are not compared all against all. `CandidateIndex` in `similarity.py`
is an exact inverted index. It files each program under its shape, which
finds renamed short programs. It also files each program under its rarest
shingles and each task under its rarest trigrams, taking as many as any
partner at the threshold must share at least one of. A size-ratio prefilter
then drops each pair whose fingerprint sizes alone keep its Jaccard index
below the threshold. Only the pairs it proposes are scored, by the unchanged
functions, so the result is what comparing every pair gives.
`test_overlap_scale.py` checks that against the old quadratic code on a
synthetic corpus of 2,043 items, with pairs planted just below, exactly on
and just above every threshold.

Measured on 2026-12-01 on an Apple M4 MacBook Pro (10 cores, 32 GB,
macOS 27.0.1) with Python 3.15.0, while other jobs were using the machine.
"Before" is `main` at `07c4fb5`, which compared every pair:

| What | Before | After |
|------|-------:|------:|
| `python3 training/overlap.py` (175 seeds, 417 harvested examples, 55 benchmark tasks) | 0.46 s | 0.29 s |
| `python3 training/overlap.py --top 10`, the same material | 0.74 s | 0.62 s |
| `near_duplicates`, the 2,043 synthetic items against each other, at 0.7 / task 0.5 | 5.16 s | 0.105 s |
| the same at 0.8 / task 0.5 | 5.16 s | 0.079 s |
| the same at 0.9, programs only | 3.45 s | 0.049 s |
| `near_duplicates`, 200 of them against the other 1,843, at 0.7 / task 0.5 | 0.91 s | 0.044 s |
| `harvest_duplicates`, 200 of them as seeds and 1,843 harvested | 2.26 s | 0.047 s |
| `closest`, the 2,043 items against each other, top 10 | 5.92 s | 0.077 s |

The `overlap.py` figures are the median of 11 runs of the whole command, run
from a Python script with `time.perf_counter` around `subprocess.run`, with
the two versions taking turns. They include interpreter start-up and loading
the material. The synthetic figures are the median of 3 calls of each
function in one process, with every fingerprint computed beforehand and the
corpus built by `test_overlap_scale.py`.

Skip the harvest with `--no-harvest` to regenerate from seeds alone.

### Volume

`stats.json` measures how much tuonelang the run validated, so progress
towards a corpus of millions of lines is a number. Counts come only from
what the compiler validated in that run, never estimated: a run with a
failing seed emits nothing, `stats.json` included.

`volume` holds one record per origin, kept apart so hand-written volume is
not confused with mined volume, and their total:

| Key | Programs it measures |
|-----|----------------------|
| `seed` | the solution of every training seed |
| `mutant` | every mutant of those seeds (a seed with two mutants is two programs) |
| `harvested` | the harvested examples emitted, after the compile gate and the copy drop; all zeros with `--no-harvest` |
| `live` | the live attempts emitted as repair transcripts; a stale attempt, or one repeating a program already emitted for the seed, is not counted |
| `total_lines` | the sum of the four records' `lines` |

Each record has these fields, all integers:

| Field | What |
|-------|------|
| `programs` | how many programs were measured |
| `lines` | their lines (the rule below) |
| `bytes` | their UTF-8 bytes |
| `spec_lines` | the lines inside their `spec` blocks, so "lines with specs" is a number |
| `spec_bytes` | the bytes of those blocks |
| `spec_blocks` | how many `spec` blocks they hold |
| `spec_assertions` | how many `then` assertions those blocks hold |

`volume_by_concept` gives the `seed` and `mutant` records of each concept,
`{concept: {"seed": ..., "mutant": ...}}`. `difficulties` counts the training
seeds per `difficulty`, keyed by the difficulty as a string (`"0"`, unrated,
to `"5"`), listing only the values that occur, next to the per-tier `tiers`.

How `volume.py` counts, as `test_volume.py` pins:

- A **line** is a line with at least one non-whitespace character. Blank and
  whitespace-only lines are not counted. Comment lines, `///` doc comments
  included, are counted: they are part of the source a model learns from.
- **Bytes** are the UTF-8 length of the whole program, blank lines included.
- A **spec block** starts at a `spec` keyword at the top level (outside every
  brace, comment and string), named or `spec "<string>"`, and runs through the
  `}` that closes its first `{`. Nested braces (a struct literal, an `if`)
  are followed, and braces in strings, characters and comments are ignored.
  Its lines are the counted lines from the line holding `spec` through the
  line holding that `}`. Its bytes are the bytes of those whole lines,
  newlines and any blank line between them included.
- An **assertion** is a `then` keyword inside a spec block. A `then` in a
  comment or a string is not one.

Comments and strings are recognised with `similarity.py`'s tokenizer.

At the end of a full run `generate.py` prints a short report of the same
numbers: the total lines of validated tuonelang, the lines, spec lines, spec
blocks and `then` assertions per origin, and the ten largest and ten smallest
concepts by seed plus mutant lines (ties broken by name).

To check progress in seconds, without the compiler:

```bash
python3 training/generate.py --stats-only
```

prints the same report from the seed files on disk. It counts files and
validates nothing, and says so. It writes no file, and it never counts or
mentions the private eval seeds. Its limits follow from having no compiler:
harvested examples are not counted (harvesting needs the compiler), and live
attempts are counted as recorded, including any stale one a full run would
drop, so its `live` line can be higher than a full run's.

### Chat record shapes

One-shot (`sft_oneshot.jsonl`):

```json
{"messages": [
  {"role": "system", "content": "You are a professional tuonelang programmer..."},
  {"role": "user", "content": "Write `double(x)` returning x + x, specced..."},
  {"role": "assistant", "content": "```tuo\nfn double(take x: Int) -> Int {...}\n```"}
]}
```

Repair (`sft_repair.jsonl`) — the middle `tool` turn is the compiler's **actual**
output. For a compile break (parse, type, or ownership) it is the first
diagnostic from `tuo --message-format=json check`; for a **spec break** — a
program that checks but whose logic is wrong (an off-by-one bound, a swapped
operator, or a seed's own `mutants`) — it is the real `tuo spec` failure report,
and the turn reads `$ tuo spec program.tuo`. Timings and temp-file paths are
normalized so regeneration is byte-reproducible. `stats.json` breaks the
transcripts down by `repair_by_kind` (parse / type / ownership / spec) as well
as by break rule.

```json
{"messages": [
  {"role": "system",    "content": "You are a professional tuonelang programmer..."},
  {"role": "user",      "content": "Write `square(n)`... (the compiler will give feedback)"},
  {"role": "assistant", "content": "```tuo\nfn square(n: Int) -> Int {...}\n```"},
  {"role": "tool", "name": "tuo_compiler",
   "content": "$ tuo check program.tuo\nerror[P0002]: malformed item: skipped 14 token(s)..."},
  {"role": "assistant", "content": "```tuo\nfn square(take n: Int) -> Int {...}\n```"}
]}
```

If your fine-tuning stack does not support a `tool` role, flatten it into the
`user` turn (prefix the diagnostic with `Compiler output:\n`). The signal — *code,
then real error, then fix* — is what matters.

## Adapting to your fine-tuning stack

The records use the common OpenAI-style `messages` schema. Convert as needed:

- **Anthropic / Claude fine-tuning or few-shot:** map `system` → the system
  prompt, alternate `user`/`assistant`; render the `tool` turn as a `user`
  message carrying the compiler output.
- **Raw completion format:** concatenate `system` + `\n\n` + `user` +
  `\n\n` + `assistant` and train on the assistant span.
- **Preference/RLAIF:** use `score_eval.py` as the reward signal — a completion
  that compiles and passes its specs is preferred over one that does not.

## Scaling up

The seed library is the *coverage skeleton*, not the final corpus. To scale:

1. **Add seeds** (`seeds/`) — new concepts or more tasks per concept. A seed
   is a group of files in `seeds/<concept>/`, named after the function it is
   about:

   ```
   seeds/hash-map/most_common.toml          task, notes, run_exit, tier, ...
   seeds/hash-map/most_common.tuo           the solution: a complete program
   seeds/hash-map/most_common.heldout.tuo   optional: held-out spec blocks
   seeds/hash-map/most_common.mutant1.tuo   optional: wrong programs, 1..n
   ```

   The `.toml` carries `task` (required), `notes`, `run_exit` (present exactly
   when the program has a `main` to run natively), `stdlib_deps`, a `tier`
   (`executable` / `effect` / `interpreter`; inferred when omitted and checked
   when declared, and an `executable` seed with no `main` must still build
   natively once a stub `main` is added, so a generic struct, which has no
   native layout in v0, is `interpreter`), a `difficulty` 1–5, and an
   `origin`. Each mutant must
   check and must fail a spec, and becomes a spec-failure repair transcript.
   Every `.tuo` file must be canonically formatted (`tuo fmt`), since a model
   learns its style from them. A held-out spec belongs to an eval seed in the
   private set, never here.

   `crates/tuo-cli/tests/training_seeds.rs` admits every seed on each
   `cargo test` — formatting, `check`, `spec`, `run_exit`, mutants, and stray
   files — so a language change that breaks a seed fails in the same PR, and
   `generate.py` validates them again before emitting. With `TUO_EVAL_DIR`
   set it admits the private eval seeds too; CI has no copy of them, so run
   it locally after a language change.
2. **Add break rules** (`breaks.py`) — more mistake patterns produce more repair
   transcripts from the same seeds. A break that fails to actually break a
   program (or that the compiler still accepts) is skipped, never faked.
3. **Feed real programs** — `harvest.py` already ingests `../examples/`,
   `../corpus/correct/`, and `../crates/tuo-stdlib/src/std/` directly. To widen
   it, teach the harvester a new origin (or raise its keep rate by emitting a
   stdlib function together with the module context its prompt shows).
4. **Generate → repair with a live model** — the highest-value data is a real
   model's *own* mistakes. `live_attempts.py` does this for the training
   tasks (see "Live model attempts" above); run it against your candidate
   model. Never against the eval tasks: a transcript of an eval task is
   training on the eval set.

Because validation is the real compiler, the corpus can grow without ever
drifting away from what tuonelang actually is.

## Evaluating a fine-tuned model

Produce a completions file — one JSON line per held-out task,
`{"task": "<verbatim task string>", "completion": "<model output>"}` — then
score it. `run_eval.py` produces one from any OpenAI-compatible endpoint
(local Ollama by default), sending each record's own system prompt and task
at temperature 0 with `tuo bench run`'s fixed seed; `--prime` adds the
language brief exactly as `tuo bench run --prime` does:

```bash
export TUO_BIN="$(pwd)/target/debug/tuo" TUO_EVAL_DIR=../tuonelang-eval
python3 training/run_eval.py --model qwen3-coder:30b --prime
python3 training/score_eval.py "$TUO_EVAL_DIR/results/qwen3-coder-30b-primed.jsonl" \
    --summary "$TUO_EVAL_DIR/results/qwen3-coder-30b-primed.score.json"
```

The completions repeat the tasks, so `run_eval.py` writes them into the
private repo and refuses a path inside this one. `--summary` writes the
metrics alone (counts and concept names, no task text), which is what may be
quoted publicly.

The scorer prints the SHA-256 of the eval set it read; quote it with a
result, and compare it with the manifest's `eval.sha256`, so a number always
names the exact set it was measured on. Do not paste eval tasks or model
completions of them anywhere public: a leaked task is burned.

It extracts the ```` ```tuo ```` block from each completion, compiles it, runs
its specs, and (for runnable tasks) runs it natively — reporting:

- **Compile@1** — fraction whose `tuo check` passes.
- **SpecPass@1** — fraction whose specs all pass.
- **TestPass@1** — fraction of tasks with held-out specs whose held-out specs
  also pass.
- **Run@1** — fraction of runnable tasks hitting the expected exit byte.

TestPass@1 and Run@1 count a completion that does not compile as a failure:
their denominators are every task with held-out specs and every runnable
task, not only those that compiled. (`tuo bench report`'s TestPass@1 is
measured over the programs that checked, so the two are not comparable.)
An empty completion fails every metric (`tuo check` accepts an empty file,
and a reasoning model that spends its token cap thinking returns nothing),
and a completion with no spec fails SpecPass@1 unless the task's reference
has none either.

The private set covers every training concept, and the scorer reports
Compile@1 and SpecPass@1 per concept, so a result can be read area by area
rather than as one number.

Sanity-check the harness itself (reference solutions must score 100%):

```bash
python3 training/score_eval.py --reference
```

### Baselines (2026-10-28)

Untuned local models on the private set (sha256 `d0b87c53…96ca1b`, 37
tasks; 30 with held-out specs, 7 runnable), one completion per task at
temperature 0 and seed 7, local Ollama 0.35.1 on a 32 GB Mac, 32k context.
"Brief" is `--prime`: the system prompt plus the language brief, about 13k
prompt tokens.

| Model | Brief | Compile@1 | SpecPass@1 | TestPass@1 | Run@1 |
|---|---|---|---|---|---|
| qwen3-coder:30b | no | 4/37 (10.8%) | 0/37 | 3/30 | 0/7 |
| qwen3-coder:30b | yes | 13/37 (35.1%) | 8/37 (21.6%) | 5/30 | 2/7 |
| gemma4:latest | no | 0/37 | 0/37 | 0/30 | 0/7 |
| gemma4:latest | yes | 11/37 (29.7%) | 7/37 (18.9%) | 6/30 | 1/7 |
| qwen3:4b | yes | 9/37 (24.3%) | 4/37 (10.8%) | 6/30 | 1/7 |

- gemma4 ran with `--reasoning-effort none`, which it honours. qwen3:4b
  reasons regardless (see `benchmarks/llm/codegen/results/README.md`) and
  ran with `--max-tokens 8192`: 19 of its 37 replies hit the cap before any
  code and score as failures, so its row measures the cap as much as the
  model. The run took four hours; the others took 4 to 18 minutes.
- Unprimed, almost nothing parses: 33 of qwen3-coder's 37 replies stop at a
  parse error. That gap, closed without a 13k-token brief, is what a
  fine-tune is for.
- Primed, the most common parse failure is `let mut` (6 of qwen3-coder's 11),
  which the system prompt rules out by name; then mismatched types (`T0001`)
  and invented library names (`R0002`).

The completions and per-task scores are in the private repo's `results/`.

## The language, in one screen

The single source of truth for *what to teach* is
[`../REFERENCE.md`](../REFERENCE.md) — a complete, compiler-accurate programmer's
guide. The system prompt in `generate.py` distills the highest-frequency
correctness rules a model coming from other languages gets wrong:

- Mutable bindings are `var`, not `let mut`; assignment is plain `=` (no `+=`).
- `import`, not `use`; generics use `[]` (`Option[Int]`), never `<>`.
- Option/Result payloads are **named fields**: `Some { value: x }`,
  `Ok { value: x }`, `Err { error: e }` — there is no `Some(x)`.
- Every parameter has a **mode** (`take`/`in`/`mut`) and a type.
- No negative literals (`-5` is unary minus); comparisons don't chain; integer
  overflow **traps**.
- **No methods** — free functions only: `area(r)`, never `r.area()`.
- The standard library is called by **full path** from any program —
  `std::core::abs(x)` — with nothing to import or copy: the toolchain loads
  every module a program names (ADR-0038). The `std::array` / `std::string` /
  `std::map` heap ops and the `std::rt` effects are compiler builtins.

## Provenance and honesty

- Every emitted program compiled clean through `tuo` at generation time.
- Every repair diagnostic is the compiler's real output, not hand-written.
- The eval set never overlaps the SFT sets or the public benchmark, even
  renamed or reworded (checked, not assumed), and it is never published. No
  training seed copies a benchmark task.
- `stats.json` records exactly what was produced, including which break rules
  fired and how often — silent truncation is visible, not hidden.

If a seed ever stops compiling (say, after a language change),
`training_seeds.rs` fails in that change's own CI run, and `generate.py`
fails loudly and emits nothing rather than shipping a stale example.
