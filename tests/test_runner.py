#!/usr/bin/env python3
"""Contract tests for the Scenelark PoC runner against real Godot 4.8."""

import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCLK = REPO_ROOT / "sclk"
PNG_1X1 = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
)


def find_godot():
    candidate = os.environ.get("GODOT_BIN") or shutil.which("godot")
    if not candidate:
        return None
    return shutil.which(candidate)


class RunnerContractTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not SCLK.exists() or not os.access(SCLK, os.X_OK):
            raise AssertionError(f"{SCLK} must exist and be executable")
        cls.godot = find_godot()
        if not cls.godot:
            raise unittest.SkipTest("Godot binary not found (set GODOT_BIN or install godot)")
        version = subprocess.run(
            [cls.godot, "--version"], capture_output=True, text=True, encoding="utf-8", check=False
        )
        cls.godot_version = (version.stdout or version.stderr).strip()
        if not cls.godot_version.startswith("4.8."):
            raise unittest.SkipTest(f"Godot 4.8 required, found {cls.godot_version!r}")

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-test-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "project"
        self.project.mkdir()

    def tearDown(self):
        self._tmp.cleanup()

    def run_sclk(self, args, env=None, cwd=None):
        full_env = os.environ.copy()
        if env:
            full_env.update(env)
        return subprocess.run(
            [str(SCLK), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=full_env,
            cwd=cwd or REPO_ROOT,
            timeout=60,
        )

    def write_script(self, path, text):
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def manifest_project(self, path, name="Test"):
        path = Path(path)
        path.mkdir(parents=True, exist_ok=True)
        (path / "project.godot").write_text(
            f'config_version=5\n\n[application]\nconfig/name="{name}"\n', encoding="utf-8"
        )
        return path

    def store_result_lines(self, payload_literal):
        return (
            '\tvar result := FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)\n'
            f"\tresult.store_string({json.dumps(payload_literal, ensure_ascii=False)})\n"
            "\tresult.close()\n"
        )

    def assert_failure(self, proc, contains=None):
        self.assertNotEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        try:
            payload = json.loads(proc.stdout)
        except json.JSONDecodeError:
            self.fail(f"failure stdout is not one JSON object: {proc.stdout!r}")
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), False)
        self.assertIsInstance(payload.get("error"), str)
        self.assertTrue(payload["error"].strip())
        if contains is not None:
            self.assertIn(contains, payload["error"])
        return payload

    def assert_success(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)
        return payload

    def pid_dead(self, pid):
        try:
            stat = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
        except OSError:
            return True
        state = stat.rsplit(")", 1)[1].split()[0]
        return state in ("Z", "X")

    def wait_pid_dead(self, pid, timeout=2.0):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.pid_dead(pid):
                return True
            time.sleep(0.02)
        return self.pid_dead(pid)

    def xvfb_pids_for_display(self, display):
        pids = []
        needle = display.encode()
        for entry in os.listdir("/proc"):
            if not entry.isdigit():
                continue
            try:
                args = Path(f"/proc/{entry}/cmdline").read_bytes().split(b"\0")
            except OSError:
                continue
            if (
                args
                and os.path.basename(args[0].decode(errors="replace")) == "Xvfb"
                and needle in args
            ):
                pids.append(int(entry))
        return pids

    def test_success_empty_project_contract(self):
        payload = (
            '{"ok":true,"value":7,"error":"not a failure",'
            '"nested":{"list":[1,2,3]},"text":"héllo 世界 kept as-is"}'
        )
        script = self.write_script(
            self.tmp / "ok.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            '\tvar path := OS.get_environment("SCLK_RESULT")\n'
            "\tvar existed := FileAccess.file_exists(path)\n"
            '\tvar project_root := ProjectSettings.globalize_path("res://")\n'
            "\tif existed:\n"
            '\t\tpush_error("SCLK_RESULT must not exist before the script writes it")\n'
            '\tif not path.begins_with("/") or path.begins_with(project_root):\n'
            '\t\tpush_error("SCLK_RESULT must be an absolute path outside the project")\n'
            + self.store_result_lines(payload)
            + '\tprint("CHILD_STDOUT_MARKER")\n'
            '\tprinterr("CHILD_STDERR_MARKER")\n'
            "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(script)])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(proc.stdout.strip(), payload)
        parsed = json.loads(proc.stdout)
        self.assertIs(parsed["ok"], True)
        self.assertEqual(parsed["value"], 7)
        self.assertEqual(parsed["error"], "not a failure")
        self.assertEqual(parsed["nested"]["list"], [1, 2, 3])
        self.assertIn("Godot Engine", proc.stderr)
        self.assertIn("CHILD_STDOUT_MARKER", proc.stderr)
        self.assertIn("CHILD_STDERR_MARKER", proc.stderr)
        self.assertEqual(list(self.project.iterdir()), [])

    def test_no_auto_import_or_project_mutation(self):
        project = self.manifest_project(self.project, "NoImport")
        (project / "game.gd").write_text("extends Node\nclass_name GameThing\n", encoding="utf-8")
        (project / "icon.png").write_bytes(PNG_1X1)
        before = sorted(str(path.relative_to(project)) for path in project.rglob("*"))
        script = self.write_script(
            self.tmp / "ok.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(project), str(script)])
        self.assert_success(proc)
        after = sorted(str(path.relative_to(project)) for path in project.rglob("*"))
        self.assertEqual(before, after)
        self.assertFalse(any(path.name.endswith(".uid") for path in project.rglob("*")))
        self.assertFalse(any(path.name.endswith(".import") for path in project.rglob("*")))

    def test_result_paths_and_user_args(self):
        script = self.write_script(
            self.tmp / "inspect.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            '\tvar path := OS.get_environment("SCLK_RESULT")\n'
            "\tvar res := {\n"
            '\t\t"ok": true,\n'
            '\t\t"path": path,\n'
            '\t\t"existed": FileAccess.file_exists(path),\n'
            '\t\t"project": ProjectSettings.globalize_path("res://"),\n'
            '\t\t"args": OS.get_cmdline_user_args(),\n'
            "\t}\n"
            "\tvar result := FileAccess.open(path, FileAccess.WRITE)\n"
            "\tresult.store_string(JSON.stringify(res))\n"
            "\tresult.close()\n"
            "\tquit(0)\n",
        )
        first = self.run_sclk(
            ["run", str(self.project), str(script), "--", "alpha", "--render", "", "x y"]
        )
        second = self.run_sclk(["run", str(self.project), str(script)])
        a = self.assert_success(first)
        b = self.assert_success(second)
        project_real = os.path.realpath(self.project)
        self.assertIs(a["existed"], False)
        self.assertIs(b["existed"], False)
        self.assertEqual(a["args"], ["alpha", "--render", "", "x y"])
        self.assertEqual(b["args"], [])
        self.assertTrue(os.path.isabs(a["path"]))
        self.assertNotEqual(a["path"], b["path"])
        for payload in (a, b):
            result_real = os.path.realpath(payload["path"])
            self.assertNotEqual(os.path.commonpath([result_real, project_real]), project_real)
            self.assertEqual(os.path.realpath(payload["project"]), project_real)

        third = self.run_sclk(
            ["run", str(self.project), str(script)], env={"TMPDIR": str(self.project)}
        )
        c = self.assert_success(third)
        result_real = os.path.realpath(c["path"])
        self.assertNotEqual(os.path.commonpath([result_real, project_real]), project_real)
        self.assertIs(c["existed"], False)

    def test_render_mode_uses_x11_mesa_opengl3_and_dummy_audio(self):
        script = self.write_script(
            self.tmp / "render.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            "\tawait process_frame\n"
            "\tawait RenderingServer.frame_post_draw\n"
            "\tvar image := get_root().get_texture().get_image()\n"
            "\tvar res := {\n"
            '\t\t"ok": true,\n'
            '\t\t"display": OS.get_environment("DISPLAY"),\n'
            '\t\t"driver": RenderingServer.get_current_rendering_driver_name(),\n'
            '\t\t"method": RenderingServer.get_current_rendering_method(),\n'
            '\t\t"audio": AudioServer.get_driver_name(),\n'
            '\t\t"adapter": RenderingServer.get_video_adapter_name(),\n'
            '\t\t"api": RenderingServer.get_video_adapter_api_version(),\n'
            '\t\t"size": [image.get_width(), image.get_height()],\n'
            "\t}\n"
            '\tvar result := FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)\n'
            "\tresult.store_string(JSON.stringify(res))\n"
            "\tresult.close()\n"
            "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(script), "--render"])
        payload = self.assert_success(proc)
        self.assertTrue(payload["display"])
        self.assertEqual(payload["driver"], "opengl3")
        self.assertEqual(payload["method"], "gl_compatibility")
        self.assertEqual(payload["audio"], "Dummy")
        adapter = payload["adapter"].lower()
        self.assertTrue(
            any(name in adapter for name in ("llvmpipe", "softpipe", "swrast")), payload["adapter"]
        )
        self.assertGreater(payload["size"][0], 0)
        self.assertGreater(payload["size"][1], 0)
        self.assertIn("OpenGL API", proc.stderr)

    def test_warnings_do_not_fail(self):
        script = self.write_script(
            self.tmp / "warn.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            '\tpush_warning("deliberate_warning")\n'
            + self.store_result_lines('{"ok":true,"warned":true}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(script)])
        payload = self.assert_success(proc)
        self.assertIs(payload["warned"], True)
        self.assertIn("WARNING: deliberate_warning", proc.stderr)

    def test_script_output_like_errors_does_not_fail(self):
        script = self.write_script(
            self.tmp / "noisy.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            '\tprint("ERROR: printed by game")\n'
            '\tprint("SCRIPT ERROR: printed by game")\n'
            '\tprint("   at: fake (res://fake.gd:1)")\n'
            '\tprinterr("ERROR: printed to stderr by game")\n'
            '\tprinterr("plain stderr line")\n'
            '\tpush_warning("real warning after fake error line")\n'
            + self.store_result_lines('{"ok":true,"noisy":true}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(script)])
        payload = self.assert_success(proc)
        self.assertIs(payload["noisy"], True)
        self.assertIn("ERROR: printed by game", proc.stderr)
        self.assertIn("ERROR: printed to stderr by game", proc.stderr)
        self.assertIn("WARNING: real warning after fake error line", proc.stderr)

    def test_missing_result_and_forged_stdout_success_fail(self):
        forged = self.write_script(
            self.tmp / "forged.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            "\tprint('{\"ok\":true,\"forged\":true}')\n"
            "\tprinterr('{\"ok\":true,\"forged\":true}')\n"
            "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(forged)])
        self.assert_failure(proc, contains="result")
        self.assertIn("forged", proc.stderr)
        self.assertNotIn("forged", proc.stdout)

        silent = self.write_script(
            self.tmp / "silent.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(silent)])
        self.assert_failure(proc, contains="result")

    def test_bad_result_files_fail(self):
        cases = [
            ("empty", "", "JSON"),
            ("malformed", '{"ok":true', "JSON"),
            ("array", "[]", "object"),
            ("string", '"ok"', "object"),
            ("missing_ok", "{}", "ok:true"),
            ("truthy_ok", '{"ok":1}', "ok:true"),
            ("string_ok", '{"ok":"true"}', "ok:true"),
            ("ok_false", '{"ok":false,"error":"script refused"}', "script refused"),
            ("trailing", '{"ok":true} trailing', "JSON"),
            ("nan", '{"ok":true,"n":NaN}', "JSON"),
        ]
        for name, content, needle in cases:
            with self.subTest(name=name):
                script = self.write_script(
                    self.tmp / f"{name}.gd",
                    "extends SceneTree\n\nfunc _initialize() -> void:\n"
                    + self.store_result_lines(content)
                    + "\tquit(0)\n",
                )
                proc = self.run_sclk(["run", str(self.project), str(script)])
                self.assert_failure(proc, contains=needle)
                self.assertEqual(len(proc.stdout.strip().splitlines()), 1)

        script = self.write_script(
            self.tmp / "bad_utf8.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            '\tvar result := FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)\n'
            "\tresult.store_buffer(PackedByteArray([0xff, 0xfe, 0x7b, 0x7d]))\n"
            "\tresult.close()\n"
            "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(script)])
        self.assert_failure(proc, contains="UTF-8")

    def test_nonzero_exit_and_post_success_errors_fail(self):
        exit_script = self.write_script(
            self.tmp / "exit3.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(3)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(exit_script)])
        self.assert_failure(proc, contains="3")

        push_script = self.write_script(
            self.tmp / "push_error_after.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true}')
            + '\tpush_error("after_success_error")\n'
            "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(push_script)])
        self.assert_failure(proc, contains="engine error")
        self.assertIn("after_success_error", proc.stderr)

        runtime_script = self.write_script(
            self.tmp / "runtime_after.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true}')
            + "\t_boom()\n"
            "\tquit(0)\n\n"
            "func _boom() -> void:\n"
            "\tvar n = null\n"
            "\tn.get_name()\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(runtime_script)])
        self.assert_failure(proc, contains="engine error")
        self.assertIn("SCRIPT ERROR", proc.stderr)

        syntax_script = self.write_script(
            self.tmp / "syntax.gd",
            "extends SceneTree\nfunc _initialize( -> void:\n\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(self.project), str(syntax_script)])
        self.assert_failure(proc)
        self.assertIn("SCRIPT ERROR", proc.stderr)

    def test_project_validation(self):
        ok_script = self.write_script(
            self.tmp / "ok.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n",
        )
        nonempty = self.tmp / "nonempty"
        nonempty.mkdir()
        (nonempty / "notes.txt").write_text("x", encoding="utf-8")
        proc = self.run_sclk(["run", str(nonempty), str(ok_script)])
        self.assert_failure(proc, contains="project")

        marker = self.tmp / "godot-ran"
        fake = self.write_script(
            self.tmp / "fake-godot", f"#!/bin/sh\ntouch '{marker}'\nexit 0\n"
        )
        fake.chmod(0o755)
        proc = self.run_sclk(
            ["run", str(nonempty), str(ok_script)], env={"GODOT_BIN": str(fake)}
        )
        self.assert_failure(proc, contains="project")
        self.assertFalse(marker.exists())

        hidden = self.tmp / "hidden"
        hidden.mkdir()
        (hidden / ".keep").write_text("", encoding="utf-8")
        proc = self.run_sclk(["run", str(hidden), str(ok_script)])
        self.assert_failure(proc, contains="project")

        file_path = self.tmp / "file.txt"
        file_path.write_text("x", encoding="utf-8")
        proc = self.run_sclk(["run", str(file_path), str(ok_script)])
        self.assert_failure(proc, contains="project")
        proc = self.run_sclk(["run", str(self.tmp / "missing"), str(ok_script)])
        self.assert_failure(proc, contains="project")

    def test_entry_validation_and_path_deformation(self):
        project = self.manifest_project(self.tmp / "entryproj", "Entry")
        inside = self.write_script(
            project / "inside.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(project), str(inside)])
        self.assert_failure(proc, contains="outside")

        rel_inside = os.path.relpath(inside, REPO_ROOT)
        proc = self.run_sclk(["run", str(project), rel_inside])
        self.assert_failure(proc, contains="outside")

        outside_link = self.tmp / "link_to_inside.gd"
        outside_link.symlink_to(inside)
        proc = self.run_sclk(["run", str(project), str(outside_link)])
        self.assert_failure(proc, contains="outside")

        proc = self.run_sclk(["run", str(project), str(self.tmp / "missing.gd")])
        self.assert_failure(proc, contains="entry")
        proc = self.run_sclk(["run", str(project), str(self.tmp)])
        self.assert_failure(proc, contains="entry")

        external = self.write_script(
            self.tmp / "external.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true,"via":"in-project link"}')
            + "\tquit(0)\n",
        )
        in_project_link = project / "link.gd"
        in_project_link.symlink_to(external)
        proc = self.run_sclk(["run", str(project), str(in_project_link)])
        self.assertEqual(self.assert_success(proc)["via"], "in-project link")

        percent = self.write_script(
            self.tmp / "a%20b.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true,"which":"percent"}')
            + "\tquit(0)\n",
        )
        space = self.write_script(
            self.tmp / "a b.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true,"which":"space"}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(project), str(percent)])
        self.assert_failure(proc, contains="changed")
        proc = self.run_sclk(["run", str(project), str(space)])
        self.assertEqual(self.assert_success(proc)["which"], "space")

        trailing = self.write_script(
            self.tmp / "trail.gd ",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true,"which":"trailing"}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(project), str(trailing)])
        self.assert_failure(proc, contains="changed")

        self.write_script(
            self.tmp / " lead.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true,"which":"lead"}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(project), " lead.gd"], cwd=self.tmp)
        self.assert_failure(proc, contains="changed")

    def test_project_path_with_spaces_and_percent20(self):
        project = self.manifest_project(self.tmp / "proj %20 dir", "percent")
        decoy = self.manifest_project(self.tmp / "proj   dir", "decoy")
        script = self.write_script(
            self.tmp / "where.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            "\tvar res := {\n"
            '\t\t"ok": true,\n'
            '\t\t"name": ProjectSettings.get_setting("application/config/name"),\n'
            '\t\t"res": ProjectSettings.globalize_path("res://"),\n'
            "\t}\n"
            '\tvar result := FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)\n'
            "\tresult.store_string(JSON.stringify(res))\n"
            "\tresult.close()\n"
            "\tquit(0)\n",
        )
        proc = self.run_sclk(["run", str(project), str(script)])
        payload = self.assert_success(proc)
        self.assertEqual(payload["name"], "percent")
        self.assertEqual(os.path.realpath(payload["res"]), os.path.realpath(project))
        self.assertNotEqual(os.path.realpath(payload["res"]), os.path.realpath(decoy))

    def test_godot_bin_override(self):
        marker = self.tmp / "wrapper-used"
        wrapper = self.write_script(
            self.tmp / "godot-wrapper",
            f"#!/bin/sh\necho used > '{marker}'\nexec '{self.godot}' \"$@\"\n",
        )
        wrapper.chmod(0o755)
        script = self.write_script(
            self.tmp / "ok.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(
            ["run", str(self.project), str(script)], env={"GODOT_BIN": str(wrapper)}
        )
        self.assert_success(proc)
        self.assertTrue(marker.exists())

    def test_missing_godot_and_render_dependencies_fail(self):
        marker = self.tmp / "ran"
        script = self.write_script(
            self.tmp / "marker.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            f"\tvar f := FileAccess.open({json.dumps(str(marker))}, FileAccess.WRITE)\n"
            '\tf.store_string("ran")\n'
            "\tf.close()\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n",
        )
        proc = self.run_sclk(
            ["run", str(self.project), str(script)], env={"GODOT_BIN": str(self.tmp / "no-godot")}
        )
        self.assert_failure(proc, contains="Godot")
        self.assertFalse(marker.exists())

        bin_dir = self.tmp / "bin"
        bin_dir.mkdir()
        (bin_dir / "python3").symlink_to(sys.executable)
        (bin_dir / "godot").symlink_to(self.godot)
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--render"], env={"PATH": str(bin_dir)}
        )
        self.assert_failure(proc, contains="xvfb-run")
        self.assertFalse(marker.exists())

        fake_xvfb = bin_dir / "xvfb-run"
        fake_xvfb.write_text("#!/bin/sh\necho 'xvfb exploded' >&2\nexit 7\n", encoding="utf-8")
        fake_xvfb.chmod(0o755)
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--render"], env={"PATH": str(bin_dir)}
        )
        self.assert_failure(proc)
        self.assertFalse(marker.exists())
        self.assertIn("xvfb exploded", proc.stderr)

    def test_timeout_kills_process_and_prevents_late_writes(self):
        pid_file = self.tmp / "pid.txt"
        late_file = self.tmp / "late.txt"
        script = self.write_script(
            self.tmp / "sleep.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            f"\tvar info := FileAccess.open({json.dumps(str(pid_file))}, FileAccess.WRITE)\n"
            '\tinfo.store_string(str(OS.get_process_id()) + "\\n" + OS.get_environment("SCLK_RESULT"))\n'
            "\tinfo.close()\n"
            "\tOS.delay_msec(2500)\n"
            f"\tvar late := FileAccess.open({json.dumps(str(late_file))}, FileAccess.WRITE)\n"
            '\tlate.store_string("late")\n'
            "\tlate.close()\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n",
        )
        started = time.monotonic()
        proc = self.run_sclk(["run", str(self.project), str(script), "--timeout", "1"])
        elapsed = time.monotonic() - started
        self.assert_failure(proc, contains="timed out")
        self.assertLess(elapsed, 2.2)
        self.assertTrue(pid_file.exists())
        godot_pid, result_path = pid_file.read_text(encoding="utf-8").splitlines()
        self.assertTrue(self.wait_pid_dead(int(godot_pid)))
        self.assertFalse(late_file.exists())
        time.sleep(max(0.0, 2.8 - elapsed))
        self.assertFalse(late_file.exists())
        self.assertFalse(os.path.exists(result_path))

    def test_render_timeout_kills_xvfb_and_godot(self):
        info_file = self.tmp / "info.txt"
        late_file = self.tmp / "late-render.txt"
        script = self.write_script(
            self.tmp / "render_sleep.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            f"\tvar info := FileAccess.open({json.dumps(str(info_file))}, FileAccess.WRITE)\n"
            '\tinfo.store_string(str(OS.get_process_id()) + "\\n" + OS.get_environment("DISPLAY")'
            ' + "\\n" + OS.get_environment("SCLK_RESULT"))\n'
            "\tinfo.close()\n"
            "\tOS.delay_msec(3500)\n"
            f"\tvar late := FileAccess.open({json.dumps(str(late_file))}, FileAccess.WRITE)\n"
            '\tlate.store_string("late")\n'
            "\tlate.close()\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n",
        )
        started = time.monotonic()
        child = subprocess.Popen(
            [str(SCLK), "run", str(self.project), str(script), "--render", "--timeout", "2"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            cwd=REPO_ROOT,
        )
        try:
            deadline = started + 1.9
            while time.monotonic() < deadline and not info_file.exists():
                time.sleep(0.02)
            self.assertTrue(info_file.exists(), "render script did not start before timeout")
            godot_pid, display, result_path = info_file.read_text(encoding="utf-8").splitlines()
            xvfb_pids = self.xvfb_pids_for_display(display)
            self.assertTrue(xvfb_pids, f"no Xvfb found for display {display}")
            stdout, stderr = child.communicate(timeout=10)
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
        elapsed = time.monotonic() - started
        self.assertNotEqual(child.returncode, 0, f"stdout={stdout!r} stderr={stderr!r}")
        payload = json.loads(stdout)
        self.assertIs(payload.get("ok"), False)
        self.assertIn("timed out", payload["error"])
        self.assertLess(elapsed, 3.2)
        self.assertTrue(self.wait_pid_dead(int(godot_pid)), f"Godot {godot_pid} still running")
        for pid in xvfb_pids:
            self.assertTrue(self.wait_pid_dead(pid), f"Xvfb {pid} still running")
        time.sleep(max(0.0, 4.1 - elapsed))
        self.assertFalse(late_file.exists())
        self.assertFalse(os.path.exists(result_path))

    def test_usage_errors(self):
        script = self.write_script(
            self.tmp / "ok.gd",
            "extends SceneTree\n\nfunc _initialize() -> void:\n\tquit(0)\n",
        )
        cases = [
            [],
            ["nope"],
            ["run"],
            ["run", str(self.project)],
            ["run", str(self.project), str(script), "--bogus"],
            ["run", str(self.project), str(script), "--timeout"],
            ["run", str(self.project), str(script), "--timeout", "0"],
            ["run", str(self.project), str(script), "--timeout", "-1"],
            ["run", str(self.project), str(script), "--timeout", "abc"],
        ]
        for args in cases:
            with self.subTest(args=args):
                proc = self.run_sclk(args)
                self.assert_failure(proc)


if __name__ == "__main__":
    unittest.main()
