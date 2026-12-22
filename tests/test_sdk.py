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

BODY_RGB = (51, 204, 102)
EXPECTED_BODY_PIXELS = 256
VIEWPORT = (320, 180)
EXPECTED_START = (40.0, 90.0)
EXPECTED_END = (100.0, 90.0)
MOVE_STEPS = 20
RELEASE_STEPS = 4

SECOND_PROJECT_GODOT = """; Engine configuration file.

config_version=5

[application]

config/name="SDK Arena"
run/main_scene="res://main.tscn"
config/features=PackedStringArray("4.8", "GL Compatibility")
boot_splash/show_image=false
boot_splash/bg_color=Color(0.07, 0.1, 0.14, 1)

[display]

window/size/viewport_width=320
window/size/viewport_height=180
window/size/resizable=false
window/stretch/mode="viewport"
window/stretch/aspect="keep"

[physics]

common/physics_ticks_per_second=60

[rendering]

renderer/rendering_method="gl_compatibility"
renderer/rendering_method.mobile="gl_compatibility"
textures/canvas_textures/default_texture_filter=0
environment/defaults/default_clear_color=Color(0.07, 0.1, 0.14, 1)
"""

SECOND_PROJECT_RUNNER = """extends Node2D

const STEP_PIXELS := 3.0
const BODY_COLOR := Color("#33cc66")

func _physics_process(_delta: float) -> void:
\tposition.x += Input.get_axis("ui_left", "ui_right") * STEP_PIXELS

func _draw() -> void:
\tdraw_rect(Rect2(-8, -8, 16, 16), BODY_COLOR)
"""

SECOND_PROJECT_SCENE = """[gd_scene format=3]

[ext_resource type="Script" path="res://runner.gd" id="1_runner"]

[node name="Arena" type="Node2D"]

[node name="Runner" type="Node2D" parent="."]
position = Vector2(40, 90)
script = ExtResource("1_runner")
"""

RELOAD_CHECK_SCRIPT = """extends SceneTree

func _initialize() -> void:
\tvar sdk_path := OS.get_environment("SCLK_SDK")
\tvar sdk = load(sdk_path)
\tif sdk == null:
\t\tprinterr("SCLK_RELOAD_FAILED: cannot load SDK")
\t\tquit(1)
\t\treturn
\tvar source: PackedScene = sdk.load_scene("res://main.tscn")
\tif source == null:
\t\tsdk.fail(self, "cannot load res://main.tscn")
\t\treturn
\tvar scene: Node = source.instantiate()
\tif scene == null:
\t\tsdk.fail(self, "cannot instantiate res://main.tscn")
\t\treturn
\tvar player: Node2D = sdk.find_node(scene, "Player") as Node2D
\tif player == null:
\t\tscene.free()
\t\tsdk.fail(self, "missing Node2D Player")
\t\treturn
\tvar x: float = player.position.x
\tvar script := player.get_script() as Script
\tvar script_path := script.resource_path if script != null else ""
\tvar backdrop: Node = sdk.find_node(scene, "Backdrop")
\tvar backdrop_children := backdrop.get_child_count() if backdrop != null else 0
\tscene.free()
\tif not is_equal_approx(x, 137.0):
\t\tsdk.fail(self, "Player.x is %s, expected 137" % x)
\t\treturn
\tif script_path != "res://player.gd":
\t\tsdk.fail(self, "Player script is %s" % script_path)
\t\treturn
\tif backdrop_children == 0:
\t\tsdk.fail(self, "Backdrop children were not preserved")
\t\treturn
\tsdk.succeed(self, {
\t\t"sdk_path": sdk_path,
\t\t"x": x,
\t\t"script": script_path,
\t\t"backdrop_children": backdrop_children,
\t})
"""

