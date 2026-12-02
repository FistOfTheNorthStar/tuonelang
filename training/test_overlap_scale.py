"""Tests that the candidate index finds exactly the pairs every-pair
comparison finds. Run with ``python3 -m unittest discover -s training``.

``near_duplicates``, ``harvest_duplicates`` and ``closest`` used to compare
every pair. Their quadratic versions are kept below, verbatim, as the oracle,
and the indexed versions must return what they return on a synthetic corpus
of more than 2,000 items, with pairs planted just either side of every
threshold in use.
"""

import random
import sys
import unittest
from array import array
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from harvest import Harvested  # noqa: E402
from overlap import (  # noqa: E402
    BENCH_PROGRAM,
    EVAL_PROGRAM,
    TASK,
    TRAIN_PROGRAM,
    closest,
    harvest_duplicates,
    harvest_item,
    seed_item,
)
from seeds import Seed  # noqa: E402
from similarity import (  # noqa: E402
    MIN_IDENTICAL,
    MIN_SHINGLES,
    Item,
    Match,
    jaccard,
    near_duplicates,
    program_similarity,
)

# ---- the oracle: the quadratic implementations, verbatim ------------------


def oracle_near_duplicates(
    items: list[Item],
    against: list[Item] | None,
    program_threshold: float,
    task_threshold: float | None,
) -> list[Match]:
    """Every pair whose programs or tasks are at least as similar as the
    thresholds: ``items`` against ``against``, or, when that is ``None``,
    ``items`` against each other. Each pair is reported once, by its program
    when both match. A ``task_threshold`` of ``None`` compares programs only."""
    found = []
    pairs = (
        ((a, b) for a in items for b in against)
        if against is not None
        else ((a, b) for i, a in enumerate(items) for b in items[i + 1 :])
    )
    for a, b in pairs:
        score = program_similarity(a, b)
        if score >= program_threshold:
            found.append(Match(a, b, "program", score))
            continue
        if task_threshold is None:
            continue
        score = jaccard(a.task_fp, b.task_fp)
        if score >= task_threshold:
            found.append(Match(a, b, "task", score))
    return found


def oracle_harvest_duplicates(train: list[Seed], harvested: list[Harvested]) -> list[int]:
    """The indices into ``harvested`` of each example whose program copies a
    seed or an earlier harvested example."""
    kept = [seed_item(s, "seed") for s in train]
    dropped = []
    for i, h in enumerate(harvested):
        item = harvest_item(h)
        if any(program_similarity(item, k) >= TRAIN_PROGRAM for k in kept):
            dropped.append(i)
        else:
            kept.append(item)
    return dropped


def oracle_closest(items: list[Item], others: list[Item] | None, n: int) -> list[str]:
    """The ``n`` most similar pairs, by program or by task, for review."""
    pairs = (
        ((a, b) for a in items for b in others)
        if others is not None
        else ((a, b) for i, a in enumerate(items) for b in items[i + 1 :])
    )
    scored = sorted(
        (
            (max(program_similarity(a, b), jaccard(a.task_fp, b.task_fp)), a.label, b.label)
            for a, b in pairs
        ),
        reverse=True,
    )
    return [f"{score:.2f}  {a} ~ {b}" for score, a, b in scored[:n]]


def oracle_pairs(items: list[Item], against: list[Item] | None):
    """The pairs the oracle compares, in its order."""
    return (
        ((a, b) for a in items for b in against)
        if against is not None
        else ((a, b) for i, a in enumerate(items) for b in items[i + 1 :])
    )


def pair_scores(items: list[Item], against: list[Item] | None) -> tuple[array, array]:
    """The program and task score of every pair the oracle compares, in its
    order, from the unchanged functions. Scoring two thousand items against
    each other takes seconds, so it is done once and each threshold filters
    the scores (``oracle_near_duplicates_from``)."""
    programs, tasks = array("d"), array("d")
    for a, b in oracle_pairs(items, against):
        programs.append(program_similarity(a, b))
        tasks.append(jaccard(a.task_fp, b.task_fp))
    return programs, tasks


