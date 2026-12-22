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
        guide = subprocess.check_output([SCLK, "guide", "export"], text=True)
        preset = guide[guide.index("[preset.0]"):].split("\n\n", 1)[0]
        (self.game / "export_presets.cfg").write_text(preset + "\n")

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

    def isolated_template_env(self):
        home = self.root / "empty-home"
        data = self.root / "empty-data"
        bin_dir = self.root / "empty-bin"
        for path in (home, data, bin_dir):
            path.mkdir()
        return dict(
            os.environ,
            HOME=str(home),
            XDG_DATA_HOME=str(data),
            XDG_CACHE_HOME=str(self.game / ".cache"),
            PATH=str(bin_dir),
        )

    def source_snapshot(self):
        return {
            str(path.relative_to(self.game)): (
                path.is_dir(),
                None if path.is_dir() else path.read_bytes(),
            )
            for path in sorted(self.game.rglob("*"))
        }

    def test_export_missing_preset_does_not_fetch_template(self):
        self.cli("init", self.game)
        (self.game / "export_presets.cfg").write_text(check_export.LINUX_PRESET)
        before = self.source_snapshot()
        output = self.root / "missing-preset-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Missing",
            "--output",
            output,
            ok=False,
            env=self.isolated_template_env(),
        )
        self.assertIn("preset", data["error"])
        self.assertFalse(output.exists())
        self.assertFalse((self.game / ".cache").exists())
        self.assertEqual(self.source_snapshot(), before)

    def test_export_rejects_empty_template_cache_inside_project(self):
        self.cli("init", self.game)
        (self.game / "export_presets.cfg").write_text(check_export.LINUX_PRESET)
        before = self.source_snapshot()
        output = self.root / "inside-cache-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Linux",
            "--output",
            output,
            ok=False,
            env=self.isolated_template_env(),
        )
        error = data["error"].lower()
        self.assertTrue(
            any(word in error for word in ("template", "cache", "project")), data["error"]
        )
        self.assertFalse(output.exists())
        self.assertFalse((self.game / ".cache").exists())
        self.assertEqual(self.source_snapshot(), before)

    def test_export_rejects_non_linux_or_non_x86_64_preset_before_template(self):
        self.cli("init", self.game)
        env = self.isolated_template_env()
        cases = [
            (
                "Windows",
                check_export.LINUX_PRESET.replace('name="Linux"', 'name="Windows"').replace(
                    'platform="Linux"', 'platform="Windows Desktop"'
                ),
                "Linux preset",
            ),
            (
                "LinuxArm",
                check_export.LINUX_PRESET.replace('name="Linux"', 'name="LinuxArm"').replace(
                    'binary_format/architecture="x86_64"',
                    'binary_format/architecture="arm64"',
                ),
                "x86_64",
            ),
        ]
        for preset, contents, expected in cases:
            with self.subTest(preset=preset):
                (self.game / "export_presets.cfg").write_text(contents)
                before = self.source_snapshot()
                output = self.root / f"{preset}-output"
                data = self.cli(
                    "export",
                    self.game,
                    "--preset",
                    preset,
                    "--output",
                    output,
                    ok=False,
                    env=env,
                )
                self.assertIn(expected, data["error"])
                self.assertFalse(output.exists())
                self.assertFalse((self.game / ".cache").exists())
                self.assertEqual(self.source_snapshot(), before)

    def test_export_offline_uses_valid_custom_linux_template(self):
        data_home = os.environ.get("XDG_DATA_HOME")
        if data_home and Path(data_home).is_absolute():
            share = Path(data_home)
        else:
            share = Path.home() / ".local/share"
        template = share / "godot/export_templates/4.8.stable/linux_release.x86_64"
        self.assertTrue(template.is_file(), template)
        self.cli("init", self.game)
        (self.game / "main.gd").write_text("extends Node\n", encoding="utf-8")
        preset = check_export.LINUX_PRESET.replace(
            'custom_template/release=""', f'custom_template/release="{template}"'
        )
        (self.game / "export_presets.cfg").write_text(preset)
        home = self.root / "custom-home"
        data_dir = self.root / "custom-data"
        cache = self.root / "custom-cache"
        for path in (home, data_dir, cache):
            path.mkdir()
        env = dict(
            os.environ,
            HOME=str(home),
            XDG_DATA_HOME=str(data_dir),
            XDG_CACHE_HOME=str(cache),
        )
        output = self.root / "custom-template-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Linux",
            "--output",
            output,
            "--offline",
            env=env,
        )
        self.assertTrue(Path(data["executable"]).is_file())
        self.assertTrue(Path(data["pck"]).is_file())
        self.assertEqual(list(cache.iterdir()), [])

    def test_export_real_preset_name_with_semicolon_and_comments(self):
        self.cli("init", self.game)
        (self.game / "main.gd").write_text("extends Node\n", encoding="utf-8")
        preset = "; generated preset\n" + check_export.LINUX_PRESET.replace(
            'name="Linux"', 'name="Linux; Desktop" ; release preset'
        ).replace(
            'platform="Linux"', 'platform="Linux" ; native'
        ).replace(
            'binary_format/architecture="x86_64"',
            'binary_format/architecture="x86_64" ; native',
        )
        (self.game / "export_presets.cfg").write_text(preset)
        output = self.root / "semicolon-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Linux; Desktop",
            "--output",
            output,
            "--offline",
        )
        self.assertTrue(Path(data["executable"]).is_file())
        self.assertTrue(Path(data["pck"]).is_file())

    def test_export_relative_custom_template_does_not_use_cli_cwd(self):
        self.cli("init", self.game)
        (self.game / "main.gd").write_text("extends Node\n", encoding="utf-8")
        (self.root / "cwd-template").write_bytes(b"not in project")
        preset = check_export.LINUX_PRESET.replace(
            'custom_template/release=""', 'custom_template/release="cwd-template"'
        )
        (self.game / "export_presets.cfg").write_text(preset)
        before = self.source_snapshot()
        output = self.root / "cwd-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Linux",
            "--output",
            output,
            "--offline",
            ok=False,
            env=self.isolated_template_env(),
        )
        self.assertIn("custom export template not found", data["error"])
        self.assertFalse(output.exists())
        self.assertFalse((self.game / ".cache").exists())
        self.assertEqual(self.source_snapshot(), before)

    def test_export_rejects_project_link_before_reading_presets(self):
        self.cli("init", self.game)
        external = self.root / "external-presets.cfg"
        external.write_text(check_export.LINUX_PRESET)
        (self.game / "export_presets.cfg").symlink_to(external)
        output = self.root / "link-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Linux",
            "--output",
            output,
            ok=False,
            env=self.isolated_template_env(),
        )
        self.assertIn("link", data["error"].lower())
        self.assertFalse(output.exists())
        self.assertFalse((self.game / ".cache").exists())

    def test_export_rejects_template_paths_outside_copy(self):
        self.cli("init", self.game)
        (self.game / "main.gd").write_text("extends Node\n", encoding="utf-8")
        tmpdir = self.root / "tmp"
        tmpdir.mkdir()
        outside = tmpdir / "outside"
        outside.write_bytes(b"outside template")
        env = dict(
            os.environ,
            TMPDIR=str(tmpdir),
            GODOT_BIN=check_export.find_godot(),
        )
        cases = [
            ("relative", "../../outside"),
            ("res-relative", "res://../../outside"),
            ("res-absolute", f"res://{outside}"),
        ]
        for label, value in cases:
            with self.subTest(label=label):
                preset = check_export.LINUX_PRESET.replace(
                    'custom_template/release=""', f'custom_template/release="{value}"'
                )
                (self.game / "export_presets.cfg").write_text(preset)
                before = self.source_snapshot()
                output = self.root / f"escape-{label}"
                data = self.cli(
                    "export",
                    self.game,
                    "--preset",
                    "Linux",
                    "--output",
                    output,
                    "--offline",
                    ok=False,
                    env=env,
                )
                self.assertIn("inside the project", data["error"])
                self.assertFalse(output.exists())
                self.assertEqual(self.source_snapshot(), before)

    def test_export_invalid_godot_bin_does_not_fetch_template(self):
        self.cli("init", self.game)
        (self.game / "main.gd").write_text("extends Node\n", encoding="utf-8")
        (self.game / "export_presets.cfg").write_text(check_export.LINUX_PRESET)
        before = self.source_snapshot()
        home = self.root / "no-home"
        data_dir = self.root / "no-data"
        cache = self.root / "no-cache"
        bin_dir = self.root / "curl-bin"
        for path in (home, data_dir, cache, bin_dir):
            path.mkdir()
        marker = self.root / "curl-called"
        curl = bin_dir / "curl"
        curl.write_text(f"#!/bin/sh\necho called > '{marker}'\nexit 42\n", encoding="utf-8")
        curl.chmod(0o755)
        env = dict(
            os.environ,
            HOME=str(home),
            XDG_DATA_HOME=str(data_dir),
            XDG_CACHE_HOME=str(cache),
            PATH=str(bin_dir),
            GODOT_BIN=str(self.root / "missing-godot"),
        )
        output = self.root / "invalid-engine-output"
        data = self.cli(
            "export",
            self.game,
            "--preset",
            "Linux",
            "--output",
            output,
            ok=False,
            env=env,
        )
        self.assertIn("Godot", data["error"])
        self.assertFalse(marker.exists(), "export requested a template despite invalid GODOT_BIN")
        self.assertFalse(output.exists())
        self.assertEqual(self.source_snapshot(), before)
