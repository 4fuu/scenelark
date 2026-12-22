#!/usr/bin/env python3
"""Renderer selection and probe tests against real Godot 4.8 and Xvfb."""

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
SOFTWARE_ADAPTERS = ("llvmpipe", "softpipe", "swrast")


def find_godot():
    candidate = os.environ.get("GODOT_BIN") or shutil.which("godot")
    if not candidate:
        return None
    return shutil.which(candidate)


def find_render_diag(payload):
    if isinstance(payload, dict):
        if "probe_ok" in payload and "mode" in payload and "adapter" in payload:
            return payload
        for value in payload.values():
            found = find_render_diag(value)
            if found is not None:
                return found
    elif isinstance(payload, list):
        for value in payload:
            found = find_render_diag(value)
            if found is not None:
                return found
    return None


def quote(path):
    return "'" + str(path).replace("'", "'\\''") + "'"


class RenderProbeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not sys.platform.startswith("linux"):
            raise unittest.SkipTest("render probe fallback tests target Linux Xvfb")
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
        cls.xvfb_run = shutil.which("xvfb-run")
        if not cls.xvfb_run:
            raise AssertionError("xvfb-run is required")

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-render-test-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "game"
        self.project.mkdir()
        self.result_tmp = self.tmp / "cli-tmp"
        self.result_tmp.mkdir()
        self.autoload_dir = self.tmp / "autoload-runs"
        self.autoload_dir.mkdir()
        self.run_dir = self.tmp / "script-runs"
        self.run_dir.mkdir()
        self.write_project(self.project)

    def tearDown(self):
        try:
            self.assertEqual(
                list(self.result_tmp.iterdir()), [], "CLI left temporary render probe files behind"
            )
        finally:
            self._tmp.cleanup()

    def write_project(self, path, name="Render Probe Test", autoload=True):
        path.mkdir(parents=True, exist_ok=True)
        autoload_section = ""
        if autoload:
            autoload_section = (
                "\n[autoload]\n"
                'Marker="*res://marker_autoload.gd"\n'
            )
            (path / "marker_autoload.gd").write_text(
                "extends Node\n\n"
                "func _ready() -> void:\n"
                '\tvar directory := OS.get_environment("AUTOLOAD_DIR")\n'
                '\tif directory == "":\n'
                "\t\treturn\n"
                '\tvar file := FileAccess.open(directory + "/" + str(OS.get_process_id()), FileAccess.WRITE)\n'
                "\tif file != null:\n"
                '\t\tfile.store_string("autoload")\n'
                "\t\tfile.close()\n",
                encoding="utf-8",
            )
        (path / "project.godot").write_text(
            "config_version=5\n\n"
            "[application]\n"
            f'config/name="{name}"\n'
            f"{autoload_section}",
            encoding="utf-8",
        )
        return path

    def write_script(self, path, extra=""):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            "extends SceneTree\n\n"
            "func _initialize() -> void:\n"
            '\tvar directory := OS.get_environment("RUN_DIR")\n'
            '\tif directory != "":\n'
            '\t\tvar marker := FileAccess.open(directory + "/" + str(OS.get_process_id()), FileAccess.WRITE)\n'
            "\t\tif marker != null:\n"
            '\t\t\tmarker.store_string("run")\n'
            "\t\t\tmarker.close()\n"
            + extra
            + '\tvar result_path := OS.get_environment("SCLK_RESULT")\n'
            "\tvar result := {\n"
            '\t\t"ok": true,\n'
            '\t\t"display": OS.get_environment("DISPLAY"),\n'
            '\t\t"adapter": RenderingServer.get_video_adapter_name(),\n'
            '\t\t"vendor": RenderingServer.get_video_adapter_vendor(),\n'
            '\t\t"adapter_type": RenderingServer.get_video_adapter_type(),\n'
            '\t\t"driver": RenderingServer.get_current_rendering_driver_name(),\n'
            '\t\t"method": RenderingServer.get_current_rendering_method(),\n'
            '\t\t"audio": AudioServer.get_driver_name(),\n'
            '\t\t"project": ProjectSettings.globalize_path("res://"),\n'
            '\t\t"result_path": result_path,\n'
            "\t}\n"
            "\tawait process_frame\n"
            "\tawait RenderingServer.frame_post_draw\n"
            "\tvar image := get_root().get_texture().get_image()\n"
            '\tresult["size"] = [image.get_width(), image.get_height()]\n'
            "\tvar file := FileAccess.open(result_path, FileAccess.WRITE)\n"
            "\tfile.store_string(JSON.stringify(result))\n"
            "\tfile.close()\n"
            "\tquit(0)\n",
            encoding="utf-8",
        )
        return path

    def write_wrapper(self, path, log=None, hang_marker=None, real_godot=None):
        path.parent.mkdir(parents=True, exist_ok=True)
        lines = ["#!/bin/sh"]
        if log is not None:
            lines.append(f"printf '%s\\n' \"$*\" >> {quote(log)}")
        if hang_marker is not None:
            lines.append("for arg in \"$@\"; do")
            lines.append("  case \"$arg\" in")
            lines.append("    *scenelark-render-probe-*)")
            lines.append(f"      printf '%s\\n' \"$$\" > {quote(hang_marker)}")
            lines.append("      sleep 30")
            lines.append("      exit 0")
            lines.append("      ;;")
            lines.append("  esac")
            lines.append("done")
        lines.append(f"exec {quote(real_godot or self.godot)} \"$@\"")
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        path.chmod(0o755)
        return path

    def write_probe_result_wrapper(self, path, result_path):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            "#!/bin/sh\n"
            'if [ "$1" = "--version" ]; then\n'
            "  printf '4.8.stable.official.6b1d9928d\\n'\n"
            "  exit 0\n"
            "fi\n"
            'for arg in "$@"; do\n'
            '  case "$arg" in\n'
            "    *scenelark-render-probe-*)\n"
            f'      cp {quote(result_path)} "$SCENELARK_RENDER_PROBE_RESULT"\n'
            "      exit 0\n"
            "      ;;\n"
            "  esac\n"
            "done\n"
            f'exec {quote(self.godot)} "$@"\n',
            encoding="utf-8",
        )
        path.chmod(0o755)
        return path

    def write_env_wrapper(self, path, log):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            "#!/bin/sh\n"
            f'printf \'LIBGL=%s ARGS=%s\\n\' "${{LIBGL_ALWAYS_SOFTWARE:-}}" "$*" >> {quote(log)}\n'
            f'exec {quote(self.godot)} "$@"\n',
            encoding="utf-8",
        )
        path.chmod(0o755)
        return path

    def cli_env(self, extra=None, display=None, keep_display=False):
        env = os.environ.copy()
        env["TMPDIR"] = str(self.result_tmp)
        env["GODOT_BIN"] = str(self.godot)
        env["AUTOLOAD_DIR"] = str(self.autoload_dir)
        env["RUN_DIR"] = str(self.run_dir)
        env.pop("LIBGL_ALWAYS_SOFTWARE", None)
        env.pop("GALLIUM_DRIVER", None)
        if not keep_display:
            env.pop("DISPLAY", None)
            env.pop("WAYLAND_DISPLAY", None)
        if display is not None:
            env["DISPLAY"] = display
        if extra:
            env.update(extra)
        return env

    def run_sclk(self, args, env=None, timeout=60):
        return subprocess.run(
            [str(SCLK), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env(env),
            cwd=REPO_ROOT,
            timeout=timeout,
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

    def run_in_xvfb(self, args, env=None, path=None, timeout=60):
        env = self.cli_env(env, keep_display=True)
        command = [self.xvfb_run, "-a"]
        if path is not None:
            command += ["/usr/bin/env", f"PATH={path}"]
        command += [str(SCLK), *args]
        return subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=env,
            cwd=REPO_ROOT,
            timeout=timeout,
        )

    def assert_success(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)
        return payload

    def assert_failure(self, proc, contains=None):
        self.assertNotEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), False)
        self.assertIsInstance(payload.get("error"), str)
        self.assertTrue(payload["error"].strip())
        if contains is not None:
            self.assertIn(contains, payload["error"])
        return payload

    def assert_software_adapter(self, adapter):
        self.assertTrue(
            any(name in adapter.lower() for name in SOFTWARE_ADAPTERS),
            f"expected software adapter, got {adapter!r}",
        )

    def run_files(self):
        return sorted(path.name for path in self.run_dir.iterdir())

    def autoload_files(self):
        return sorted(path.name for path in self.autoload_dir.iterdir())

    def wait_for_file(self, path, timeout=5):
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
        return stat.rsplit(")", 1)[1].split()[0] in ("Z", "X")

    def wait_pid_dead(self, pid, timeout=3.0):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.pid_dead(pid):
                return True
            time.sleep(0.02)
        return self.pid_dead(pid)

    def test_auto_without_display_runs_once_through_real_xvfb_and_isolates_probe(self):
        script = self.write_script(self.tmp / "scripts" / "render.gd")
        before = sorted(str(path.relative_to(self.project)) for path in self.project.rglob("*"))
        proc = self.run_sclk(["run", str(self.project), str(script), "--render"])
        payload = self.assert_success(proc)
        self.assert_software_adapter(payload["adapter"])
        self.assertEqual(payload["driver"], "opengl3")
        self.assertEqual(payload["method"], "gl_compatibility")
        self.assertEqual(payload["audio"], "Dummy")
        self.assertTrue(payload["display"])
        self.assertGreater(payload["size"][0], 0)
        self.assertGreater(payload["size"][1], 0)
        self.assertEqual(os.path.realpath(payload["project"]), os.path.realpath(self.project))
        self.assertFalse(Path(payload["result_path"]).exists())
        self.assertEqual(len(self.run_files()), 1, "user script must run exactly once")
        self.assertEqual(
            len(self.autoload_files()), 1, "probe must not load the user project or autoloads"
        )
        after = sorted(str(path.relative_to(self.project)) for path in self.project.rglob("*"))
        self.assertEqual(before, after)
        self.assertIn("OpenGL API", proc.stderr)

    def test_invalid_display_native_probe_failure_falls_back_and_runs_once(self):
        script = self.write_script(self.tmp / "render.gd")
        wrapper = self.write_wrapper(self.tmp / "wrapper-godot", log=self.tmp / "invocations.txt")
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--render"],
            env={"DISPLAY": ":987654", "GODOT_BIN": str(wrapper)},
        )
        payload = self.assert_success(proc)
        self.assert_software_adapter(payload["adapter"])
        self.assertTrue(payload["display"])
        self.assertNotEqual(payload["display"], ":987654")
        self.assertEqual(len(self.run_files()), 1)
        self.assertEqual(len(self.autoload_files()), 1)
        self.assertIn("X11 Display is not available", proc.stderr)
        invocations = (self.tmp / "invocations.txt").read_text(encoding="utf-8").splitlines()
        probe_calls = [line for line in invocations if "scenelark-render-probe-" in line]
        self.assertTrue(probe_calls, "probe was not invoked")
        self.assertTrue(all(str(self.project) not in line for line in probe_calls))
        self.assertEqual(
            sum(1 for line in invocations if str(script) in line),
            1,
            "user script must be invoked exactly once",
        )

    def test_explicit_gpu_rejects_software_adapter_without_running_script(self):
        script = self.write_script(self.tmp / "render.gd")
        proc = self.run_in_xvfb(
            ["run", str(self.project), str(script), "--renderer", "gpu"]
        )
        payload = self.assert_failure(proc, contains="GPU rendering rejected")
        self.assertIn("llvmpipe", payload["error"].lower())
        self.assertEqual(self.run_files(), [])
        self.assertEqual(self.autoload_files(), [])

    def test_doctor_fallback_diagnostics_show_frame_and_native_failure(self):
        proc = self.run_sclk(["doctor"], env={"DISPLAY": ":987654"})
        payload = self.assert_success(proc)
        diag = find_render_diag(payload)
        self.assertIsNotNone(diag, f"renderer diagnostics missing from {payload!r}")
        self.assertEqual(diag["requested"], "auto")
        self.assertEqual(diag["mode"], "software")
        self.assertEqual(diag["backend"], "xvfb")
        self.assertEqual(diag["software"], True)
        self.assertEqual(diag["probe_attempted"], True)
        self.assertEqual(diag["probe_ok"], True)
        self.assertIsNone(diag["probe_error"])
        self.assertIsNotNone(diag["adapter"])
        self.assert_software_adapter(diag["adapter"])
        self.assertEqual(len(diag["frame"]), 2)
        self.assertGreater(diag["frame"][0], 0)
        self.assertGreater(diag["frame"][1], 0)
        self.assertEqual(diag["native_probe_attempted"], True)
        self.assertEqual(diag["native_probe_ok"], False)
        self.assertIsInstance(diag["native_probe_error"], str)
        self.assertTrue(diag["native_probe_error"].strip())
        self.assertEqual(diag["fallback_used"], True)
        self.assertIsInstance(diag["fallback_reason"], str)
        self.assertIn("hardware OpenGL probe failed", diag["fallback_reason"])

    def test_doctor_software_diagnostics_read_frame_from_xvfb(self):
        proc = self.run_sclk(["doctor", "--renderer", "software"])
        payload = self.assert_success(proc)
        diag = find_render_diag(payload)
        self.assertIsNotNone(diag, f"renderer diagnostics missing from {payload!r}")
        self.assertEqual(diag["requested"], "software")
        self.assertEqual(diag["mode"], "software")
        self.assertEqual(diag["backend"], "xvfb")
        self.assertEqual(diag["software"], True)
        self.assertEqual(diag["probe_attempted"], True)
        self.assertEqual(diag["probe_ok"], True)
        self.assertIsNone(diag["probe_error"])
        self.assert_software_adapter(diag["adapter"])
        self.assertEqual(len(diag["frame"]), 2)
        self.assertGreater(diag["frame"][0], 0)
        self.assertGreater(diag["frame"][1], 0)
        self.assertEqual(diag["native_probe_attempted"], False)
        self.assertEqual(diag["fallback_used"], False)
        self.assertIsNone(diag["fallback_reason"])

    def test_doctor_gpu_rejection_keeps_device_evidence(self):
        proc = self.run_in_xvfb(["doctor", "--renderer", "gpu"])
        self.assertNotEqual(proc.returncode, 0, proc.stdout)
        payload = json.loads(proc.stdout)
        self.assertIs(payload.get("ok"), False)
        self.assertIn("GPU rendering rejected", payload.get("error", ""))
        diag = find_render_diag(payload)
        self.assertIsNotNone(diag, f"renderer diagnostics missing from {payload!r}")
        self.assertEqual(diag["requested"], "gpu")
        self.assertEqual(diag["mode"], "none")
        self.assertEqual(diag["backend"], "native")
        self.assertEqual(diag["software"], True)
        self.assertEqual(diag["probe_ok"], True)
        self.assert_software_adapter(diag["adapter"])
        self.assertEqual(len(diag["frame"]), 2)
        self.assertGreater(diag["frame"][0], 0)
        self.assertGreater(diag["frame"][1], 0)
        self.assertIsInstance(diag["probe_error"], str)
        self.assertTrue(diag["probe_error"].strip())
        self.assertIn("GPU rendering rejected", diag["probe_error"])

    def test_probe_adapter_classification_through_doctor(self):
        cases = (
            ("Unknown", "", 0, "unknown", None),
            ("Mystery", "Mystery", 0, "unknown", None),
            ("Unknown", "NVIDIA Corporation", 0, "unknown", None),
            ("Mystery", "NVIDIA Corporation", 0, "unknown", None),
            ("", "NVIDIA Corporation", 0, "unknown", None),
            ("Unknown", "Microsoft Corporation", 0, "unknown", None),
            ("Mystery", "Virtualization", 0, "unknown", None),
            ("VMware SVGA II", "VMware, Inc.", 0, "unknown", None),
            ("NVIDIA GeForce RTX 4090", "VMware, Inc.", 0, "unknown", None),
            (
                "ANGLE (Apple, ANGLE Metal Renderer: Apple Paravirtual device, Version 27.3 (Build 26C62))",
                "Google Inc. (Apple)",
                0,
                "unknown",
                None,
            ),
            ("virgl", "", 0, "unknown", None),
            ("virtio_gpu", "", 0, "unknown", None),
            ("SVGA3D", "", 0, "unknown", None),
            ("GDI Generic", "Microsoft Corporation", 0, "software", True),
            ("NVIDIA GeForce RTX 4090", "NVIDIA Corporation", 0, "gpu", False),
            ("AMD Radeon RX 7900 XTX", "AMD", 0, "gpu", False),
        )
        for index, (adapter, vendor, adapter_type, mode, software) in enumerate(cases):
            with self.subTest(adapter=adapter, vendor=vendor):
                result_path = self.tmp / f"probe-{index}.json"
                result_path.write_text(
                    json.dumps(
                        {
                            "ok": True,
                            "error": "",
                            "adapter": adapter,
                            "vendor": vendor,
                            "adapter_type": adapter_type,
                            "version": "4.5",
                            "driver": "opengl3",
                            "method": "gl_compatibility",
                            "display_server": "X11",
                            "display": ":0",
                            "frame": [640, 360],
                        }
                    ),
                    encoding="utf-8",
                )
                wrapper = self.write_probe_result_wrapper(
                    self.tmp / f"wrapper-{index}", result_path
                )
                env = {"GODOT_BIN": str(wrapper), "DISPLAY": ":0"}
                auto = self.run_sclk(["doctor"], env=env)
                auto_payload = self.assert_success(auto)
                diag = find_render_diag(auto_payload)
                self.assertIsNotNone(diag, auto_payload)
                self.assertEqual(diag["mode"], mode)
                self.assertEqual(diag["software"], software)
                self.assertEqual(diag["adapter"], adapter)
                self.assertEqual(diag["probe_ok"], True)
                self.assertEqual(diag["frame"], [640, 360])
                self.assertEqual(diag["backend"], "native")
                if mode == "gpu":
                    self.assertEqual(diag["requested"], "auto")
                    self.assertIsNone(diag["fallback_reason"])
                else:
                    self.assertIsInstance(diag["fallback_reason"], str)
                    self.assertTrue(diag["fallback_reason"].strip())
                    if mode == "unknown":
                        self.assertIn("without claiming GPU acceleration", diag["fallback_reason"])

                gpu = self.run_sclk(["doctor", "--renderer", "gpu"], env=env)
                if mode == "gpu":
                    gpu_payload = self.assert_success(gpu)
                    gpu_diag = find_render_diag(gpu_payload)
                    self.assertEqual(gpu_diag["mode"], "gpu")
                    self.assertEqual(gpu_diag["software"], False)
                else:
                    self.assertNotEqual(gpu.returncode, 0, gpu.stdout)
                    gpu_payload = json.loads(gpu.stdout)
                    self.assertIs(gpu_payload.get("ok"), False)
                    gpu_diag = find_render_diag(gpu_payload)
                    self.assertIsNotNone(gpu_diag, gpu_payload)
                    self.assertEqual(gpu_diag["mode"], "none")
                    self.assertEqual(gpu_diag["software"], software)
                    self.assertEqual(gpu_diag["adapter"], adapter)
                    self.assertEqual(gpu_diag["probe_ok"], True)
                    self.assertEqual(gpu_diag["frame"], [640, 360])
                    self.assertIsInstance(gpu_diag["probe_error"], str)
                    self.assertTrue(gpu_diag["probe_error"].strip())
                    self.assertIn("GPU rendering rejected", gpu_diag["probe_error"])
                    if mode == "unknown":
                        if adapter:
                            self.assertIn("unknown OpenGL adapter", gpu_diag["probe_error"])
                        else:
                            self.assertIn("no adapter name", gpu_diag["probe_error"])
                    else:
                        self.assertIn("software renderer detected", gpu_diag["probe_error"])

    def test_native_probe_and_real_script_share_driver_env_and_args(self):
        script = self.write_script(self.tmp / "render.gd")
        log = self.tmp / "wrapper.log"
        wrapper = self.write_env_wrapper(self.tmp / "env-wrapper", log)
        proc = self.run_in_xvfb(
            ["run", str(self.project), str(script), "--render"],
            env={"LIBGL_ALWAYS_SOFTWARE": "1", "GODOT_BIN": str(wrapper)},
        )
        payload = self.assert_success(proc)
        self.assert_software_adapter(payload["adapter"])
        self.assertEqual(len(self.run_files()), 1)
        self.assertEqual(len(self.autoload_files()), 1)
        lines = log.read_text(encoding="utf-8").splitlines()
        probe_lines = [line for line in lines if "scenelark-render-probe-" in line]
        script_lines = [line for line in lines if str(script) in line]
        self.assertEqual(len(probe_lines), 1, lines)
        self.assertEqual(len(script_lines), 1, lines)
        prefix = (
            "LIBGL=1 ARGS=--rendering-method gl_compatibility "
            "--rendering-driver opengl3 --audio-driver Dummy --path . --script "
        )
        for line in (probe_lines[0], script_lines[0]):
            self.assertTrue(line.startswith(prefix), line)
            self.assertNotIn("--display-driver", line)

    def test_explicit_gpu_without_display_fails_without_running_script(self):
        script = self.write_script(self.tmp / "render.gd")
        wrapper = self.write_wrapper(self.tmp / "wrapper-godot", log=self.tmp / "invocations.txt")
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--renderer", "gpu"],
            env={"GODOT_BIN": str(wrapper)},
        )
        payload = self.assert_failure(proc, contains="display")
        self.assertIn("GPU", payload["error"])
        self.assertEqual(self.run_files(), [])
        self.assertFalse((self.tmp / "invocations.txt").exists())
        doctor = self.run_sclk(["doctor", "--renderer", "gpu"])
        self.assert_failure(doctor, contains="display")

    def test_software_mode_paths_with_spaces_and_unicode_force_xvfb(self):
        project = self.write_project(self.tmp / "my game 世界", name="Path Probe")
        script = self.write_script(self.tmp / "scripts with space" / "run me.gd")
        log = self.tmp / "invocations.txt"
        wrapper = self.write_wrapper(self.tmp / "editor bin" / "godot wrapper", log=log)
        proc = self.run_sclk(
            ["run", str(project), str(script), "--renderer", "software"],
            env={"DISPLAY": ":987654", "GODOT_BIN": str(wrapper)},
        )
        payload = self.assert_success(proc)
        self.assert_software_adapter(payload["adapter"])
        self.assertTrue(payload["display"])
        self.assertNotEqual(payload["display"], ":987654")
        self.assertEqual(os.path.realpath(payload["project"]), os.path.realpath(project))
        self.assertEqual(len(self.run_files()), 1)
        self.assertEqual(len(self.autoload_files()), 1)
        invocations = log.read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(invocations), 2, invocations)
        self.assertIn("scenelark-render-probe-", invocations[0])
        self.assertNotIn(str(project), invocations[0])
        self.assertIn("--display-driver x11", invocations[0])
        self.assertIn("--rendering-method gl_compatibility", invocations[0])
        self.assertIn("--rendering-driver opengl3", invocations[0])
        self.assertIn("--audio-driver Dummy", invocations[0])
        self.assertIn(str(script), invocations[1])
        self.assertIn("--display-driver x11", invocations[1])

    def test_auto_reuses_native_llvmpipe_without_xvfb_run(self):
        script = self.write_script(self.tmp / "render.gd")
        empty_bin = self.tmp / "empty-bin"
        empty_bin.mkdir()
        proc = self.run_in_xvfb(
            ["run", str(self.project), str(script), "--render"], path=empty_bin
        )
        payload = self.assert_success(proc)
        self.assert_software_adapter(payload["adapter"])
        self.assertTrue(payload["display"])
        self.assertEqual(len(self.run_files()), 1)
        self.assertEqual(len(self.autoload_files()), 1)
        software = self.run_in_xvfb(
            ["run", str(self.project), str(script), "--renderer", "software"], path=empty_bin
        )
        self.assert_failure(software, contains="xvfb-run")
        self.assertEqual(len(self.run_files()), 1)
        self.assertEqual(len(self.autoload_files()), 1)

    def test_probe_signal_is_not_swallowed_and_cleans_up(self):
        script = self.write_script(self.tmp / "render.gd")
        for signum in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(signal=signum):
                marker = self.tmp / f"probe-{signum}.pid"
                wrapper = self.write_wrapper(
                    self.tmp / f"wrapper-{signum}", hang_marker=marker
                )
                child = self.popen_sclk(
                    ["run", str(self.project), str(script), "--render"],
                    env={"DISPLAY": ":0", "GODOT_BIN": str(wrapper)},
                )
                try:
                    self.assertTrue(self.wait_for_file(marker, 5), "probe did not start")
                    wrapper_pid = int(marker.read_text(encoding="utf-8").strip())
                    started = time.monotonic()
                    child.send_signal(signum)
                    stdout, stderr = child.communicate(timeout=10)
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.wait()
                elapsed = time.monotonic() - started
                self.assertEqual(child.returncode, 128 + int(signum), stdout + stderr)
                payload = json.loads(stdout)
                self.assertIs(payload.get("ok"), False)
                self.assertIn(f"interrupted by signal {int(signum)}", payload["error"])
                self.assertLess(elapsed, 3.0)
                self.assertTrue(self.wait_pid_dead(wrapper_pid), "probe child still running")
                self.assertEqual(self.run_files(), [])
                self.assertEqual(self.autoload_files(), [])
                self.assertEqual(list(self.result_tmp.iterdir()), [])

    def test_probe_timeout_cleans_up_without_running_script(self):
        script = self.write_script(self.tmp / "render.gd")
        marker = self.tmp / "probe-timeout.pid"
        wrapper = self.write_wrapper(self.tmp / "wrapper-timeout", hang_marker=marker)
        proc = self.run_sclk(
            ["run", str(self.project), str(script), "--renderer", "gpu"],
            env={"DISPLAY": ":0", "GODOT_BIN": str(wrapper)},
            timeout=30,
        )
        payload = self.assert_failure(proc, contains="timed out")
        self.assertIn("GPU rendering probe failed", payload["error"])
        self.assertTrue(marker.exists(), "probe did not start")
        wrapper_pid = int(marker.read_text(encoding="utf-8").strip())
        self.assertTrue(self.wait_pid_dead(wrapper_pid), "probe child still running")
        self.assertEqual(self.run_files(), [])
        self.assertEqual(self.autoload_files(), [])
        self.assertEqual(list(self.result_tmp.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
