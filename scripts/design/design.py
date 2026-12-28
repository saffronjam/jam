#!/usr/bin/env python3
"""List, get, capture or check Jam's design references offline."""
import argparse
import ctypes
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, nullcontext
import fcntl
import hashlib
from html import escape
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import tarfile

try:
    import tomllib
except ImportError:
    # Apple's bundled Python is often first on PATH even with Homebrew installed.
    for minor in range(15, 10, -1):
        binary = shutil.which(f"python3.{minor}")
        if binary:
            os.execv(binary, [binary, *sys.argv])
    raise SystemExit("just design requires Python 3.11 or newer")

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
DEST = ROOT / "docs/design"
# First immutable checkout containing both original capture adapters.
ORIGINAL_GALLERIES = "5a54ee60f2790e5679c65bb2e479623bc2647852"
DEFAULT = dict(source="fixture", actions=[], width=1200, height=760, panels=0, sheet=False, popover=False, position="center",
               theme="midnight", scheme="dark", note="")
SLUG = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")


def catalog(directory):
    cases = {}
    for file in sorted(directory.glob("*/*.toml")):
        group, name = file.parent.name, file.stem
        fields = tomllib.loads(file.read_text())
        if not (SLUG.fullmatch(name) and SLUG.fullmatch(group) and fields.get("title")):
            raise ValueError(f"{file}: expected group/name.toml and a title")
        unknown = set(fields) - DEFAULT.keys() - {"title", "motion"}
        if unknown:
            raise ValueError(f"{file}: unknown fields {sorted(unknown)}")
        case = DEFAULT | fields
        if any(type(case[k]) is not type(v) for k, v in DEFAULT.items()) or not isinstance(case["title"], str):
            raise ValueError(f"{file}: invalid field type")
        if not (all(isinstance(a, str) and a.strip() for a in case["actions"])
                and case["source"] in ("shipped", "fixture", "native") and case["scheme"] in ("dark", "light")
                and case["position"] in ("center", "top", "bottom") and case["width"] >= 800 and case["height"] >= 520 and case["panels"] >= 0):
            raise ValueError(f"{file}: invalid scene parameters")
        if "motion" in case and (not isinstance(case["motion"], str) or not case["motion"].strip()):
            raise ValueError(f"{file}: describe the animated part of the window")
        if case["source"] in ("shipped", "native"):
            fixed = DEFAULT.keys() - {"source", "note", "actions"}
            if any(case[k] != DEFAULT[k] for k in fixed) or (case["source"] == "shipped" and case["actions"]):
                raise ValueError(f"{file}: the release preview has a fixed viewport, theme and scene")
        key = group + "." + name
        cases[key] = dict(case, id=key, image=f"{group}/{name}.png")
    if not cases:
        raise ValueError("No design cases found")
    return cases


def selected(cases, case_ids, groups):
    missing = (set(case_ids) - cases.keys()) | (set(groups) - {k.split(".")[0] for k in cases})
    if missing:
        raise ValueError("Unknown design case or group: " + ", ".join(sorted(missing)))
    return [c for k, c in cases.items() if not (case_ids or groups) or k in case_ids or k.split(".")[0] in groups]


def saved_image(platform, case_id):
    tree = DEST / platform
    manifest = tree / "manifest.json"
    if not manifest.is_file():
        raise ValueError(f"No saved screenshot gallery for {platform}")
    for case in json.loads(manifest.read_text())["cases"]:
        if case["id"] == case_id:
            path = tree / case["image"]
            if not path.is_file():
                raise ValueError(f"Missing screenshot for {case_id}: {path}")
            return path
    raise ValueError(f"No saved screenshot for {case_id} on {platform}. Run 'just design list' to find case IDs.")


def adapter_for(platform, directory=HERE):
    path = directory / "platforms" / platform / "adapter.py"
    spec = importlib.util.spec_from_file_location(f"design_platform_{platform}_{abs(hash(path.resolve()))}", path, submodule_search_locations=[str(path.parent)])
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


@contextmanager
def historical_adapter(platform, revision):
    # Reproduce the driver, fixture data and actions as well as the app binary.
    with tempfile.TemporaryDirectory(prefix="jam-design-driver-") as temp:
        with tempfile.TemporaryFile() as archive:
            subprocess.run(["git", "archive", revision, "scripts/design"], cwd=ROOT, stdout=archive, check=True)
            archive.seek(0)
            with tarfile.open(fileobj=archive) as tar:
                tar.extractall(temp, filter="data")
        directory = Path(temp) / "scripts/design"
        module = adapter_for(platform, directory)
        module.ROOT = ROOT
        if revision == ORIGINAL_GALLERIES:
            original = module.Adapter
            module.Adapter = lambda work, cases, revision: original(work, cases)
            reference = getattr(module, "reference_case", lambda case: case)
            module.reference_case = lambda case, revision: reference(case)
        yield module, catalog(directory / "cases")