def oracle_near_duplicates_from(
    scores: tuple[array, array],
    items: list[Item],
    against: list[Item] | None,
    program_threshold: float,
    task_threshold: float | None,
) -> list[Match]:
    """``oracle_near_duplicates``, reading each pair's scores from
    ``pair_scores(items, against)`` instead of computing them."""
    found = []
    for (a, b), program, task in zip(oracle_pairs(items, against), *scores):
        if program >= program_threshold:
            found.append(Match(a, b, "program", program))
            continue
        if task_threshold is None:
            continue
        if task >= task_threshold:
            found.append(Match(a, b, "task", task))
    return found


# ---- the synthetic corpus --------------------------------------------------

THRESHOLDS = [(EVAL_PROGRAM, TASK), (BENCH_PROGRAM, TASK), (TRAIN_PROGRAM, None)]
"""The (program, task) thresholds ``overlap.py`` uses."""

TYPES = [
    a + b
    for a in ("Point", "Span", "Cell", "Node", "Edge", "Tree", "Heap", "Port")
    for b in ("", "Id", "Set", "Key")
]
CALLS = ["min", "max", "abs", "len", "push", "get", "sum", "parse"]
MODULES = ["core", "array", "str", "math", "collections"]
WORDS = """array index value count total largest smallest first last even odd sum
product average string byte prefix suffix word line number digit sign positive
negative zero list map key entry sorted reverse unique repeated pair window range
step limit bound return returns given take each every element position found
missing empty default compute check whether contains equal between before after
inside outside parse format""".split()
STATEMENTS = [
    "let {v} = {u} {op} {w};",
    "var {v} = {n};",
    "{v} = {v} {op} {u};",
    "if {v} {cmp} {u} {{ return {v}; }}",
    "for {x} in {u} {{ {v} = {v} {op} {x}; }}",
    "while {v} {cmp} {n} {{ {v} = {v} {op} 1; }}",
    "let {v} = std::{m}::{c}({u});",
    "let {v} = {T} {{ a: {u}, b: {w} }};",
    "match {v} {{ {T}::A => {u}, _ => {w} }}",
]
SHORT_BODIES = ["a", "a + a", "a * 2", "0 - a", "std::core::abs(a)", "if a > 0 { a } else { 0 }"]

SPLIT = 200
"""``corpus[:SPLIT]`` holds the first item of each planted pair and plays the
eval seeds against everything after it, and the training seeds for
``harvest_duplicates``."""

HARVEST = 1000
"""``corpus[SPLIT:HARVEST]`` holds the second item of each planted pair and
plays the harvested examples."""


def background(rng: random.Random, k: int) -> Item:
    """A random function and task. Half are one-line bodies under
    ``MIN_SHINGLES``, as many harvested call sites are; they all share header
    shingles, as real programs do."""
    t1, t2 = rng.choice(TYPES), rng.choice(TYPES)
    if rng.random() < 0.5:
        program = f"fn f{k}(take a: {t1}) -> {t1} {{\n    {rng.choice(SHORT_BODIES)}\n}}\n"
    else:
        names = "abcdefg"
        body = "".join(
            "    "
            + rng.choice(STATEMENTS).format(
                v=rng.choice(names),
                u=rng.choice(names),
                w=rng.choice(names),
                x=rng.choice(names),
                op=rng.choice("+-*/%"),
                cmp=rng.choice(["<", ">", "==", "!="]),
                n=rng.randint(0, 99),
                m=rng.choice(MODULES),
                c=rng.choice(CALLS),
                T=rng.choice(TYPES),
            )
            + "\n"
            for _ in range(rng.randint(1, 8))
        )
        program = (
            f"fn f{k}(take a: {t1}, in b: {t2}) -> {t1} {{\n{body}    a\n}}\n"
            f"\nspec f{k} {{\n    then f{k}(1) == 1;\n}}\n"
        )
    words = " ".join(rng.choice(WORDS) for _ in range(rng.randint(4, 12)))
    return Item(f"synthetic:{k}", f"Write `f{k}(a, b)` that returns the {words}.", program)


