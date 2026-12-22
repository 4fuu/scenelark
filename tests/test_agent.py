#!/usr/bin/env python3
"""Agent-facing CLI regression tests against the built binary and real Godot 4.8."""

import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SCLK = Path(os.environ.get("SCLK_BIN") or ROOT / "target" / "debug" / "sclk")
PNG_1X1 = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
)

CONTROLLER = """extends Node3D
signal fired(count: int)
const MAX_CLICKS := 3
enum Mode { IDLE, RUN }
@export var speed := 4.0
@export var label_text := "READY"
@export var state := "INIT"
@export var initialized := false
var clicks := 0
var mode: Mode = Mode.IDLE

func _init() -> void:
\tinitialized = true

func _ready() -> void:
\tstate = "READY"
\tposition.x = 30.0
\t$Hud/Button.pressed.connect(_on_fire)
\tvar marker := Node2D.new()
\tmarker.name = "RuntimeMarker"
\tadd_child(marker)

func _physics_process(_delta: float) -> void:
\tposition.x += Input.get_axis("ui_left", "ui_right") * speed

func _on_fire() -> void:
\tclicks += 1
\tfired.emit(clicks)

func bump() -> int:
\treturn 11
"""

WORLD = """[gd_scene format=3]

[ext_resource type="Script" path="res://controller.gd" id="1_ctrl"]

[sub_resource type="BoxMesh" id="BoxMesh_1"]
size = Vector3(1, 1, 1)

[node name="Main" type="Node3D"]
script = ExtResource("1_ctrl")

[node name="Camera" type="Camera3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 4)
fov = 50.0

[node name="Box" type="MeshInstance3D" parent="."]
mesh = SubResource("BoxMesh_1")

[node name="Light" type="DirectionalLight3D" parent="."]
rotation_degrees = Vector3(-45, 30, 0)

[node name="Hud" type="CanvasLayer" parent="."]

[node name="Button" type="Button" parent="Hud"]
offset_left = 20.0
offset_top = 20.0
offset_right = 120.0
offset_bottom = 60.0
text = "Fire"
"""

HELPER = """class_name PlayHelper
extends RefCounted
const OFFSET := 5

static func twice(x: int) -> int:
\treturn x * 2
"""

STATE = """extends Node
@export var score := 0
"""

TICK = """extends Node2D
const STEP := 7.0
@export var state := "INIT"
@export var initialized := false

func _init() -> void:
\tinitialized = true

func _ready() -> void:
\tposition.x = 30.0
\tstate = "READY"
\tvar marker := Node2D.new()
\tmarker.name = "RuntimeMarker"
\tadd_child(marker)

func _physics_process(_delta: float) -> void:
\tposition.x += STEP

func bump() -> int:
\treturn 11

func _draw() -> void:
\tdraw_rect(Rect2(0, 10, 4, 4), Color(1, 0, 0))
"""

TICK_SCENE = """[gd_scene format=3]

[ext_resource type="Script" path="res://tick.gd" id="1_tick"]

[node name="Tick" type="Node2D"]
position = Vector2(9, 0)
script = ExtResource("1_tick")
"""

ITEM_RESOURCE = """[gd_resource type="Resource" format=3]

[resource]
resource_name = "Item"
"""

IDENTITY_STATE = """extends Node
const HERO = preload("res://hero.gd")
const ITEM = preload("res://item.tres")
"""

IDENTITY_HERO = """extends Node2D
@export var item: Resource

func _ready() -> void:
\tposition = Vector2(1 if is_instance_of(self, State.HERO) else 0, 1 if item == State.ITEM else 0)
\tprint("READY ", position)
"""

IDENTITY_SCENE = """[gd_scene format=3]

[ext_resource type="Script" path="res://hero.gd" id="1_hero"]
[ext_resource type="Resource" path="res://item.tres" id="2_item"]

[node name="World" type="Node2D"]
script = ExtResource("1_hero")
item = ExtResource("2_item")
"""


def write(path, text):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def project_text(main_scene=None, name="Probe", autoload=False):
    lines = [
        "config_version=5",
        "",
        "[application]",
        f'config/name="{name}"',
    ]
    if main_scene:
        lines.append(f'run/main_scene="{main_scene}"')
    lines.extend(
        [
            'config/features=PackedStringArray("4.8", "GL Compatibility")',
            "",
            "[display]",
            "window/size/viewport_width=320",
            "window/size/viewport_height=180",
            "",
            "[physics]",
            "common/physics_ticks_per_second=60",
            "",
            "[rendering]",
            'renderer/rendering_method="gl_compatibility"',
            'renderer/rendering_method.mobile="gl_compatibility"',
            "environment/defaults/default_clear_color=Color(0.08, 0.08, 0.12, 1)",
            "",
        ]
    )
    if autoload:
        lines.extend(["[autoload]", 'State="*res://state.gd"', ""])
    return "\n".join(lines)


def make_world_project(path, main_scene=True, autoload=True):
    path = Path(path)
    path.mkdir(parents=True, exist_ok=True)
    write(path / "project.godot", project_text("res://world.tscn" if main_scene else None, "Probe", autoload))
    write(path / "controller.gd", CONTROLLER)
    write(path / "world.tscn", WORLD)
    write(path / "helper.gd", HELPER)
    write(path / "state.gd", STATE)
    (path / "icon.png").write_bytes(PNG_1X1)
    return path


def make_tick_project(path, main_scene=True):
    path = Path(path)
    path.mkdir(parents=True, exist_ok=True)
    text = project_text("res://tick.tscn" if main_scene else None, "Tick")
    text = text.replace("Color(0.08, 0.08, 0.12, 1)", "Color(0.05, 0.05, 0.05, 1)")
    write(path / "project.godot", text)
    write(path / "tick.gd", TICK)
    write(path / "tick.tscn", TICK_SCENE)
    return path


def make_big_project(path):
    path = Path(path)
    path.mkdir(parents=True, exist_ok=True)
    write(path / "project.godot", project_text(None, "Big"))
    lines = [
        "[gd_scene format=3]",
        "",
        '[ext_resource type="Script" path="res://target.gd" id="1_target"]',
        "",
        '[node name="Root" type="Node2D"]',
    ]
    for index in range(600):
        lines.append(f'[node name="Node{index}" type="Node2D" parent="."]')
        lines.append(f"position = Vector2({index}, 0)")
    lines.extend(
        [
            '[node name="Target" type="Label" parent="Node520"]',
            "position = Vector2(7, 9)",
            'text = "Target"',
            'script = ExtResource("1_target")',
        ]
    )
    write(path / "big.tscn", "\n".join(lines) + "\n")
    write(path / "target.gd", "extends Label\nfunc label() -> String:\n\treturn text\n")
    write(path / "other.tscn", '[gd_scene format=3]\n\n[node name="Other" type="Node2D"]\n')
    return path


def make_identity_project(path):
    path = Path(path)
    path.mkdir(parents=True, exist_ok=True)
    write(
        path / "project.godot",
        project_text("res://world.tscn", "Identity").replace(
            "[display]",
            '[autoload]\nState="*res://state.gd"\n\n[display]',
        ),
    )
    write(path / "state.gd", IDENTITY_STATE)
    write(path / "hero.gd", IDENTITY_HERO)
    write(path / "item.tres", ITEM_RESOURCE)
    write(path / "world.tscn", IDENTITY_SCENE)
    return path


