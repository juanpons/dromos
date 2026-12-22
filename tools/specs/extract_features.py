#!/usr/bin/env python3
"""Extracts the scenarios of specs/BEHAVIOUR-SPECS.md into .feature files, unchanged.

Every fenced `gherkin` block becomes one file in test/features/, named after the block's area
tag and its feature: `@area-1.1` / `Feature: Units` gives `area-1.1-units.feature`. A file
this script wrote earlier and no block gives any more is removed.

    tools/specs/extract_features.py            write the files
    tools/specs/extract_features.py --check    fail if a file differs from the specs
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPECS = ROOT / "specs" / "BEHAVIOUR-SPECS.md"
FEATURES = ROOT / "test" / "features"

BLOCK = re.compile(r"^```gherkin[ \t]*\n(.*?)^```[ \t]*$", re.MULTILINE | re.DOTALL)
AREA = re.compile(r"@(area-[\w.]+)")
FEATURE = re.compile(r"^\s*Feature:\s*(.+?)\s*$", re.MULTILINE)


def name_of(block: str, number: int) -> str:
    area = AREA.search(block)
    feature = FEATURE.search(block)
    if not area or not feature:
        sys.exit(f"extract_features: gherkin block {number} has no @area tag or no Feature line")
    slug = re.sub(r"[^a-z0-9]+", "-", feature.group(1).lower()).strip("-")
    return f"{area.group(1)}-{slug}.feature"


def main() -> int:
    check = "--check" in sys.argv[1:]
    text = SPECS.read_text(encoding="utf-8").replace("\r\n", "\n")
    wanted = {}
    for number, match in enumerate(BLOCK.finditer(text), start=1):
        name = name_of(match.group(1), number)
        if name in wanted:
            sys.exit(f"extract_features: two gherkin blocks give {name}")
        wanted[name] = match.group(1)
    if not wanted:
        sys.exit(f"extract_features: no gherkin block in {SPECS}")

    FEATURES.mkdir(parents=True, exist_ok=True)
    stale = 0
    for name, block in wanted.items():
        path = FEATURES / name
        current = path.read_bytes().decode("utf-8") if path.exists() else None
        if current != block:
            stale += 1
            if check:
                print(f"extract_features: {path.relative_to(ROOT)} differs from the specs")
            else:
                path.write_bytes(block.encode("utf-8"))
    for path in FEATURES.glob("area-*.feature"):
        if path.name not in wanted:
            stale += 1
            if check:
                print(f"extract_features: {path.relative_to(ROOT)} is in no gherkin block")
            else:
                path.unlink()
    if check:
        return 1 if stale else 0
    print(f"extract_features: {len(wanted)} features, {stale} changed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
