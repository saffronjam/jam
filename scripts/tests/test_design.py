import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from unittest.mock import patch

if sys.version_info < (3, 11):
    raise unittest.SkipTest("The design catalog uses Python 3.11 TOML support")

from scripts.design import design


class GalleryTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.cases = self.root / "cases"
        for key in ["menus.tint", "menus.tab", "workspaces.overview"]:
            group, name = key.split(".")
            path = self.cases / group / (name + ".toml")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(f'title = "{key}"\n')
        self.catalog = design.catalog(self.cases)
        self.dest = self.root / "refs"
        self.dest.mkdir()
        self.label = "before"
        self.failed_case = None
        test = self

        class Platform:
            RELEASE = {"tag": "v1", "commit": "abc"}

            class Adapter:
                environment = {"host": "test"}
                def __init__(self, work, cases, revision):
                    pass

                def capture(self, case, path):
                    if case["id"] == test.failed_case:
                        raise ValueError("fixture failed")
                    path.write_text(test.label + case["id"])

                def matches(self, a, b, case):
                    return a.read_bytes() == b.read_bytes()
        self.platform = Platform
        validator = patch.object(design, "validate_png", side_effect=lambda p, c: hashlib.sha256(p.read_bytes()).hexdigest())
        validator.start()
        self.addCleanup(validator.stop)

    def batch(self, keys=(), groups=(), check=False):
        selected = design.selected(self.catalog, keys, groups)
        design.batch(self.dest, "demo", selected, bool(keys or groups), check, self.platform)

    def snapshot(self):
        return {p.relative_to(self.dest): p.read_bytes() for p in self.dest.rglob("*") if p.is_file()}

    def test_get_returns_only_the_saved_image_path_from_any_directory(self):
        for platform in ("macos", "linux"):
            with self.subTest(platform=platform):
                run = subprocess.run(
                    [sys.executable, design.__file__, "get", "menus.chip", "--platform", platform],
                    cwd=self.root, capture_output=True, text=True, check=True,
                )
                image = design.DEST / platform / "menus/chip.png"
                self.assertEqual(run.stdout, f"{image}\n")
                self.assertTrue(image.is_file())

    def test_get_reports_unsaved_and_missing_images(self):
        self.batch(keys=["menus.tab"])
        with patch.object(design, "DEST", self.dest):
            with self.assertRaisesRegex(ValueError, "No saved screenshot for menus.tint"):
                design.saved_image("demo", "menus.tint")
            (self.dest / "demo/menus/tab.png").unlink()
            with self.assertRaisesRegex(ValueError, "Missing screenshot for menus.tab"):
                design.saved_image("demo", "menus.tab")

    def test_scoped_replacement_and_index(self):
        self.batch()
        before = self.snapshot()
        self.label = "after"
        self.batch(groups=["menus"])
        after = self.snapshot()
        self.assertEqual(before.keys(), after.keys())
        self.assertEqual(before[Path("demo/workspaces/overview.png")], after[Path("demo/workspaces/overview.png")])
        self.assertNotEqual(before[Path("demo/menus/tab.png")], after[Path("demo/menus/tab.png")])
        self.assertEqual(len(json.loads(after[Path("demo/manifest.json")])["cases"]), 3)
        self.batch(keys=["menus.tab"], check=True)
        self.assertEqual(after, self.snapshot())

    def test_stale_batch_is_atomic_and_preserves_other_sources(self):
        self.batch()
        tree = self.dest / "demo"
        menus = design.selected(self.catalog, [], ["menus"])
        design.mark_stale(tree, "demo", menus, "New menu surface", self.platform.RELEASE)
        before = self.snapshot()
        self.failed_case = "menus.tint"
        with self.assertRaisesRegex(ValueError, "fixture failed"):
            design.batch(self.dest, "demo", menus, True, False, self.platform, "def")
        self.assertEqual(self.snapshot(), before)
        self.failed_case = None
        design.batch(self.dest, "demo", menus[:1], True, False, self.platform, "def")
        entries = design.saved_entries(tree)
        self.assertEqual(entries["menus.tab"]["revision"], "def")
        self.assertNotIn("stale", entries["menus.tab"])
        self.assertEqual(entries["menus.tint"]["stale"], "New menu surface")
        self.assertEqual(entries["workspaces.overview"]["revision"], "abc")
        self.assertEqual(before[Path("demo/menus/tint.png")], (tree / "menus/tint.png").read_bytes())

    def test_first_captures_are_queued_until_published(self):
        self.batch(keys=["menus.tab"])
        tree = self.dest / "demo"
        choices = design.selected(self.catalog, ["menus.tint", "workspaces.overview"], [])
        design.mark_stale(tree, "demo", choices, "New views", self.platform.RELEASE)
        self.assertEqual(design.saved_pending(tree), {c["id"]: "New views" for c in choices})
        self.assertEqual(set(design.saved_entries(tree)), {"menus.tab"})
        self.batch(groups=["menus"])
        self.assertEqual(design.saved_pending(tree), {"workspaces.overview": "New views"})
        self.batch()
        self.assertFalse(design.saved_pending(tree))

    def test_stale_selection_is_platform_specific_and_empty_queue_does_not_build(self):
        self.batch()
        def cli(*args):
            with patch.object(design, "DEST", self.dest), patch.object(design, "catalog", return_value=self.catalog), \
                    patch.object(design, "adapter_for", return_value=self.platform), \
                    patch.object(sys, "argv", ["design", *args]):
                design.main()
        (self.dest / "demo").rename(self.dest / "macos")
        cli("mark-stale", "--platform", "macos", "--group", "menus", "--reason", "Layout")
        with patch.object(self.platform, "Adapter", side_effect=AssertionError("unexpected build")):
            cli("capture", "--platform", "linux", "--stale")
            cli("capture", "--platform", "macos", "--group", "workspaces", "--stale")
            cli("list", "--platform", "macos", "--stale")
        self.assertEqual(design.saved_entries(self.dest / "macos")["menus.tint"]["stale"], "Layout")

    def test_failure_after_first_capture_preserves_every_file(self):
        self.batch()
        before = self.snapshot()
        self.label = "after"
        self.failed_case = "menus.tint"
        with self.assertRaisesRegex(ValueError, "fixture failed"):
            self.batch()
        self.assertEqual(before, self.snapshot())
        self.assertFalse(list(self.dest.glob(".design-*")))

    def test_check_reports_drift_without_publishing(self):
        self.batch()
        before = self.snapshot()
        self.label = "after"
        with self.assertRaisesRegex(ValueError, "Design drift"):
            self.batch(check=True)
        self.assertEqual(before, self.snapshot())

    def test_discovery_removal_and_unknown_selectors(self):
        self.batch()
        (self.cases / "menus/tab.toml").unlink()
        (self.cases / "menus/child.toml").write_text('title = "Nested"\nactions = ["menu jam"]\n')
        self.catalog = design.catalog(self.cases)
        self.batch()
        self.assertTrue((self.dest / "demo/menus/child.png").exists())
        self.assertFalse((self.dest / "demo/menus/tab.png").exists())
        with self.assertRaisesRegex(ValueError, "Unknown"):
            self.batch(keys=["menus.missing"])

    def test_invalid_scene_rejected_before_render(self):
        path = self.cases / "menus/child.toml"
        for invalid in ['unknown = "x"', 'actions = "menu jam"', 'panels = true', 'width = 10',
                        'source = "shipped"\nactions = ["menu jam"]']:
            with self.subTest(field=invalid):
                path.write_text('title = "Nested"\n' + invalid)
                with self.assertRaises(ValueError):
                    design.catalog(self.cases)

    def test_mac_footer_menu_uses_the_screen_edge_to_stay_inside_the_capture(self):
        mac = design.adapter_for("macos")
        case = design.catalog(design.HERE / "cases")["menus.machine"]
        self.assertEqual(mac.reference_case(case, "current")["position"], "bottom")
        self.assertEqual(mac.reference_case(case, mac.RELEASE["commit"])["position"], "center")
        self.assertEqual(design.adapter_for("linux").reference_case(case)["position"], "center")

    def test_overlapping_selectors_capture_once(self):
        result = design.selected(self.catalog, ["menus.tab"], ["menus"])
        self.assertEqual([c["id"] for c in result], ["menus.tab", "menus.tint"])

    @unittest.skipUnless(sys.platform == "darwin", "Uses the macOS image decoder")
    def test_static_menu_catches_a_small_missing_mark(self):
        def png(path, size):
            def chunk(name, data):
                return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
            rows = b"".join(b"\0" + b"".join(b"\xff" if x < size and y < size else b"\0"
                                           for x in range(64)) for y in range(64))
            path.write_bytes(b"\x89PNG\r\n\x1a\n"
                             + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 64, 8, 0, 0, 0, 0))
                             + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))

        before, after = self.root / "before.png", self.root / "after.png"
        png(before, 0)
        png(after, 10)
        platform = design.adapter_for("macos")
        comparator = object.__new__(platform.Adapter)
        comparator.work = self.root
        self.assertTrue(comparator.matches(before, before, {}))
        self.assertFalse(comparator.matches(before, after, {}))
        self.assertTrue(comparator.matches(before, after, {"motion": "spinner"}))

    @unittest.skipUnless(sys.platform == "linux", "Uses the Linux image decoder")
    def test_linux_comparison_scopes_the_font_rasterization_difference(self):
        try:
            from PIL import Image
        except ModuleNotFoundError:
            self.skipTest("Linux pixel comparison requires Pillow")
        comparator = object.__new__(design.adapter_for("linux").Adapter)
        image = Image.new("RGB", (1500, 800))
        before, after = self.root / "before.png", self.root / "after.png"
        image.save(before)
        image.putpixel((1458, 728), (255, 255, 255))
        image.save(after)
        self.assertTrue(comparator.matches(before, after, {"id": "agents.close"}))
        self.assertFalse(comparator.matches(before, after, {"id": "menus.chip"}))
        image.putpixel((1458, 729), (255, 255, 255))
        image.save(after)
        self.assertFalse(comparator.matches(before, after, {"id": "agents.close"}))

    def test_catalog_matches_checked_in_manifest(self):
        cases = design.catalog(design.HERE / "cases")
        for platform in ("macos", "linux"):
            root = design.DEST / platform
            adapter = design.adapter_for(platform)
            reference_case = getattr(adapter, "reference_case", lambda case, revision: case)
            manifest = json.loads((root / "manifest.json").read_text())
            self.assertEqual(adapter.RELEASE, manifest["release"])
            saved = {entry["id"] for entry in manifest["cases"]}
            pending = design.saved_pending(root)
            self.assertTrue(saved.isdisjoint(pending))
            self.assertTrue(all(reason.strip() for reason in pending.values()))
            self.assertEqual(set(cases), saved.union(pending))
            html = (root / "index.html").read_text()
            self.assertEqual({entry["image"] for entry in manifest["cases"]},
                             {p.relative_to(root).as_posix() for p in root.glob("*/*.png")})
            for entry in manifest["cases"]:
                with self.subTest(platform=platform, case=entry["id"]):
                    png = (root / entry["image"]).read_bytes()
                    self.assertEqual(entry["sha256"], hashlib.sha256(png).hexdigest())
                    self.assertEqual(png[:8], b"\x89PNG\r\n\x1a\n")
                    self.assertEqual(struct.unpack(">II", png[16:24]), (2 * entry["width"], 2 * entry["height"]))
                    for field, value in reference_case(cases[entry["id"]], entry.get("revision", manifest["release"]["commit"])).items():
                        self.assertEqual(entry[field], value)
                    self.assertIn('id="' + entry["id"] + '"', html)


if __name__ == "__main__":
    unittest.main()
