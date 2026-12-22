#!/usr/bin/env python3
"""Core regression: create a project via sclk, edit the saved scene, reload cold."""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def resolve_sclk():
    override = os.environ.get("SCLK_BIN")
    if override:
        path = Path(override)
        if not path.is_absolute():
            raise AssertionError("SCLK_BIN must be an absolute path")
        return path
    return ROOT / "target" / "debug" / "sclk"


SCLK = resolve_sclk()
CREATE = ROOT / "examples" / "create.gd"
PROJECT_FILES = {"project.godot", "main.tscn", "player.gd"}

EDIT_BODY = """\tvar source := load("res://main.tscn") as PackedScene
\tif source == null:
\t\t_finish(false, "cannot load res://main.tscn")
\t\treturn
\tvar scene := source.instantiate()
\tvar error := _edit(scene)
\tscene.free()
\t_finish(error.is_empty(), error)

func _edit(scene: Node) -> String:
\tvar player := scene.get_node_or_null("Player") as Node2D
\tif player == null:
\t\treturn "missing Main/Player"
\tplayer.position.x = 137.0
\tvar packed := PackedScene.new()
\tvar err := packed.pack(scene)
\tif err != OK:
\t\treturn "PackedScene.pack failed: %s" % error_string(err)
\terr = ResourceSaver.save(packed, "res://main.tscn")
\tif err != OK:
\t\treturn "ResourceSaver.save failed: %s" % error_string(err)
\treturn ""
"""

CHECK_BODY = """\tvar source := load("res://main.tscn") as PackedScene
\tif source == null:
\t\t_finish(false, "cannot load res://main.tscn")
\t\treturn
\tvar scene := source.instantiate()
\tvar error := _check(scene)
\tscene.free()
\t_finish(error.is_empty(), error)

func _check(scene: Node) -> String:
\tvar player := scene.get_node_or_null("Player") as Node2D
\tif player == null:
\t\treturn "missing Main/Player"
\tif not is_equal_approx(player.position.x, 137.0):
\t\treturn "Player.x is %s, expected 137" % player.position.x
\tvar script := player.get_script() as Script
\tif script == null or script.resource_path != "res://player.gd":
\t\treturn "Player script is not res://player.gd"
\tvar backdrop := scene.get_node_or_null("Backdrop")
\tif backdrop == null or backdrop.get_child_count() == 0:
\t\treturn "Backdrop children were not preserved"
\treturn ""
"""


def make_script(body):
    return (
        "extends SceneTree\n\nfunc _initialize() -> void:\n"
        + body
        + '\nfunc _finish(ok: bool, error: String = "") -> void:\n'
        '\tvar payload := {"ok": ok}\n'
        "\tif not ok:\n"
        '\t\tpayload["error"] = error\n'
        '\tvar file := FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)\n'
        "\tfile.store_string(JSON.stringify(payload))\n"
        "\tfile.close()\n"
        "\tquit(0 if ok else 1)\n"
    )


def find_godot():
    candidate = os.environ.get("GODOT_BIN") or shutil.which("godot")
    return shutil.which(candidate) if candidate else None


class EditRegressionTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not (SCLK.is_file() and os.access(SCLK, os.X_OK)):
            raise AssertionError(f"{SCLK} must exist and be executable")
        if not CREATE.is_file():
            raise AssertionError(f"{CREATE} must exist")
        cls.godot = find_godot()
        if not cls.godot:
            raise unittest.SkipTest("Godot binary not found (set GODOT_BIN or install godot)")
        version = subprocess.run(
            [cls.godot, "--version"], capture_output=True, text=True, encoding="utf-8", check=False
        )
        cls.godot_version = (version.stdout or version.stderr).strip()
        if not (cls.godot_version.startswith("4.8.") and ".official." in cls.godot_version):
            raise unittest.SkipTest(
                f"Official Godot 4.8 required, found {cls.godot_version!r}"
            )

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-edit-test-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "project"
        self.project.mkdir()

    def tearDown(self):
        self._tmp.cleanup()

    def run_sclk(self, script):
        return subprocess.run(
            [str(SCLK), "run", str(self.project), str(script)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            cwd=ROOT,
            timeout=60,
        )

    def assert_ok(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)

    def write_script(self, name, body):
        path = self.tmp / name
        path.write_text(body, encoding="utf-8")
        return path

    def project_files(self):
        entries = list(self.project.iterdir())
        self.assertTrue(all(path.is_file() for path in entries))
        return {path.name: path.read_bytes() for path in entries}

    def test_create_edit_reload_and_duplicate_create(self):
        self.assert_ok(self.run_sclk(CREATE))
        created = self.project_files()
        self.assertEqual(set(created), PROJECT_FILES)

        edit = self.write_script("edit.gd", make_script(EDIT_BODY))
        self.assert_ok(self.run_sclk(edit))
        edited = self.project_files()
        self.assertEqual(set(edited), PROJECT_FILES)
        self.assertNotEqual(edited["main.tscn"], created["main.tscn"])

        duplicate = self.run_sclk(CREATE)
        self.assertNotEqual(
            duplicate.returncode, 0, f"stdout={duplicate.stdout!r} stderr={duplicate.stderr!r}"
        )
        self.assertIs(json.loads(duplicate.stdout).get("ok"), False)
        self.assertEqual(self.project_files(), edited)

        check = self.write_script("check.gd", make_script(CHECK_BODY))
        self.assert_ok(self.run_sclk(check))


if __name__ == "__main__":
    unittest.main()
