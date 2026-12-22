#!/usr/bin/env python3
"""Isolation regressions using temporary stand-in engines (no real Godot)."""

import json
import os
import shlex
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCLK = Path(os.environ.get("SCLK_BIN") or REPO_ROOT / "target" / "debug" / "sclk")


def wait_for(path, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if Path(path).exists():
            return True
        time.sleep(0.02)
    return Path(path).exists()


class IsolationRegressionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not (SCLK.is_file() and os.access(SCLK, os.X_OK)):
            raise AssertionError(f"{SCLK} must exist and be executable")

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-isolation-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "project"
        self.project.mkdir()
        self.entry = self.write_entry("entry.gd")
        self.result_tmp = self.tmp / "cli-tmp"
        self.result_tmp.mkdir()

    def tearDown(self):
        self._tmp.cleanup()

    def write_entry(self, name, directory=None):
        path = (directory or self.tmp) / name
        path.write_text("extends SceneTree\n", encoding="utf-8")
        return path

    def write_standin(self, name, body):
        path = self.tmp / name
        path.write_text("#!/bin/sh\nset -e\n" + body, encoding="utf-8")
        path.chmod(0o755)
        return path

    def cli_env(self, extra=None):
        env = os.environ.copy()
        env["TMPDIR"] = str(self.result_tmp)
        if extra:
            env.update(extra)
        return env

    def run_sclk(self, project, godot, entry=None, extra_env=None, timeout=15):
        env = self.cli_env({"GODOT_BIN": str(godot)})
        if extra_env:
            env.update(extra_env)
        return subprocess.run(
            [str(SCLK), "run", str(project), str(entry or self.entry)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=env,
            cwd=REPO_ROOT,
            timeout=timeout,
        )

    def popen_sclk(self, project, godot, entry=None, extra_env=None):
        env = self.cli_env({"GODOT_BIN": str(godot)})
        if extra_env:
            env.update(extra_env)
        return subprocess.Popen(
            [str(SCLK), "run", str(project), str(entry or self.entry)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            env=env,
            cwd=REPO_ROOT,
        )

    def stop_process(self, proc):
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        for stream in (proc.stdout, proc.stderr):
            if stream is not None and not stream.closed:
                stream.close()

    def assert_ok(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)
        return payload

    def assert_failure(self, proc):
        self.assertNotEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), False)
        self.assertIsInstance(payload.get("error"), str)
        self.assertTrue(payload["error"].strip())
        return payload

    def test_blocked_stderr_does_not_delay_group_timeout(self):
        engine = self.write_standin("flood", """
( sleep 0.65; touch ../late ) &
touch ../started
head -c 1048576 /dev/zero >&2
sleep 2
""")
        proc = subprocess.Popen(
            [SCLK, "run", self.project, self.entry, "--timeout", "0.2"],
            env=self.cli_env({"GODOT_BIN": str(engine)}),
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        self.addCleanup(self.stop_process, proc)
        self.assertTrue(wait_for(self.tmp / "started", 3))
        time.sleep(1)
        self.assertFalse((self.tmp / "late").exists())
        stdout, _ = proc.communicate(timeout=3)
        self.assertNotEqual(proc.returncode, 0)
        self.assertIn("timed out", json.loads(stdout)["error"])

    def test_signal_or_incomplete_drain_overrides_success(self):
        engine = self.write_standin("drain", r'''
printf '{"ok":true}' > "$SCLK_RESULT"
head -c 262144 /dev/zero >&2
touch ../ready
''')
        ready = self.tmp / "ready"
        for signum, code in ((signal.SIGTERM, 143), (None, 1)):
            with self.subTest(signum=signum):
                proc = self.popen_sclk(self.project, engine)
                try:
                    self.assertTrue(wait_for(ready, 3))
                    ready.unlink()
                    time.sleep(0.05)
                    if signum:
                        proc.send_signal(signum)
                    self.assertEqual(proc.wait(timeout=3), code)
                    stdout, _ = proc.communicate()
                    error = json.loads(stdout)["error"]
                    self.assertIn("interrupted" if signum else "draining", error)
                finally:
                    self.stop_process(proc)

    def test_error_after_progress_return_is_not_success(self):
        engine = self.write_standin("progress", r'''
printf 'progress\rERROR: probe\n   at: push_error (probe:1)\n' >&2
printf '{"ok":true}' > "$SCLK_RESULT"
''')
        self.assert_failure(self.run_sclk(self.project, engine))

    def test_alias_to_multiline_entry_is_rejected_before_launch(self):
        engine = self.write_standin("marker", "touch ../launched")
        alias = self.tmp / "alias.gd"
        alias.symlink_to(self.write_entry("run\ntime.gd"))
        self.assert_failure(self.run_sclk(self.project, engine, alias))
        self.assertFalse((self.tmp / "launched").exists())

    def test_normal_exit_stops_descendant_before_late_write(self):
        started = self.tmp / "descendant-started"
        late = self.project / "late.txt"
        standin = self.write_standin(
            "godot-late",
            f"""
(
    : > {shlex.quote(str(started))}
    sleep 0.6
    : > {shlex.quote(str(late))}
) </dev/null >/dev/null 2>&1 &
i=0
while [ ! -e {shlex.quote(str(started))} ] && [ "$i" -lt 100 ]; do
    sleep 0.05
    i=$((i + 1))
done
printf '%s' '{{"ok":true}}' > "$SCLK_RESULT"
exit 0
""",
        )
        proc = self.run_sclk(self.project, standin)
        self.assert_ok(proc)
        self.assertTrue(started.exists(), "stand-in descendant did not start")
        time.sleep(0.9)
        self.assertFalse(late.exists(), "descendant survived normal exit and wrote late")
        self.assertEqual(list(self.project.iterdir()), [])

    def test_project_alias_is_mutually_exclusive(self):
        alias = self.tmp / "alias"
        alias.symlink_to(self.project, target_is_directory=True)
        ready = self.tmp / "holder-ready"
        finish = self.tmp / "holder-finish"
        log = self.tmp / "engine-log"
        holder_standin = self.write_standin(
            "godot-holder",
            f"""
printf '%s\\n' "$$" >> {shlex.quote(str(log))}
: > {shlex.quote(str(ready))}
i=0
while [ ! -e {shlex.quote(str(finish))} ] && [ "$i" -lt 300 ]; do
    sleep 0.05
    i=$((i + 1))
done
printf '%s' '{{"ok":true,"holder":true}}' > "$SCLK_RESULT"
exit 0
""",
        )
        fast_standin = self.write_standin(
            "godot-fast",
            f"""
printf '%s\\n' "$$" >> {shlex.quote(str(log))}
printf '%s' '{{"ok":true,"competitor":true}}' > "$SCLK_RESULT"
exit 0
""",
        )
        second_tmp = self.tmp / "cli-tmp-2"
        second_tmp.mkdir()
        holder = self.popen_sclk(self.project, holder_standin)
        try:
            self.assertTrue(wait_for(ready, 5), "holder did not start the engine")
            competitor = self.run_sclk(
                alias,
                fast_standin,
                extra_env={"TMPDIR": str(second_tmp)},
                timeout=5,
            )
            self.assert_failure(competitor)
            lines = log.read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(lines), 1, "competing command launched the engine")
            finish.write_text("done", encoding="utf-8")
            stdout, stderr = holder.communicate(timeout=10)
        finally:
            self.stop_process(holder)
        self.assertEqual(holder.returncode, 0, f"stdout={stdout!r} stderr={stderr!r}")
        payload = json.loads(stdout)
        self.assertIs(payload.get("ok"), True)
        self.assertIs(payload.get("holder"), True)
        self.assertEqual(list(self.project.iterdir()), [])

    def test_unrelated_projects_run_concurrently(self):
        project_a = self.tmp / "project-a"
        project_b = self.tmp / "project-b"
        project_a.mkdir()
        project_b.mkdir()
        entry_a = self.write_entry("entry-a.gd")
        entry_b = self.write_entry("entry-b.gd")
        ready_a = self.tmp / "ready-a"
        ready_b = self.tmp / "ready-b"

        def standin(name, own, peer):
            return self.write_standin(
                name,
                f"""
: > {shlex.quote(str(own))}
i=0
while [ ! -e {shlex.quote(str(peer))} ] && [ "$i" -lt 100 ]; do
    sleep 0.05
    i=$((i + 1))
done
[ -e {shlex.quote(str(peer))} ] || exit 9
printf '%s' '{{"ok":true}}' > "$SCLK_RESULT"
exit 0
""",
            )

        standin_a = standin("godot-a", ready_a, ready_b)
        standin_b = standin("godot-b", ready_b, ready_a)
        tmp_a = self.tmp / "cli-tmp-a"
        tmp_b = self.tmp / "cli-tmp-b"
        tmp_a.mkdir()
        tmp_b.mkdir()
        proc_a = self.popen_sclk(
            project_a, standin_a, entry_a, extra_env={"TMPDIR": str(tmp_a)}
        )
        proc_b = self.popen_sclk(
            project_b, standin_b, entry_b, extra_env={"TMPDIR": str(tmp_b)}
        )
        try:
            out_a, err_a = proc_a.communicate(timeout=10)
            out_b, err_b = proc_b.communicate(timeout=10)
        finally:
            self.stop_process(proc_a)
            self.stop_process(proc_b)
        self.assertEqual(proc_a.returncode, 0, f"stdout={out_a!r} stderr={err_a!r}")
        self.assertEqual(proc_b.returncode, 0, f"stdout={out_b!r} stderr={err_b!r}")
        self.assertIs(json.loads(out_a).get("ok"), True)
        self.assertIs(json.loads(out_b).get("ok"), True)

    def test_interrupt_releases_project_lock(self):
        for signum, expected_returncode in ((signal.SIGINT, 130), (signal.SIGTERM, 143)):
            with self.subTest(signal=signum):
                ready = self.tmp / f"interrupt-ready-{signum}"
                log = self.tmp / f"interrupt-log-{signum}"
                holder_standin = self.write_standin(
                    f"godot-holder-{signum}",
                    f"""
printf '%s\\n' "$$" >> {shlex.quote(str(log))}
: > {shlex.quote(str(ready))}
sleep 10
printf '%s' '{{"ok":true}}' > "$SCLK_RESULT"
exit 0
""",
                )
                fast_standin = self.write_standin(
                    f"godot-fast-{signum}",
                    f"""
printf '%s\\n' "$$" >> {shlex.quote(str(log))}
printf '%s' '{{"ok":true,"after":true}}' > "$SCLK_RESULT"
exit 0
""",
                )
                holder = self.popen_sclk(self.project, holder_standin)
                try:
                    self.assertTrue(wait_for(ready, 5), "holder did not start the engine")
                    competitor = self.run_sclk(self.project, fast_standin, timeout=5)
                    self.assert_failure(competitor)
                    self.assertEqual(len(log.read_text(encoding="utf-8").splitlines()), 1)
                    holder.send_signal(signum)
                    stdout, stderr = holder.communicate(timeout=10)
                finally:
                    self.stop_process(holder)
                self.assertEqual(
                    holder.returncode,
                    expected_returncode,
                    f"stdout={stdout!r} stderr={stderr!r}",
                )
                payload = json.loads(stdout)
                self.assertIs(payload.get("ok"), False)
                self.assertIn("interrupted", payload["error"])
                retry = self.run_sclk(self.project, fast_standin, timeout=10)
                self.assertIs(self.assert_ok(retry).get("after"), True)
                self.assertEqual(list(self.project.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