def planted_program(p: int, names: list[str]) -> str:
    """A program with one statement per name. Each name is a type no other
    planted program uses, so each statement adds five shingles of its own,
    and the header and tail add 20 more."""
    body = "".join(f"    x = {name}::step(x);\n" for name in names)
    return f"fn plant{p}(take x: Int) -> Int {{\n    x = x + 1;\n{body}    x\n}}\n"


BASES = {EVAL_PROGRAM: 45, BENCH_PROGRAM: 44, TRAIN_PROGRAM: 41}
"""Statements in each program threshold's planted base: 245, 240 and 225
shingles, so that adding 105, 60 and 25 lands exactly on 0.7, 0.8 and 0.9."""

SHORT = [
    "fn {f}(take {x}: Int) -> Int {{\n    {x} + {x}\n}}\n",
    "fn {f}(take {x}: Bool) -> Bool {{\n    !{x}\n}}\n",
    "fn {f}(take {x}: Int) -> Bool {{\n    {x} > 0\n}}\n",
    "fn {f}(take {x}: Float) -> Float {{\n    {x} * 2.0\n}}\n",
]
"""Short programs, compared only for an identical shape."""


@dataclass
class Planted:
    """A pair planted to score just below, at or just above a threshold."""

    a: Item
    b: Item
    what: str
    threshold: float
    reaches: bool

    def score(self) -> float:
        if self.what == "program":
            return program_similarity(self.a, self.b)
        return jaccard(self.a.task_fp, self.b.task_fp)


def straddling(base: Item, variants: list[Item], what: str, threshold: float) -> list[Planted]:
    """The variants of ``base`` scoring closest below ``threshold``, exactly
    on it and closest above it, as planted pairs."""
    pairs = [Planted(base, v, what, threshold, True) for v in variants]
    scored = [(p.score(), p) for p in pairs]
    below = max((s, i) for i, (s, _) in enumerate(scored) if s < threshold)
    above = min((s, i) for i, (s, _) in enumerate(scored) if s > threshold)
    found = [Planted(base, scored[below[1]][1].b, what, threshold, False), scored[above[1]][1]]
    found += [p for s, p in scored if s == threshold]
    return found


def planted_pairs(rng: random.Random) -> list[Planted]:
    """Program pairs around each program threshold and task pairs around the
    task threshold, each made by extending a base and by editing its end;
    and renamed copies of short programs."""
    found = []
    for p, (threshold, m) in enumerate(BASES.items()):
        names = [f"Plant{p}Base{i}" for i in range(m)]
        task = background(rng, 9000 + p).task
        base = Item(f"plant:{threshold}/base", task, planted_program(p, names))
        extended = [names + [f"Plant{p}Extra{i}" for i in range(e)] for e in range(1, 2 * m)]
        edited = [names[: m - r] + [f"Plant{p}Edit{i}" for i in range(r)] for r in range(1, m)]
        for how, variants in (("extended", extended), ("edited", edited)):
            items = [
                Item(f"plant:{threshold}/{how}{i}", background(rng, 9100 + i).task, planted_program(p, v))
                for i, v in enumerate(variants)
            ]
            found += straddling(base, items, "program", threshold)
    words = [f"word{i}" for i in range(62)]
    base = Item("plant:task/base", " ".join(words), "")
    extended = [words + [f"extra{i}" for i in range(e)] for e in range(1, 120)]
    edited = [words[: 62 - r] + [f"edit{i}" for i in range(r)] for r in range(1, 62)]
    for how, variants in (("extended", extended), ("edited", edited)):
        items = [Item(f"plant:task/{how}{i}", " ".join(v), "") for i, v in enumerate(variants)]
        found += straddling(base, items, "task", TASK)
    for s, template in enumerate(SHORT):
        a, b, c = (
            Item(f"short:{s}/{f}", f"Write `{f}`.", template.format(f=f, x=x))
            for f, x in (("one", "x"), ("two", "n"), ("three", "value"))
        )
        found += [Planted(a, b, "program", TRAIN_PROGRAM, True), Planted(a, c, "program", TRAIN_PROGRAM, True)]
    return found


