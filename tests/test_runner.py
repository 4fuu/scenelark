#!/usr/bin/env python3
"""Contract tests for the sclk CLI against real Godot 4.8.

Runs target/debug/sclk unless SCLK_BIN names an absolute executable path.
"""

import base64
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCLK = Path(os.environ.get("SCLK_BIN") or REPO_ROOT / "target" / "debug" / "sclk")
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
        self.result_tmp = self.tmp / "cli-tmp"
        self.result_tmp.mkdir()

    def tearDown(self):
        try:
            self.assertEqual(
                list(self.result_tmp.iterdir()), [], "CLI left temporary result directories behind"
            )
        finally:
            self._tmp.cleanup()

    def cli_env(self, env=None):
        full_env = os.environ.copy()
        full_env["TMPDIR"] = str(self.result_tmp)
        if env:
            full_env.update(env)
        return full_env

    def run_sclk(self, args, env=None, cwd=None):
        return subprocess.run(
            [str(SCLK), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env(env),
            cwd=cwd or REPO_ROOT,
            timeout=60,
        )

    def popen_sclk(self, args, env=None):
        return subprocess.Popen(
            [str(SCLK), *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            env=self.cli_env(env),
            cwd=REPO_ROOT,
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

    def script_text(self, payload='{"ok":true}', prelude="", epilogue="\tquit(0)\n"):
        return (
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + prelude
            + self.store_result_lines(payload)
            + epilogue
        )

    def result_script(self, path, payload='{"ok":true}', prelude="", epilogue="\tquit(0)\n"):
        if not isinstance(path, Path):
            path = self.tmp / path
        return self.write_script(path, self.script_text(payload, prelude, epilogue))

    def dict_script(self, name, fields, prelude=""):
        text = (
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            + prelude
            + "\tvar res := {\n"
            '\t\t"ok": true,\n'
            + fields
            + "\t}\n"
            '\tvar result := FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)\n'
            "\tresult.store_string(JSON.stringify(res))\n"
            "\tresult.close()\n"
            "\tquit(0)\n"
        )
        return self.write_script(self.tmp / name, text)

    def sleep_script(self, name, info_file, late_file, delay_ms, include_display=False):
        fields = ["str(OS.get_process_id())"]
        if include_display:
            fields.append('OS.get_environment("DISPLAY")')
        fields.append('OS.get_environment("SCLK_RESULT")')
        expr = ' + "\\n" + '.join(fields)
        text = (
            "extends SceneTree\n\nfunc _initialize() -> void:\n"
            f"\tvar info := FileAccess.open({json.dumps(str(info_file))}, FileAccess.WRITE)\n"
            f"\tinfo.store_string({expr})\n"
            "\tinfo.close()\n"
            f"\tOS.delay_msec({delay_ms})\n"
            f"\tvar late := FileAccess.open({json.dumps(str(late_file))}, FileAccess.WRITE)\n"
            '\tlate.store_string("late")\n'
            "\tlate.close()\n"
            + self.store_result_lines('{"ok":true}')
            + "\tquit(0)\n"
        )
        return self.write_script(self.tmp / name, text)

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

    def assert_result_removed(self, result_path):
        self.assertFalse(os.path.exists(result_path))
        self.assertFalse(os.path.exists(os.path.dirname(result_path)))

    def wait_for_file(self, path, timeout):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if Path(path).exists():
                return True
            time.sleep(0.02)
        return Path(path).exists()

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
        self.assertEqual(list(self.result_tmp.iterdir()), [])

    def test_no_auto_import_or_project_mutation(self):
        project = self.manifest_project(self.project, "NoImport")
        (project / "game.gd").write_text("extends Node\nclass_name GameThing\n", encoding="utf-8")
        (project / "icon.png").write_bytes(PNG_1X1)
        before = sorted(str(path.relative_to(project)) for path in project.rglob("*"))
        proc = self.run_sclk(["run", str(project), str(self.result_script("ok.gd"))])
        self.assert_success(proc)
        after = sorted(str(path.relative_to(project)) for path in project.rglob("*"))
        self.assertEqual(before, after)
        self.assertFalse(any(path.name.endswith(".uid") for path in project.rglob("*")))
        self.assertFalse(any(path.name.endswith(".import") for path in project.rglob("*")))

    def test_result_paths_and_user_args(self):
        script = self.dict_script(
            "inspect.gd",
            prelude='\tvar path := OS.get_environment("SCLK_RESULT")\n',
            fields=(
                '\t\t"path": path,\n'
                '\t\t"existed": FileAccess.file_exists(path),\n'
                '\t\t"project": ProjectSettings.globalize_path("res://"),\n'
                '\t\t"args": OS.get_cmdline_user_args(),\n'
            ),
        )
        first = self.run_sclk(
            [
                "run",
                str(self.project),
                str(script),
                "--",
                "alpha",
                "--render",
                "--offline",
                "--renderer",
                "gpu",
                "",
                "x y",
            ]
        )
        second = self.run_sclk(["run", str(self.project), str(script)])
        third = self.run_sclk(
            ["run", str(self.project), str(script)], env={"TMPDIR": str(self.project)}
        )
        a = self.assert_success(first)
        b = self.assert_success(second)
        c = self.assert_success(third)
        project_real = os.path.realpath(self.project)
        self.assertIs(a["existed"], False)
        self.assertIs(b["existed"], False)
        self.assertEqual(
            a["args"], ["alpha", "--render", "--offline", "--renderer", "gpu", "", "x y"]
        )
        self.assertEqual(b["args"], [])
        self.assertTrue(os.path.isabs(a["path"]))
        self.assertNotEqual(a["path"], b["path"])
        self.assertNotEqual(b["path"], c["path"])
        for payload in (a, b, c):
            result_real = os.path.realpath(payload["path"])
            self.assertNotEqual(os.path.commonpath([result_real, project_real]), project_real)
            self.assertEqual(os.path.realpath(payload["project"]), project_real)
            self.assert_result_removed(payload["path"])

    def test_render_mode_uses_x11_mesa_opengl3_and_dummy_audio(self):
        script = self.dict_script(
            "render.gd",
            prelude=(
                "\tawait process_frame\n"
                "\tawait RenderingServer.frame_post_draw\n"
                "\tvar image := get_root().get_texture().get_image()\n"
            ),
            fields=(
                '\t\t"display": OS.get_environment("DISPLAY"),\n'
                '\t\t"driver": RenderingServer.get_current_rendering_driver_name(),\n'
                '\t\t"method": RenderingServer.get_current_rendering_method(),\n'
                '\t\t"audio": AudioServer.get_driver_name(),\n'
                '\t\t"adapter": RenderingServer.get_video_adapter_name(),\n'
                '\t\t"size": [image.get_width(), image.get_height()],\n'
            ),
        )
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--renderer", "software"]
        )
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
        script = self.result_script(
            "warn.gd",
            '{"ok":true,"warned":true}',
            prelude='\tpush_warning("deliberate_warning")\n',
        )
        proc = self.run_sclk(["run", str(self.project), str(script)])
        payload = self.assert_success(proc)
        self.assertIs(payload["warned"], True)
        self.assertIn("WARNING: deliberate_warning", proc.stderr)

    def test_script_output_like_errors_does_not_fail(self):
        script = self.result_script(
            "noisy.gd",
            '{"ok":true,"noisy":true}',
            prelude=(
                '\tprint("ERROR: printed by game")\n'
                '\tprint("SCRIPT ERROR: printed by game")\n'
                '\tprint("   at: fake (res://fake.gd:1)")\n'
                '\tprinterr("ERROR: printed to stderr by game")\n'
                '\tprinterr("plain stderr line")\n'
                '\tpush_warning("real warning after fake error line")\n'
            ),
        )
        proc = self.run_sclk(["run", str(self.project), str(script)])
        payload = self.assert_success(proc)
        self.assertIs(payload["noisy"], True)
        self.assertIn("ERROR: printed by game", proc.stderr)
        self.assertIn("ERROR: printed to stderr by game", proc.stderr)
        self.assertIn("WARNING: real warning after fake error line", proc.stderr)

    def test_engine_error_multiline_and_bounded_matching(self):
        multiline = self.result_script(
            "multiline.gd",
            epilogue='\tpush_error("first line\\nsecond line\\nthird line")\n\tquit(0)\n',
        )
        proc = self.run_sclk(["run", str(self.project), str(multiline)])
        self.assert_failure(proc, contains="engine error")
        self.assertIn("first line", proc.stderr)

        long_error = self.result_script(
            "long_error.gd",
            epilogue='\tpush_error("failure\\n" + "detail\\n".repeat(35))\n\tquit(0)\n',
        )
        proc = self.run_sclk(["run", str(self.project), str(long_error)])
        self.assert_failure(proc, contains="engine error")
        self.assertIn("ERROR: failure", proc.stderr)
        self.assertIn("at: push_error", proc.stderr)

        far = self.result_script(
            "far.gd",
            '{"ok":true,"far":true}',
            prelude=(
                '\tprinterr("ERROR: fake header without at line")\n'
                "\tfor i in range(40):\n"
                '\t\tprinterr("filler " + str(i))\n'
                '\tprinterr("   at: fake (fake.gd:1)")\n'
                '\tprinterr("ERROR: fake header before warning")\n'
                '\tpush_warning("real warning between header and at line")\n'
                '\tprinterr("   at: fake2 (fake.gd:2)")\n'
            ),
        )
        proc = self.run_sclk(["run", str(self.project), str(far)])
        payload = self.assert_success(proc)
        self.assertIs(payload["far"], True)
        self.assertIn("filler 39", proc.stderr)
        self.assertIn("real warning between header and at line", proc.stderr)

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
        self.assertEqual(list(self.result_tmp.iterdir()), [])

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
                script = self.result_script(f"{name}.gd", content)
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
        self.assertEqual(list(self.result_tmp.iterdir()), [])

    def test_nonzero_exit_and_post_success_errors_fail(self):
        exit_script = self.result_script("exit3.gd", epilogue="\tquit(3)\n")
        proc = self.run_sclk(["run", str(self.project), str(exit_script)])
        self.assert_failure(proc, contains="3")

        push_script = self.result_script(
            "push_error_after.gd",
            epilogue='\tpush_error("after_success_error")\n\tquit(0)\n',
        )
        proc = self.run_sclk(["run", str(self.project), str(push_script)])
        self.assert_failure(proc, contains="engine error")
        self.assertIn("after_success_error", proc.stderr)

        runtime_script = self.write_script(
            self.tmp / "runtime_after.gd",
            self.script_text(epilogue="\t_boom()\n\tquit(0)\n")
            + "\nfunc _boom() -> void:\n\tvar n = null\n\tn.get_name()\n",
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
        ok_script = self.result_script("ok.gd")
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
        inside = self.result_script(project / "inside.gd")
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

        external = self.result_script(self.tmp / "external.gd", '{"ok":true,"via":"in-project link"}')
        in_project_link = project / "link.gd"
        in_project_link.symlink_to(external)
        proc = self.run_sclk(["run", str(project), str(in_project_link)])
        self.assertEqual(self.assert_success(proc)["via"], "in-project link")

        percent = self.result_script(self.tmp / "a%20b.gd", '{"ok":true,"which":"percent"}')
        space = self.result_script(self.tmp / "a b.gd", '{"ok":true,"which":"space"}')
        proc = self.run_sclk(["run", str(project), str(percent)])
        self.assert_failure(proc, contains="changed")
        proc = self.run_sclk(["run", str(project), str(space)])
        self.assertEqual(self.assert_success(proc)["which"], "space")

        trailing = self.result_script(self.tmp / "trail.gd ", '{"ok":true,"which":"trailing"}')
        proc = self.run_sclk(["run", str(project), str(trailing)])
        self.assert_failure(proc, contains="changed")

        self.result_script(self.tmp / " lead.gd", '{"ok":true,"which":"lead"}')
        proc = self.run_sclk(["run", str(project), " lead.gd"], cwd=self.tmp)
        self.assert_failure(proc, contains="changed")

    def test_backslash_paths_rejected(self):
        marker = self.tmp / "executed"
        marker_prelude = (
            f"\tvar f := FileAccess.open({json.dumps(str(marker))}, FileAccess.WRITE)\n"
            '\tf.store_string("ran")\n'
            "\tf.close()\n"
        )
        script = self.result_script("ok.gd", prelude=marker_prelude)

        base = self.tmp / "bs"
        decoded_project = base / "c" / "d"
        literal_project = base / "c\\d"
        decoded_project.mkdir(parents=True)
        literal_project.mkdir(parents=True)
        proc = self.run_sclk(["run", str(literal_project), str(script)])
        self.assert_failure(proc, contains="backslash")
        self.assertFalse(marker.exists())
        self.assertEqual(list(decoded_project.iterdir()), [])
        self.assertEqual(list(literal_project.iterdir()), [])

        entries_dir = self.tmp / "entries"
        entries_dir.mkdir()
        literal_entry = self.result_script(self.tmp / "entries\\task.gd", prelude=marker_prelude)
        decoded_entry = self.result_script(entries_dir / "task.gd", prelude=marker_prelude)
        proc = self.run_sclk(["run", str(self.project), str(literal_entry)])
        self.assert_failure(proc, contains="backslash")
        self.assertFalse(marker.exists())
        self.assertTrue(decoded_entry.exists())

        backslash_tmp = self.tmp / "tmp\\dir"
        backslash_tmp.mkdir()
        proc = self.run_sclk(
            ["run", str(self.project), str(script)], env={"TMPDIR": str(backslash_tmp)}
        )
        self.assert_failure(proc, contains="backslash")
        self.assertFalse(marker.exists())
        self.assertEqual(list(backslash_tmp.iterdir()), [])
        self.assertFalse((self.tmp / "tmp").exists())

    def test_empty_args_and_missing_intermediate_paths_rejected(self):
        marker = self.tmp / "executed"
        script = self.result_script(
            "marker.gd",
            prelude=(
                f"\tvar f := FileAccess.open({json.dumps(str(marker))}, FileAccess.WRITE)\n"
                '\tf.store_string("ran")\n'
                "\tf.close()\n"
            ),
        )
        proc = self.run_sclk(["run", "", str(script)], cwd=self.project)
        self.assert_failure(proc, contains="empty")
        self.assertFalse(marker.exists())

        proc = self.run_sclk(["run", str(self.project), ""])
        self.assert_failure(proc, contains="empty")
        self.assertFalse(marker.exists())

        untouched = self.tmp / "untouched"
        untouched.mkdir()
        proc = self.run_sclk(["run", f"{self.tmp}/nonexistent/../untouched", str(script)])
        self.assert_failure(proc, contains="project")
        self.assertFalse(marker.exists())
        self.assertEqual(list(untouched.iterdir()), [])

        proc = self.run_sclk(
            ["run", str(self.project), f"{self.tmp}/nonexistent/../marker.gd"]
        )
        self.assert_failure(proc, contains="entry")
        self.assertFalse(marker.exists())

    def test_project_path_with_spaces_and_percent20(self):
        project = self.manifest_project(self.tmp / "proj %20 dir", "percent")
        decoy = self.manifest_project(self.tmp / "proj   dir", "decoy")
        script = self.dict_script(
            "where.gd",
            fields=(
                '\t\t"name": ProjectSettings.get_setting("application/config/name"),\n'
                '\t\t"res": ProjectSettings.globalize_path("res://"),\n'
            ),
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
        script = self.result_script("ok.gd")
        proc = self.run_sclk(
            ["run", str(self.project), str(script)], env={"GODOT_BIN": str(wrapper)}
        )
        self.assert_success(proc)
        self.assertTrue(marker.exists())

    def test_missing_godot_and_render_dependencies_fail(self):
        marker = self.tmp / "ran"
        script = self.result_script(
            "marker.gd",
            prelude=(
                f"\tvar f := FileAccess.open({json.dumps(str(marker))}, FileAccess.WRITE)\n"
                '\tf.store_string("ran")\n'
                "\tf.close()\n"
            ),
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
            ["run", str(self.project), str(script), "--renderer", "software"],
            env={"PATH": str(bin_dir)},
        )
        self.assert_failure(proc, contains="xvfb-run")
        self.assertFalse(marker.exists())

        fake_xvfb = bin_dir / "xvfb-run"
        fake_xvfb.write_text("#!/bin/sh\necho 'xvfb exploded' >&2\nexit 7\n", encoding="utf-8")
        fake_xvfb.chmod(0o755)
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--renderer", "software"],
            env={"PATH": str(bin_dir)},
        )
        self.assert_failure(proc)
        self.assertFalse(marker.exists())
        self.assertIn("xvfb exploded", proc.stderr)

    def test_launch_exception_cleans_result_temp(self):
        bad = self.write_script(self.tmp / "bad-godot", "#!/nonexistent/interpreter\n")
        bad.chmod(0o755)
        script = self.result_script("ok.gd")
        proc = self.run_sclk(
            ["run", str(self.project), str(script)], env={"GODOT_BIN": str(bad)}
        )
        self.assert_failure(proc, contains="failed to start Godot")
        self.assertEqual(list(self.result_tmp.iterdir()), [])

    def test_timeout_kills_process_and_prevents_late_writes(self):
        pid_file = self.tmp / "pid.txt"
        late_file = self.tmp / "late.txt"
        script = self.sleep_script("sleep.gd", pid_file, late_file, 2500)
        started = time.monotonic()
        proc = self.run_sclk(["run", str(self.project), str(script), "--timeout", "1"])
        elapsed = time.monotonic() - started
        self.assert_failure(proc, contains="timed out")
        self.assertLess(elapsed, 2.2)
        godot_pid, result_path = pid_file.read_text(encoding="utf-8").splitlines()
        self.assertTrue(self.wait_pid_dead(int(godot_pid)))
        self.assert_result_removed(result_path)
        self.assertEqual(list(self.result_tmp.iterdir()), [])
        self.assertFalse(late_file.exists())
        time.sleep(max(0.0, 2.8 - elapsed))
        self.assertFalse(late_file.exists())
        self.assertFalse(os.path.exists(result_path))

    def test_render_timeout_kills_xvfb_and_godot(self):
        info_file = self.tmp / "info.txt"
        late_file = self.tmp / "late-render.txt"
        script = self.sleep_script(
            "render_sleep.gd", info_file, late_file, 3500, include_display=True
        )
        child = self.popen_sclk(
            [
                "run",
                str(self.project),
                str(script),
                "--renderer",
                "software",
                "--timeout",
                "2",
            ]
        )
        try:
            self.assertTrue(
                self.wait_for_file(info_file, 10), "render script did not start before precheck"
            )
            marker_time = time.monotonic()
            godot_pid, display, result_path = info_file.read_text(encoding="utf-8").splitlines()
            xvfb_pids = self.xvfb_pids_for_display(display)
            self.assertTrue(xvfb_pids, f"no Xvfb found for display {display}")
            stdout, stderr = child.communicate(timeout=10)
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
        elapsed = time.monotonic() - marker_time
        self.assertNotEqual(child.returncode, 0, f"stdout={stdout!r} stderr={stderr!r}")
        payload = json.loads(stdout)
        self.assertIs(payload.get("ok"), False)
        self.assertIn("timed out", payload["error"])
        self.assertLess(elapsed, 3.2)
        self.assertTrue(self.wait_pid_dead(int(godot_pid)), f"Godot {godot_pid} still running")
        for pid in xvfb_pids:
            self.assertTrue(self.wait_pid_dead(pid), f"Xvfb {pid} still running")
        self.assert_result_removed(result_path)
        self.assertEqual(list(self.result_tmp.iterdir()), [])
        time.sleep(max(0.0, marker_time + 4.1 - time.monotonic()))
        self.assertFalse(late_file.exists())
        self.assertFalse(os.path.exists(result_path))

    def test_interrupt_kills_child_group_and_cleans_temp(self):
        for signum in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(signal=signum):
                info_file = self.tmp / f"interrupt-info-{signum}.txt"
                late_file = self.tmp / f"interrupt-late-{signum}.txt"
                script = self.sleep_script(
                    f"interrupt-{signum}.gd", info_file, late_file, 1200
                )
                child = self.popen_sclk(
                    ["run", str(self.project), str(script), "--timeout", "30"]
                )
                try:
                    self.assertTrue(self.wait_for_file(info_file, 5), "script did not start")
                    marker_time = time.monotonic()
                    godot_pid, result_path = info_file.read_text(encoding="utf-8").splitlines()
                    child.send_signal(signum)
                    stdout, stderr = child.communicate(timeout=10)
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.wait()
                self.assertNotEqual(child.returncode, 0, f"stdout={stdout!r} stderr={stderr!r}")
                payload = json.loads(stdout)
                self.assertIs(payload.get("ok"), False)
                self.assertIn("interrupted", payload["error"])
                self.assertTrue(self.wait_pid_dead(int(godot_pid)), f"Godot {godot_pid} still running")
                self.assert_result_removed(result_path)
                self.assertEqual(list(self.result_tmp.iterdir()), [])
                remaining = marker_time + 1.6 - time.monotonic()
                if remaining > 0:
                    time.sleep(remaining)
                self.assertFalse(late_file.exists())

    def test_huge_timeout_rejected_before_start(self):
        marker = self.tmp / "executed"
        script = self.result_script(
            "marker.gd",
            prelude=(
                f"\tvar f := FileAccess.open({json.dumps(str(marker))}, FileAccess.WRITE)\n"
                '\tf.store_string("ran")\n'
                "\tf.close()\n"
            ),
        )
        for value in ("1e30", "1e100", "86401"):
            with self.subTest(timeout=value):
                proc = self.run_sclk(
                    ["run", str(self.project), str(script), "--timeout", value]
                )
                self.assert_failure(proc, contains="timeout")
                self.assertNotIn("Traceback", proc.stderr)
                self.assertFalse(marker.exists())
                self.assertEqual(list(self.result_tmp.iterdir()), [])

        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--timeout", "86400"]
        )
        self.assert_success(proc)
        self.assertTrue(marker.exists())

    def test_usage_errors(self):
        script = self.result_script("ok.gd")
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
            ["run", str(self.project), str(script), "--timeout", "1e30"],
            ["run", str(self.project), str(script), "--renderer", "bogus"],
            ["init", str(self.project), "--renderer", "auto"],
        ]
        for args in cases:
            with self.subTest(args=args):
                proc = self.run_sclk(args)
                self.assert_failure(proc)


if __name__ == "__main__":
    unittest.main()
