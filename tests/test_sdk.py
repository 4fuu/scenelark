#!/usr/bin/env python3
"""External SDK tests against the Rust runner and real Godot 4.8."""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
CREATE = ROOT / "examples" / "create.gd"
EDIT = ROOT / "examples" / "edit.gd"
SDK_SOURCE = ROOT / "sdk" / "scenelark.gd"

SECOND_GODOT = """config_version=5
[application]
config/name="SDK Arena"
run/main_scene="res://main.tscn"
config/features=PackedStringArray("4.8", "GL Compatibility")
[display]
window/size/viewport_width=320
window/size/viewport_height=180
[physics]
common/physics_ticks_per_second=60
"""

SECOND_RUNNER = """extends Node2D
const STEP_PIXELS := 3.0
const BODY_COLOR := Color("#33cc66")
func _physics_process(_delta: float) -> void:
\tposition.x += Input.get_axis("ui_left", "ui_right") * STEP_PIXELS
func _draw() -> void:
\tdraw_rect(Rect2(-8, -8, 16, 16), BODY_COLOR)
"""

SECOND_SCENE = """[gd_scene format=3]
[ext_resource type="Script" path="res://runner.gd" id="1_runner"]
[node name="Arena" type="Node2D"]
[node name="Runner" type="Node2D" parent="."]
position = Vector2(40, 90)
script = ExtResource("1_runner")
"""

NESTED_PLAYER = """[gd_scene format=3]
[ext_resource type="Script" path="res://player.gd" id="1_script"]
[node name="Player" type="Node2D"]
script = ExtResource("1_script")
[node name="Hat" type="Node2D" parent="."]
position = Vector2(0, -10)
"""

NESTED_PLAYER_SCRIPT = """extends Node2D
func probe() -> String:
\treturn "script-ok"
"""

NESTED_MAIN = """[gd_scene format=3]
[ext_resource type="PackedScene" path="res://player.tscn" id="1_player"]
[node name="Main" type="Node2D"]
[node name="Player" parent="." instance=ExtResource("1_player")]
position = Vector2(100, 180)
"""

