import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCLK = Path(os.environ.get("SCLK_BIN") or ROOT / "target/debug/sclk")


class EngineTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.bin_dir = self.root / "bin"
        self.bin_dir.mkdir()
        self.env = dict(os.environ, PATH=str(self.root), XDG_CACHE_HOME=str(self.root))
        self.env.pop("GODOT_BIN", None)
        self.env.pop("SCLK_OFFLINE", None)

    def cli(self, args, env=None, timeout=15):
        full_env = dict(self.env)
        if env:
            full_env.update(env)
        return subprocess.run(
            [SCLK, *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=full_env,
            timeout=timeout,
        )

    def popen(self, args, env=None):
        full_env = dict(self.env)
        if env:
            full_env.update(env)
        return subprocess.Popen(
            [SCLK, *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            env=full_env,
        )

    def engine(self, command, ok):
        proc = self.cli(["engine", command])
        self.assertEqual(proc.returncode == 0, ok, proc.stderr)
        data = json.loads(proc.stdout)
        self.assertIs(data["ok"], ok)
        return data

    def doctor(self, ok, env=None):
        proc = self.cli(["doctor"], env=env, timeout=20)
        self.assertEqual(proc.returncode == 0, ok, proc.stderr)
        data = json.loads(proc.stdout)
        self.assertIs(data["ok"], ok)
        if not ok:
            self.assertIsInstance(data.get("error"), str)
            self.assertTrue(data["error"].strip())
        return data

    def project(self):
        project = self.root / "project"
        project.mkdir(exist_ok=True)
        entry = self.root / "entry.gd"
        entry.write_text("extends SceneTree\n", encoding="utf-8")
        return ["run", str(project), str(entry)]

    def stub(self, name, body):
        path = self.bin_dir / name
        path.write_text("#!/bin/sh\n" + body, encoding="utf-8")
        path.chmod(0o755)
        return path

    def wait_file(self, path, timeout=3):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if Path(path).exists():
                return True
            time.sleep(0.02)
        return Path(path).exists()

    def wait_pid_dead(self, pid, timeout=3):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                stat = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
            except OSError:
                return True
            if stat.rsplit(")", 1)[1].split()[0] in ("Z", "X"):
                return True
            time.sleep(0.02)
        return False

    def test_corrupt_cache_blocks_fallback_but_not_explicit_override(self):
        editor = self.root / "godot"
        editor.symlink_to("/bin/true")
        self.assertEqual(Path(self.engine("status", True)["path"]), editor)
        bad = self.root / "scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64"
        bad.parent.mkdir(parents=True)
        bad.write_bytes(b"bad")
        bad.chmod(0o755)
        for command in ("status", "install"):
            self.assertIn("sha256 mismatch", self.engine(command, False)["error"])
        self.env["GODOT_BIN"] = str(editor)
        self.assertEqual(Path(self.engine("status", True)["path"]), editor)
        self.env["GODOT_BIN"] = str(self.root / "missing")
        self.assertIn("not found", self.engine("status", False)["error"])

    def test_corrupt_download_does_not_publish_or_remove_existing_directories(self):
        directory = self.root / "scenelark/4.8-stable"
        directory.mkdir(parents=True)
        curl = self.root / "curl"
        curl.write_text('''#!/bin/sh
test "$1" = -q || exit 1
while [ "$1" != -o ]; do shift; done
printf broken > "$2"
''')
        curl.chmod(0o755)
        self.assertIn("sha256 mismatch", self.engine("install", False)["error"])
        self.assertEqual(list(directory.iterdir()), [])

    def test_status_does_not_execute_path_godot(self):
        marker = self.root / "status-ran"
        stub = self.stub(
            "godot",
            ': > "$STUB_MARKER"\nprintf "4.8.stable.official.6b1d9928d\\n"\n',
        )
        env = {"PATH": str(self.bin_dir), "STUB_MARKER": str(marker)}
        control = subprocess.run(
            [stub],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=dict(self.env, **env),
            timeout=5,
        )
        self.assertEqual(control.returncode, 0, control.stderr)
        self.assertTrue(marker.exists(), "shell redirection control did not create marker")
        marker.unlink()
        proc = self.cli(["engine", "status"], env=env)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(Path(json.loads(proc.stdout)["path"]), stub)
        self.assertFalse(marker.exists())

    def test_runtime_probes_path_version_and_runs_compatible_editor(self):
        log = self.root / "args.log"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  printf "4.8.stable.official.6b1d9928d\\n"
  exit 0
fi
if [ -n "${SCLK_RESULT:-}" ]; then printf '{"ok":true}' > "$SCLK_RESULT"; fi
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "STUB_LOG": str(log),
            "SCLK_OFFLINE": "1",
        }
        proc = self.cli(self.project(), env=env)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIs(json.loads(proc.stdout)["ok"], True)
        lines = log.read_text(encoding="utf-8").splitlines()
        self.assertEqual(lines[0], "--version")
        self.assertEqual(len(lines), 2, lines)
        self.assertTrue(lines[1].startswith("--headless"), lines)
        self.assertFalse((self.root / "scenelark").exists())

    def test_runtime_rejects_incompatible_path_editor_then_offline_install_fails(self):
        log = self.root / "args.log"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  printf "4.7.stable.official.deadbeef\\n"
  exit 0
fi
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "STUB_LOG": str(log),
            "SCLK_OFFLINE": "1",
        }
        proc = self.cli(self.project(), env=env)
        self.assertNotEqual(proc.returncode, 0, proc.stdout)
        payload = json.loads(proc.stdout)
        self.assertIs(payload["ok"], False)
        self.assertIn("4.7", payload["error"])
        self.assertEqual(log.read_text(encoding="utf-8").splitlines(), ["--version"])
        self.assertFalse((self.root / "scenelark").exists())

    def test_explicit_godot_bin_is_not_probed_at_runtime(self):
        log = self.root / "args.log"
        stub = self.stub(
            "wrapper",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  printf "4.8.stable.official.6b1d9928d\\n"
  exit 0
fi
if [ -n "${SCLK_RESULT:-}" ]; then printf '{"ok":true}' > "$SCLK_RESULT"; fi
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "GODOT_BIN": str(stub),
            "STUB_LOG": str(log),
        }
        proc = self.cli(self.project(), env=env)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        lines = log.read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(lines), 1, lines)
        self.assertTrue(lines[0].startswith("--headless"), lines)

    def test_missing_explicit_godot_bin_does_not_fallback_or_install(self):
        log = self.root / "args.log"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then printf "4.8.stable.official.6b1d9928d\\n"; fi
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "GODOT_BIN": str(self.root / "missing"),
            "STUB_LOG": str(log),
            "SCLK_OFFLINE": "1",
        }
        proc = self.cli(self.project(), env=env)
        self.assertNotEqual(proc.returncode, 0, proc.stdout)
        self.assertIn("not found", json.loads(proc.stdout)["error"])
        self.assertFalse(log.exists())
        self.assertFalse((self.root / "scenelark").exists())

    def test_corrupt_cache_blocks_runtime_without_path_probe(self):
        bad = self.root / "scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64"
        bad.parent.mkdir(parents=True)
        bad.write_bytes(b"bad")
        bad.chmod(0o755)
        log = self.root / "args.log"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then printf "4.8.stable.official.6b1d9928d\\n"; fi
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "STUB_LOG": str(log),
            "SCLK_OFFLINE": "1",
        }
        proc = self.cli(self.project(), env=env)
        self.assertNotEqual(proc.returncode, 0, proc.stdout)
        self.assertIn("sha256 mismatch", json.loads(proc.stdout)["error"])
        self.assertFalse(log.exists())

    def test_doctor_missing_engine_reports_actionable_json_without_installing(self):
        data = self.doctor(False, env={"PATH": str(self.bin_dir)})
        engine = data["engine"]
        self.assertEqual(engine["source"], "missing")
        self.assertIs(engine["compatible"], False)
        self.assertEqual(engine["cache_status"], "missing")
        self.assertTrue(engine["cache_path"].endswith(
            "scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64"
        ))
        deps = data["dependencies"]
        self.assertIn("platform", deps)
        self.assertIn("curl", deps)
        if os.name == "posix" and os.uname().sysname == "Linux":
            for name in ("xvfb_run", "xvfb", "xauth", "unzip"):
                self.assertIn(name, deps)
        self.assertEqual(data["failures"][0]["stage"], "engine")
        self.assertTrue(data["next_steps"])
        self.assertIn("local Godot", data["next_steps"][0])
        self.assertTrue(any("network access" in step and "offline mode disabled" in step for step in data["next_steps"]))
        self.assertFalse((self.root / "scenelark").exists())

    def test_doctor_probes_explicit_godot_bin_version(self):
        log = self.root / "args.log"
        stub = self.stub(
            "explicit",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
printf "4.7.stable.official.deadbeef\\n"
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "GODOT_BIN": str(stub),
            "STUB_LOG": str(log),
        }
        data = self.doctor(False, env=env)
        engine = data["engine"]
        self.assertEqual(engine["source"], "godot_bin")
        self.assertEqual(Path(engine["path"]), stub)
        self.assertEqual(engine["version"], "4.7.stable.official.deadbeef")
        self.assertIs(engine["compatible"], False)
        self.assertIn("4.8", data["error"])
        self.assertNotIn("could not be verified", data["error"])
        self.assertEqual(data["failures"][0]["stage"], "engine")
        self.assertTrue(data["next_steps"])
        self.assertEqual(log.read_text(encoding="utf-8").splitlines(), ["--version"])

    def test_explicit_wrapper_probe_failure_is_unverified_but_runtime_trusts(self):
        log = self.root / "args.log"
        stub = self.stub(
            "unverified-wrapper",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  printf "not a version\\n"
  exit 1
fi
if [ -n "${SCLK_RESULT:-}" ]; then printf '{"ok":true}' > "$SCLK_RESULT"; fi
exit 0
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "GODOT_BIN": str(stub),
            "STUB_LOG": str(log),
        }
        data = self.doctor(False, env=env)
        engine = data["engine"]
        self.assertEqual(engine["source"], "godot_bin")
        self.assertIsNone(engine["version"])
        self.assertIsNone(engine["compatible"])
        self.assertIn("could not be verified", data["error"])
        self.assertIn("runs trust this explicit path", data["error"])
        self.assertTrue(any("wrapper supports --version" in step for step in data["next_steps"]))
        self.assertEqual(log.read_text(encoding="utf-8").splitlines(), ["--version"])
        log.unlink()
        proc = self.cli(self.project(), env=env)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIs(json.loads(proc.stdout)["ok"], True)
        lines = log.read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(lines), 1, lines)
        self.assertTrue(lines[0].startswith("--headless"), lines)

    def test_doctor_probes_explicit_godot_bin_compatible_version(self):
        log = self.root / "args.log"
        stub = self.stub(
            "explicit-ok",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  printf "4.8.stable.official.6b1d9928d\\n"
  exit 0
fi
exit 1
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "GODOT_BIN": str(stub),
            "STUB_LOG": str(log),
        }
        data = self.doctor(False, env=env)
        engine = data["engine"]
        self.assertEqual(engine["source"], "godot_bin")
        self.assertEqual(Path(engine["path"]), stub)
        self.assertEqual(engine["version"], "4.8.stable.official.6b1d9928d")
        self.assertIs(engine["compatible"], True)
        self.assertEqual(data["failures"][0]["stage"], "render")
        self.assertEqual(log.read_text(encoding="utf-8").splitlines()[0], "--version")

    def test_doctor_path_incompatible_version(self):
        log = self.root / "args.log"
        stub = self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