def validate_png(path, case):
    data = path.read_bytes()
    if (len(data) < 1024 or data[:16] != b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"
            or struct.unpack(">II", data[16:24]) != (2 * case["width"], 2 * case["height"])
            or data[-8:] != b"IEND\xaeB\x60\x82"):
        raise ValueError(f"{case['id']}: incomplete PNG or unexpected dimensions")
    return hashlib.sha256(data).hexdigest()


def saved_entries(tree):
    manifest = tree / "manifest.json"
    if not manifest.exists():
        return {}
    saved = json.loads(manifest.read_text())
    return {entry["id"]: {"revision": saved["release"]["commit"], "driver_revision": ORIGINAL_GALLERIES, **entry}
            for entry in saved["cases"]}


def saved_pending(tree):
    manifest = tree / "manifest.json"
    return json.loads(manifest.read_text()).get("pending", {}) if manifest.exists() else {}


def write_index(tree, entries, platform, release, pending):
    rows = [f'<article id="{escape(key)}"><h2>{escape(key)}</h2>'
            f'<p><strong>First capture pending</strong> {escape(pending[key])}</p></article>'
            for key in sorted(pending)]
    for c in sorted(entries.values(), key=lambda c: c["id"]):
        title, key, path = map(escape, [c["title"], c["id"], c["image"]])
        actions = " → ".join(c["actions"]) or "Open the preview workspace"
        rows.append(f'<article id="{key}"><a href="{path}"><img loading="lazy" src="{path}" alt="{title}"></a>'
                    f'<h2>{title}</h2><a href="#{key}">{key}</a><p>{escape(actions)}</p>'
                    f'<small>{escape(c["revision"][:12])} · {c["source"]} · {c["width"]} × {c["height"]} pt · {c["theme"]} / {c["scheme"]}</small>'
                    + (f'<p><strong>Stale</strong> {escape(c["stale"])}</p>' if c.get("stale") else "")
                    + (f'<p><strong>Design note</strong> {escape(c["note"])}</p>' if c["note"] else "") + "</article>")
    (tree / "index.html").write_text((HERE / "gallery.html").read_text()
                                    .replace("{{title}}", escape(f"Jam / {platform}"))
                                    .replace("{{cases}}", "\n".join(rows)))
    value = dict(platform=platform, release=release, scale=2, cases=[entries[k] for k in sorted(entries)])
    if pending:
        value["pending"] = {key: pending[key] for key in sorted(pending)}
    (tree / "manifest.json").write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def publish(staged, destination):
    if not destination.exists():
        staged.rename(destination)
        return
    # Swap entire directory trees. Readers never observe a half-updated batch;
    # after a successful swap the temporary directory owns the old generation.
    libc = ctypes.CDLL(None, use_errno=True)
    if sys.platform == "darwin":
        result = libc.renamex_np(os.fsencode(staged), os.fsencode(destination), 2)
    elif sys.platform == "linux":
        result = libc.renameat2(-100, os.fsencode(staged), -100, os.fsencode(destination), 2)
    else:
        raise ValueError("This platform has no supported atomic directory swap")
    if result:
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error))


def mark_stale(tree, platform, choices, reason, release):
    entries = saved_entries(tree)
    pending = saved_pending(tree)
    for c in choices:
        key = c["id"]
        record, field = (entries[key], "stale") if key in entries else (pending, key)
        reasons = record.get(field, "").splitlines()
        if reason not in reasons:
            record[field] = "\n".join([*reasons, reason])
    with tempfile.TemporaryDirectory(prefix=".design-", dir=tree.parent) as temp:
        staged = Path(temp) / "generation"
        if tree.exists():
            shutil.copytree(tree, staged)
        else:
            staged.mkdir()
        write_index(staged, entries, platform, release, pending)
        publish(staged, tree)