def add_shared_item_to_demo(path):
    path = Path(path)
    write(path / "item.tres", ITEM_RESOURCE)
    write(
        path / "state.gd",
        'extends Node\nconst ITEM = preload("res://item.tres")\n',
    )
    settings = path / "project.godot"
    settings.write_text(
        settings.read_text(encoding="utf-8") + '\n[autoload]\nState="*res://state.gd"\n',
        encoding="utf-8",
    )
    player = path / "player.gd"
    text = player.read_text(encoding="utf-8")
    text = text.replace("extends Node2D\n", "extends Node2D\n@export var item: Resource\n", 1)
    text = text.replace(
        '\tprint("PLAYER_READY")\n',
        '\tprint("PLAYER_READY")\n\tprint("SHARED ", item == State.ITEM)\n',
        1,
    )
    player.write_text(text, encoding="utf-8")
    scene = path / "main.tscn"
    lines = scene.read_text(encoding="utf-8").splitlines()
    for index, line in enumerate(lines):
        if line.startswith("[ext_resource "):
            lines.insert(
                index + 1,
                '[ext_resource type="Resource" path="res://item.tres" id="2_item"]',
            )
            break
    for index, line in enumerate(lines):
        if line.startswith('script = ExtResource("'):
            lines.insert(index + 1, 'item = ExtResource("2_item")')
            break
    scene.write_text("\n".join(lines) + "\n", encoding="utf-8")


def make_ambiguous_project(path):
    path = Path(path)
    path.mkdir(parents=True, exist_ok=True)
    write(path / "project.godot", project_text("res://root.tscn", "Ambiguous"))
    write(
        path / "root.tscn",
        """[gd_scene format=3]

[node name="World" type="Node2D"]

[node name="World" type="Node2D" parent="."]

[node name="Nested" type="Node2D" parent="World"]

[node name="Direct" type="Node2D" parent="."]

[node name="Box" type="Node2D" parent="."]
""",
    )
    return path


def vector_numbers(text):
    return [float(value) for value in re.findall(r"-?\d+(?:\.\d+)?", text)]


class AgentCliTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not SCLK.exists() or not os.access(SCLK, os.X_OK):
            raise AssertionError(f"{SCLK} must exist and be executable")
        candidate = os.environ.get("GODOT_BIN") or "godot"
        cls.godot = shutil.which(candidate)
        if not cls.godot:
            raise unittest.SkipTest("Godot binary not found (set GODOT_BIN or install godot)")
        result = subprocess.run(
            [cls.godot, "--version"], capture_output=True, text=True, encoding="utf-8", check=False
        )
        version = (result.stdout or result.stderr).strip()
        if not version.startswith("4.8."):
            raise unittest.SkipTest(f"Godot 4.8 required, found {version!r}")

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="sclk-agent-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.cli_tmp = self.root / "cli-tmp"
        self.cli_tmp.mkdir()

    def tearDown(self):
        self.assertEqual(
            list(self.cli_tmp.iterdir()), [], "CLI left temporary result directories behind"
        )

    def cli_env(self, extra=None):
        env = os.environ.copy()
        env["TMPDIR"] = str(self.cli_tmp)
        if extra:
            env.update(extra)
        return env

    def run_raw(self, args, cwd=None, env=None, input=None, timeout=180, binary=None):
        return subprocess.run(
            [str(binary or SCLK), *[str(arg) for arg in args]],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=self.cli_env(env),
            cwd=cwd or self.root,
            input=input,
            timeout=timeout,
        )

    def cli(self, *args, ok=True, cwd=None, env=None, input=None, timeout=180, binary=None):
        result = self.run_raw(
            args, cwd=cwd, env=env, input=input, timeout=timeout, binary=binary
        )
        self.assertEqual(
            result.returncode == 0,
            ok,
            f"sclk {' '.join(str(arg) for arg in args)}\nstdout={result.stdout}\nstderr={result.stderr}",
        )
        try:
            data = json.loads(result.stdout)
        except json.JSONDecodeError as error:
            self.fail(f"stdout is not one JSON object: {error}\n{result.stdout!r}\n{result.stderr}")
        self.assertIsInstance(data, dict)
        self.assertIs(data.get("ok"), ok)
        if not ok:
            self.assertIsInstance(data.get("error"), str)
            self.assertTrue(data["error"].strip())
        return data, result

    def text(self, *args, cwd=None, binary=None):
        result = self.run_raw(args, cwd=cwd, binary=binary)
        self.assertEqual(
            result.returncode, 0, f"stdout={result.stdout}\nstderr={result.stderr}"
        )
        self.assertNotIn("Godot Engine", result.stdout)
        return result.stdout

    def guide_eval(self, topic, index=0, *, cwd=None, binary=None, ok=True):
        guide = self.text("guide", topic, cwd=cwd, binary=binary)
        examples = re.findall(r"^sclk (eval [^\n]+) <<'GD'\n(.*?)^GD$", guide, re.M | re.S)
        command, body = examples[index]
        return self.cli(*command.split(), input=body, cwd=cwd, binary=binary, ok=ok)

    def test_help_guides_and_examples_are_self_contained(self):
        help_text = self.text("--help")
        for needle in (
            "Usage: sclk [OPTIONS] <COMMAND>",
            "--offline",
            "sclk example create",
            "sclk inspect",
            "sclk api --project",
            "sclk guide inspect",
            "Not a GUI controller",
            "--editor --script",
            "never filtered",
        ):
            self.assertIn(needle, help_text)
        self.assertNotIn("without loading your game", help_text)
        self.assertNotIn("without running gameplay", help_text)
        self.assertEqual(self.text("guide"), self.text("guide", "start"))
        guide_help = self.text("guide", "--help")
        for topic in (
            "start",
            "api",
            "inspect",
            "capture",
            "import",
            "eval",
            "run",
            "edit",
            "play",
            "export",
            "sdk",
        ):
            self.assertIn(topic, guide_help)
            output = self.text("guide", topic)
            self.assertGreater(len(output), 50)
            self.assertFalse(output.lstrip().startswith("{"), topic)

        inspect_guide = self.text("guide", "inspect")
        for needle in ("'.' is the scene root", "--search", "constructor", "autoloads", "512"):
            self.assertIn(needle, inspect_guide)
        api_guide = self.text("guide", "api")
        for needle in (
            "ClassDB metadata",
            "excludes project",
            "not guaranteed side-effect-free",
            "autoloads",
        ):
            self.assertIn(needle, api_guide)
        play_guide = self.text("guide", "play")
        for needle in (
            "change_scene_to_packed",
            "await scene_changed",
            "play_frame.png",
            "C:/",
            "load_runtime_scene",
        ):
            self.assertIn(needle, play_guide)
        self.assertNotIn("capture original frame.png", play_guide)
        self.assertIn("# BEGIN probe.gd", self.text("guide", "run"))
        self.assertIn("load_runtime_scene", self.text("guide", "eval"))
        self.assertIn("export_presets.cfg", self.text("guide", "export"))
        self.assertIn("load_runtime_scene", self.text("guide", "sdk"))
        self.assertEqual(
            self.text("guide", "sdk").rstrip(),
            (ROOT / "sdk" / "scenelark.gd").read_text(encoding="utf-8").rstrip(),
        )

        inspect_help = self.text("inspect", "--help")
        self.assertIn("'.' means root", inspect_help)
        self.assertIn("root name prefix is optional", inspect_help)
        self.assertNotIn("or  [default", inspect_help)
        api_help = self.text("api", "--help")
        self.assertIn("ClassDB metadata", api_help)
        self.assertIn("--project", api_help)
        self.assertIn("not guaranteed side-effect-free", api_help)
        self.assertNotIn("without loading your game", api_help)
        inspect_help = self.text("inspect", "--help")
        self.assertNotIn("without running gameplay", inspect_help)
        self.assertIn("change_scene_to_packed", self.text("play", "--help"))
        example_help = self.text("example", "--help")
        for name in ("create", "edit", "playtest"):
            self.assertIn(name, example_help)
        self.assertEqual(
            self.text("example", "create").rstrip(),
            (ROOT / "examples" / "create.gd").read_text(encoding="utf-8").rstrip(),
        )
        self.assertEqual(
            self.text("example", "edit").rstrip(),
            (ROOT / "examples" / "edit.gd").read_text(encoding="utf-8").rstrip(),
        )
        playtest = self.text("example", "playtest")
        self.assertEqual(
            playtest.rstrip(),
            (ROOT / "examples" / "playtest.gd").read_text(encoding="utf-8").rstrip(),
        )
        self.assertIn('"Main/Player"', playtest)

    def test_first_scene_from_init_guide(self):
        self.assertIn("sclk guide edit", self.text("init", "--help"))
        self.cli("init", "game")
        missing, _ = self.cli("inspect", "game", ok=False)
        self.assertIn("sclk guide edit", missing["error"])
        self.guide_eval("edit")
        scene, _ = self.cli("inspect", "game")
        self.assertEqual(scene["scene"], "res://main.tscn")
        self.assertEqual(scene["nodes"][0]["name"], "Main")
        self.guide_eval("edit", 1)
        self.guide_eval("edit", ok=False)
        score, _ = self.cli("inspect", "game", "--node", "Score")
        self.assertEqual(score["properties"]["text"], "Score: 0")

    def test_binary_only_offline_start_workflow(self):
        binary = self.root / "bin" / "sclk"
        binary.parent.mkdir()
        shutil.copy2(SCLK, binary)
        binary.chmod(0o755)
        work = self.root / "work"
        work.mkdir()
        status, _ = self.cli("engine", "status", cwd=work, binary=binary)
        self.assertTrue(Path(status["path"]).exists())

        game = work / "game"
        game.mkdir()
        create = self.run_raw(["example", "create"], cwd=work, binary=binary)
        self.assertEqual(create.returncode, 0)
        (work / "create.gd").write_text(create.stdout, encoding="utf-8")
        created, _ = self.cli("run", "game", "create.gd", cwd=work, binary=binary)
        self.assertEqual(created["player_node"], "Main/Player")
        for name in ("project.godot", "main.tscn", "player.gd"):
            self.assertTrue((game / name).is_file(), name)

        hierarchy, _ = self.cli("inspect", "game", cwd=work, binary=binary)
        self.assertFalse(hierarchy["runtime"])
        self.assertIn("Player", [node["path"] for node in hierarchy["nodes"]])
        for node_arg in ("Main/Player", "Player"):
            node, _ = self.cli(
                "inspect", "game", "--node", node_arg, cwd=work, binary=binary
            )
            self.assertEqual(node["node"]["path"], "Player")
            self.assertEqual(vector_numbers(node["properties"]["position"]), [100.0, 180.0])

        backup, _ = self.cli("snapshot", "game", "backup", cwd=work, binary=binary)
        self.assertTrue(Path(backup["output"]).is_dir())
        edit = self.run_raw(["example", "edit"], cwd=work, binary=binary)
        self.assertEqual(edit.returncode, 0)
        (work / "edit.gd").write_text(edit.stdout, encoding="utf-8")
        self.cli("run", "game", "edit.gd", cwd=work, binary=binary)
        edited, _ = self.cli(
            "inspect", "game", "--node", "Player", cwd=work, binary=binary
        )
        self.assertEqual(vector_numbers(edited["properties"]["position"]), [137.0, 180.0])

        capture, _ = self.cli(
            "capture", "game", "frame.png", "--steps", "5", cwd=work, binary=binary
        )
        output = Path(capture["output"])
        self.assertTrue(output.is_absolute())
        self.assertEqual(output, (work / "frame.png").resolve())
        self.assertEqual((capture["width"], capture["height"]), (640, 360))
        with Image.open(output) as image:
            self.assertEqual(image.size, (640, 360))

        restored, _ = self.cli("restore", "backup", "original", cwd=work, binary=binary)
        self.assertTrue(Path(restored["output"]).is_dir())
        original, _ = self.cli(
            "inspect", "original", "--node", "Main/Player", cwd=work, binary=binary
        )
        self.assertEqual(vector_numbers(original["properties"]["position"]), [100.0, 180.0])

        guide = self.run_raw(["guide", "run"], cwd=work, binary=binary)
        self.assertEqual(guide.returncode, 0)
        lines = guide.stdout.splitlines()
        start = lines.index("# BEGIN probe.gd")
        end = lines.index("# END probe.gd")
        self.assertEqual(lines[start + 1], "extends SceneTree")
        (work / "probe.gd").write_text("\n".join(lines[start : end + 1]) + "\n", encoding="utf-8")
        probe, _ = self.cli(
            "run", "original", "probe.gd", "--", "res://main.tscn", cwd=work, binary=binary
        )
        self.assertTrue(probe["exists"])

        edit_result, _ = self.guide_eval("edit", 1, cwd=work, binary=binary)
        self.assertEqual(edit_result["value"], "OK")
        score, _ = self.cli(
            "inspect", "game", "--node", "Score", cwd=work, binary=binary
        )
        self.assertEqual(score["properties"]["text"], "Score: 0")

        play_result, _ = self.guide_eval("play", cwd=work, binary=binary)
        self.assertEqual(play_result["value"]["width"], 640)
        self.assertEqual(play_result["value"]["scene"], "Main")
        self.assertIn("_ready", play_result["value"]["methods"])
        self.assertEqual(play_result["value"]["x"], 160.0)

        script, _ = self.cli(
            "api", "--project", "original", "player.gd", cwd=work, binary=binary
        )
        self.assertEqual(script["path"], "res://player.gd")
        self.assertIn("_ready() -> void", script["methods"])
        imported, _ = self.cli("import", "original", cwd=work, binary=binary)
        self.assertEqual(Path(imported["project"]), (work / "original").resolve())
        self.assertTrue((work / "original" / ".godot").is_dir())

    def test_inspect_paths_fallback_and_errors(self):
        project = make_ambiguous_project(self.root / "ambiguous")
        real, _ = self.cli("inspect", project, "--node", "World/Nested")
        self.assertEqual(real["node"]["path"], "World/Nested")
        child, _ = self.cli("inspect", project, "--node", "World")
        self.assertEqual(child["node"]["path"], "World")
        self.assertEqual(child["node"]["child_count"], 1)
        fallback, _ = self.cli("inspect", project, "--node", "World/Direct")
        self.assertEqual(fallback["node"]["path"], "Direct")
        direct, _ = self.cli("inspect", project, "--node", "Direct")
        self.assertEqual(direct["node"]["path"], "Direct")
        root, _ = self.cli("inspect", project, "--node", ".")
        self.assertEqual(root["node"]["path"], ".")
        self.assertEqual(root["node"]["name"], "World")
        self.assertEqual(root["node"]["child_count"], 3)

        for bad in ("/World", "Box:sub", "Box/../Direct"):
            error, _ = self.cli("inspect", project, "--node", bad, ok=False)
            self.assertTrue(error["error"])
        missing, _ = self.cli("inspect", project, "--node", "Missing", ok=False)
        self.assertIn("node not found: Missing", missing["error"])
        self.assertIn("--search", missing["error"])
        empty_search, _ = self.cli("inspect", project, "--search", "", ok=False)
        self.assertIn("search text must not be empty", empty_search["error"])
        bad_scene, _ = self.cli("inspect", project, "--scene", "res://nope.tscn", ok=False)
        self.assertIn("cannot load scene", bad_scene["error"])
        self.assertIn("sclk api --project", bad_scene["error"])

        single = self.root / "single"
        single.mkdir()
        write(single / "project.godot", project_text(None, "Single"))
        write(single / "only.tscn", '[gd_scene format=3]\n\n[node name="Only" type="Node2D"]\n')
        no_main, _ = self.cli("inspect", single, ok=False)
        self.assertIn("application/run/main_scene is not configured", no_main["error"])
        self.assertIn("--scene res://only.tscn", no_main["error"])
        no_main_capture, _ = self.cli(
            "capture", single, self.root / "single.png", ok=False
        )
        self.assertIn("--scene res://only.tscn", no_main_capture["error"])

        not_project = self.root / "not-project"
        not_project.mkdir()
        write(not_project / "notes.txt", "x")
        bad_project, _ = self.cli("inspect", not_project, ok=False)
        self.assertIn("project", bad_project["error"])

    def test_unfamiliar_project_no_main_scene_and_large_tree(self):
        project = make_big_project(self.root / "big")
        no_main, _ = self.cli("inspect", project, ok=False)
        self.assertIn("application/run/main_scene is not configured", no_main["error"])
        self.assertIn("--scene PATH", no_main["error"])
        self.assertIn("res://big.tscn", no_main["error"])
        self.assertIn("res://other.tscn", no_main["error"])

        listing, _ = self.cli("api", "--project", project)
        self.assertEqual(listing["main_scene"], "")
        self.assertEqual(listing["scenes"], ["res://big.tscn", "res://other.tscn"])
        self.assertEqual([entry["path"] for entry in listing["scripts"]], ["res://target.gd"])
        self.assertFalse(listing["truncated"])

        truncated, _ = self.cli("inspect", project, "--scene", "res://big.tscn")
        self.assertTrue(truncated["truncated"])
        self.assertEqual(len(truncated["nodes"]), 512)
        self.assertIn("--search", truncated["hint"])
        self.assertIn("last:", truncated["hint"])
        self.assertNotIn("Target", [node["name"] for node in truncated["nodes"]])

        found, _ = self.cli(
            "inspect", project, "--scene", "res://big.tscn", "--search", "Target"
        )
        self.assertFalse(found["truncated"])
        self.assertEqual(len(found["matches"]), 1)
        match = found["matches"][0]
        self.assertEqual(match["path"], "Node520/Target")
        self.assertEqual(match["name"], "Target")
        self.assertEqual(match["type"], "Label")
        self.assertEqual(match["script"], "res://target.gd")

        target, _ = self.cli(
            "inspect", project, "--scene", "res://big.tscn", "--node", "Node520/Target"
        )
        self.assertEqual(target["node"]["path"], "Node520/Target")
        self.assertEqual(vector_numbers(target["properties"]["position"]), [7.0, 9.0])
        self.assertEqual(target["properties"]["text"], "Target")

        for query in ("target.gd", "Label"):
            by_meta, _ = self.cli(
                "inspect", project, "--scene", "res://big.tscn", "--search", query
            )
            self.assertIn("Node520/Target", [item["path"] for item in by_meta["matches"]])
        scoped, _ = self.cli(
            "inspect",
            project,
            "--scene",
            "res://big.tscn",
            "--node",
            "Node520",
            "--search",
            "Target",
        )
        self.assertEqual([item["path"] for item in scoped["matches"]], ["Node520/Target"])
        many, _ = self.cli(
            "inspect", project, "--scene", "res://big.tscn", "--search", "Node"
        )
        self.assertTrue(many["truncated"])
        self.assertEqual(len(many["matches"]), 128)
        self.assertIn("Search truncated", many["hint"])
        self.assertIn("refine --search", many["hint"])

        small_capture, _ = self.cli(
            "capture",
            project,
            self.root / "other.png",
            "--scene",
            "res://other.tscn",
            "--steps",
            "0",
        )
        self.assertEqual((small_capture["width"], small_capture["height"]), (320, 180))

    def test_inspect_runtime_vs_off_tree_and_constructor(self):
        project = make_tick_project(self.root / "tick")
        saved, _ = self.cli("inspect", project, "--node", ".")
        self.assertFalse(saved["runtime"])
        self.assertEqual(vector_numbers(saved["properties"]["position"]), [9.0, 0.0])
        self.assertEqual(saved["properties"]["state"], "INIT")
        self.assertIs(saved["properties"]["initialized"], True)
        self.assertEqual(saved["node"]["child_count"], 0)
        saved_tree, _ = self.cli("inspect", project)
        self.assertEqual([node["name"] for node in saved_tree["nodes"]], ["Tick"])

        runtime, _ = self.cli("inspect", project, "--node", ".", "--runtime")
        self.assertTrue(runtime["runtime"])
        self.assertEqual(vector_numbers(runtime["properties"]["position"]), [30.0, 0.0])
        self.assertEqual(runtime["properties"]["state"], "READY")
        self.assertEqual(runtime["node"]["child_count"], 1)
        by_root_name, _ = self.cli("inspect", project, "--node", "Tick", "--runtime")
        self.assertEqual(by_root_name["node"]["path"], ".")
        found, _ = self.cli("inspect", project, "--search", "RuntimeMarker", "--runtime")
        self.assertTrue(found["runtime"])
        self.assertEqual([item["path"] for item in found["matches"]], ["RuntimeMarker"])

        values, _ = self.cli(
            "eval",
            project,
            input="""var err = change_scene_to_packed(sdk.load_scene("res://tick.tscn"))
if err != OK:
    push_error(error_string(err))
    return
await scene_changed
var scene = current_scene
var methods = scene.get_script().get_script_method_list().map(func(m): return String(m.name))
return {"scene": String(scene.name), "x": scene.position.x, "state": scene.state, "bump": scene.bump(), "children": scene.get_child_count(), "methods": methods}
""",
        )
        self.assertEqual(values["value"]["scene"], "Tick")
        self.assertEqual(values["value"]["x"], 30.0)
        self.assertEqual(values["value"]["state"], "READY")
        self.assertEqual(values["value"]["bump"], 11)
        self.assertEqual(values["value"]["children"], 1)
        for method in ("bump", "_ready", "_physics_process"):
            self.assertIn(method, values["value"]["methods"])

        detached, _ = self.cli(
            "eval",
            project,
            input="""var scene = sdk.load_scene("res://tick.tscn").instantiate()
root.add_child(scene)
await process_frame
var current = current_scene
scene.free()
return current == null
""",
        )
        self.assertIs(detached["value"], True)

    def test_eval_triple_strings_mapping_and_failures(self):
        project = make_tick_project(self.root / "evalproj")
        value, _ = self.cli("eval", project, "return 7")
        self.assertEqual(value["value"], 7)
        false_value, _ = self.cli("eval", project, "return false")
        self.assertIs(false_value["value"], False)

        triple, _ = self.cli(
            "eval", project, input='return """\nalpha\nbeta\n"""\n'
        )
        self.assertEqual(triple["value"], "\nalpha\nbeta\n")
        self.assertNotIn("    beta", triple["value"])
        inline, _ = self.cli("eval", project, input='return """alpha\nbeta"""\n')
        self.assertEqual(inline["value"], "alpha\nbeta")
        single, _ = self.cli("eval", project, input="return '''\nalpha\n  beta\n'''\n")
        self.assertEqual(single["value"], "\nalpha\n  beta\n")
        tabs, _ = self.cli("eval", project, input='return """\n\talpha\n\n\tbeta\n"""\n')
        self.assertEqual(tabs["value"], "\n\talpha\n\n\tbeta\n")
        combined, _ = self.cli(
            "eval", project, input='var text = "a # b \\" quote"\n# comment with """\nreturn text\n'
        )
        self.assertEqual(combined["value"], 'a # b " quote')
        after, _ = self.cli("eval", project, input='return """alpha\nbeta""" + "!"\n')
        self.assertEqual(after["value"], "alpha\nbeta!")

        logged, result = self.cli("eval", project, input='print("hello log")\nreturn 7\n')
        self.assertEqual(logged["value"], 7)
        self.assertIn("hello log", result.stderr)

        waited, _ = self.cli(
            "eval", project, input='await sdk.wait_physics_steps(self, 2)\nreturn "waited"\n'
        )
        self.assertEqual(waited["value"], "waited")

        empty, _ = self.cli("eval", project, "", ok=False)
        self.assertIn("expected a GDScript body", empty["error"])

        parse_error, result = self.cli(
            "eval", project, input="var x = 1\nthis is bad\n", ok=False
        )
        self.assertIn("task.gd line 3", parse_error["error"])
        self.assertIn("subtract 2", parse_error["error"])
        self.assertIn("Parse Error", result.stderr)
        lines = [int(match) for match in re.findall(r"task\.gd:(\d+)", result.stderr)]
        self.assertIn(4, lines)

        runtime_error, result = self.cli(
            "eval", project, input="var x = null\nreturn x.foo()\n", ok=False
        )
        self.assertIn("engine error diagnostic", runtime_error["error"])
        self.assertIn("Nonexistent function", result.stderr)
        self.assertIn("task.gd:4", result.stderr)

        pushed, result = self.cli(
            "eval", project, input='push_error("boom")\nreturn false\n', ok=False
        )
        self.assertIn("ERROR: boom", pushed["error"])
        self.assertIn("ERROR: boom", result.stderr)

        unterminated, result = self.cli(
            "eval", project, input='return """alpha\nbeta\n', ok=False
        )
        self.assertIn("Unterminated string", result.stderr)
        self.assertIn("task.gd:3", result.stderr)

        world = make_world_project(self.root / "leak")
        leaked, result = self.cli(
            "eval",
            world,
            input='var scene = sdk.load_scene("res://world.tscn").instantiate()\nreturn scene.get_child_count()\n',
            ok=False,
        )
        self.assertIn("engine error diagnostic", leaked["error"])
        self.assertIn("leaked", result.stderr.lower())

    def test_api_classdb_and_editor_metadata_caveat(self):
        camera, _ = self.cli("api", "Camera3D")
        self.assertEqual(camera["source"], "ClassDB")
        self.assertIn("ClassDB metadata", camera["note"])
        self.assertIn("not guaranteed", camera["note"])
        self.assertIn("excludes project scripts", camera["note"])
        self.assertEqual(camera["parent"], "Node3D")
        self.assertTrue(camera["instantiable"])
        self.assertFalse(camera["inherited"])
        self.assertIn("fov", camera["properties"])
        self.assertIn("get_fov() -> float", camera["methods"])
        self.assertIn("PROJECTION_PERSPECTIVE", camera["constants"])

        inherited, _ = self.cli("api", "Node2D", "--search", "add_child")
        self.assertTrue(inherited["inherited"])
        self.assertIn(
            "add_child(node: Node, force_readable_name: bool = false, internal: Node.InternalMode = 0) -> void",
            inherited["methods"],
        )
        self.assertEqual(inherited["source"], "ClassDB")

        searched, _ = self.cli("api", "--search", "camera")
        self.assertIn("Camera3D", searched["classes"])
        self.assertIn("Camera2D", searched["classes"])
        self.assertEqual(searched["source"], "ClassDB")
        self.assertIn("excludes project scripts", searched["note"])

        editor, _ = self.cli("api", "EditorInterface", "--search", "get_editor")
        self.assertIn("get_editor_scale() -> float", editor["methods"])
        self.assertEqual(editor["source"], "ClassDB")
        self.assertIn("not guaranteed", editor["note"])
        project = make_tick_project(self.root / "editorprobe")
        failed, result = self.cli(
            "eval", project, "return EditorInterface.get_editor_scale()", ok=False
        )
        self.assertIn("engine error diagnostic", failed["error"])
        self.assertIn("Nonexistent function 'get_editor_scale'", result.stderr)

        unknown, _ = self.cli("api", "NoSuchClass", ok=False)
        self.assertIn("Unknown ClassDB class", unknown["error"])
        self.assertIn("sclk api --project", unknown["error"])
        empty_search, _ = self.cli("api", "--search", "", ok=False)
        self.assertIn("search text must not be empty", empty_search["error"])
        non_project, _ = self.cli("api", "--project", self.root / "none", ok=False)
        self.assertIn("project path cannot be resolved", non_project["error"])
        no_manifest = self.root / "no-manifest"
        no_manifest.mkdir()
        missing, _ = self.cli("api", "--project", no_manifest, ok=False)
        self.assertIn("project.godot", missing["error"])

    def test_api_project_scripts_and_truncated_listing(self):
        project = make_world_project(self.root / "scripts")
        listing, _ = self.cli("api", "--project", project)
        self.assertEqual(listing["source"], "project")
        self.assertEqual(listing["main_scene"], "res://world.tscn")
        self.assertEqual(listing["scenes"], ["res://world.tscn"])
        self.assertEqual(listing["autoloads"], {"State": "res://state.gd"})
        self.assertFalse(listing["truncated"])
        entries = {entry["path"]: entry for entry in listing["scripts"]}
        self.assertEqual(
            set(entries), {"res://controller.gd", "res://helper.gd", "res://state.gd"}
        )
        self.assertEqual(entries["res://controller.gd"]["base"], "Node3D")
        self.assertEqual(entries["res://helper.gd"]["class_name"], "PlayHelper")
        self.assertEqual(entries["res://helper.gd"]["base"], "RefCounted")
        self.assertFalse(entries["res://helper.gd"]["tool"])

        found, _ = self.cli("api", "--project", project, "--search", "fire")
        self.assertEqual([entry["path"] for entry in found["scripts"]], ["res://controller.gd"])
        self.assertTrue(found["scripts"][0]["lines"])
        self.assertTrue(all(isinstance(line, int) for line in found["scripts"][0]["lines"]))
        by_class, _ = self.cli("api", "--project", project, "--search", "PlayHelper")
        self.assertEqual([entry["path"] for entry in by_class["scripts"]], ["res://helper.gd"])

        helper, _ = self.cli("api", "--project", project, "helper.gd")
        self.assertEqual(helper["source"], "project")
        self.assertEqual(helper["path"], "res://helper.gd")
        self.assertEqual(helper["class_name"], "PlayHelper")
        self.assertEqual(helper["base"], "RefCounted")
        self.assertFalse(helper["tool"])
        self.assertIn("twice(x: int) -> int", helper["methods"])
        self.assertEqual(helper["constants"], {"OFFSET": 5})
        self.assertEqual(helper["exported"], [])

        by_name, _ = self.cli("api", "--project", project, "PlayHelper")
        self.assertEqual(by_name["path"], "res://helper.gd")
        controller, _ = self.cli("api", "--project", project, "controller.gd")
        self.assertEqual(controller["base"], "Node3D")
        self.assertEqual(controller["properties"]["speed"], "float")
        self.assertEqual(controller["properties"]["state"], "String")
        self.assertEqual(controller["exported"], ["initialized", "label_text", "speed", "state"])
        self.assertEqual(controller["constants"]["MAX_CLICKS"], 3)
        self.assertEqual(controller["constants"]["Mode"], {"IDLE": 0, "RUN": 1})
        self.assertIn("bump() -> int", controller["methods"])
        self.assertIn("_on_fire() -> void", controller["methods"])
        self.assertEqual(controller["signals"], ["fired(count: int) -> void"])

        filtered, _ = self.cli(
            "api", "--project", project, "controller.gd", "--search", "speed"
        )
        self.assertEqual(filtered["properties"], {"speed": "float"})
        self.assertEqual(filtered["exported"], ["speed"])
        self.assertEqual(filtered["methods"], [])
        self.assertEqual(filtered["signals"], [])

        missing, _ = self.cli("api", "--project", project, "Nope", ok=False)
        self.assertIn("Project script not found", missing["error"])
        self.assertIn("sclk api --project", missing["error"])
        not_gd, _ = self.cli("api", "--project", project, "res://world.tscn", ok=False)
        self.assertIn("must be a .gd file", not_gd["error"])

    def test_api_project_search_beyond_limits_and_containment(self):
        project = self.root / "large"
        project.mkdir()
        write(project / "project.godot", project_text(None, "Large"))
        for index in range(270):
            write(project / f"example{index:03d}.gd", f"extends Node\nvar index := {index}\n")
        for index in range(270):
            write(
                project / f"scene{index:03d}.tscn",
                f'[gd_scene format=3]\n\n[node name="Scene{index}" type="Node2D"]\n',
            )
        write(
            project / "target_scene.tscn",
            '[gd_scene format=3]\n\n[node name="SpecialTarget" type="Node2D"]\n',
        )
        write(project / "sub_a" / "dup.gd", "extends Node\n")
        write(project / "sub_b" / "dup.gd", "extends Node\n")

        outside = self.root / "elsewhere.gd"
        write(outside, "extends Node\nvar leaked := true\n")
        (project / "linked.gd").symlink_to(outside)
        outside_dir = self.root / "outside_dir"
        write(outside_dir / "hidden.gd", "extends Node\n")
        (project / "linked_dir").symlink_to(outside_dir, target_is_directory=True)

        listing, _ = self.cli("api", "--project", project)
        self.assertTrue(listing["truncated"])
        self.assertEqual(len(listing["scripts"]), 256)
        self.assertEqual(len(listing["scenes"]), 256)
        self.assertIn("--search", listing["hint"])

        late, _ = self.cli("api", "--project", project, "--search", "example269.gd")
        self.assertEqual([entry["path"] for entry in late["scripts"]], ["res://example269.gd"])
        self.assertFalse(late["truncated"])
        self.assertNotIn("hint", late)
        detail, _ = self.cli("api", "--project", project, "example269.gd")
        self.assertEqual(detail["path"], "res://example269.gd")
        self.assertEqual(detail["properties"]["index"], "int")

        scene_path, _ = self.cli("api", "--project", project, "--search", "scene269.tscn")
        self.assertEqual(scene_path["scenes"], ["res://scene269.tscn"])
        self.assertFalse(scene_path["truncated"])
        self.assertNotIn("hint", scene_path)
        scene_text, _ = self.cli("api", "--project", project, "--search", "SpecialTarget")
        self.assertEqual(scene_text["scenes"], ["res://target_scene.tscn"])
        self.assertFalse(scene_text["truncated"])

        ambiguous, _ = self.cli("api", "--project", project, "dup", ok=False)
        self.assertIn("Ambiguous project script name", ambiguous["error"])
        self.assertIn("sub_a/dup.gd", ambiguous["error"])
        self.assertIn("sub_b/dup.gd", ambiguous["error"])

        for target in (
            "../elsewhere.gd",
            "res://../elsewhere.gd",
            "linked.gd",
            "res://linked.gd",
            "linked_dir/hidden.gd",
        ):
            rejected, _ = self.cli("api", "--project", project, target, ok=False)
            self.assertIn("Project script not found", rejected["error"], target)
        for query in ("linked", "hidden.gd", "elsewhere"):
            found, _ = self.cli("api", "--project", project, "--search", query)
            self.assertEqual(found["scripts"], [], query)

    def test_import_assets_and_global_classes(self):
        project = make_world_project(self.root / "importproj")
        before = {
            name: hashlib.sha256((project / name).read_bytes()).hexdigest()
            for name in ("controller.gd", "world.tscn", "helper.gd")
        }
        imported, _ = self.cli("import", project)
        self.assertEqual(Path(imported["project"]), project.resolve())
        self.assertTrue((project / ".godot").is_dir())
        classes, _ = self.cli("eval", project, "return ProjectSettings.get_global_class_list()")
        self.assertIn(
            {"class": "PlayHelper", "path": "res://helper.gd", "base": "RefCounted"},
            [
                {"class": item["class"], "path": item["path"], "base": item["base"]}
                for item in classes["value"]
            ],
        )
        again, _ = self.cli("import", project)
        self.assertTrue(again["ok"])
        after = {
            name: hashlib.sha256((project / name).read_bytes()).hexdigest()
            for name in ("controller.gd", "world.tscn", "helper.gd")
        }
        self.assertEqual(before, after)

        empty = self.root / "empty-import"
        empty.mkdir()
        missing, _ = self.cli("import", empty, ok=False)
        self.assertIn("import requires project.godot", missing["error"])
        bad_timeout, _ = self.cli("import", project, "--timeout", "0", ok=False)
        self.assertIn("timeout", bad_timeout["error"])

    def test_capture_steps_pixels_and_path_errors(self):
        project = make_tick_project(self.root / "captureproj")
        outputs = {}
        for steps in (0, 1, 7):
            output = self.root / f"frame_{steps}.png"
            data, _ = self.cli(
                "capture", project, output, "--steps", str(steps)
            )
            self.assertEqual(data["scene"], "res://tick.tscn")
            self.assertEqual(data["physics_steps"], steps)
            self.assertEqual((data["width"], data["height"]), (320, 180))
            self.assertEqual(Path(data["output"]), output.resolve())
            self.assertTrue(output.is_file())
            image = Image.open(output).convert("RGB")
            self.assertEqual(image.size, (320, 180))
            reds = [
                x
                for y in range(image.height)
                for x in range(image.width)
                if image.getpixel((x, y)) == (255, 0, 0)
            ]
            self.assertTrue(reds)
            outputs[steps] = min(reds)
        self.assertEqual(outputs, {0: 30, 1: 37, 7: 79})

        existing = self.root / "frame_0.png"
        original = existing.read_bytes()
        reused, _ = self.cli("capture", project, existing, ok=False)
        self.assertIn("already exists", reused["error"])
        self.assertEqual(existing.read_bytes(), original)

        inside, _ = self.cli("capture", project, project / "inside.png", ok=False)
        self.assertIn("outside the project", inside["error"])
        bad_ext, _ = self.cli("capture", project, self.root / "frame.jpg", ok=False)
        self.assertIn("end with .png", bad_ext["error"])
        dotdot, _ = self.cli(
            "capture", project, f"{self.root}/sub/../dotdot.png", ok=False
        )
        self.assertIn("'.' or '..'", dotdot["error"])
        curdir, _ = self.cli("capture", project, f"{self.root}/./curdir.png", ok=False)
        self.assertIn("'.' or '..'", curdir["error"])
        missing_parent, _ = self.cli(
            "capture", project, self.root / "missing" / "frame.png", ok=False
        )
        self.assertIn("does not exist", missing_parent["error"])
        trailing, _ = self.cli("capture", project, f"{self.root}/dir/", ok=False)
        self.assertIn("must name a new .png file", trailing["error"])

        link = self.root / "link.png"
        link.symlink_to(self.root / "target.png")
        symlink, _ = self.cli("capture", project, link, ok=False)
        self.assertIn("symlink", symlink["error"])
        into = self.root / "into"
        into.symlink_to(project, target_is_directory=True)
        escaped, _ = self.cli("capture", project, into / "frame.png", ok=False)
        self.assertIn("outside the project", escaped["error"])
        bad_scene = self.root / "missing-scene.png"
        no_scene, _ = self.cli(
            "capture", project, bad_scene, "--scene", "res://missing.tscn", ok=False
        )
        self.assertIn("cannot load scene", no_scene["error"])
        self.assertFalse(bad_scene.exists())

        relative_dir = self.root / "relative-out"
        relative_dir.mkdir()
        relative, _ = self.cli(
            "capture", project, "relative.png", cwd=relative_dir
        )
        self.assertEqual(Path(relative["output"]), (relative_dir / "relative.png").resolve())

    def test_3d_inspect_save_reload_and_capture(self):
        project = make_world_project(self.root / "worldproj")
        hierarchy, _ = self.cli("inspect", project)
        self.assertFalse(hierarchy["truncated"])
        nodes = {node["path"]: node for node in hierarchy["nodes"]}
        self.assertEqual(nodes["."]["type"], "Node3D")
        self.assertEqual(nodes["."]["script"], "res://controller.gd")
        self.assertEqual(nodes["Camera"]["type"], "Camera3D")
        self.assertEqual(nodes["Box"]["type"], "MeshInstance3D")
        self.assertEqual(nodes["Light"]["type"], "DirectionalLight3D")
        self.assertEqual(nodes["Hud/Button"]["type"], "Button")

        box, _ = self.cli("inspect", project, "--node", "Main/Box")
        self.assertEqual(box["node"]["path"], "Box")
        self.assertEqual(vector_numbers(box["properties"]["position"]), [0.0, 0.0, 0.0])
        self.assertIn("res://world.tscn::", box["properties"]["mesh"])
        root, _ = self.cli("inspect", project, "--node", "Main")
        self.assertEqual(root["properties"]["speed"], 4.0)
        self.assertEqual(root["properties"]["state"], "INIT")
        self.assertIs(root["properties"]["initialized"], True)

        frame = self.root / "world.png"
        captured, _ = self.cli("capture", project, frame)
        self.assertEqual((captured["width"], captured["height"]), (320, 180))
        image = Image.open(frame).convert("RGB")
        colors = set(image.getdata())
        self.assertGreater(len(colors), 10)

        edited, _ = self.cli(
            "eval",
            project,
            input="""var scene = sdk.load_scene("res://world.tscn").instantiate(PackedScene.GEN_EDIT_STATE_MAIN)
var box = scene.get_node("Box") as Node3D
box.position = Vector3(1.5, 0, 0)
var label = Label.new()
label.name = "Score"
label.text = "Score: 0"
scene.get_node("Hud").add_child(label)
label.owner = scene
var err = sdk.save_scene(scene, "res://world.tscn")
scene.free()
if err != OK:
    push_error(error_string(err))
return error_string(err)
""",
        )
        self.assertEqual(edited["value"], "OK")
        saved_box, _ = self.cli("inspect", project, "--node", "Box")
        self.assertEqual(vector_numbers(saved_box["properties"]["position"]), [1.5, 0.0, 0.0])
        saved_label, _ = self.cli("inspect", project, "--node", "Hud/Score")
        self.assertEqual(saved_label["properties"]["text"], "Score: 0")
        self.assertIn('name="Score"', (project / "world.tscn").read_text(encoding="utf-8"))

        reloaded, _ = self.cli(
            "eval",
            project,
            input="""var err = change_scene_to_packed(sdk.load_scene("res://world.tscn"))
if err != OK:
    push_error(error_string(err))
    return
await scene_changed
var scene = current_scene
var box = scene.get_node("Box") as Node3D
return {"scene": String(scene.name), "x": box.position.x, "label": scene.get_node("Hud/Score").text}
""",
        )
        self.assertEqual(reloaded["value"], {"scene": "Main", "x": 1.5, "label": "Score: 0"})

    def test_runtime_shared_resources_match_native_and_playtest(self):
        project = make_identity_project(self.root / "identity")
        native = subprocess.run(
            [self.godot, "--headless", "--path", str(project), "--quit-after", "3"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=60,
        )
        self.assertEqual(native.returncode, 0, native.stderr)
        self.assertIn("READY (1.0, 1.0)", native.stdout + native.stderr)

        inspected, inspect_result = self.cli(
            "inspect", project, "--runtime", "--node", "."
        )
        self.assertTrue(inspected["runtime"])
        self.assertEqual(vector_numbers(inspected["properties"]["position"]), [1.0, 1.0])
        self.assertIn("READY (1.0, 1.0)", inspect_result.stderr)

        frame = self.root / "identity.png"
        _, capture_result = self.cli("capture", project, frame)
        self.assertTrue(frame.is_file())
        self.assertIn("READY (1.0, 1.0)", capture_result.stderr)

        runtime_eval, _ = self.cli(
            "eval",
            project,
            input="""var err = change_scene_to_packed(sdk.load_runtime_scene("res://world.tscn"))
if err != OK:
    push_error(error_string(err))
    return
await scene_changed
return [current_scene.position.x, current_scene.position.y]
""",
        )
        self.assertEqual(runtime_eval["value"], [1.0, 1.0])
        deep_eval, _ = self.cli(
            "eval",
            project,
            input="""var err = change_scene_to_packed(sdk.load_scene("res://world.tscn"))
if err != OK:
    push_error(error_string(err))
    return
await scene_changed
return [current_scene.position.x, current_scene.position.y]
""",
        )
        self.assertEqual(deep_eval["value"], [1.0, 0.0])

        demo = self.root / "original"
        demo.mkdir()
        self.cli("run", demo, ROOT / "examples" / "create.gd")
        add_shared_item_to_demo(demo)
        direct_demo = subprocess.run(
            [self.godot, "--headless", "--path", str(demo), "--quit-after", "3"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=60,
        )
        self.assertEqual(direct_demo.returncode, 0, direct_demo.stderr)
        self.assertIn("SHARED true", direct_demo.stdout + direct_demo.stderr)

        out = self.root / "playtest-out"
        played, played_result = self.cli(
            "play", demo, ROOT / "examples" / "playtest.gd", "--", out, "right"
        )
        self.assertEqual(played["player_node"], "Main/Player")
        self.assertIn("SHARED true", played_result.stderr)
        self.assertNotIn("SHARED false", played_result.stderr)

        guided, guided_result = self.guide_eval("play")
        self.assertEqual(guided["value"]["x"], 160.0)
        self.assertIn("SHARED true", guided_result.stderr)

    def test_click_updates_input_polling_once_and_releases(self):
        project = make_tick_project(self.root / "clickproj")
        clicked, _ = self.cli(
            "eval",
            project,
            "--render",
            input="""var button := Button.new()
button.position = Vector2(20, 20)
button.size = Vector2(120, 60)
button.text = "Probe"
root.add_child(button)
InputMap.add_action("probe")
var action_event := InputEventMouseButton.new()
action_event.button_index = MOUSE_BUTTON_LEFT
InputMap.action_add_event("probe", action_event)
var records := []
var signals := []
button.gui_input.connect(func(event):
\tif event is InputEventMouseButton:
\t\trecords.append([event.pressed, Input.is_mouse_button_pressed(MOUSE_BUTTON_LEFT), Input.is_action_pressed("probe")])
)
button.pressed.connect(func(): signals.append("pressed"))
await process_frame
await process_frame
await sdk.click(self, Vector2(80, 50))
await process_frame
return {
\t"records": records,
\t"signals": signals,
\t"after_pressed": Input.is_mouse_button_pressed(MOUSE_BUTTON_LEFT),
\t"after_action": Input.is_action_pressed("probe"),
}
""",
        )
        self.assertEqual(
            clicked["value"],
            {
                "records": [[True, True, True], [False, False, False]],
                "signals": ["pressed"],
                "after_pressed": False,
                "after_action": False,
            },
        )

    def test_play_keyboard_mouse_ui_and_screenshot(self):
        project = make_world_project(self.root / "playproj")
        script = self.root / "play.gd"
        write(
            script,
            """extends SceneTree

func _initialize() -> void:
\tvar sdk = load(OS.get_environment("SCLK_SDK"))
\tvar err = change_scene_to_packed(sdk.load_scene("res://world.tscn"))
\tif err != OK:
\t\tsdk.fail(self, "change_scene failed: " + error_string(err))
\t\treturn
\tawait scene_changed
\tvar world = current_scene
\tif world == null:
\t\tsdk.fail(self, "current_scene was not set")
\t\treturn
\tvar button = world.get_node("Hud/Button")
\tvar methods = world.get_script().get_script_method_list().map(func(m): return String(m.name))
\tvar start = world.position.x
\tsdk.press_key(KEY_RIGHT)
\tawait sdk.wait_physics_steps(self, 30)
\tsdk.release_key(KEY_RIGHT)
\tvar moved = world.position.x
\tawait sdk.wait_physics_steps(self, 5)
\tvar stopped = world.position.x
\tvar released = not Input.is_action_pressed("ui_right")
\tawait sdk.click(self, button.get_global_rect().get_center())
\tawait process_frame
\tvar image = await sdk.capture_image(self)
\tif image == null:
\t\tsdk.fail(self, "cannot capture image")
\t\treturn
\tsdk.succeed(self, {
\t\t"scene": String(current_scene.name), "methods": methods,
\t\t"start": start, "moved": moved, "stopped": stopped, "released": released,
\t\t"clicks": world.clicks, "bump": world.bump(),
\t\t"size": [image.get_width(), image.get_height()],
\t})
""",
        )
        data, result = self.cli("play", project, script)
        self.assertEqual(data["scene"], "Main")
        for method in ("_ready", "_physics_process", "_on_fire", "bump"):
            self.assertIn(method, data["methods"])
        self.assertEqual(data["start"], 30.0)
        self.assertEqual(data["moved"], 150.0)
        self.assertEqual(data["stopped"], 150.0)
        self.assertTrue(data["released"])
        self.assertEqual(data["clicks"], 1)
        self.assertEqual(data["bump"], 11)
        self.assertEqual(data["size"], [320, 180])
        self.assertIn("OpenGL", result.stderr)

    def test_negative_public_errors_and_stdout_protocol(self):
        project = make_world_project(self.root / "negproj")
        inside = project / "inside.gd"
        write(inside, "extends SceneTree\n")
        rejected, _ = self.cli("run", project, inside, ok=False)
        self.assertIn("outside the project", rejected["error"])
        self.assertFalse((project / ".godot").exists())

        missing_project, _ = self.cli("inspect", self.root / "absent", ok=False)
        self.assertIn("project path cannot be resolved", missing_project["error"])
        usage = self.run_raw(["api"])
        self.assertNotEqual(usage.returncode, 0)
        payload = json.loads(usage.stdout)
        self.assertIs(payload["ok"], False)
        self.assertIn("required arguments", payload["error"])
        bad_topic = self.run_raw(["guide", "nope"])
        self.assertNotEqual(bad_topic.returncode, 0)
        self.assertIs(json.loads(bad_topic.stdout)["ok"], False)

        missing_main = self.root / "missing-main"
        missing_main.mkdir()
        write(missing_main / "project.godot", project_text(None, "NoMain"))
        no_scene, _ = self.cli("inspect", missing_main, ok=False)
        self.assertIn("no .tscn or .scn files found", no_scene["error"])
        self.assertIn("sclk guide edit", no_scene["error"])

        timeout, _ = self.cli(
            "eval", project, "--timeout", "0.5", "while true: pass", ok=False
        )
        self.assertIn("timed out after 0.5s", timeout["error"])


if __name__ == "__main__":
    unittest.main()