printf "4.7.stable.official.deadbeef\\n"
exit 0
''',
        )
        env = {"PATH": str(self.bin_dir), "STUB_LOG": str(log)}
        data = self.doctor(False, env=env)
        engine = data["engine"]
        self.assertEqual(engine["source"], "path")
        self.assertEqual(Path(engine["path"]), stub)
        self.assertEqual(engine["version"], "4.7.stable.official.deadbeef")
        self.assertIs(engine["compatible"], False)
        self.assertEqual(data["failures"][0]["stage"], "engine")
        self.assertEqual(log.read_text(encoding="utf-8").splitlines(), ["--version"])

    def test_probe_uses_stdout_only_for_version(self):
        stub = self.bin_dir / "godot"
        cases = [
            (
                "4.7.stable.official.deadbeef\n",
                "4.8.stable.official.6b1d9928d\n",
                "4.7.stable.official.deadbeef",
                False,
            ),
            (
                "4.8.stable.official.6b1d9928d\n",
                "4.7.stable.official.deadbeef\n",
                "4.8.stable.official.6b1d9928d",
                True,
            ),
        ]
        for stdout, stderr, version, compatible in cases:
            with self.subTest(version=version):
                stub.write_text(
                    f'''#!/bin/sh
if [ "$1" = "--version" ]; then
  printf '{stdout}'
  printf '{stderr}' >&2
  exit 0
