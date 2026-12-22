import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCLK = Path(os.environ.get("SCLK_BIN") or ROOT / "target/debug/sclk")


class EngineTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.env = dict(os.environ, PATH=str(self.root), XDG_CACHE_HOME=str(self.root))
        self.env.pop("GODOT_BIN", None)

    def engine(self, command, ok):
        proc = subprocess.run([SCLK, "engine", command], capture_output=True, env=self.env)
        self.assertEqual(proc.returncode == 0, ok, proc.stderr)
        data = json.loads(proc.stdout)
        self.assertIs(data["ok"], ok)
        return data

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
