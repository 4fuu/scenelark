import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCLK = Path(os.environ.get("SCLK_BIN", ROOT / "target/debug/sclk"))


class WorkspaceTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.game = self.root / "my game"

    def cli(self, *args, ok=True, env=None):
        result = subprocess.run(
            [SCLK, *args], cwd=self.root, text=True, capture_output=True, timeout=150, env=env
        )
        self.assertEqual(result.returncode == 0, ok, result.stderr + result.stdout)
        data = json.loads(result.stdout)
        self.assertIs(data["ok"], ok)
        return data

    def test_new_project_and_non_destructive_restore(self):
        self.cli("init", self.game)
        self.assertEqual(list(self.game.iterdir()), [self.game / "project.godot"])
        self.cli("init", self.game, ok=False)
        for name in (".git", ".godot", "scenes"):
            (self.game / name).mkdir()
        asset = self.game / "scenes" / "x.gd.uid"
        asset.write_bytes(b"original")
        (self.game / ".hidden").write_bytes(b"untracked")
        snapshot = self.root / "backup"
        self.cli("snapshot", self.game, snapshot)
        asset.write_bytes(b"edited")
        self.cli("restore", snapshot, self.game, ok=False)
        self.assertEqual(asset.read_bytes(), b"edited")
        restored = self.root / "restored"
        self.cli("restore", snapshot, restored)
        self.assertEqual((restored / "scenes/x.gd.uid").read_bytes(), b"original")
        self.assertEqual((restored / ".hidden").read_bytes(), b"untracked")
        self.assertFalse((restored / ".git").exists())
        self.assertFalse((restored / ".godot").exists())

    def test_unsafe_copy_leaves_no_output(self):
        self.cli("init", self.game)
        self.cli("snapshot", self.game, self.game / "copy", ok=False)
        link = self.game / "external.gd"
        link.symlink_to(ROOT / "examples/create.gd")
        self.cli("snapshot", self.game, "copy", ok=False)
        link.unlink()
        os.mkfifo(link)
        self.cli("snapshot", self.game, "copy", ok=False)
        self.assertEqual(list(self.root.iterdir()), [self.game])
        self.assertFalse((self.game / "copy").exists())

    def test_template_install_offline_and_conflicts(self):
        data = self.root / "user data"
        env = dict(os.environ, XDG_DATA_HOME=str(data), PATH="")
        for flags in ([], ["--all"]):
            result = self.cli("engine", "install-templates", *flags, "--offline", ok=False, env=env)
            self.assertIn("offline", result["error"])
            self.assertFalse(data.exists())
        templates = data / "godot/export_templates/4.8.stable"
        templates.mkdir(parents=True)
        web = templates / "web_nothreads_release.zip"
        web.write_bytes(b"custom")
        for flags in ([], ["--all"]):
            result = self.cli("engine", "install-templates", *flags, ok=False, env=env)
            self.assertIn("refusing to replace", result["error"])
            self.assertEqual(web.read_bytes(), b"custom")

    def test_bad_template_download_never_publishes(self):
        data = self.root / "data"
        env = dict(os.environ, XDG_DATA_HOME=str(data), PATH=str(self.root), SCLK_OFFLINE="0")
        curl = self.root / "curl"
        curl.write_text('#!/bin/sh\nwhile [ "$1" != -o ]; do shift; done\necho bad > "$2"\n')
        curl.chmod(0o755)
        for flags in ([], ["--all"]):
            result = self.cli("engine", "install-templates", *flags, ok=False, env=env)
            self.assertIn("sha256", result["error"].lower())
            self.assertEqual(list((data / "godot/export_templates/4.8.stable").iterdir()), [])