def batch(dest, platform, choices, scoped, check, adapter, revision=None, driver_revision=None):
    tree = dest / platform
    previous = saved_entries(tree)
    revision = revision or adapter.RELEASE["commit"]
    if hasattr(adapter, "reference_case"):
        choices = [adapter.reference_case(case, revision) for case in choices]
    entries = previous.copy() if scoped else {}
    if check and not scoped and set(previous) != {c["id"] for c in choices}:
        raise ValueError("Baseline case set differs from catalog. Run a full capture.")
    with tempfile.TemporaryDirectory(prefix=".design-", dir=None if check else dest) as temporary, tempfile.TemporaryDirectory(prefix="jam-design-", dir="/tmp") as work:
        staged = Path(temporary) / "generation"
        if scoped and tree.exists() and not check:
            shutil.copytree(tree, staged)
        else:
            staged.mkdir()
        runner = adapter.Adapter(Path(work), choices, revision)
        drift = []
        def render(c):
            out = staged / c["image"]
            out.parent.mkdir(exist_ok=True)
            out.unlink(missing_ok=True)
            runner.capture(c, out)
            return out, validate_png(out, c)

        # Native foreground adapters use one display. Headless adapters can own
        # a separate display for each concurrent case.
        count = getattr(adapter, "CAPTURE_WORKERS", 1)
        with (ThreadPoolExecutor(max_workers=count) if count > 1 else nullcontext()) as workers:
            captures = (workers.map if workers else map)(render, choices)
            for n, (c, (out, digest)) in enumerate(zip(choices, captures), 1):
                print(f"[{n}/{len(choices)}] {c['id']}", flush=True)
                entries[c["id"]] = dict(c, sha256=digest, environment=runner.environment, revision=revision,
                                         driver_revision=driver_revision or revision)
                if check:
                    ref = tree / c["image"]
                    expected = previous.get(c["id"], {})
                    metadata = {k: v for k, v in expected.items() if k not in ("environment", "revision", "driver_revision", "stale")}
                    valid = ref.is_file() and metadata == dict(c, sha256=validate_png(ref, c))
                    if not valid or (digest != expected["sha256"] and not runner.matches(ref, out, c)):
                        drift.append(c["id"])
        if drift:
            raise ValueError("Design drift in " + ", ".join(drift))
        if not check:
            pending = saved_pending(tree) if scoped else {}
            write_index(staged, entries, platform, adapter.RELEASE,
                        {key: reason for key, reason in pending.items() if key not in entries})
            publish(staged, tree)
    print(f"{'Checked' if check else 'Captured'} {len(choices)} cases for {platform}.")


def main():
    platforms = sorted(p.parent.name for p in (HERE / "platforms").glob("*/adapter.py"))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["list", "get", "capture", "check", "mark-stale"], default="list", nargs="?")
    parser.add_argument("case_id", nargs="?", metavar="GROUP.NAME", help="case to look up with get")
    parser.add_argument("--platform", choices=platforms, default="macos")
    parser.add_argument("--case", action="append", default=[], metavar="GROUP.NAME")
    parser.add_argument("--group", action="append", default=[])
    parser.add_argument("--stale", action="store_true", help="select only flagged cases")
    parser.add_argument("--reason", help="describe the visible change requiring a new capture")
    args = parser.parse_intermixed_args()
    if args.stale and args.command not in ("list", "capture"):
        parser.error("--stale applies to list or capture")
    if args.command == "mark-stale" and not (args.reason or "").strip():
        parser.error("mark-stale requires --reason")
    if args.reason is not None and args.command != "mark-stale":
        parser.error("--reason applies to mark-stale")
    if args.command == "get":
        ids = ([args.case_id] if args.case_id else []) + args.case
        if len(ids) != 1 or args.group:
            parser.error("get requires exactly one case, e.g. just design get menus.chip --platform macos")
        print(saved_image(args.platform, ids[0]))
        return
    if args.case_id:
        parser.error(f"{args.command} takes case IDs via --case {args.case_id}")
    choices = selected(catalog(HERE / "cases"), args.case, args.group)
    adapter = adapter_for(args.platform)
    tree = DEST / args.platform
    # Hold the same lock from queue selection through atomic publication.
    lock = os.open(DEST, os.O_RDONLY)
    try:
        fcntl.flock(lock, fcntl.LOCK_SH if args.command == "list" else fcntl.LOCK_EX | fcntl.LOCK_NB)
        entries = saved_entries(tree)
        pending = saved_pending(tree)
        if args.stale:
            choices = [c for c in choices if c["id"] in pending or entries.get(c["id"], {}).get("stale")]
            if not choices:
                print(f"0 stale cases for {args.platform}.")
                return
        if args.command == "list":
            for case in choices:
                if case["id"] in pending:
                    print(f"{case['id']:<35} {case['title']}  [first capture] {pending[case['id']]}")
                    continue
                stale = entries.get(case["id"], {}).get("stale")
                print(f"{case['id']:<35} {case['title']}" + (f"  [stale] {stale}" if stale else ""))
            return
        if args.command == "mark-stale":
            mark_stale(tree, args.platform, choices, args.reason.strip(), adapter.RELEASE)
            print(f"Marked {len(choices)} cases stale for {args.platform}.")
            return
        scoped = bool(args.case or args.group or args.stale)
        if args.command == "capture":
            revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=HERE, text=True).strip()
            with historical_adapter(args.platform, revision) as (runner, committed):
                batch(DEST, args.platform, [committed[c["id"]] for c in choices], scoped, False, runner, revision)
        else:
            if not scoped and set(entries) != {c["id"] for c in choices}:
                raise ValueError("Baseline case set differs from catalog. Run a full capture.")
            revisions = {}
            for case in choices:
                if case["id"] not in entries:
                    raise ValueError("Missing baseline for " + case["id"])
                entry = entries[case["id"]]
                revisions.setdefault((entry["revision"], entry["driver_revision"]), []).append(case)
            for (revision, driver_revision), group in revisions.items():
                with historical_adapter(args.platform, driver_revision) as (runner, committed):
                    batch(DEST, args.platform, [committed[c["id"]] for c in group], True, True,
                          runner, revision, driver_revision)
    finally:
        os.close(lock)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
