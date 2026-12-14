import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from xml.etree import ElementTree

import pytest

from jam_e2e.sharding import BATCH_COUNTS, AcceptanceFailed, estimate, manifest, matrix, partition, reconcile


def reports(tmp_path):
    ids = ["A-001", "B-001", "C-001"]
    folders = []
    for index in range(2):
        folder = tmp_path / str(index)
        folder.mkdir()
        receipt = manifest(ids, index, 2, "macos", "source", "producer")
        (folder / "shard.json").write_text(json.dumps(receipt))
        root = ElementTree.Element("testsuite")
        for case in receipt["selected"]:
            ElementTree.SubElement(root, "testcase", name=f"test_user_journey[{case}]")
        ElementTree.ElementTree(root).write(folder / "acceptance.xml")
        folders.append(folder)
    return ids, folders


def test_complete_disjoint_shards_reconcile(tmp_path):
    ids, folders = reports(tmp_path)
    assert partition(ids, 0, 2, "linux") == ["A-001", "C-001"]
    assert reconcile(folders, ids, "macos", "source", "producer")["cases"] == 3


@pytest.mark.parametrize("corruption", ["missing", "duplicate", "source", "producer",
                                       "catalog", "selected", "error", "failure", "skipped",
                                       "missing-case", "duplicate-case"])
def test_incomplete_or_failed_shards_cannot_be_green(tmp_path, corruption):
    ids, folders = reports(tmp_path)
    if corruption == "missing":
        folders.pop()
    elif corruption == "duplicate":
        folders[1] = folders[0]
    elif corruption in {"source", "producer", "catalog", "selected"}:
        p = folders[0] / "shard.json"
        r = json.loads(p.read_text())
        r["revision" if corruption == "source" else corruption] = "wrong"
        p.write_text(json.dumps(r))
    else:
        p = folders[0] / "acceptance.xml"
        root = ElementTree.parse(p).getroot()
        if corruption == "missing-case":
            root.remove(root[0])
        elif corruption == "duplicate-case":
            ElementTree.SubElement(root, "testcase", name=root[0].get("name"))
        else:
            ElementTree.SubElement(root[0], corruption)
        ElementTree.ElementTree(root).write(p)
    with pytest.raises((ValueError, TypeError)):
        reconcile(folders, ids, "macos", "source", "producer")


@pytest.mark.parametrize("index,count", [(None, 2), (0, 0), (-1, 2), (2, 2), (0, 4)])
def test_invalid_partitions_fail(index, count):
    with pytest.raises((ValueError, TypeError)):
        partition(["A", "B", "C"], index, count, "linux")


def test_real_pytest_shards_execute_the_entire_missing_app_contract(tmp_path):
    from jam_e2e.cases import CASES

    source = Path(__file__).parents[1]
    copied = tmp_path / "suite"
    shutil.copytree(source, copied, ignore=shutil.ignore_patterns(
        "artifacts", ".venv", "harness", "__pycache__", ".pytest_cache", "upstream"))
    env = dict(os.environ, PYTHONPATH=str(copied))
    platform = "macos" if sys.platform == "darwin" else "linux"
    combined = []
    reports = []
    for index in range(2):
        folder = tmp_path / f"results-{index}"
        command = [sys.executable, "-m", "pytest", "-c", "pyproject.toml", "tests", "-q",
                   "--platform", platform, "--shard-index", str(index), "--shard-count", "2",
                   "--source-revision", "source", "--fixture-producer", "producer",
                   "--artifacts-dir", str(folder), "--junitxml", str(folder / "acceptance.xml")]
        result = subprocess.run(command, cwd=copied, env=env, capture_output=True,
                                text=True, timeout=30)
        assert result.returncode == 1, result.stdout + result.stderr
        root = ElementTree.parse(folder / "acceptance.xml").getroot()
        reports.append(folder)
        cases = list(root.iter("testcase"))
        receipt = json.loads((folder / "shard.json").read_text())
        assert [c.get("name").removeprefix("test_user_journey[").removesuffix("]")
                for c in cases] == receipt["selected"]
        assert all(c.find("error") is not None and "Missing application artifact" in
                   c.find("error").get("message", "") for c in cases)
        assert not list(root.iter("skipped"))
        combined.extend(receipt["selected"])
        if index == 0:
            for extra in (["-k", "TERM"], ["-m", "acceptance"], ["--allow-subset"]):
                rejected_xml = tmp_path / "rejected-selection.xml"
                rejected = subprocess.run(command[:-1] + [str(rejected_xml), *extra], cwd=copied, env=env,
                                          capture_output=True, text=True, timeout=30)
                assert rejected.returncode == 4, rejected.stdout + rejected.stderr
    assert len(combined) == len(set(combined)) == len(CASES)
    assert set(combined) == {c.id for c in CASES}
    with pytest.raises(AcceptanceFailed) as rejected:
        reconcile(reports, [case.id for case in CASES], platform, "source", "producer")
    assert rejected.value.report["cases"] == rejected.value.report["missing_application"] == len(CASES)
    assert rejected.value.report["errors"] == len(CASES)
    assert rejected.value.report["passed"] == rejected.value.report["skipped"] == 0


