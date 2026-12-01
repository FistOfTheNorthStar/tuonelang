"""Tests for the volume counts in ``volume.py``. Run with
``python3 -m unittest discover -s training``; no compiler is needed.
"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from seeds import Seed  # noqa: E402
from volume import by_concept, difficulties, measure, report, totals  # noqa: E402

# A function before and after the spec; inside it, a struct literal and an
# `if` nest braces, and a string and a comment hold a `}` and the word `then`.
PROGRAM = """\
/// Doubles `x`, then returns it.
fn double(take x: Int) -> Int {
    x + x
}

spec double {
    given p = Point { x: 1 };
    // a stray } and then nothing
    when s = "} then {";
    if p.x == 1 {
        then double(p.x) == 2;
    }
    then double(3) == 6;
}

fn after() -> Int {
    0
}
"""


class Lines(unittest.TestCase):
    def test_blank_and_whitespace_only_lines_are_not_counted(self):
        r = measure(["fn f() {}\n\n   \n\t\nfn g() {}\n"])
        self.assertEqual(r["lines"], 2)

    def test_comment_lines_are_counted(self):
        r = measure(["// a comment\n/// a doc comment\nfn f() {}\n"])
        self.assertEqual(r["lines"], 3)

    def test_bytes_count_everything_in_utf8(self):
        text = "// ä\n\n  \nfn f() {}\n"
        self.assertEqual(measure([text])["bytes"], len(text) + 1)  # `ä` is two bytes

    def test_no_programs_is_all_zeros(self):
        self.assertEqual(
            measure([]),
            {
                "programs": 0,
                "lines": 0,
                "bytes": 0,
                "spec_lines": 0,
                "spec_bytes": 0,
                "spec_blocks": 0,
                "spec_assertions": 0,
            },
        )


class Specs(unittest.TestCase):
    def test_a_spec_block_runs_to_the_brace_that_closes_it(self):
        r = measure([PROGRAM])
        self.assertEqual(r["lines"], 16)
        self.assertEqual(r["spec_blocks"], 1)
        # From `spec double {` through its `}`: nine lines, none blank.
        self.assertEqual(r["spec_lines"], 9)
        block = PROGRAM[PROGRAM.index("spec double") : PROGRAM.index("\n\nfn after") + 1]
        self.assertEqual(r["spec_bytes"], len(block.encode()))

    def test_then_in_a_comment_or_string_is_not_an_assertion(self):
        self.assertEqual(measure([PROGRAM])["spec_assertions"], 2)

    def test_then_outside_a_spec_is_not_an_assertion(self):
        text = "/// sort, then scan\nfn f() -> Int {\n    0\n}\n"
        r = measure([text])
        self.assertEqual((r["spec_blocks"], r["spec_assertions"]), (0, 0))

    def test_a_spec_named_by_a_string(self):
        text = 'module example;\n\nspec "std::core::min" {\n    then std::core::min(2, 5) == 2;\n}\n'
        r = measure([text])
        self.assertEqual((r["spec_blocks"], r["spec_lines"], r["spec_assertions"]), (1, 3, 1))

    def test_blank_lines_in_a_spec_are_bytes_but_not_lines(self):
        text = "spec f {\n\n    then f() == 1;\n}\n"
        r = measure([text])
        self.assertEqual((r["spec_lines"], r["spec_bytes"]), (3, len(text)))

    def test_two_spec_blocks(self):
        text = "spec a {\n    then a() == 1;\n}\n\nspec b {\n    then b() == 2;\n    then b() != 3;\n}\n"
        r = measure([text])
        self.assertEqual((r["spec_blocks"], r["spec_lines"], r["spec_assertions"]), (2, 7, 3))


class Seeds(unittest.TestCase):
    def seed(self, concept: str, solution: str, mutants: tuple[str, ...] = (), difficulty: int = 0) -> Seed:
        return Seed(concept=concept, task="", solution=solution, mutants=mutants, difficulty=difficulty)

    def test_a_seed_with_two_mutants(self):
        seed = self.seed(
            "loops",
            "fn f() -> Int {\n    1\n}\n",
            ("fn f() -> Int {\n    2\n}\n", "// wrong\n\nfn f() -> Int {\n    3\n}\n"),
        )
        volume = totals([seed], [], [])
        self.assertEqual(volume["seed"]["programs"], 1)
        self.assertEqual(volume["seed"]["lines"], 3)
        self.assertEqual(volume["mutant"]["programs"], 2)
        self.assertEqual(volume["mutant"]["lines"], 3 + 4)
        self.assertEqual(volume["harvested"], measure([]))
        self.assertEqual(volume["total_lines"], 10)

    def test_totals_add_the_harvested_and_live_lines(self):
        seed = self.seed("loops", "fn f() {}\n")
        volume = totals([seed], ["fn h() {}\n", "fn i() {}\n"], ["fn l() {\n}\n"])
        self.assertEqual(volume["harvested"]["programs"], 2)
        self.assertEqual(volume["live"]["lines"], 2)
        self.assertEqual(volume["total_lines"], 1 + 2 + 2)

    def test_volume_is_grouped_by_concept(self):
        seeds = [
            self.seed("loops", "fn a() {}\n", ("fn a() {\n}\n",)),
            self.seed("hash-map", "fn b() {}\n// b\n"),
            self.seed("loops", "fn c() {}\n"),
        ]
        concepts = by_concept(seeds)
        self.assertEqual(sorted(concepts), ["hash-map", "loops"])
        self.assertEqual(concepts["loops"]["seed"]["programs"], 2)
        self.assertEqual(concepts["loops"]["seed"]["lines"], 2)
        self.assertEqual(concepts["loops"]["mutant"]["lines"], 2)
        self.assertEqual(concepts["hash-map"]["seed"]["lines"], 2)
        self.assertEqual(concepts["hash-map"]["mutant"], measure([]))

    def test_difficulties_count_only_the_values_that_occur(self):
        seeds = [self.seed("a", "", difficulty=d) for d in (2, 0, 2, 5)]
        self.assertEqual(difficulties(seeds), {"0": 1, "2": 2, "5": 1})


class Report(unittest.TestCase):
    def concepts(self, n: int) -> list[Seed]:
        # Concept `c<k>` has k + 1 lines; c03 and c04's twin `d03` tie.
        seeds = [Seed(concept=f"c{k:02}", task="", solution="x\n" * (k + 1)) for k in range(n)]
        return seeds + [Seed(concept="d03", task="", solution="x\n" * 4)]

    def ranked(self, text: str, title: str) -> list[str]:
        lines = text.splitlines()
        start = lines.index(f"{title} concepts by seed and mutant lines:") + 1
        return [line.split()[0] for line in lines[start : start + 10]]

    def test_the_ten_largest_and_smallest_concepts_ties_by_name(self):
        seeds = self.concepts(25)
        text = report(totals(seeds, [], []), by_concept(seeds), validated=True)
        self.assertEqual(self.ranked(text, "Largest"), [f"c{k}" for k in range(24, 14, -1)])
        self.assertEqual(
            self.ranked(text, "Smallest"),
            ["c00", "c01", "c02", "c03", "d03", "c04", "c05", "c06", "c07", "c08"],
        )

    def test_a_count_of_the_files_says_it_validated_nothing(self):
        seeds = self.concepts(3)
        text = report(totals(seeds, [], []), by_concept(seeds), validated=False)
        self.assertIn("validated nothing", text)
        self.assertIn("harvested  not counted", text)
        self.assertNotIn("lines of validated", text)


if __name__ == "__main__":
    unittest.main()
