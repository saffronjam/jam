"""Deterministic full-catalog partitions and strict evidence reconciliation."""

import argparse
import hashlib
import json
import os
from pathlib import Path
from xml.etree import ElementTree


# Keep scheduling and the required number of receipts in one place.
BATCH_COUNTS = {"linux": 14, "macos": 24}

# Approximate extra seconds observed in hosted macOS JUnit results.
MACOS_WAIT_COST = {
    "server_unresponsive": 60,
    "display_scale": 28,
    "takeover_rolled_back": 38,
    "upgrade_rolled_back": 25,
    "interrupt_remote_install": 34,
    "input_source": 15,
    "native_reduced_motion": 24,
}


def matrix(platform):
    count = BATCH_COUNTS[platform]
    return [dict(shard=i, count=count) for i in range(count)] + [dict(shard="transport")]


class AcceptanceFailed(ValueError):
    def __init__(self, report):
        super().__init__("Acceptance failures, errors and skips block publication")
        self.report = report


def estimate(case, platform):
    # Approximate setup and step costs from installed-app JUnit durations.
    # A restored, emulated Debian peer still takes longer than a local container.
    fixture = (case.fixture or "") if case else ""
    remote = fixture.startswith(("remote-", "update-required", "usage-remote-"))
    weight = 5 + (len(case.steps) if case else 0)
    if remote:
        weight += 62 if platform == "macos" else 5
    if platform == "macos" and case:
        # Replacing a server under emulation takes much longer than connecting.
        weight += 2 + sum(MACOS_WAIT_COST.get(step[0], 0) for step in case.steps)
        if fixture == "remote-update-available":
            weight += 120
        elif fixture == "remote-legacy":
            weight += 50
    if fixture.startswith("update-"):
        weight += 10
    return remote, weight


def partition(ids, index, count, platform):
    if len(ids) != len(set(ids)) or not ids:
        raise ValueError("Catalog must be nonempty and unique")
    if type(index) is not int or type(count) is not int:
        raise ValueError("Shard indices and counts must be integers")
    if not 1 <= count <= len(ids) or not 0 <= index < count:
        raise ValueError("Invalid or empty shard")
    from .cases import CASES

    # Start with the longest SSH journeys. Each batch gets a similar number of
    # guests, then local cases fill the remaining gaps in estimated work.
    known = {case.id: case for case in CASES}
    costs = {key: estimate(known.get(key), platform) for key in ids}
    loads = [0] * count
    guests = [0] * count
    assigned = {}
    for key in sorted(ids, key=costs.__getitem__, reverse=True):
        remote, weight = costs[key]
        batch = min(range(count), key=lambda i: (guests[i] if remote else 0, loads[i]))
        assigned[key] = batch
        loads[batch] += weight
        guests[batch] += int(remote)
    # Local runs can boot a guest during the first cases. Keep catalog order
    # within each group so JUnit and the planned receipt agree exactly.
    return sorted((key for key in ids if assigned[key] == index), key=lambda key: costs[key][0])


def manifest(ids, index, count, platform, revision, producer):
    selected = partition(ids, index, count, platform)
    if not revision or not producer:
        raise ValueError("Shard evidence requires source and fixture identities")
    return dict(schema=1, platform=platform, revision=revision, producer=producer,
                index=index, count=count, catalog=ids, selected=selected,
                catalog_sha256=hashlib.sha256(json.dumps(ids).encode()).hexdigest())


def reconcile(folders, expected, platform, revision, producer, count=2):
    """Require all cases exactly once, including setup/teardown success."""
    seen, indices = [], set()
    elapsed, batches = {}, [0.0] * count
    outcomes = dict(passed=0, failures=0, errors=0, skipped=0, missing_application=0)
    for folder in map(Path, folders):
        receipt = json.loads((folder / "shard.json").read_text())
        index = receipt["index"]
        if index in indices:
            raise ValueError("Duplicate shard")
        indices.add(index)
        wanted = manifest(expected, index, count, platform, revision, producer)
        if receipt != wanted:
            raise ValueError("Shard source, fixture, catalog or partition mismatch")
        root = ElementTree.parse(folder / "acceptance.xml").getroot()
        cases = list(root.iter("testcase"))
        ids = [c.get("name", "").removeprefix("test_user_journey[").removesuffix("]")
               for c in cases]
        if ids != receipt["selected"]:
            raise ValueError("JUnit cases differ from the assigned shard")
        for name, case in zip(ids, cases, strict=True):
            elapsed[name] = float(case.get("time", 0))
            batches[index] += elapsed[name]
            failure = case.find("failure")
            error = case.find("error")
            skip = case.find("skipped")
            outcomes["failures"] += failure is not None
            outcomes["errors"] += error is not None
            outcomes["skipped"] += skip is not None
            outcomes["passed"] += all(outcome is None for outcome in (failure, error, skip))
            if error is not None and "Missing application artifact" in error.get("message", ""):
                outcomes["missing_application"] += 1
        seen.extend(ids)
    if indices != set(range(count)) or len(seen) != len(expected) or set(seen) != set(expected):
        raise ValueError("Missing, duplicate or incomplete catalog evidence")
    timing = dict(batches=[round(seconds, 3) for seconds in batches],
                  slowest=sorted(elapsed.items(), key=lambda item: -item[1])[:10])
    report = dict(platform=platform, cases=len(seen), revision=revision, producer=producer,
                  timing=timing, **outcomes)
    if outcomes["passed"] != len(seen):
        raise AcceptanceFailed(report)
    return report


def desktop_summary(results, output):
    print("### Installed desktop tests", file=output)
    print("Case times include setup and teardown. Batches can run in parallel.", file=output)
    for platform, result in results.items():
        print(f"\n#### {platform}", file=output)
        if "timing" not in result:
            print("Incomplete test evidence. See the reconciliation log.", file=output)
            continue
        timing = result["timing"]
        batches = timing["batches"]
        print(f"{result['passed']} of {result['cases']} passed. "
              f"The longest batch took {max(batches):.1f}s. "
              f"All batches used {sum(batches):.1f}s of runner time.", file=output)
        print("\n| Slowest cases | Seconds |\n| --- | ---: |", file=output)
        for key, seconds in timing["slowest"]:
            print(f"| {key} | {seconds:.1f} |", file=output)


def main():
    from .cases import CASES

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--producer", required=True)
    args = parser.parse_args()
    results = {}
    for platform, runner in (("macos", "macos-26"), ("linux", "ubuntu-24.04")):
        count = BATCH_COUNTS[platform]
        folders = [args.root / f"desktop-acceptance-{runner}-shard-{i}" for i in range(count)]
        try:
            results[platform] = reconcile(folders, [case.id for case in CASES], platform,
                                          args.revision, args.producer, count)
        except AcceptanceFailed as error:
            results[platform] = {**error.report, "error": str(error)}
        except Exception as error:
            results[platform] = {"error": str(error)}
    report = json.dumps(results, indent=2)
    args.root.mkdir(parents=True, exist_ok=True)
    (args.root / "summary.json").write_text(report + "\n")
    print(report)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a") as output:
            desktop_summary(results, output)
    return int(any("error" in result for result in results.values()))


if __name__ == "__main__":
    raise SystemExit(main())