def build_corpus() -> tuple[list[Item], list[Planted]]:
    """The background items with the planted pairs among them: each pair's
    first item in ``corpus[:SPLIT]`` and its second in
    ``corpus[SPLIT:HARVEST]``, both at shuffled positions. Some items share
    nothing with any other and one label, as tasks with no reference
    solution can."""
    rng = random.Random(116)
    planted = planted_pairs(rng)
    firsts = list({id(p.a): p.a for p in planted}.values())
    seconds = list({id(p.b): p.b for p in planted}.values())
    loners = [Item("synthetic:loner", f"Solve puzzle{k} quietly{k} alone{k}.", "") for k in range(6)]
    items = [background(rng, k) for k in range(2000)]
    n_head = SPLIT - len(firsts) - len(loners)
    n_middle = HARVEST - SPLIT - len(seconds)
    head = items[:n_head] + firsts + loners
    middle = items[n_head : n_head + n_middle] + seconds
    tail = items[n_head + n_middle :]
    rng.shuffle(head)
    rng.shuffle(middle)
    return head + middle + tail, planted


CORPUS, PLANTED = build_corpus()


def as_seed(item: Item, k: int) -> Seed:
    return Seed(concept="synthetic", task=item.task, solution=item.program, name=f"s{k}")


def as_harvested(item: Item, k: int) -> Harvested:
    return Harvested(origin="corpus", name=f"h{k}", task=item.task, solution=item.program)


class CorpusTest(unittest.TestCase):
    def test_the_corpus_has_two_thousand_items_and_the_plants(self):
        self.assertGreaterEqual(len(CORPUS), 2000)
        ids = {id(item) for item in CORPUS}
        self.assertEqual([p for p in PLANTED if id(p.a) not in ids or id(p.b) not in ids], [])

    def test_each_planted_pair_lands_on_its_side_of_its_threshold(self):
        for p in PLANTED:
            with self.subTest(a=p.a.label, b=p.b.label):
                score = p.score()
                if p.reaches:
                    self.assertGreaterEqual(score, p.threshold)
                else:
                    self.assertLess(score, p.threshold)
                if p.a.label.startswith("plant:"):  # not a short program, which scores 1.0
                    self.assertLess(abs(score - p.threshold), 0.04)

    def test_every_threshold_is_planted_below_on_and_above(self):
        for threshold, what in [*((t, "program") for t, _ in THRESHOLDS), (TASK, "task")]:
            with self.subTest(threshold=threshold, what=what):
                scores = {p.score() for p in PLANTED if p.what == what and p.threshold == threshold}
                self.assertTrue(any(s < threshold for s in scores))
                self.assertIn(threshold, scores)
                self.assertTrue(any(threshold < s < 1.0 for s in scores))

    def test_short_programs_are_planted_as_identical_shapes(self):
        short = [p for p in PLANTED if p.a.label.startswith("short:")]
        self.assertEqual(len(short), 2 * len(SHORT))
        for p in short:
            with self.subTest(a=p.a.label, b=p.b.label):
                self.assertGreaterEqual(len(p.a.program_shape), MIN_IDENTICAL)
                self.assertLess(len(p.a.program_fp), MIN_SHINGLES)
                self.assertNotEqual(p.a.program, p.b.program)
                self.assertEqual(p.score(), 1.0)


def chain() -> list[Item]:
    """Four harvested programs whose duplicates depend on which earlier ones
    were kept: the second copies the first; the third copies the second but
    not the first, so it is kept once the second is dropped; the fourth is
    the first renamed."""
    names = [f"ChainBase{i}" for i in range(BASES[TRAIN_PROGRAM])]
    second = names + [f"ChainExtra{i}" for i in range(4)]
    third = second + [f"ChainMore{i}" for i in range(4)]
    programs = [
        planted_program(7, names),
        planted_program(7, second),
        planted_program(7, third),
        planted_program(8, names),
    ]
    return [Item(f"chain:{k}", f"Chain link {k}.", program) for k, program in enumerate(programs)]


