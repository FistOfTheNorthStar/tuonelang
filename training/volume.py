"""How much tuonelang the training material holds: lines, bytes, specs and
``then`` assertions.

``generate.py`` records these counts in ``stats.json`` for the programs it
validated, and prints them as a short report; ``generate.py --stats-only``
prints the same report from the files on disk. This module only counts: it
calls no compiler and writes no file, so its tests need neither.

The rules, which ``README.md`` states and ``test_volume.py`` pins:

* A **line** is a line of the text with at least one non-whitespace
  character. Blank and whitespace-only lines are not counted; comment lines,
  ``///`` doc comments included, are, since a model learns from them too.
* **Bytes** are the UTF-8 length of the whole text, blank lines included.
* A **spec block** starts at a ``spec`` keyword at the top level (outside
  every brace, comment and string) and runs through the ``}`` that closes its
  first ``{``. Braces inside strings, characters and comments do not count.
  Its lines are the counted lines from the line holding ``spec`` through the
  line holding that ``}``; its bytes are those whole lines' bytes, newlines
  and any blank line between them included. A block nothing closes runs to
  the end of the text.
* An **assertion** is a ``then`` keyword inside a spec block. A ``then`` in a
  comment or a string is not one.

Tokens are ``similarity.py``'s, so both modules agree on what a comment or a
string is.
"""

from __future__ import annotations

import sys
from collections.abc import Iterable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from seeds import Seed  # noqa: E402
from similarity import _TOKEN  # noqa: E402

FIELDS = ("programs", "lines", "bytes", "spec_lines", "spec_bytes", "spec_blocks", "spec_assertions")
"""The keys of one volume record, all ints."""

ORIGINS = ("seed", "mutant", "harvested", "live")
"""The origins ``stats.json``'s ``volume`` keeps apart, in report order."""

RANKED = 10
"""How many of the largest and of the smallest concepts the report lists."""


def spec_blocks(text: str) -> list[tuple[int, int, int]]:
    """Each top-level spec block of ``text`` as ``(first line, last line,
    then count)``, lines numbered from 0."""
    blocks = []
    depth = 0  # braces open outside any spec block
    start = None  # the line of the open block's `spec`, if one is open
    opened = False  # whether the open block has reached its first `{`
    inner = 0  # braces open inside the open block
    then = 0
    line = last = 0
    for m in _TOKEN.finditer(text):
        kind, tok = m.lastgroup, m.group()
        if kind in ("ws", "comment"):
            line += tok.count("\n")
            continue
        last = line
        if start is None:
            if kind == "ident" and tok == "spec" and depth == 0:
                start, opened, inner, then = line, False, 0, 0
            elif tok == "{":
                depth += 1
            elif tok == "}":
                depth = max(0, depth - 1)
        elif tok == "{":
            opened = True
            inner += 1
        elif not opened:
            if tok in (";", "}"):
                start = None  # `spec` with no block after it
        elif tok == "}":
            inner -= 1
            if inner == 0:
                blocks.append((start, line, then))
                start = None
        elif kind == "ident" and tok == "then":
            then += 1
    if start is not None and opened:
        blocks.append((start, last, then))
    return blocks


def _measure_one(text: str) -> dict[str, int]:
    """The volume record of one program."""
    rows = text.split("\n")
    sizes = [len(row.encode()) + 1 for row in rows]
    sizes[-1] -= 1  # the last row has no newline after it
    blocks = spec_blocks(text)
    in_specs = {n for first, end, _ in blocks for n in range(first, end + 1)}
    return {
        "programs": 1,
        "lines": sum(1 for row in rows if row.strip()),
        "bytes": len(text.encode()),
        "spec_lines": sum(1 for n in in_specs if rows[n].strip()),
        "spec_bytes": sum(sizes[n] for n in in_specs),
        "spec_blocks": len(blocks),
        "spec_assertions": sum(then for *_, then in blocks),
    }


def measure(programs: Iterable[str]) -> dict[str, int]:
    """The summed volume record of ``programs``; all zeros for none."""
    total = dict.fromkeys(FIELDS, 0)
    for text in programs:
        for field, n in _measure_one(text).items():
            total[field] += n
    return total


def totals(seeds: list[Seed], harvested: list[str], live: list[str]) -> dict:
    """``stats.json``'s ``volume``: the solutions of ``seeds``, every one of
    their mutants, the ``harvested`` and the ``live`` programs, each measured
    on its own, and the sum of their lines."""
    volume = {
        "seed": measure(s.solution for s in seeds),
        "mutant": measure(m for s in seeds for m in s.mutants),
        "harvested": measure(harvested),
        "live": measure(live),
    }
    volume["total_lines"] = sum(volume[origin]["lines"] for origin in ORIGINS)
    return volume


def by_concept(seeds: list[Seed]) -> dict[str, dict[str, dict[str, int]]]:
    """``stats.json``'s ``volume_by_concept``: the seed and mutant records of
    each concept in ``seeds``."""
    grouped: dict[str, list[Seed]] = {}
    for seed in seeds:
        grouped.setdefault(seed.concept, []).append(seed)
    return {
        concept: {
            "seed": measure(s.solution for s in group),
            "mutant": measure(m for s in group for m in s.mutants),
        }
        for concept, group in grouped.items()
    }


def difficulties(seeds: list[Seed]) -> dict[str, int]:
    """``stats.json``'s ``difficulties``: how many of ``seeds`` have each
    difficulty that occurs, keyed by the difficulty as a string."""
    counts: dict[str, int] = {}
    for seed in seeds:
        counts[str(seed.difficulty)] = counts.get(str(seed.difficulty), 0) + 1
    return counts


def report(volume: dict, concepts: dict, validated: bool) -> str:
    """The volume report ``generate.py`` prints, from ``totals`` and
    ``by_concept``. ``validated`` is False for ``--stats-only``, which counted
    files and has no harvest."""
    if validated:
        out = [f"Volume: {volume['total_lines']:,} lines of validated tuonelang"]
    else:
        out = [
            "--stats-only: counted the files on disk and validated nothing; no compiler ran.",
            "Harvested examples are not counted, since harvesting needs the compiler.",
            "Live attempts are counted as recorded, including any the compiler no longer objects to.",
            "",
            f"Volume: {volume['total_lines']:,} lines counted, none validated",
        ]
    out.append(f"  {'':<10} {'lines':>9} {'spec lines':>11} {'spec blocks':>12} {'then':>7}")
    for origin in ORIGINS:
        r = volume[origin]
        if origin == "harvested" and not validated:
            out.append(f"  {origin:<10} not counted: harvesting needs the compiler")
            continue
        out.append(
            f"  {origin:<10} {r['lines']:>9,} {r['spec_lines']:>11,} "
            f"{r['spec_blocks']:>12,} {r['spec_assertions']:>7,}"
        )
    sizes = {c: v["seed"]["lines"] + v["mutant"]["lines"] for c, v in concepts.items()}
    width = max(map(len, sizes), default=0)
    for title, order in (
        ("Largest", sorted(sizes, key=lambda c: (-sizes[c], c))),
        ("Smallest", sorted(sizes, key=lambda c: (sizes[c], c))),
    ):
        out += ["", f"{title} concepts by seed and mutant lines:"]
        out += [f"  {c:<{width}} {sizes[c]:>7,}" for c in order[:RANKED]]
    return "\n".join(out)