fi
exit 1
''',
                    encoding="utf-8",
                )
                stub.chmod(0o755)
                data = self.doctor(False, env={"PATH": str(self.bin_dir)})
                self.assertEqual(data["engine"]["version"], version)
                self.assertIs(data["engine"]["compatible"], compatible)

    def test_probe_bounds_large_stdout_and_drains(self):
        chunk = "x" * 256
        self.stub(
            "godot",
            f'''if [ "$1" = "--version" ]; then
  printf "4.8.stable.official.6b1d9928d\\n"
  i=0
  while [ "$i" -lt 2000 ]; do
    printf '{chunk}'
    printf '{chunk}' >&2
    i=$((i + 1))
  done
  exit 0
fi
exit 1
''',
        )
        started = time.monotonic()
        data = self.doctor(False, env={"PATH": str(self.bin_dir)})
        elapsed = time.monotonic() - started
        self.assertLess(elapsed, 5)
        self.assertEqual(data["engine"]["version"], "4.8.stable.official.6b1d9928d")
        self.assertIs(data["engine"]["compatible"], True)
        self.assertEqual(data["failures"][0]["stage"], "render")

    def test_doctor_corrupt_cache_under_user_app_dir_stays_file_level(self):
        app = self.root / "Other.app"
        bad = app / "scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64"
        bad.parent.mkdir(parents=True)
        bad.write_bytes(b"bad")
        bad.chmod(0o755)
        env = {"PATH": str(self.bin_dir), "XDG_CACHE_HOME": str(app)}
        data = self.doctor(False, env=env)
        self.assertEqual(data["engine"]["source"], "managed")
        self.assertEqual(Path(data["engine"]["path"]), bad)
        self.assertTrue(any(f"at {bad}," in step for step in data["next_steps"]))

    def test_doctor_corrupt_cache_does_not_probe_path(self):
        bad = self.root / "scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64"
        bad.parent.mkdir(parents=True)
        bad.write_bytes(b"bad")
        bad.chmod(0o755)
        log = self.root / "args.log"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then printf "4.8.stable.official.6b1d9928d\\n"; fi
exit 0
''',
        )
        env = {"PATH": str(self.bin_dir), "STUB_LOG": str(log)}
        data = self.doctor(False, env=env)
        engine = data["engine"]
        self.assertEqual(engine["source"], "managed")
        self.assertEqual(engine["cache_status"], "corrupt")
        self.assertIn("sha256 mismatch", data["error"])
        self.assertFalse(log.exists())
        self.assertTrue(any("corrupt" in step for step in data["next_steps"]))

    def test_doctor_reports_render_failure_after_compatible_engine(self):
        log = self.root / "args.log"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  printf "4.8.stable.official.6b1d9928d\\n"
  exit 0
