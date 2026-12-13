"""One inventory of behavior guarantees, verified against executable tests."""
import argparse
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def native_cases():
    return [case["id"] for name in ("task-states.json", "shortcut-states.json", "git-summaries.json")
            for case in json.loads((ROOT / name).read_text())]


def persistence_tests():
    source = (ROOT.parent / "crates/jam/tests/persistence.rs").read_text()
    tests = re.findall(r"^#\[test\]\nfn (term_(\d{3})_\w+)\(\)", source, re.MULTILINE)
    owners = {"TERM-" + number: name for name, number in tests}
    if len(owners) != len(tests):
        raise ValueError("Duplicate PTY test ID")
    return owners


def validate(ledger, desktop, native, persistence=()):
    if ledger["schema"] != 2:
        raise ValueError("Unsupported coverage schema")
    owners = {}
    for suite, cases in (("desktop", desktop), ("native", native), ("pty", persistence)):
        for case in cases:
            if not case or case in owners:
                raise ValueError(f"Missing or duplicate test ID: {case}")
            owners[case] = suite
    rows = ledger["behaviors"]
    if not rows or len({r["id"] for r in rows}) != len(rows):
        raise ValueError("Behavior IDs must be unique")
    mapped = set()
    for row in rows:
        if (not row["id"] or not row["cases"] or not row["assertions"]
                or any(not isinstance(a, str) or not a.strip() for a in row["assertions"])):
            raise ValueError(f"Incomplete behavior: {row['id']}")
        if len(set(row["cases"])) != len(row["cases"]):
            raise ValueError(f"Duplicate mapping: {row['id']}")
        mapped.update(row["cases"])
    if mapped != set(owners):
        raise ValueError(f"Unmapped tests: {sorted(owners.keys() - mapped)}, "
                         f"missing tests: {sorted(mapped - owners.keys())}")
    return owners


def inventory():
    from .cases import CASES

    ledger = json.loads((ROOT / "coverage.json").read_text())
    owners = validate(ledger, [c.id for c in CASES], native_cases(),
                      persistence_tests())
    return ledger, owners


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    ledger, owners = inventory()
    print(f"{len(ledger['behaviors'])} behaviors, {len(owners)} executable scenarios")
    if not args.check:
        for row in ledger["behaviors"]:
            print(row["title"])
            for assertion in row["assertions"]:
                print(f"  - {assertion}")
            for suite in sorted(set(owners.values())):
                cases = [key for key in row["cases"] if owners[key] == suite]
                if cases:
                    print(" ", suite, *cases)


if __name__ == "__main__":
    main()
