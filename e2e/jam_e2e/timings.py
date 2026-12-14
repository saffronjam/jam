"""Refresh the scheduling estimates from downloaded desktop acceptance artifacts."""

import argparse
import csv
import json
from collections import defaultdict
from pathlib import Path
from statistics import median
from xml.etree import ElementTree

HISTORY = Path(__file__).parents[1] / "desktop-seconds.csv"
PLATFORMS = ("linux", "macos")


def load():
    with HISTORY.open(newline="") as stream:
        return {(row["case"], platform): int(row[platform])
                for row in csv.DictReader(stream) for platform in PLATFORMS if row[platform]}


def samples(roots):
    results = defaultdict(dict)
    for root in roots:
        for path in root.glob("desktop-acceptance-*-shard-*/acceptance.xml"):
            shard = json.loads(path.with_name("shard.json").read_text())
            for case in ElementTree.parse(path).iter("testcase"):
                if any(case.find(tag) is not None for tag in ("error", "failure", "skipped")):
                    continue
                key = case.get("name").removeprefix("test_user_journey[").removesuffix("]")
                seconds = float(case.get("time"))
                if seconds > 0 and key in shard["selected"]:
                    results[key, shard["platform"]][shard["producer"]] = seconds
    return {key: max(1, round(median(values.values()))) for key, values in results.items()}


def main():
    from .cases import CASES

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roots", nargs="+", type=Path)
    estimates = samples(parser.parse_args().roots)
    if not estimates:
        parser.error("No successful desktop cases found")
    timings = load() if HISTORY.exists() else {}
    timings.update(estimates)
    with HISTORY.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["case", *PLATFORMS])
        for case in sorted(CASES, key=lambda case: case.id):
            writer.writerow([case.id, *(timings.get((case.id, platform)) for platform in PLATFORMS)])


if __name__ == "__main__":
    main()