@pytest.mark.parametrize("platform", ["linux", "macos"])
def test_long_and_remote_journeys_are_balanced_with_local_work_before_guest_use(platform):
    from jam_e2e.cases import CASES

    ids = [case.id for case in CASES]
    remote = {c.id for c in CASES if (c.fixture or "").startswith(
        ("remote-", "update-required", "usage-remote-"))}
    for count in (2, 4, 8, BATCH_COUNTS[platform]):
        batches = [partition(ids, i, count, platform) for i in range(count)]
        assert sorted(key for batch in batches for key in batch) == sorted(ids)
        for batch in batches:
            assert batch == sorted(batch, key=lambda key: (key in remote, ids.index(key)))
        peers = [len(remote.intersection(batch)) for batch in batches]
        assert max(peers) - min(peers) <= 1
        loads = [sum(estimate(c, platform)[1] for c in CASES if c.id in batch) for batch in batches]
        assert max(loads) < min(loads) * 1.05


def test_macos_remote_upgrade_never_competes_with_another_guest():
    from jam_e2e.cases import CASES

    ids = [case.id for case in CASES]
    upgrades = {case.id for case in CASES if case.fixture == "remote-update-available"}
    guests = {case.id for case in CASES if estimate(case, "macos")[0]}
    count = BATCH_COUNTS["macos"]
    for index in range(count):
        batch = set(partition(ids, index, count, "macos"))
        if upgrades.intersection(batch):
            assert len(guests.intersection(batch)) == 1
        assert len(guests.intersection(batch)) <= 2


def test_local_screen_readers_reuse_remote_ocr_without_overloading_the_batch(monkeypatch):
    from jam_e2e.sharding import SECONDS

    # The remote preview already requires OCR. The local preview can
    # share that installation only when it fits the remaining time.
    weights = {"PREVIEW-008": 100, "REMOTE-008": 90, "PREVIEW-003": 20,
               "COORD-013": 15, "AGENT-001": 15}
    for key, weight in weights.items():
        monkeypatch.setitem(SECONDS, (key, "macos"), weight)
    ids = list(weights)
    assert partition(ids, 0, 2, "macos") == ["PREVIEW-003", "PREVIEW-008"]
    monkeypatch.setitem(SECONDS, ("PREVIEW-003", "macos"), 40)
    assert "PREVIEW-003" in partition(ids, 1, 2, "macos")
    for index in range(len(ids)):
        assert len(partition(ids, index, len(ids), "macos")) == 1