SDK_SCRIPT = """extends SceneTree

class Counter:
\textends Node
\tvar ticks := 0
\tfunc _physics_process(_delta: float) -> void:
\t\tticks += 1

func _initialize() -> void:
\tvar sdk = load(OS.get_environment("SCLK_SDK"))
\tvar args := OS.get_cmdline_user_args()
\tmatch args[0]:
\t\t"inspect": _inspect(sdk, args)
\t\t"edit_second": _edit_second(sdk)
\t\t"steps": await _steps(sdk)
\t\t"playtest": await _playtest(sdk, args)
\t\t"save_targets": _save_targets(sdk, args)
\t\t"reload_nested": _reload_nested(sdk)
\t\t_: sdk.succeed(self, {"value": 1})

func _children(node: Node) -> Array:
\tvar rows := []
\tfor child in node.get_children():
\t\trows.append([String(child.name), String(child.owner.name) if child.owner != null else ""])
\treturn rows

func _inspect(sdk, args: PackedStringArray) -> void:
\tvar scene: Node = sdk.load_scene(args[1]).instantiate()
\tvar node: Node = sdk.find_node(scene, args[2])
\tif node == null:
\t\tscene.free()
\t\tsdk.fail(self, "missing node " + args[2])
\t\treturn
\tvar node2d := node as Node2D
\tvar script := node.get_script() as Script
\tvar sdk_path := OS.get_environment("SCLK_SDK")
\tvar info := {
\t\t"root": String(scene.name), "position": [node2d.position.x, node2d.position.y],
\t\t"script": script.resource_path if script != null else "",
\t\t"scene_file_path": node.scene_file_path, "children": _children(node),
\t\t"root_children": _children(scene), "sdk_path": sdk_path,
\t\t"sdk_present": FileAccess.file_exists(sdk_path),
\t}
\tscene.free()
\tsdk.succeed(self, info)

func _edit_second(sdk) -> void:
\tvar scene: Node = sdk.load_scene("res://main.tscn").instantiate(PackedScene.GEN_EDIT_STATE_MAIN)
\tvar runner: Node2D = sdk.find_node(scene, "Runner") as Node2D
\trunner.position.x = 77.0
\tvar marker := Node2D.new()
\tmarker.name = "Marker"
\tscene.add_child(marker)
\tmarker.owner = scene
\tvar temp := Node2D.new()
\ttemp.name = "Temp"
\tscene.add_child(temp)
\tvar err: int = sdk.save_scene(scene, "res://main.tscn")
\tscene.free()
\tif err != OK:
\t\tsdk.fail(self, "cannot save res://main.tscn: %s" % error_string(err))
\t\treturn
\tsdk.succeed(self)

func _steps(sdk) -> void:
\tvar counter := Counter.new()
\troot.add_child(counter)
\tawait process_frame
\tvar ticks := {}
\tfor entry in ["idle", "physics"]:
\t\tfor n in [0, 1, 30]:
\t\t\tif entry == "idle":
\t\t\t\tawait process_frame
\t\t\telse:
\t\t\t\tawait physics_frame
\t\t\tcounter.ticks = 0
\t\t\tawait sdk.wait_physics_steps(self, n)
\t\t\tticks["%s_%d" % [entry, n]] = counter.ticks
\tsdk.succeed(self, {"ticks": ticks})

func _save_targets(sdk, args: PackedStringArray) -> void:
\tvar saves := {}
\tfor index in range(1, args.size()):
\t\tvar root := Node2D.new()
\t\troot.name = "Probe"
\t\tsaves[args[index]] = sdk.save_scene(root, args[index])
\t\troot.free()
\tsdk.succeed(self, {"saves": saves})

func _reload_nested(sdk) -> void:
\tvar first: PackedScene = sdk.load_scene("res://main.tscn")
\tvar child: PackedScene = sdk.load_scene("res://player.tscn")
\tvar child_scene: Node = child.instantiate(PackedScene.GEN_EDIT_STATE_MAIN)
\tvar hat: Node2D = sdk.find_node(child_scene, "Hat") as Node2D
\that.position.x = 95.0
\tvar save_error: int = sdk.save_scene(child_scene, "res://player.tscn")
\tchild_scene.free()
\tif save_error != OK:
\t\tsdk.fail(self, "cannot save res://player.tscn: %s" % error_string(save_error))
\t\treturn
\tvar latest: PackedScene = sdk.load_scene("res://main.tscn")
\tvar scene: Node = latest.instantiate()
\tvar player: Node2D = sdk.find_node(scene, "Player") as Node2D
\tvar latest_hat: Node2D = sdk.find_node(scene, "Player/Hat") as Node2D
\tvar script := player.get_script() as Script
\tvar script_path := script.resource_path if script != null else ""
\tvar script_ok: bool = player.has_method("probe") and player.probe() == "script-ok"
\tvar kept_first := first != null
\tvar x: float = latest_hat.position.x
\tscene.free()
\tsdk.succeed(self, {
\t\t"x": x, "script": script_path, "script_ok": script_ok, "kept_first": kept_first,
\t})

func _playtest(sdk, args: PackedStringArray) -> void:
\tif DisplayServer.get_name() == "headless":
\t\tsdk.fail(self, "playtest requires rendering; rerun with --render")
\t\treturn
\tvar scene: Node = sdk.load_scene("res://main.tscn").instantiate()
\troot.add_child(scene)
\tcurrent_scene = scene
\tawait process_frame
\tvar runner: Node2D = sdk.find_node(scene, "Runner") as Node2D
\tvar start: Vector2 = runner.position
\tvar before: Image = await sdk.capture_image(self)
\tbefore.save_png(args[1].path_join("before.png"))
\tif args[2] == "right":
\t\tsdk.press_key(KEY_RIGHT)
\tawait sdk.wait_physics_steps(self, 20)
\tvar moved: Vector2 = runner.position
\tvar pressed_after_move := Input.is_action_pressed("ui_right")
\tif args[2] == "right":
\t\tsdk.release_key(KEY_RIGHT)
\tawait sdk.wait_physics_steps(self, 4)
\tvar final_position: Vector2 = runner.position
\tvar pressed_after_release := Input.is_action_pressed("ui_right")
\tvar after: Image = await sdk.capture_image(self)
\tafter.save_png(args[1].path_join("after.png"))
\tsdk.succeed(self, {
\t\t"start": [start.x, start.y], "moved": [moved.x, moved.y],
\t\t"final": [final_position.x, final_position.y],
\t\t"pressed_after_move": pressed_after_move,
\t\t"pressed_after_release": pressed_after_release,
\t\t"before_size": [before.get_width(), before.get_height()],
\t\t"after_size": [after.get_width(), after.get_height()],
\t})
"""


