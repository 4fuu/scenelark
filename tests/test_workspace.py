import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import check_export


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

    def test_linux_cli_export(self):
        self.game.mkdir()
        self.cli("run", self.game, ROOT / "examples/create.gd")
        (self.game / "other.gd").write_text("extends Node\n")
        (self.game / "export_presets.cfg").write_text(check_export.LINUX_PRESET)

        def source():
            return {p.name: p.read_bytes() for p in self.game.iterdir()}

        before = source()
        output = self.root / "release %20 build"
        env = dict(os.environ, XDG_CONFIG_HOME=str(self.game / ".config"), XDG_CACHE_HOME=str(self.game / ".cache"))
        self.cli("export", self.game, "--preset", "Missing", "--output", output, ok=False, env=env)
        self.assertFalse(output.exists())
        self.assertEqual(source(), before)
        data = self.cli("export", self.game, "--preset", "Linux", "--output", output, env=env)
        self.assertEqual(source(), before)
        exe, pck = Path(data["executable"]), Path(data["pck"])
        self.assertEqual((exe.parent, pck.parent), (output, output))
        check_export.check_isolated_startup(exe, pck, self.root, "cli")
        probe = self.root / "probe.gd"
        probe.write_text(check_export.PCK_PROBE)
        # Godot decodes %20 in command-line paths, so inspect the isolated copy.
        isolated = self.root / "cli-isolated" / pck.name
        raw, logical = check_export.inspect_pck(
            check_export.find_godot(), isolated, probe, self.root, "cli"
        )
        self.assertEqual(check_export.audit_pck(raw, logical, {"player.gd", "other.gd"}), [])