def test_only_macos_batches_reading_text_from_pixels_install_ocr():
    from jam_e2e.cases import CASES

    jobs = matrix("macos")
    assert jobs[-1]["shard"] == "transport" and not jobs[-1].get("ocr")
    ids = [c.id for c in CASES]
    readers = set()
    for job in jobs[:-1]:
        if job["ocr"]:
            readers.update(partition(ids, job["shard"], job["count"], "macos"))
    assert {"PREVIEW-001", "SELECT-001", "REMOTE-011", "VISUAL-001",
            "RENAME-001", "SIDEBAR-001"} <= readers < set(ids)
    assert not any(job.get("ocr") for job in matrix("linux"))


def test_batch_costs_use_one_successful_observation_per_run_and_platform(tmp_path):
    from jam_e2e.timings import samples

    roots = []
    for run, platform, seconds in [(1, "linux", 6), (2, "macos", 40), (3, "macos", 60)]:
        root = tmp_path / str(run)
        roots.append(root)
        folder = root / "desktop-acceptance-runner-shard-0"
        folder.mkdir(parents=True)
        receipt = {"producer": str(run), "platform": platform, "selected": ["A", "B"]}
        (folder / "shard.json").write_text(json.dumps(receipt))
        (folder / "acceptance.xml").write_text(
            f'<testsuite><testcase name="test_user_journey[A]" time="{seconds}"/>'
            '<testcase name="test_user_journey[B]" time="90"><failure/></testcase></testsuite>'
        )
    assert samples([*roots, roots[-1]]) == {("A", "linux"): 6, ("A", "macos"): 50}


def test_timing_separates_parallel_elapsed_time_and_runner_work(tmp_path):
    ids, folders = reports(tmp_path)
    for folder, times in zip(folders, [(4, 9), (11,)], strict=True):
        xml = folder / "acceptance.xml"
        doc = ElementTree.parse(xml)
        for test, seconds in zip(doc.iter("testcase"), times, strict=True):
            test.set("time", str(seconds))
        doc.write(xml)

    timing = reconcile(folders, ids, "macos", "source", "producer")["timing"]
    assert timing["batches"] == [13, 11]
    assert timing["slowest"] == [("B-001", 11), ("C-001", 9), ("A-001", 4)]


def test_ci_summary_includes_each_platform_and_rejects_missing_batches(tmp_path):
    from jam_e2e.cases import CASES

    ids = [case.id for case in CASES]
    for platform, runner in (("macos", "macos-26"), ("linux", "ubuntu-24.04")):
        jobs = matrix(platform)
        assert jobs.pop() == {"shard": "transport"}
        assert len(jobs) == BATCH_COUNTS[platform]
        for job in jobs:
            i = job["shard"]
            folder = tmp_path / f"desktop-acceptance-{runner}-shard-{i}"
            folder.mkdir()
            receipt = manifest(ids, i, job["count"], platform, "revision", "run")
            (folder / "shard.json").write_text(json.dumps(receipt))
            suite = ElementTree.Element("testsuite")
            for key in receipt["selected"]:
                ElementTree.SubElement(suite, "testcase", name=f"test_user_journey[{key}]", time="2.25")
            ElementTree.ElementTree(suite).write(folder / "acceptance.xml")
    output = tmp_path / "summary.md"
    command = [sys.executable, "-m", "jam_e2e.sharding", str(tmp_path),
               "--revision", "revision", "--producer", "run"]

    def check(code):
        result = subprocess.run(command, cwd=Path(__file__).parents[1], capture_output=True,
                                text=True, env=dict(os.environ, GITHUB_STEP_SUMMARY=str(output)))
        assert result.returncode == code, result.stderr + result.stdout
        return json.loads((tmp_path / "summary.json").read_text())

    report = check(0)
    assert set(report) == {"macos", "linux"}
    assert output.read_text().count("The longest batch took") == 2
    assert sum(report["linux"]["timing"]["batches"]) == 2.25 * len(ids)
    (folder / "acceptance.xml").unlink()
    assert "error" in check(1)["linux"]
    assert "Incomplete test evidence" in output.read_text()