SECOND_EDIT_SCRIPT = """extends SceneTree

func _initialize() -> void:
\tvar sdk = load(OS.get_environment("SCLK_SDK"))
\tif sdk == null:
\t\tprinterr("SCLK_SECOND_EDIT_FAILED: cannot load SDK")
\t\tquit(1)
\t\treturn
\tvar source: PackedScene = sdk.load_scene("res://main.tscn")
\tif source == null:
\t\tsdk.fail(self, "cannot load res://main.tscn")
\t\treturn
\tvar scene: Node = source.instantiate()
\tif scene == null:
\t\tsdk.fail(self, "cannot instantiate res://main.tscn")
\t\treturn
\tvar runner: Node2D = sdk.find_node(scene, "Runner") as Node2D
\tif runner == null:
\t\tscene.free()
\t\tsdk.fail(self, "missing Node2D Runner")
\t\treturn
\trunner.position.x = 77.0
\tvar marker := Node2D.new()
\tmarker.name = "Marker"
\tscene.add_child(marker)
\tvar save_error: int = sdk.save_scene(scene, "res://main.tscn")
\tscene.free()
\tif save_error != OK:
\t\tsdk.fail(self, "cannot save res://main.tscn: %s" % error_string(save_error))
\t\treturn
\tsdk.succeed(self, {"x": 77.0})
"""

SECOND_RELOAD_SCRIPT = """extends SceneTree

func _initialize() -> void:
\tvar sdk = load(OS.get_environment("SCLK_SDK"))
\tif sdk == null:
\t\tprinterr("SCLK_SECOND_RELOAD_FAILED: cannot load SDK")
\t\tquit(1)
\t\treturn
\tvar source: PackedScene = sdk.load_scene("res://main.tscn")
\tif source == null:
\t\tsdk.fail(self, "cannot load res://main.tscn")
\t\treturn
\tvar scene: Node = source.instantiate()
\tif scene == null:
\t\tsdk.fail(self, "cannot instantiate res://main.tscn")
\t\treturn
\tvar root_name := String(scene.name)
\tvar runner: Node2D = sdk.find_node(scene, "Runner") as Node2D
\tif runner == null:
\t\tscene.free()
\t\tsdk.fail(self, "missing Node2D Runner")
\t\treturn
\tvar x: float = runner.position.x
\tvar script := runner.get_script() as Script
\tvar script_path := script.resource_path if script != null else ""
\tvar marker: Node = sdk.find_node(scene, "Marker")
\tvar marker_name := String(marker.name) if marker != null else ""
\tvar missing: Node = sdk.find_node(scene, "Player")
\tvar missing_found := missing != null
\tscene.free()
\tif root_name != "Arena":
\t\tsdk.fail(self, "scene root is %s, expected Arena" % root_name)
\t\treturn
\tif not is_equal_approx(x, 77.0):
\t\tsdk.fail(self, "Runner.x is %s, expected 77" % x)
\t\treturn
\tif script_path != "res://runner.gd":
\t\tsdk.fail(self, "Runner script is %s" % script_path)
\t\treturn
\tif marker_name.is_empty():
\t\tsdk.fail(self, "Marker added before save was not packed")
\t\treturn
\tif missing_found:
\t\tsdk.fail(self, "find_node returned a node for missing path Player")
\t\treturn
\tsdk.succeed(self, {
\t\t"root": root_name,
\t\t"x": x,
\t\t"script": script_path,
\t\t"marker": marker_name,
\t})
"""

