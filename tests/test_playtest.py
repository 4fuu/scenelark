#!/usr/bin/env python3
"""Playtest example tests against real Godot 4.8 and Xvfb."""

import json
import os
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from PIL import Image

REPO_ROOT = Path(__file__).resolve().parent.parent


def resolve_sclk():
    override = os.environ.get("SCLK_BIN")
    if override:
        path = Path(override)
        if not path.is_absolute():
            raise AssertionError("SCLK_BIN must be an absolute path")
        return path
    return REPO_ROOT / "target" / "debug" / "sclk"


SCLK = resolve_sclk()
CREATE = REPO_ROOT / "examples" / "create.gd"
PLAYTEST = REPO_ROOT / "examples" / "playtest.gd"

BODY_RGB = (255, 90, 54)
BODY_BYTES = bytes(BODY_RGB)
EXPECTED_START = (100.0, 180.0)
EXPECTED_END = (160.0, 180.0)
EXPECTED_BODY_PIXELS = 320
VIEWPORT = (640, 360)


def find_godot():
    candidate = os.environ.get("GODOT_BIN") or shutil.which("godot")
    if not candidate:
        return None
    return shutil.which(candidate)


def load_png(path):
    with Image.open(path) as image:
        image.load()
        return image.format, image.size, image.convert("RGB").tobytes()


def pixel_at(raw, width, x, y):
    offset = (y * width + x) * 3
    return raw[offset : offset + 3]


