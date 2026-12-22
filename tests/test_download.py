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


class DownloadInterruptTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.bin_dir = self.root / "bin"
        self.bin_dir.mkdir()
        self.cache = self.root / "cache"
        self.cache.mkdir()
        self.tmp = self.root / "tmp"
        self.tmp.mkdir()
        self.project = self.root / "project"
        self.project.mkdir()
        (self.project / "project.godot").write_text(
            "config_version=5\n\n[application]\nconfig/name=\"Interrupt\"\n",
            encoding="utf-8",
        )
        self.env = dict(
            os.environ,
            PATH=str(self.bin_dir),
            XDG_CACHE_HOME=str(self.cache),
            TMPDIR=str(self.tmp),
        )
        self.env.pop("GODOT_BIN", None)
        self.env.pop("SCLK_OFFLINE", None)
        curl = self.bin_dir / "curl"
        curl.write_text(
            """#!/bin/sh
test "$1" = -q || exit 1
while [ "$1" != "-o" ]; do shift; done
dest=$2
echo $$ > "$SLOW_PID"
: > "$SLOW_STARTED"
/bin/sleep 1
printf late > "$dest"
: > "$SLOW_LATE"
""",
            encoding="utf-8",
        )
        curl.chmod(0o755)

    def wait_file(self, path, timeout=5):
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

    def test_auto_eval_interrupt_stops_download_without_late_write(self):
        for signum, expected in ((signal.SIGTERM, 143), (signal.SIGINT, 130)):
            with self.subTest(signal=signum):
                started = self.root / f"started-{signum}"
                late = self.root / f"late-{signum}"
                pid_file = self.root / f"pid-{signum}"
                env = dict(
                    self.env,
                    SLOW_STARTED=str(started),
                    SLOW_LATE=str(late),
                    SLOW_PID=str(pid_file),
                )
                proc = subprocess.Popen(
                    [SCLK, "eval", str(self.project), "return 1"],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    encoding="utf-8",
                    env=env,
                )
                self.addCleanup(lambda p=proc: self.stop_process(p))
                self.assertTrue(self.wait_file(started), "fake curl did not start")
                curl_pid = int(pid_file.read_text(encoding="utf-8").strip())
                proc.send_signal(signum)
                stdout, stderr = proc.communicate(timeout=5)
                self.assertEqual(
                    proc.returncode,
                    expected,
                    f"stdout={stdout!r} stderr={stderr!r}",
                )
                lines = stdout.splitlines()
                self.assertEqual(len(lines), 1, repr(stdout))
                payload = json.loads(lines[0])
                self.assertIs(payload.get("ok"), False)
                self.assertEqual(payload.get("error"), f"interrupted by signal {signum}")
                self.assertTrue(
                    self.wait_pid_dead(curl_pid),
                    f"fake curl {curl_pid} survived the interrupt",
                )
                time.sleep(1.1)
                self.assertFalse(late.exists(), "fake curl wrote late after interrupt")
                version_dir = self.cache / "scenelark" / "4.8-stable"
                self.assertFalse(
                    (version_dir / "Godot_v4.8-stable_linux.x86_64").exists(),
                    "interrupted install published a binary",
                )
                if version_dir.exists():
                    self.assertEqual(
                        [path.name for path in version_dir.glob(".scenelark-*")],
                        [],
                        "interrupted install left staging behind",
                    )
                self.assertEqual(
                    list(self.tmp.iterdir()),
                    [],
                    "interrupted eval left scratch files behind",
                )
                for path in (started, late, pid_file):
                    if path.exists():
                        path.unlink()

    def stop_process(self, proc):
        if proc.poll() is None:
            proc.kill()
            proc.wait()


if __name__ == "__main__":
    unittest.main()