SECOND_PLAYTEST_SCRIPT = """extends SceneTree

const SCENE_PATH := "res://main.tscn"
const RUNNER_NODE := "Runner"

func _initialize() -> void:
\tvar sdk = load(OS.get_environment("SCLK_SDK"))
\tif sdk == null:
\t\tprinterr("SCLK_PLAYTEST_FAILED: cannot load SDK")
\t\tquit(1)
\t\treturn
\tvar args := OS.get_cmdline_user_args()
\tif args.size() != 2:
\t\tsdk.fail(self, "expected ABS_OUTPUT_DIR and mode (right|idle), got %s" % [args])
\t\treturn
\tvar output_dir := args[0]
\tvar mode := args[1]
\tif mode != "right" and mode != "idle":
\t\tsdk.fail(self, "mode must be right or idle: " + mode)
\t\treturn
\tif DisplayServer.get_name() == "headless":
\t\tsdk.fail(self, "playtest requires rendering; rerun with --render")
\t\treturn
\tvar source: PackedScene = sdk.load_scene(SCENE_PATH)
\tif source == null:
\t\tsdk.fail(self, "cannot load " + SCENE_PATH)
\t\treturn
\tvar scene: Node = source.instantiate()
\tif scene == null:
\t\tsdk.fail(self, "cannot instantiate " + SCENE_PATH)
\t\treturn
\troot.add_child(scene)
\tcurrent_scene = scene
\tawait process_frame
\tvar runner: Node2D = sdk.find_node(scene, RUNNER_NODE) as Node2D
\tif runner == null:
\t\tsdk.fail(self, "missing Node2D " + RUNNER_NODE)
\t\treturn
\tvar start: Vector2 = runner.position
\tvar before: Image = await sdk.capture_image(self)
\tif before == null:
\t\tsdk.fail(self, "cannot capture before image from root viewport")
\t\treturn
\tvar before_path := output_dir.path_join("before.png")
\tif FileAccess.file_exists(before_path):
\t\tsdk.fail(self, "refusing to overwrite existing file " + before_path)
\t\treturn
\tvar save_error := before.save_png(before_path)
\tif save_error != OK:
\t\tsdk.fail(self, "cannot save %s: %s" % [before_path, error_string(save_error)])
\t\treturn
\tif mode == "right":
\t\tsdk.press_key(KEY_RIGHT)
\t\tif not Input.is_action_pressed("ui_right"):
\t\t\tsdk.fail(self, "ui_right is not pressed after press_key")
\t\t\treturn
\telif Input.is_action_pressed("ui_right"):
\t\tsdk.fail(self, "ui_right is unexpectedly pressed before idle run")
\t\treturn
\tawait sdk.wait_physics_steps(self, 20)
\tvar moved: Vector2 = runner.position
\tvar pressed_after_move := Input.is_action_pressed("ui_right")
\tif mode == "right":
\t\tif not pressed_after_move:
\t\t\tsdk.fail(self, "ui_right was not held during the physics steps")
\t\t\treturn
\t\tsdk.release_key(KEY_RIGHT)
\t\tif Input.is_action_pressed("ui_right"):
\t\t\tsdk.fail(self, "ui_right is still pressed after release_key")
\t\t\treturn
\telif pressed_after_move:
\t\tsdk.fail(self, "ui_right became pressed during idle run")
\t\treturn
\tawait sdk.wait_physics_steps(self, 4)
\tvar final_position: Vector2 = runner.position
\tvar pressed_after_release := Input.is_action_pressed("ui_right")
\tif pressed_after_release:
\t\tsdk.fail(self, "ui_right is pressed after release boundary")
\t\treturn
\tvar after: Image = await sdk.capture_image(self)
\tif after == null:
\t\tsdk.fail(self, "cannot capture after image from root viewport")
\t\treturn
\tvar after_path := output_dir.path_join("after.png")
\tif FileAccess.file_exists(after_path):
\t\tsdk.fail(self, "refusing to overwrite existing file " + after_path)
\t\treturn
\tsave_error = after.save_png(after_path)
\tif save_error != OK:
\t\tsdk.fail(self, "cannot save %s: %s" % [after_path, error_string(save_error)])
\t\treturn
\tsdk.succeed(self, {
\t\t"mode": mode,
\t\t"start": [start.x, start.y],
\t\t"moved": [moved.x, moved.y],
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


def snapshot_tree(root):
    snapshot = {}
    for path in sorted(Path(root).rglob("*")):
        relative = str(path.relative_to(root))
        if path.is_symlink():
            snapshot[relative] = ("link", os.readlink(path))
        elif path.is_dir():
            snapshot[relative] = ("dir", None)
        else:
            snapshot[relative] = ("file", path.read_bytes())
    return snapshot


def load_png(path):
    with Image.open(path) as image:
        image.load()
        return image.format, image.size, image.convert("RGB")


def body_stats(image):
    width, height = image.size
    raw = image.tobytes()
    coords = []
    for offset in range(0, len(raw), 3):
        if (
            raw[offset] == BODY_RGB[0]
            and raw[offset + 1] == BODY_RGB[1]
            and raw[offset + 2] == BODY_RGB[2]
        ):
            pixel = offset // 3
            coords.append((pixel % width, pixel // width))
    count = len(coords)
    if count == 0:
        return coords, None
    centroid = (
        sum(x + 0.5 for x, _ in coords) / count,
        sum(y + 0.5 for _, y in coords) / count,
    )
    return coords, centroid


class SdkTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sclk = find_sclk()
        if not cls.sclk.is_file() or not os.access(cls.sclk, os.X_OK):
            raise AssertionError(
                f"Rust runner not found or not executable: {cls.sclk} "
                "(set SCLK_BIN or build target/debug/sclk)"
            )
        for path, label in ((CREATE, "examples/create.gd"), (EDIT, "examples/edit.gd")):
            if not path.is_file():
                raise AssertionError(f"{label} must exist: {path}")
        cls.godot = find_godot()
        if not cls.godot:
            raise AssertionError("Godot binary not found (set GODOT_BIN or install godot)")
        version = subprocess.run(
            [cls.godot, "--version"], capture_output=True, text=True, encoding="utf-8", check=False
        )
        cls.godot_version = (version.stdout or version.stderr).strip()
        if not cls.godot_version.startswith("4.8."):
            raise AssertionError(f"Godot 4.8 required, found {cls.godot_version!r}")
        cls.base_env = os.environ.copy()
        cls.base_env["GODOT_BIN"] = cls.godot
        cls.base_env.pop("SCLK_SDK", None)
        cls.base_env.pop("SCLK_RESULT", None)

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="sclk-sdk-test-")
        self.tmp = Path(self._tmp.name)
        self.project = self.tmp / "project"

    def tearDown(self):
        self._tmp.cleanup()

    def run_sclk(self, args, env=None, timeout=120):
        full_env = self.base_env.copy()
        if env:
            full_env.update(env)
        return subprocess.run(
            [str(self.sclk), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=full_env,
            cwd=ROOT,
            timeout=timeout,
        )

    def assert_cli_success(self, proc):
        self.assertEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), True)
        return payload

    def assert_cli_failure(self, proc, contains=None):
        self.assertNotEqual(proc.returncode, 0, f"stdout={proc.stdout!r} stderr={proc.stderr!r}")
        payload = json.loads(proc.stdout)
        self.assertIsInstance(payload, dict)
        self.assertIs(payload.get("ok"), False)
        self.assertIsInstance(payload.get("error"), str)
        self.assertTrue(payload["error"].strip())
        if contains is not None:
            self.assertIn(contains, payload["error"])
        return payload

    def write_script(self, name, text):
        path = self.tmp / name
        path.write_text(text, encoding="utf-8")
        return path

    def create_example_project(self):
        self.project.mkdir()
        proc = self.run_sclk(["run", str(self.project), str(CREATE)])
        self.assert_cli_success(proc)
        self.assertEqual(
            sorted(path.name for path in self.project.iterdir()),
            ["main.tscn", "player.gd", "project.godot"],
        )

    def create_second_project(self):
        self.project.mkdir()
        (self.project / "project.godot").write_text(SECOND_PROJECT_GODOT, encoding="utf-8")
        (self.project / "runner.gd").write_text(SECOND_PROJECT_RUNNER, encoding="utf-8")
        (self.project / "main.tscn").write_text(SECOND_PROJECT_SCENE, encoding="utf-8")

    def assert_no_sdk_in_project(self, project, sdk_path=None):
        files = [path for path in project.rglob("*") if path.is_file()]
        names = {path.name for path in project.rglob("*")}
        self.assertNotIn("scenelark.gd", names)
        self.assertFalse((project / "sdk").exists())
        for path in files:
            text = path.read_bytes().decode("utf-8", errors="ignore")
            label = str(path.relative_to(project))
            self.assertNotIn("SCLK_SDK", text, label)
            self.assertNotIn("scenelark.gd", text, label)
            self.assertNotIn("sdk/scenelark", text, label)
            if sdk_path:
                self.assertNotIn(sdk_path, text, label)

    def assert_position(self, actual, expected, label):
        self.assertEqual(len(actual), 2, label)
        self.assertAlmostEqual(actual[0], expected[0], places=4, msg=label)
        self.assertAlmostEqual(actual[1], expected[1], places=4, msg=label)

    def test_edit_example_uses_sdk_and_reloads_cold(self):
        self.create_example_project()
        created = snapshot_tree(self.project)
        check = self.write_script("reload_check.gd", RELOAD_CHECK_SCRIPT)

        payload = self.assert_cli_success(
            self.run_sclk(["run", str(self.project), str(EDIT)])
        )
        self.assertEqual(payload["scene"], "res://main.tscn")
        self.assertEqual(payload["node"], "Player")
        self.assert_position(payload["position"], (137.0, 180.0), "edit position")

        edited = snapshot_tree(self.project)
        self.assertEqual(set(edited), set(created))
        self.assertNotEqual(edited["main.tscn"], created["main.tscn"])
        self.assertEqual(edited["player.gd"], created["player.gd"])
        self.assertEqual(edited["project.godot"], created["project.godot"])
        self.assert_no_sdk_in_project(self.project)

        reload = self.assert_cli_success(
            self.run_sclk(["run", str(self.project), str(check)])
        )
        self.assertAlmostEqual(reload["x"], 137.0, places=4)
        self.assertEqual(reload["script"], "res://player.gd")
        self.assertGreater(reload["backdrop_children"], 0)
        sdk_path = Path(reload["sdk_path"])
        self.assertTrue(sdk_path.is_absolute(), reload["sdk_path"])
        self.assertTrue(sdk_path.is_file(), reload["sdk_path"])
        project_real = self.project.resolve()
        self.assertFalse(
            sdk_path.resolve().is_relative_to(project_real),
            f"SDK path is inside project: {sdk_path}",
        )
        self.assert_no_sdk_in_project(self.project, reload["sdk_path"])
        self.assertEqual(snapshot_tree(self.project), edited)

    def test_second_project_edit_reload_missing_node_and_no_sdk_references(self):
        self.create_second_project()
        created = snapshot_tree(self.project)
        second_edit = self.write_script("second_edit.gd", SECOND_EDIT_SCRIPT)
        second_reload = self.write_script("second_reload.gd", SECOND_RELOAD_SCRIPT)

        missing = self.run_sclk(["run", str(self.project), str(EDIT)])
        self.assert_cli_failure(missing, contains="missing Node2D Player")
        self.assertEqual(snapshot_tree(self.project), created)

        self.assert_cli_success(
            self.run_sclk(["run", str(self.project), str(second_edit)])
        )
        edited = snapshot_tree(self.project)
        self.assertEqual(set(edited), set(created))
        self.assertNotEqual(edited["main.tscn"], created["main.tscn"])
        self.assertEqual(edited["runner.gd"], created["runner.gd"])
        self.assertEqual(edited["project.godot"], created["project.godot"])
        self.assert_no_sdk_in_project(self.project)

        reload = self.assert_cli_success(
            self.run_sclk(["run", str(self.project), str(second_reload)])
        )
        self.assertEqual(reload["root"], "Arena")
        self.assertAlmostEqual(reload["x"], 77.0, places=4)
        self.assertEqual(reload["script"], "res://runner.gd")
        self.assertEqual(reload["marker"], "Marker")
        self.assert_no_sdk_in_project(self.project)
        self.assertEqual(snapshot_tree(self.project), edited)

    def test_second_project_input_release_and_screenshots(self):
        self.create_second_project()
        project_before = snapshot_tree(self.project)
        playtest = self.write_script("second_playtest.gd", SECOND_PLAYTEST_SCRIPT)
        right_out = self.tmp / "right"
        idle_out = self.tmp / "idle"
        right_out.mkdir()
        idle_out.mkdir()

        right = self.assert_cli_success(
            self.run_sclk(
                [
                    "run",
                    str(self.project),
                    str(playtest),
                    "--render",
                    "--",
                    str(right_out),
                    "right",
                ]
            )
        )
        idle = self.assert_cli_success(
            self.run_sclk(
                [
                    "run",
                    str(self.project),
                    str(playtest),
                    "--render",
                    "--",
                    str(idle_out),
                    "idle",
                ]
            )
        )

        self.assertEqual(snapshot_tree(self.project), project_before)
        self.assert_no_sdk_in_project(self.project)
        for out_dir in (right_out, idle_out):
            self.assertEqual(
                sorted(path.name for path in out_dir.iterdir()), ["after.png", "before.png"]
            )

        self.assertEqual(right["mode"], "right")
        self.assertEqual(right["pressed_after_move"], True)
        self.assertEqual(right["pressed_after_release"], False)
        self.assert_position(right["start"], EXPECTED_START, "right start")
        self.assert_position(right["moved"], EXPECTED_END, "right moved")
        self.assert_position(right["final"], EXPECTED_END, "right final")
        self.assertEqual(right["before_size"], list(VIEWPORT))
        self.assertEqual(right["after_size"], list(VIEWPORT))

        self.assertEqual(idle["mode"], "idle")
        self.assertEqual(idle["pressed_after_move"], False)
        self.assertEqual(idle["pressed_after_release"], False)
        self.assert_position(idle["start"], EXPECTED_START, "idle start")
        self.assert_position(idle["moved"], EXPECTED_START, "idle moved")
        self.assert_position(idle["final"], EXPECTED_START, "idle final")
        self.assertEqual(idle["before_size"], list(VIEWPORT))
        self.assertEqual(idle["after_size"], list(VIEWPORT))

        expected_centroids = {
            "right_before": EXPECTED_START,
            "right_after": EXPECTED_END,
            "idle_before": EXPECTED_START,
            "idle_after": EXPECTED_START,
        }
        for name, path in (
            ("right_before", right_out / "before.png"),
            ("right_after", right_out / "after.png"),
            ("idle_before", idle_out / "before.png"),
            ("idle_after", idle_out / "after.png"),
        ):
            fmt, size, image = load_png(path)
            self.assertEqual(fmt, "PNG", name)
            self.assertEqual(size, VIEWPORT, name)
            coords, centroid = body_stats(image)
            self.assertEqual(len(coords), EXPECTED_BODY_PIXELS, name)
            self.assertIsNotNone(centroid, name)
            self.assertAlmostEqual(centroid[0], expected_centroids[name][0], places=4, msg=name)
            self.assertAlmostEqual(centroid[1], expected_centroids[name][1], places=4, msg=name)

        self.assertEqual((idle_out / "before.png").read_bytes(), (idle_out / "after.png").read_bytes())
        self.assertNotEqual(
            (right_out / "before.png").read_bytes(), (right_out / "after.png").read_bytes()
        )
        self.assertEqual(
            (right_out / "before.png").read_bytes(), (idle_out / "before.png").read_bytes()
        )

        headless_out = self.tmp / "headless"
        headless_out.mkdir()
        headless = self.run_sclk(
            [
                "run",
                str(self.project),
                str(playtest),
                "--",
                str(headless_out),
                "right",
            ]
        )
        self.assert_cli_failure(headless, contains="--render")
        self.assertEqual(list(headless_out.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