def body_stats(width, raw):
    coords = []
    for offset in range(0, len(raw), 3):
        if (
            raw[offset] == BODY_RGB[0]
            and raw[offset + 1] == BODY_RGB[1]
            and raw[offset + 2] == BODY_RGB[2]
        ):
            pixel = offset // 3
            coords.append((pixel % width, pixel // width))
    count = len(coords)
    if count == 0:
        return coords, None
    centroid = (
        sum(x + 0.5 for x, _ in coords) / count,
        sum(y + 0.5 for _, y in coords) / count,
    )
    return coords, centroid


class PlaytestExampleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        for path, label in (
            (SCLK, "sclk"),
            (CREATE, "examples/create.gd"),
            (PLAYTEST, "examples/playtest.gd"),
        ):
            if not path.exists():
                raise AssertionError(f"{label} must exist: {path}")
        if not os.access(SCLK, os.X_OK):
            raise AssertionError(f"{SCLK} must be executable")
        cls.godot = find_godot()
        if not cls.godot:
            raise unittest.SkipTest("Godot binary not found (set GODOT_BIN or install godot)")
        version = subprocess.run(
            [cls.godot, "--version"], capture_output=True, text=True, encoding="utf-8", check=False
        )
        cls.godot_version = (version.stdout or version.stderr).strip()
        if not cls.godot_version.startswith("4.8."):
            raise unittest.SkipTest(f"Godot 4.8 required, found {cls.godot_version!r}")
        cls.base_env = os.environ.copy()
        cls.base_env["GODOT_BIN"] = cls.godot

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-playtest-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "project"
        self.project.mkdir()
        self.result_tmp = self.tmp / "cli-tmp"
        self.result_tmp.mkdir()
        self.create_project(self.project)

    def tearDown(self):
        self._tmp.cleanup()

    def cli_env(self, extra=None):
        env = self.base_env.copy()
        env["TMPDIR"] = str(self.result_tmp)
        if extra:
            env.update(extra)
        return env

    def run_sclk(self, args, env=None, timeout=120):
        return subprocess.run(
            [str(SCLK), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env(env),
            cwd=REPO_ROOT,
            timeout=timeout,
        )

    def create_project(self, project):
        project.mkdir(parents=True, exist_ok=True)
        proc = self.run_sclk(["run", str(project), str(CREATE)])
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)
        for name in ("project.godot", "main.tscn", "player.gd"):
            self.assertTrue((project / name).is_file(), f"create did not produce {name}")

    def run_playtest(self, project, out_dir, mode, render=True, env=None):
        args = ["run", str(project), str(PLAYTEST)]
        if render:
            args.append("--render")
        args += ["--", str(out_dir), mode]
        return self.run_sclk(args, env=env)

    def assert_cli_success(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)
        return payload

    def assert_cli_failure(self, proc, contains=None):
        self.assertNotEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), False)
        self.assertIsInstance(payload.get("error"), str)
        self.assertTrue(payload["error"].strip())
        if contains is not None:
            self.assertIn(contains, payload["error"])
        return payload

    def copy_project(self, name):
        destination = self.tmp / name
        shutil.copytree(self.project, destination)
        return destination

    def snapshot_tree(self, root):
        snapshot = {}
        for path in sorted(Path(root).rglob("*")):
            relative = str(path.relative_to(root))
            if path.is_symlink():
                snapshot[relative] = ("link", os.readlink(path))
            elif path.is_dir():
                snapshot[relative] = ("dir", None)
            else:
                snapshot[relative] = ("file", path.read_bytes())
        return snapshot

    def assert_position(self, actual, expected, label):
        self.assertEqual(len(actual), 2, label)
        self.assertAlmostEqual(actual[0], expected[0], places=4, msg=label)
        self.assertAlmostEqual(actual[1], expected[1], places=4, msg=label)

    def render_background(self, project):
        probe = self.tmp / "background_probe.gd"
        probe.write_text(
            "extends SceneTree\n\n"
            "func _initialize() -> void:\n"
            '\tvar result_path := OS.get_environment("SCLK_RESULT")\n'
            "\tvar args := OS.get_cmdline_user_args()\n"
            "\tvar image_path := args[0]\n"
            '\tvar scene_path := str(ProjectSettings.get_setting("application/run/main_scene", ""))\n'
            '\tvar packed := ResourceLoader.load(scene_path, "PackedScene", ResourceLoader.CACHE_MODE_IGNORE) as PackedScene\n'
            "\tvar scene := packed.instantiate()\n"
            "\troot.add_child(scene)\n"
            '\tvar player := root.get_node_or_null("Main/Player") as CanvasItem\n'
            "\tif player != null:\n"
            "\t\tplayer.visible = false\n"
            "\tawait process_frame\n"
            "\tawait RenderingServer.frame_post_draw\n"
            "\tvar image := root.get_texture().get_image()\n"
            "\tvar error := image.save_png(image_path)\n"
            "\tvar file := FileAccess.open(result_path, FileAccess.WRITE)\n"
            '\tfile.store_string(JSON.stringify({"ok": error == OK, "image": image_path}))\n'
            "\tfile.close()\n"
            "\tquit(0)\n",
            encoding="utf-8",
        )
        out_dir = self.tmp / "background"
        out_dir.mkdir()
        image_path = out_dir / "background.png"
        proc = self.run_sclk(["run", str(project), str(probe), "--render", "--", str(image_path)])
        self.assert_cli_success(proc)
        self.assertTrue(image_path.is_file())
        return image_path

    def test_right_and_idle_render_pngs_and_measurements(self):
        right_out = self.tmp / "right"
        idle_out = self.tmp / "idle"
        project_before = self.snapshot_tree(self.project)

        right = self.assert_cli_success(self.run_playtest(self.project, right_out, "right"))
        idle = self.assert_cli_success(self.run_playtest(self.project, idle_out, "idle"))
        background_path = self.render_background(self.project)

        self.assertEqual(self.snapshot_tree(self.project), project_before)
        for out_dir in (right_out, idle_out):
            self.assertEqual(
                sorted(path.name for path in out_dir.iterdir()), ["after.png", "before.png"]
            )

        self.assertEqual(right["mode"], "right")
        self.assertEqual(right["physics_steps"], 30)
        self.assertEqual(right["release_steps"], 5)
        self.assertEqual(right["main_scene"], "res://main.tscn")
        self.assertEqual(right["player_node"], "Main/Player")
        self.assertEqual(right["player_script"], "res://player.gd")
        self.assertEqual(right["viewport"], list(VIEWPORT))
        self.assert_position(right["initial_position"], EXPECTED_START, "right initial")
        self.assert_position(right["moved_position"], EXPECTED_END, "right moved")
        self.assert_position(right["final_position"], EXPECTED_END, "right final")
        self.assertIs(right["stopped"], True)
        self.assertIs(right["action_pressed_after_move"], True)
        self.assertIs(right["action_pressed_after_release"], False)
        self.assertIs(right["images_identical"], False)

        self.assertEqual(idle["mode"], "idle")
        self.assertEqual(idle["physics_steps"], 30)
        self.assertEqual(idle["release_steps"], 5)
        self.assert_position(idle["initial_position"], EXPECTED_START, "idle initial")
        self.assert_position(idle["moved_position"], EXPECTED_START, "idle moved")
        self.assert_position(idle["final_position"], EXPECTED_START, "idle final")
        self.assertIs(idle["stopped"], True)
        self.assertIs(idle["action_pressed_after_move"], False)
        self.assertIs(idle["action_pressed_after_release"], False)
        self.assertIs(idle["images_identical"], True)

        paths = {
            "right_before": right_out / "before.png",
            "right_after": right_out / "after.png",
            "idle_before": idle_out / "before.png",
            "idle_after": idle_out / "after.png",
        }
        loaded = {}
        expected_centroids = {
            "right_before": EXPECTED_START,
            "right_after": EXPECTED_END,
            "idle_before": EXPECTED_START,
            "idle_after": EXPECTED_START,
        }
        for name, path in paths.items():
            fmt, size, data = load_png(path)
            self.assertEqual(fmt, "PNG", name)
            self.assertEqual(size, VIEWPORT, name)
            coords, centroid = body_stats(size[0], data)
            self.assertEqual(len(coords), EXPECTED_BODY_PIXELS, name)
            self.assertIsNotNone(centroid, name)
            self.assertAlmostEqual(centroid[0], expected_centroids[name][0], places=4, msg=name)
            self.assertAlmostEqual(centroid[1], expected_centroids[name][1], places=4, msg=name)
            loaded[name] = (data, coords, centroid)

        for name, payload, key in (
            ("right_before", right, "before"),
            ("right_after", right, "after"),
            ("idle_before", idle, "before"),
            ("idle_after", idle, "after"),
        ):
            data, coords, centroid = loaded[name]
            self.assertEqual(payload[key]["file"], Path(paths[name]).name)
            self.assertEqual(payload[key]["size"], list(VIEWPORT))
            self.assertEqual(payload[key]["body_pixels"], len(coords))
            self.assertAlmostEqual(payload[key]["centroid"][0], centroid[0], places=4, msg=name)
            self.assertAlmostEqual(payload[key]["centroid"][1], centroid[1], places=4, msg=name)

        self.assertEqual(paths["idle_before"].read_bytes(), paths["idle_after"].read_bytes())
        self.assertEqual(paths["right_before"].read_bytes(), paths["idle_before"].read_bytes())
        self.assertNotEqual(paths["right_before"].read_bytes(), paths["right_after"].read_bytes())

        bg_fmt, bg_size, bg_data = load_png(background_path)
        self.assertEqual(bg_fmt, "PNG")
        self.assertEqual(bg_size, VIEWPORT)
        bg_coords, _ = body_stats(bg_size[0], bg_data)
        self.assertEqual(bg_coords, [], "hidden-player background contains body color")

        before_data = loaded["right_before"][0]
        after_data = loaded["right_after"][0]
        old_mask = set()
        for pixel in range(VIEWPORT[0] * VIEWPORT[1]):
            x, y = pixel % VIEWPORT[0], pixel // VIEWPORT[0]
            if pixel_at(before_data, VIEWPORT[0], x, y) != pixel_at(bg_data, VIEWPORT[0], x, y):
                old_mask.add((x, y))
        self.assertTrue(old_mask, "player sprite is not visible against the background")
        body_coords = set(loaded["right_before"][1])
        self.assertTrue(body_coords.issubset(old_mask))
        for x, y in old_mask:
            self.assertEqual(
                pixel_at(after_data, VIEWPORT[0], x, y),
                pixel_at(bg_data, VIEWPORT[0], x, y),
                f"old sprite pixel {(x, y)} did not restore background",
            )
        for x, y in body_coords:
            self.assertNotEqual(pixel_at(after_data, VIEWPORT[0], x, y), BODY_BYTES)

        shift = int(EXPECTED_END[0] - EXPECTED_START[0])
        shifted_mask = {(x + shift, y) for x, y in old_mask}
        new_mask = set()
        for pixel in range(VIEWPORT[0] * VIEWPORT[1]):
            x, y = pixel % VIEWPORT[0], pixel // VIEWPORT[0]
            if pixel_at(after_data, VIEWPORT[0], x, y) != pixel_at(bg_data, VIEWPORT[0], x, y):
                new_mask.add((x, y))
        self.assertEqual(new_mask, shifted_mask)
        for x, y in old_mask:
            self.assertEqual(
                pixel_at(after_data, VIEWPORT[0], x + shift, y),
                pixel_at(before_data, VIEWPORT[0], x, y),
            )

    def test_disabled_diagnostics_is_rejected(self):
        project = self.copy_project("nodered")
        settings = project / "project.godot"
        text = settings.read_text(encoding="utf-8")
        self.assertIn("[application]\n", text)
        settings.write_text(
            text.replace("[application]\n", "[application]\n\nrun/disable_stderr=true\n", 1),
            encoding="utf-8",
        )
        out_dir = self.tmp / "out-nodered"
        proc = self.run_playtest(project, out_dir, "right")
        payload = self.assert_cli_failure(proc, contains="print_error_messages")
        self.assertIs(payload["ok"], False)
        self.assertFalse(out_dir.exists())

    def test_expected_error_writes_result_and_exits_zero(self):
        existing = self.tmp / "existing-out"
        existing.mkdir()
        sentinel = existing / "before.png"
        sentinel.write_bytes(b"keep me")
        result_file = self.tmp / "direct-result.json"
        direct = subprocess.run(
            [
                self.godot,
                "--headless",
                "--path",
                str(self.project),
                "--script",
                str(PLAYTEST),
                "--",
                str(existing),
                "right",
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env({"SCLK_RESULT": str(result_file)}),
            cwd=self.project,
            timeout=60,
        )
        self.assertEqual(direct.returncode, 0, f"stdout={direct.stdout!r} stderr={direct.stderr!r}")
        payload = json.loads(result_file.read_text(encoding="utf-8"))
        self.assertIs(payload.get("ok"), False)
        self.assertIn("must not exist", payload["error"])
        self.assertEqual(sentinel.read_bytes(), b"keep me")
        self.assertEqual(sorted(path.name for path in existing.iterdir()), ["before.png"])

        cli = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--", str(existing), "right"]
        )
        self.assert_cli_failure(cli, contains="must not exist")
        self.assertEqual(sentinel.read_bytes(), b"keep me")

        inside = self.project / "out"
        cli_inside = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--", str(inside), "right"]
        )
        self.assert_cli_failure(cli_inside, contains="outside the project")
        self.assertFalse(inside.exists())

        link = self.tmp / "link-to-project"
        link.symlink_to(self.project, target_is_directory=True)
        cli_link = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--", str(link / "out"), "right"]
        )
        self.assert_cli_failure(cli_link, contains="symlink")
        self.assertFalse((self.project / "out").exists())

        cli_relative = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--", "relative-out", "right"]
        )
        self.assert_cli_failure(cli_relative, contains="absolute")

        fresh = self.tmp / "fresh"
        cli_mode = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--", str(fresh), "left"]
        )
        self.assert_cli_failure(cli_mode, contains="right or idle")
        self.assertFalse(fresh.exists())

        leak_result = self.project / "leak.json"
        direct_leak = subprocess.run(
            [
                self.godot,
                "--headless",
                "--path",
                str(self.project),
                "--script",
                str(PLAYTEST),
                "--",
                str(self.tmp / "fresh-leak"),
                "right",
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env({"SCLK_RESULT": "res://leak.json"}),
            cwd=self.project,
            timeout=60,
        )
        self.assertNotEqual(direct_leak.returncode, 0)
        self.assertFalse(leak_result.exists())

    def test_headless_without_render_fails_fast_without_creating_output(self):
        out_dir = self.tmp / "headless-out"
        started = time.monotonic()
        proc = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--timeout", "2", "--", str(out_dir), "right"]
        )
        elapsed = time.monotonic() - started
        payload = self.assert_cli_failure(proc, contains="--render")
        self.assertNotIn("timed out", payload["error"])
        self.assertLess(elapsed, 2.0)
        self.assertFalse(out_dir.exists())

    def test_output_path_must_be_linux_absolute_and_resolve_safely(self):
        for bad_path in ("res://out", "user://out"):
            with self.subTest(path=bad_path):
                proc = self.run_sclk(
                    ["run", str(self.project), str(PLAYTEST), "--", bad_path, "right"]
                )
                self.assert_cli_failure(proc, contains="Linux")
        self.assertFalse((self.project / "out").exists())

        guard = self.copy_project("guard")
        (guard / "nested").mkdir()
        deep = self.tmp / "deep-link"
        deep.symlink_to(guard / "nested", target_is_directory=True)
        combined = deep / ".." / "out"
        proc = self.run_sclk(
            ["run", str(guard), str(PLAYTEST), "--", str(combined), "right"]
        )
        self.assert_cli_failure(proc, contains="..")
        self.assertFalse((guard / "out").exists())

        missing = self.tmp / "missing-parent" / ".." / "out"
        proc = self.run_sclk(
            ["run", str(self.project), str(PLAYTEST), "--", str(missing), "right"]
        )
        self.assert_cli_failure(proc, contains="..")
        self.assertFalse((self.tmp / "out").exists())

    def test_rejects_symlink_chains_and_unresolved_links(self):
        project_before = self.snapshot_tree(self.project)
        l34 = self.tmp / "l34"
        l34.symlink_to(self.project, target_is_directory=True)
        previous = l34
        for index in range(33, 0, -1):
            link = self.tmp / f"l{index}"
            link.symlink_to(previous.name, target_is_directory=True)
            previous = link
        chain_out = self.tmp / "l1" / "leak"
        proc = self.run_playtest(self.project, chain_out, "idle")
        self.assert_cli_failure(proc, contains="symlink")
        self.assertFalse((self.project / "leak").exists())
        self.assertEqual(self.snapshot_tree(self.project), project_before)

        dangling = self.tmp / "dangling"
        dangling.symlink_to(self.tmp / "missing-target", target_is_directory=True)
        proc = self.run_playtest(self.project, dangling / "out", "idle", render=False)
        self.assert_cli_failure(proc, contains="symlink")
        self.assertFalse((self.tmp / "missing-target").exists())

        loop_a = self.tmp / "loop-a"
        loop_b = self.tmp / "loop-b"
        loop_a.symlink_to(loop_b.name, target_is_directory=True)
        loop_b.symlink_to(loop_a.name, target_is_directory=True)
        proc = self.run_playtest(self.project, loop_a / "out", "idle", render=False)
        self.assert_cli_failure(proc, contains="symlink")

        final_link = self.tmp / "final-link"
        final_link.symlink_to(self.tmp / "missing-target", target_is_directory=True)
        proc = self.run_playtest(self.project, final_link, "idle", render=False)
        self.assert_cli_failure(proc, contains="must not exist")
        self.assertFalse((self.tmp / "missing-target").exists())

    def test_rejects_ambiguous_backslash_path(self):
        base = self.tmp / "backslash"
        slash_dir = base / "c" / "d"
        slash_dir.mkdir(parents=True)
        literal_dir = base / "c\\d"
        literal_dir.mkdir()
        out_dir = literal_dir / "leak"
        proc = self.run_playtest(self.project, out_dir, "idle", render=False)
        self.assert_cli_failure(proc, contains="backslash")
        self.assertFalse((slash_dir / "leak").exists())
        self.assertFalse((literal_dir / "leak").exists())

        result_literal = self.tmp / "res\\dir"
        result_literal.mkdir()
        result_slash = self.tmp / "res" / "dir"
        result_slash.mkdir(parents=True)
        direct = subprocess.run(
            [
                self.godot,
                "--headless",
                "--path",
                str(self.project),
                "--script",
                str(PLAYTEST),
                "--",
                str(self.tmp / "fresh-backslash-out"),
                "right",
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env({"SCLK_RESULT": str(result_literal / "result.json")}),
            cwd=self.project,
            timeout=60,
        )
        self.assertNotEqual(direct.returncode, 0)
        self.assertFalse((result_literal / "result.json").exists())
        self.assertFalse((result_slash / "result.json").exists())

    def test_disabled_movement_fails_right_playtest(self):
        project = self.copy_project("no-move")
        player = project / "player.gd"
        text = player.read_text(encoding="utf-8")
        movement = '\tposition.x += Input.get_axis("ui_left", "ui_right") * STEP_PIXELS\n'
        self.assertIn(movement, text)
        player.write_text(text.replace(movement, "\tpass\n"), encoding="utf-8")
        out_dir = self.tmp / "out-no-move"
        proc = self.run_playtest(project, out_dir, "right")
        payload = self.assert_cli_failure(proc, contains="moved to")
        self.assertIs(payload["ok"], False)

    def test_loads_configured_main_scene_cold(self):
        project = self.copy_project("custom-scene")
        (project / "main.tscn").rename(project / "custom.tscn")
        settings = project / "project.godot"
        text = settings.read_text(encoding="utf-8")
        self.assertIn('run/main_scene="res://main.tscn"', text)
        settings.write_text(
            text.replace('run/main_scene="res://main.tscn"', 'run/main_scene="res://custom.tscn"'),
            encoding="utf-8",
        )
        out_dir = self.tmp / "out-custom-scene"
        payload = self.assert_cli_success(self.run_playtest(project, out_dir, "idle"))
        self.assertEqual(payload["main_scene"], "res://custom.tscn")
        self.assertEqual(payload["player_script"], "res://player.gd")
        self.assertEqual(payload["initial_position"], [100.0, 180.0])


if __name__ == "__main__":
    unittest.main()