class ScaleTest(unittest.TestCase):
    """The indexed functions against the oracle on the whole corpus."""

    def assert_planted(self, found: list[Match], program_threshold: float, task_threshold: float | None):
        """Each planted pair at these thresholds is found exactly when it reaches its threshold."""
        pairs = {(id(m.a), id(m.b)) for m in found}
        for p in PLANTED:
            if (p.what, p.threshold) in (("program", program_threshold), ("task", task_threshold)):
                with self.subTest(a=p.a.label, b=p.b.label):
                    self.assertEqual((id(p.a), id(p.b)) in pairs, p.reaches)

    def test_near_duplicates_within_the_corpus_equals_the_oracle(self):
        scores = pair_scores(CORPUS, None)
        for program_threshold, task_threshold in THRESHOLDS:
            with self.subTest(program=program_threshold, task=task_threshold):
                expected = oracle_near_duplicates_from(scores, CORPUS, None, program_threshold, task_threshold)
                self.assert_planted(expected, program_threshold, task_threshold)
                self.assertEqual(near_duplicates(CORPUS, None, program_threshold, task_threshold), expected)

    def test_near_duplicates_against_other_material_equals_the_oracle(self):
        items, against = CORPUS[:SPLIT], CORPUS[SPLIT:]
        scores = pair_scores(items, against)
        for program_threshold, task_threshold in THRESHOLDS:
            with self.subTest(program=program_threshold, task=task_threshold):
                expected = oracle_near_duplicates_from(scores, items, against, program_threshold, task_threshold)
                self.assert_planted(expected, program_threshold, task_threshold)
                self.assertEqual(near_duplicates(items, against, program_threshold, task_threshold), expected)

    def test_the_scored_oracle_is_the_quadratic_oracle(self):
        for items, against in ((CORPUS[:SPLIT], None), (CORPUS[:SPLIT], CORPUS[SPLIT : SPLIT + 300])):
            scores = pair_scores(items, against)
            for program_threshold, task_threshold in THRESHOLDS:
                with self.subTest(against=against is not None, program=program_threshold, task=task_threshold):
                    self.assertEqual(
                        oracle_near_duplicates_from(scores, items, against, program_threshold, task_threshold),
                        oracle_near_duplicates(items, against, program_threshold, task_threshold),
                    )

    def test_harvest_duplicates_equals_the_oracle(self):
        train = [as_seed(item, k) for k, item in enumerate(CORPUS[:SPLIT])]
        harvested = [as_harvested(item, k) for k, item in enumerate(CORPUS[SPLIT:HARVEST])]
        links = [as_harvested(item, 1000 + k) for k, item in enumerate(chain())]
        for at, link in zip((100, 300, 500, 700), links):
            harvested.insert(at, link)
        expected = oracle_harvest_duplicates(train, harvested)
        # Copies of seeds and of earlier kept examples are dropped; the third
        # link is kept, since the link it copies was dropped.
        self.assertEqual([i in expected for i in (100, 300, 500, 700)], [False, True, False, True])
        seconds = {id(p.b) for p in PLANTED if p.what == "program" and p.threshold == TRAIN_PROGRAM and p.reaches}
        self.assertTrue(any(id(CORPUS[SPLIT + k]) in seconds for k in range(HARVEST - SPLIT)))
        self.assertEqual(harvest_duplicates(train, harvested), expected)

    def test_closest_equals_the_oracle(self):
        cases = {"within": (CORPUS[:SPLIT], None), "against": (CORPUS[:SPLIT], CORPUS[SPLIT : SPLIT + 200])}
        for name, (items, others) in cases.items():
            every_pair = oracle_closest(items, others, len(items) * len(others or items))
            with self.subTest(name, n="every pair and more"):
                # Some pairs share nothing, so the list ends in 0.00 rows.
                self.assertTrue(every_pair[-1].startswith("0.00  "))
                self.assertEqual(closest(items, others, len(every_pair) + 5), every_pair)
            # The oracle sorts every pair and keeps the first n, so its list
            # for n is every_pair[:n]. closest tries falling thresholds until
            # n pairs reach one; check lists that end just under each.
            scores = [float(line.split()[0]) for line in every_pair]
            ends = {next(k + 1 for k, s in enumerate(scores) if s < t) for t in (0.8, 0.6, 0.4, 0.2)}
            for n in sorted({1, 25, 1000} | ends):
                with self.subTest(name, n=n):
                    self.assertEqual(closest(items, others, n), every_pair[:n])