fi
exit 1
''',
        )
        env = {"PATH": str(self.bin_dir), "STUB_LOG": str(log)}
        data = self.doctor(False, env=env)
        self.assertEqual(data["engine"]["source"], "path")
        self.assertIs(data["engine"]["compatible"], True)
        self.assertIs(data["renderer"]["probe_ok"], False)
        self.assertTrue(data["renderer"]["probe_error"])
        self.assertTrue(any(item["stage"] == "render" for item in data["failures"]))
        self.assertTrue(data["next_steps"])

    def test_doctor_timeout_is_bounded(self):
        log = self.root / "args.log"
        pid_file = self.root / "probe.pid"
        self.stub(
            "godot",
            '''if [ -n "${STUB_LOG:-}" ]; then printf '%s\\n' "$*" >> "$STUB_LOG"; fi
if [ "$1" = "--version" ]; then
  echo $$ > "$STUB_PID_FILE"
  exec /bin/sleep 30
fi
exit 1
''',
        )
        env = {
            "PATH": str(self.bin_dir),
            "STUB_LOG": str(log),
            "STUB_PID_FILE": str(pid_file),
        }
        started = time.monotonic()
        data = self.doctor(False, env=env)
        elapsed = time.monotonic() - started
        self.assertLess(elapsed, 8)
        self.assertIn("timed out", data["error"])
        self.assertTrue(self.wait_file(pid_file, 1))
        pid = int(pid_file.read_text(encoding="utf-8").strip())
        self.assertTrue(self.wait_pid_dead(pid))

    @unittest.skipUnless(os.name == "posix", "POSIX signals only")
    def test_doctor_signal_is_not_swallowed_and_cleans_probe(self):
        pid_file = self.root / "probe.pid"
        self.stub(
            "godot",
            '''if [ "$1" = "--version" ]; then
  echo $$ > "$STUB_PID_FILE"
  exec /bin/sleep 30
fi
exit 1
''',
        )
        env = {"PATH": str(self.bin_dir), "STUB_PID_FILE": str(pid_file)}
        proc = self.popen(["doctor"], env=env)
        try:
            self.assertTrue(self.wait_file(pid_file), "probe did not start")
            pid = int(pid_file.read_text(encoding="utf-8").strip())
            proc.send_signal(signal.SIGTERM)
            stdout, stderr = proc.communicate(timeout=8)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
        self.assertEqual(proc.returncode, 143, f"stdout={stdout!r} stderr={stderr!r}")
        payload = json.loads(stdout)
        self.assertIs(payload["ok"], False)
        self.assertIn("interrupted by signal 15", payload["error"])
        self.assertTrue(self.wait_pid_dead(pid))


if __name__ == "__main__":
    unittest.main()