def find_sclk():
    configured = os.environ.get("SCLK_BIN")
    if configured:
        path = Path(configured).expanduser()
        return path if path.is_absolute() else (Path.cwd() / path).resolve()
    return ROOT / "target" / "debug" / "sclk"


def find_godot():
    candidate = os.environ.get("GODOT_BIN") or shutil.which("godot")
    return shutil.which(candidate) if candidate else None


def files(root):
    return {
        str(path.relative_to(root)): path.read_bytes()
        for path in root.rglob("*")
        if path.is_file()
    }


def body_stats(path):
    with Image.open(path) as image:
        image.load()
        fmt, size = image.format, image.size
        raw = image.convert("RGB").tobytes()
    width, _ = size
    coords = []
    for offset in range(0, len(raw), 3):
        if tuple(raw[offset : offset + 3]) == (51, 204, 102):
            pixel = offset // 3
            coords.append((pixel % width, pixel // width))
    if not coords:
        return fmt, size, 0, None
    centroid = (
        sum(x + 0.5 for x, _ in coords) / len(coords),
        sum(y + 0.5 for _, y in coords) / len(coords),
    )
    return fmt, size, len(coords), centroid


class SdkTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sclk = find_sclk()
        if not (cls.sclk.is_file() and os.access(cls.sclk, os.X_OK)):
            raise AssertionError(
                f"Rust runner not executable: {cls.sclk} "
                "(set SCLK_BIN or build target/debug/sclk)"
            )
        for path in (CREATE, EDIT, SDK_SOURCE):
            if not path.is_file():
                raise AssertionError(f"missing prerequisite: {path}")
        cls.godot = find_godot()
        if not cls.godot:
            raise AssertionError("Godot binary not found (set GODOT_BIN or install godot)")
        version = subprocess.run(
            [cls.godot, "--version"], capture_output=True, text=True, encoding="utf-8", check=False
        )
        cls.godot_version = (version.stdout or version.stderr).strip()
        if not cls.godot_version.startswith("4.8."):
            raise AssertionError(f"Godot 4.8 required, found {cls.godot_version!r}")
        cls.env = os.environ.copy()
        cls.env["GODOT_BIN"] = cls.godot
        cls.env.pop("SCLK_SDK", None)
        cls.env.pop("SCLK_RESULT", None)

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-sdk-test-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "project"
        self.script = self.tmp / "sdk_test.gd"
        self.script.write_text(SDK_SCRIPT, encoding="utf-8")

    def tearDown(self):
        self._tmp.cleanup()

    def run_sclk(self, args, timeout=120):
        return subprocess.run(
            [str(self.sclk), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.env,
            cwd=ROOT,
            timeout=timeout,
        )

    def assert_ok(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIs(payload.get("ok"), True)
        return payload

    def assert_fail(self, proc, contains):
        self.assertNotEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIs(payload.get("ok"), False)
        self.assertIn(contains, payload["error"])
        return payload

    def run_script(self, mode, *args, render=False):
        cmd = ["play" if render else "run", str(self.project), str(self.script)]
        cmd += ["--", mode, *args]
        return self.assert_ok(self.run_sclk(cmd))

    def make_project(self, extra):
        self.project.mkdir()
        (self.project / "project.godot").write_text(SECOND_GODOT, encoding="utf-8")
        for name, text in extra.items():
            (self.project / name).write_text(text, encoding="utf-8")

    def inspect(self, scene, node):
        return self.run_script("inspect", scene, node)

    def assert_clean(self, info=None):
        if info is not None:
            path = Path(info["sdk_path"])
            self.assertIs(info["sdk_present"], True)
            self.assertTrue(path.is_absolute(), path)
            self.assertFalse(path.resolve().is_relative_to(self.project.resolve()), path)
            self.assertFalse(path.exists(), f"SDK path was not cleaned up: {path}")
        names = {path.name for path in self.project.rglob("*")}
        self.assertNotIn("scenelark.gd", names)
        self.assertFalse((self.project / "sdk").exists())
        needles = ("SCLK_SDK", "scenelark.gd", "sdk/scenelark")
        if info is not None:
            needles += (info["sdk_path"],)
        for path in self.project.rglob("*"):
            if path.is_file():
                text = path.read_bytes().decode("utf-8", "ignore")
                for needle in needles:
                    self.assertNotIn(needle, text, str(path))

    def test_edit_example_and_cold_reload(self):
        self.project.mkdir()
        self.assert_ok(self.run_sclk(["run", str(self.project), str(CREATE)]))
        created = files(self.project)
        payload = self.assert_ok(self.run_sclk(["run", str(self.project), str(EDIT)]))
        self.assertEqual(payload["node"], "Player")
        self.assertEqual(payload["position"], [137.0, 180.0])
        edited = files(self.project)
        self.assertEqual(set(edited), set(created))
        self.assertNotEqual(edited["main.tscn"], created["main.tscn"])
        self.assertEqual(edited["player.gd"], created["player.gd"])
        info = self.inspect("res://main.tscn", "Player")
        self.assertEqual(
            [info["root"], info["position"], info["script"], info["scene_file_path"], info["children"]],
            ["Main", [137.0, 180.0], "res://player.gd", "", []],
        )
        self.assert_clean(info)
        self.assertEqual(files(self.project), edited)

    def test_second_project_edit_reload_and_missing_node(self):
        self.make_project({"runner.gd": SECOND_RUNNER, "main.tscn": SECOND_SCENE})
        created = files(self.project)
        self.assert_fail(
            self.run_sclk(["run", str(self.project), str(EDIT)]), "missing Node2D Player"
        )
        self.assertEqual(files(self.project), created)
        self.run_script("edit_second")
        edited = files(self.project)
        self.assertEqual(set(edited), set(created))
        self.assertNotEqual(edited["main.tscn"], created["main.tscn"])
        self.assertEqual(edited["runner.gd"], created["runner.gd"])
        info = self.inspect("res://main.tscn", "Runner")
        self.assertEqual(
            [info["root"], info["position"], info["script"]],
            ["Arena", [77.0, 90.0], "res://runner.gd"],
        )
        self.assertEqual(
            sorted(info["root_children"]), [["Marker", "Arena"], ["Runner", "Arena"]]
        )
        self.assert_clean(info)
        self.assertEqual(files(self.project), edited)

    def test_nested_instance_reload_does_not_duplicate_nodes(self):
        self.make_project(
            {
                "player.gd": NESTED_PLAYER_SCRIPT,
                "player.tscn": NESTED_PLAYER,
                "main.tscn": NESTED_MAIN,
            }
        )
        created = files(self.project)
        payload = self.assert_ok(self.run_sclk(["run", str(self.project), str(EDIT)]))
        self.assertEqual(payload["position"], [137.0, 180.0])
        edited = files(self.project)
        self.assertEqual(set(edited), set(created))
        self.assertNotEqual(edited["main.tscn"], created["main.tscn"])
        self.assertEqual(edited["player.tscn"], created["player.tscn"])
        self.assertEqual(edited["player.gd"], created["player.gd"])
        main_text = edited["main.tscn"].decode("utf-8")
        self.assertIn("instance=ExtResource", main_text)
        self.assertNotIn('name="Hat"', main_text)
        info = self.inspect("res://main.tscn", "Player")
        self.assertEqual(
            [info["root"], info["position"], info["script"], info["scene_file_path"], info["children"]],
            ["Main", [137.0, 180.0], "res://player.gd", "res://player.tscn", [["Hat", "Player"]]],
        )
        self.assert_clean(info)
        self.assertEqual(files(self.project), edited)

    def test_edit_preserves_inherited_and_overridden_scripts(self):
        self.make_project({
            "main.tscn": NESTED_MAIN,
            "player.tscn": NESTED_PLAYER,
            "player.gd": NESTED_PLAYER_SCRIPT,
            "next.gd": "extends Node2D\n",
            "override.gd": "extends Node2D\n",
        })
        override = NESTED_MAIN.replace(
            '[node name="Main"',
            '[ext_resource type="Script" path="res://override.gd" id="2"]\n[node name="Main"',
        ) + 'script = ExtResource("2")\n'
        for parent, expected in ((NESTED_MAIN, "next.gd"), (override, "override.gd")):
            with self.subTest(expected=expected):
                (self.project / "main.tscn").write_text(parent)
                child = self.project / "player.tscn"
                child.write_text(NESTED_PLAYER)
                self.assert_ok(self.run_sclk(["run", self.project, EDIT]))
                child.write_text(NESTED_PLAYER.replace("player.gd", "next.gd"))
                info = self.inspect("res://main.tscn", "Player")
                self.assertEqual(info["script"], "res://" + expected)
                self.assertEqual(info["position"], [137, 180])

    def test_nested_reload_with_parent_reference_reads_latest_child(self):
        self.make_project(
            {
                "player.gd": NESTED_PLAYER_SCRIPT,
                "player.tscn": NESTED_PLAYER,
                "main.tscn": NESTED_MAIN,
            }
        )
        payload = self.run_script("reload_nested")
        self.assertEqual(
            payload,
            {
                "ok": True,
                "x": 95.0,
                "script": "res://player.gd",
                "script_ok": True,
                "kept_first": True,
            },
        )

    def test_edit_preserves_scene_uid_and_game_starts(self):
        uid = "uid://bg2w7pv0mn3nq"
        headers = (
            ("compact", f'[gd_scene uid="{uid}" format=3]'),
            ("spaced", f'[gd_scene format=3 uid = "{uid}"]'),
        )
        for label, header in headers:
            with self.subTest(header=label):
                project = self.tmp / label
                project.mkdir()
                self.assert_ok(self.run_sclk(["run", str(project), str(CREATE)]))
                main = project / "main.tscn"
                text = main.read_text(encoding="utf-8")
                self.assertTrue(text.startswith("[gd_scene format=3]"))
                main.write_text(
                    text.replace("[gd_scene format=3]", header, 1),
                    encoding="utf-8",
                )
                settings = project / "project.godot"
                settings.write_text(
                    settings.read_text(encoding="utf-8").replace(
                        'run/main_scene="res://main.tscn"',
                        f'run/main_scene="{uid}"',
                    ),
                    encoding="utf-8",
                )
                payload = self.assert_ok(self.run_sclk(["run", str(project), str(EDIT)]))
                self.assertEqual(payload["position"], [137.0, 180.0])
                self.assertIn(f'uid="{uid}"', main.read_text(encoding="utf-8").splitlines()[0])
                imported = subprocess.run(
                    [self.godot, "--headless", "--path", str(project), "--import"],
                    capture_output=True, text=True, encoding="utf-8", timeout=120,
                )
                self.assertEqual(imported.returncode, 0, imported.stderr)
                self.assertIn(f'uid="{uid}"', main.read_text(encoding="utf-8").splitlines()[0])
                started = subprocess.run(
                    [self.godot, "--headless", "--path", str(project), "--quit-after", "5"],
                    capture_output=True, text=True, encoding="utf-8", timeout=60,
                )
                self.assertEqual(
                    started.returncode, 0,
                    f"stdout={started.stdout!r} stderr={started.stderr!r}",
                )
                self.assertIn("PLAYER_READY", started.stdout + started.stderr)
                self.assertNotIn("ERROR:", started.stderr)

    def test_text_uid_attribute_parsing_and_rejection(self):
        self.make_project({"runner.gd": SECOND_RUNNER, "main.tscn": SECOND_SCENE})
        uid = "uid://bg2w7pv0mn3nq"
        cases = {
            "spaced.tscn": (f'[gd_scene format=3 uid = "{uid}"]\n', True, uid),
            "tabbed.tscn": (f'[gd_scene\tformat=3\tuid\t=\t"{uid}"\t]\n', True, uid),
            "boundary.tscn": (f'[gd_scene format=3 my_uid = "{uid}"]\n', True, None),
            "ambiguous.tscn": (f'[gd_scene format=3 uid="{uid}" uid = "{uid}"]\n', False, None),
            "unquoted.tscn": (f"[gd_scene format=3 uid={uid}]\n", False, None),
            "malformed.tscn": (f'[gd_scene format=3 uid = "{uid}" junk]\n', False, None),
            "broken.tscn": ('[gd_scene format=3 uid="not-a-uid"]\n', False, None),
            "notes.txt": ("not a scene\n", False, None),
        }
        original = {}
        for name, (content, _, _) in cases.items():
            path = self.project / name
            path.write_text(content, encoding="utf-8")
            original[name] = path.read_bytes()
        payload = self.run_script(
            "save_targets", *[f"res://{name}" for name in cases]
        )
        saves = payload["saves"]
        for name, (_, should_save, expected_uid) in cases.items():
            path = self.project / name
            with self.subTest(name=name):
                if not should_save:
                    self.assertNotEqual(saves[f"res://{name}"], 0)
                    self.assertEqual(path.read_bytes(), original[name])
                    continue
                self.assertEqual(saves[f"res://{name}"], 0)
                header = path.read_text(encoding="utf-8").splitlines()[0]
                if expected_uid:
                    self.assertIn(f'uid="{expected_uid}"', header)
                else:
                    self.assertNotIn("uid://", header)

    def test_physics_wait_from_idle_and_physics_entries(self):
        self.make_project({"runner.gd": SECOND_RUNNER, "main.tscn": SECOND_SCENE})
        payload = self.run_script("steps")
        self.assertEqual(
            payload["ticks"],
            {"idle_0": 0, "idle_1": 1, "idle_30": 30,
             "physics_0": 0, "physics_1": 1, "physics_30": 30},
        )

    def test_input_release_and_four_screenshots(self):
        self.make_project({"runner.gd": SECOND_RUNNER, "main.tscn": SECOND_SCENE})
        before = files(self.project)
        right_out, idle_out = self.tmp / "right", self.tmp / "idle"
        right_out.mkdir()
        idle_out.mkdir()
        right = self.run_script("playtest", str(right_out), "right", render=True)
        idle = self.run_script("playtest", str(idle_out), "idle", render=True)
        self.assertEqual(files(self.project), before)
        self.assert_clean()
        for out in (right_out, idle_out):
            self.assertEqual(
                sorted(path.name for path in out.iterdir()), ["after.png", "before.png"]
            )
        for payload, expected in (
            (right, ([40.0, 90.0], [100.0, 90.0], [100.0, 90.0], True, False)),
            (idle, ([40.0, 90.0], [40.0, 90.0], [40.0, 90.0], False, False)),
        ):
            self.assertEqual(
                [payload["start"], payload["moved"], payload["final"],
                 payload["pressed_after_move"], payload["pressed_after_release"]],
                list(expected),
            )
            self.assertEqual([payload["before_size"], payload["after_size"]], [[320, 180], [320, 180]])
        expected = {
            right_out / "before.png": (40.0, 90.0),
            right_out / "after.png": (100.0, 90.0),
            idle_out / "before.png": (40.0, 90.0),
            idle_out / "after.png": (40.0, 90.0),
        }
        for path, centroid_expected in expected.items():
            fmt, size, count, centroid = body_stats(path)
            self.assertEqual((fmt, size, count), ("PNG", (320, 180), 256), path)
            self.assertAlmostEqual(centroid[0], centroid_expected[0], places=4, msg=path)
            self.assertAlmostEqual(centroid[1], centroid_expected[1], places=4, msg=path)
        self.assertEqual(
            (idle_out / "before.png").read_bytes(), (idle_out / "after.png").read_bytes()
        )
        self.assertNotEqual(
            (right_out / "before.png").read_bytes(), (right_out / "after.png").read_bytes()
        )
        self.assertEqual(
            (right_out / "before.png").read_bytes(), (idle_out / "before.png").read_bytes()
        )
        headless = self.tmp / "headless"
        headless.mkdir()
        self.assert_fail(
            self.run_sclk(
                ["run", str(self.project), str(self.script), "--", "playtest", str(headless), "right"]
            ),
            "--render",
        )
        self.assertEqual(list(headless.iterdir()), [])

    def test_result_path_rejects_virtual_and_linked_paths(self):
        self.make_project({"runner.gd": SECOND_RUNNER, "main.tscn": SECOND_SCENE})

        def direct(result_path):
            env = dict(self.env, SCLK_SDK=str(SDK_SOURCE), SCLK_RESULT=result_path)
            return subprocess.run(
                [self.godot, "--headless", "--path", str(self.project),
                 "--script", str(self.script), "--", "result"],
                capture_output=True, text=True, encoding="utf-8",
                env=env, cwd=self.project, timeout=60,
            )

        def reject(result_path, needle):
            proc = direct(result_path)
            self.assertNotEqual(proc.returncode, 0, proc.stderr)
            self.assertIn(needle, proc.stderr)

        valid = self.tmp / "direct.json"
        proc = direct(str(valid))
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIs(json.loads(valid.read_text(encoding="utf-8"))["ok"], True)
        for bad in ("res://leak.json", "user://leak.json"):
            reject(bad, "absolute Linux path")
        reject(str(self.tmp / "trailing.json") + "/", "must name a file")
        self.assertFalse((self.tmp / "trailing.json").exists())
        reject(str(self.project / "leak.json"), "outside the project directory")
        self.assertFalse((self.project / "leak.json").exists())
        link = self.tmp / "link-to-project"
        link.symlink_to(self.project, target_is_directory=True)
        reject(str(link / "leak.json"), "symlink")
        self.assertFalse((self.project / "leak.json").exists())
        dangling = self.tmp / "dangling.json"
        dangling.symlink_to(self.tmp / "missing.json")
        reject(str(dangling), "must not exist")
        self.assertFalse((self.tmp / "missing.json").exists())


if __name__ == "__main__":
    unittest.main()
