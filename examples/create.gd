extends SceneTree
## Scenelark PoC example: builds the standalone "Moonlit Clover Meadow" game in an
## existing empty project directory. Run with:
##   godot --headless --path . --script /abs/path/to/examples/create.gd
## The outcome is written as one JSON object to the new file named by the
## SCLK_RESULT environment variable. Non-empty directories are never overwritten,
## and completed files are left in place when a later step fails.

const RESULT_ENV := "SCLK_RESULT"
const PROJECT_FILE_PATH := "res://project.godot"
const MAIN_SCENE_PATH := "res://main.tscn"
const PLAYER_SCRIPT_PATH := "res://player.gd"
const EXPECTED_PROJECT_FILES := ["main.tscn", "player.gd", "project.godot"]
const START_POSITION := Vector2(100, 180)
const STEP_PIXELS := 2
const VIEWPORT_SIZE := Vector2i(640, 360)
const BODY_COLOR_HTML := "#ff5a36"
const BODY_PIXEL_AREA := 320

const PROJECT_SETTINGS_TEXT := """; Engine configuration file.

config_version=5

[application]

config/name="Moonlit Clover Meadow"
run/main_scene="res://main.tscn"
config/features=PackedStringArray("4.8", "GL Compatibility")
boot_splash/show_image=false
boot_splash/bg_color=Color(0.054902, 0.078431, 0.211765, 1)

[display]

window/size/viewport_width=640
window/size/viewport_height=360
window/size/resizable=false
window/stretch/mode="viewport"
window/stretch/aspect="keep"

[physics]

common/physics_ticks_per_second=60

[rendering]

renderer/rendering_method="gl_compatibility"
renderer/rendering_method.mobile="gl_compatibility"
textures/canvas_textures/default_texture_filter=0
environment/defaults/default_clear_color=Color(0.054902, 0.078431, 0.211765, 1)
"""

const PLAYER_SCRIPT_TEXT := """extends Node2D

const STEP_PIXELS := 2.0
const BODY_COLOR := Color("#ff5a36")
const ACCENT_COLOR := Color("#b22a4a")
const INK_COLOR := Color("#2a1633")
const CREAM_COLOR := Color("#ffe2b0")
const GLINT_COLOR := Color("#fff6e6")
const BLUSH_COLOR := Color("#ff9d7a")

func _ready() -> void:
	print("PLAYER_READY")

func _physics_process(_delta: float) -> void:
	position.x += Input.get_axis("ui_left", "ui_right") * STEP_PIXELS

func _draw() -> void:
	# tail
	draw_rect(Rect2(10, 2, 8, 10), ACCENT_COLOR)
	draw_rect(Rect2(14, -4, 8, 10), ACCENT_COLOR)
	draw_rect(Rect2(18, -8, 4, 6), CREAM_COLOR)
	# feet
	draw_rect(Rect2(-9, 12, 6, 4), INK_COLOR)
	draw_rect(Rect2(3, 12, 6, 4), INK_COLOR)
	# ears
	draw_rect(Rect2(-11, -16, 6, 8), ACCENT_COLOR)
	draw_rect(Rect2(-11, -20, 4, 4), ACCENT_COLOR)
	draw_rect(Rect2(5, -16, 6, 8), ACCENT_COLOR)
	draw_rect(Rect2(7, -20, 4, 4), ACCENT_COLOR)
	# body: the visible BODY_COLOR pixels are 320 px with their centroid at the node origin
	draw_rect(Rect2(-8, -8, 16, 16), BODY_COLOR)
	draw_rect(Rect2(-12, -4, 4, 8), BODY_COLOR)
	draw_rect(Rect2(8, -4, 4, 8), BODY_COLOR)
	draw_rect(Rect2(-4, -14, 8, 6), BODY_COLOR)
	draw_rect(Rect2(-4, 8, 8, 8), BODY_COLOR)
	# belly
	draw_rect(Rect2(-4, 4, 8, 6), CREAM_COLOR)
	# eyes
	draw_rect(Rect2(-8, -6, 4, 6), INK_COLOR)
	draw_rect(Rect2(4, -6, 4, 6), INK_COLOR)
	draw_rect(Rect2(-8, -6, 2, 2), GLINT_COLOR)
	draw_rect(Rect2(4, -6, 2, 2), GLINT_COLOR)
	# mouth and cheeks
	draw_rect(Rect2(-2, 2, 4, 2), INK_COLOR)
	draw_rect(Rect2(-10, 2, 2, 2), BLUSH_COLOR)
	draw_rect(Rect2(8, 2, 2, 2), BLUSH_COLOR)
"""

const SKY_BANDS := [
	[0, 32, "#0e1436"],
	[32, 32, "#141d48"],
	[64, 32, "#1b285c"],
	[96, 32, "#243472"],
	[128, 32, "#2e4188"],
	[160, 32, "#3a4f9e"],
]

const SMALL_STARS := [
	[24, 18, "#b9c6ff"],
	[68, 44, "#b9c6ff"],
	[150, 58, "#e6ecff"],
	[196, 30, "#b9c6ff"],
	[238, 74, "#b9c6ff"],
	[318, 96, "#b9c6ff"],
	[356, 48, "#e6ecff"],
	[430, 84, "#b9c6ff"],
	[466, 120, "#b9c6ff"],
	[480, 26, "#b9c6ff"],
	[70, 100, "#b9c6ff"],
	[170, 112, "#b9c6ff"],
	[250, 118, "#b9c6ff"],
	[20, 78, "#e6ecff"],
	[408, 104, "#b9c6ff"],
	[600, 20, "#b9c6ff"],
	[624, 108, "#e6ecff"],
	[590, 140, "#ffe9b0"],
	[140, 20, "#ffe9b0"],
	[448, 58, "#ffe9b0"],
]

const SPARKLE_STARS := [
	[112, 14, "#e6ecff"],
	[284, 22, "#ffe9b0"],
	[402, 18, "#e6ecff"],
	[12, 118, "#b9c6ff"],
]

const CLOUD_RECTS := [
	[0, 368, 112, 72, 8, "#34478e"],
	[0, 360, 120, 92, 8, "#34478e"],
	[0, 384, 104, 40, 8, "#34478e"],
	[1, 128, 132, 64, 8, "#4256a2"],
	[1, 120, 140, 84, 8, "#4256a2"],
	[1, 144, 124, 32, 8, "#4256a2"],
]

const MOON_HALO := [532, 64, 42, 4, "#27387c"]
const MOON_DISC := [532, 64, 30, 4, "#f3e6b8"]
const MOON_CRATERS := [
	[522, 54, 6, 2, "#e0cd98"],
	[544, 72, 8, 4, "#e0cd98"],
	[526, 80, 4, 2, "#e0cd98"],
]

const FAR_RANGE := [
	Vector2(0, 156), Vector2(44, 138), Vector2(92, 150), Vector2(148, 124),
	Vector2(196, 144), Vector2(252, 132), Vector2(300, 148), Vector2(352, 118),
	Vector2(408, 140), Vector2(458, 128), Vector2(512, 146), Vector2(566, 122),
	Vector2(612, 138), Vector2(640, 130), Vector2(640, 210), Vector2(0, 210),
]

const NEAR_RANGE := [
	Vector2(0, 172), Vector2(60, 158), Vector2(120, 168), Vector2(184, 150),
	Vector2(244, 164), Vector2(312, 156), Vector2(376, 170), Vector2(436, 152),
	Vector2(500, 166), Vector2(556, 158), Vector2(612, 170), Vector2(640, 162),
	Vector2(640, 210), Vector2(0, 210),
]

const FAR_HILL_TOPS := [182, 178, 174, 170, 168, 170, 174, 178, 180, 176, 172, 168, 166, 170, 176, 182]
const NEAR_HILL_TOPS := [188, 184, 180, 176, 174, 176, 180, 184, 188, 186, 182, 178, 176, 178, 184, 188]

const PINES := [[56, 182], [244, 180], [372, 180], [596, 180]]
const PINE_CANOPY := [
	Vector2(0, -46), Vector2(4, -46), Vector2(4, -40), Vector2(8, -40),
	Vector2(8, -32), Vector2(12, -32), Vector2(12, -22), Vector2(16, -22),
	Vector2(16, -10), Vector2(20, -10), Vector2(20, -2), Vector2(-20, -2),
	Vector2(-20, -10), Vector2(-16, -10), Vector2(-16, -22), Vector2(-12, -22),
	Vector2(-12, -32), Vector2(-8, -32), Vector2(-8, -40), Vector2(-4, -40),
	Vector2(-4, -46),
]

const MEADOW_BANDS := [
	[0, 192, 640, 4, "#248470"],
	[0, 196, 640, 8, "#1c7064"],
	[0, 204, 640, 60, "#165a55"],
	[0, 264, 640, 56, "#134e4f"],
	[0, 320, 640, 40, "#0f4248"],
]

const TUFTS := [
	[16, 194, 8, "#2f9c80"],
	[136, 194, 10, "#2f9c80"],
	[172, 194, 6, "#248470"],
	[208, 194, 10, "#2f9c80"],
	[296, 194, 8, "#248470"],
	[330, 194, 10, "#2f9c80"],
	[416, 194, 6, "#248470"],
	[452, 194, 10, "#2f9c80"],
	[500, 194, 8, "#2f9c80"],
	[548, 194, 10, "#248470"],
	[600, 194, 8, "#2f9c80"],
	[626, 194, 6, "#2f9c80"],
	[58, 306, 8, "#1c6e64"],
	[122, 336, 6, "#1c6e64"],
	[204, 274, 8, "#1c6e64"],
	[262, 316, 6, "#1c6e64"],
	[330, 292, 8, "#1c6e64"],
	[390, 340, 6, "#1c6e64"],
	[462, 286, 8, "#1c6e64"],
	[522, 322, 6, "#1c6e64"],
	[582, 278, 8, "#1c6e64"],
	[612, 344, 6, "#1c6e64"],
]

const FLOWERS := [
	[84, 302, "#ff8fb8"],
	[154, 252, "#eef2ff"],
	[226, 324, "#c9a7ff"],
	[306, 266, "#ff8fb8"],
	[356, 332, "#eef2ff"],
	[436, 302, "#c9a7ff"],
	[492, 254, "#ff8fb8"],
	[556, 338, "#eef2ff"],
	[606, 298, "#ff8fb8"],
]

const MUSHROOMS := [[184, 296], [566, 262]]

const FIREFLIES := [
	[30, 150], [126, 132], [206, 158], [276, 146], [330, 168], [404, 142],
	[476, 160], [588, 152], [150, 226], [540, 214], [24, 196],
]


func _initialize() -> void:
	var result_path := OS.get_environment(RESULT_ENV)
	var project_dir := _normalized_project_dir()
	var path_error := _validate_result_path(result_path, project_dir)
	if not path_error.is_empty():
		printerr("SCLK_CREATE_FAILED: " + path_error)
		quit(1)
		return
	var failure := _create_game(project_dir)
	if not failure.is_empty():
		printerr("SCLK_CREATE_FAILED: " + failure)
		_write_new_file(result_path, JSON.stringify({"ok": false, "error": failure}))
		quit(1)
		return
	var result := {
		"ok": true,
		"engine_version": str(Engine.get_version_info().get("string", "unknown")),
		"project_dir": project_dir,
		"files": EXPECTED_PROJECT_FILES,
		"main_scene": MAIN_SCENE_PATH,
		"player_node": "Main/Player",
		"player_script": PLAYER_SCRIPT_PATH,
		"player_start": [int(START_POSITION.x), int(START_POSITION.y)],
		"step_pixels": STEP_PIXELS,
		"physics_ticks_per_second": 60,
		"viewport": [VIEWPORT_SIZE.x, VIEWPORT_SIZE.y],
		"ready_marker": "PLAYER_READY",
		"character": {
			"body_color": BODY_COLOR_HTML,
			"body_pixel_area": BODY_PIXEL_AREA,
			"center": [int(START_POSITION.x), int(START_POSITION.y)],
		},
	}
	var result_error := _write_new_file(result_path, JSON.stringify(result))
	if not result_error.is_empty():
		printerr("SCLK_CREATE_FAILED: " + result_error)
		quit(1)
		return
	quit(0)


func _normalized_project_dir() -> String:
	var project_dir := ProjectSettings.globalize_path("res://").simplify_path()
	while project_dir.length() > 1 and project_dir.ends_with("/"):
		project_dir = project_dir.left(project_dir.length() - 1)
	return project_dir


func _validate_result_path(path: String, project_dir: String) -> String:
	if path.is_empty():
		return "SCLK_RESULT is not set"
	if not path.is_absolute_path():
		return "SCLK_RESULT must be an absolute path: " + path
	var normalized := path.simplify_path()
	if normalized == project_dir or normalized.begins_with(project_dir + "/"):
		return "SCLK_RESULT must be outside the project directory: " + path
	if FileAccess.file_exists(path) or DirAccess.dir_exists_absolute(path):
		return "SCLK_RESULT must not exist yet: " + path
	if not DirAccess.dir_exists_absolute(path.get_base_dir()):
		return "SCLK_RESULT parent directory does not exist: " + path.get_base_dir()
	return ""


func _create_game(project_dir: String) -> String:
	if not Engine.print_error_messages:
		return "Engine.print_error_messages is disabled; error diagnostics cannot be trusted"
	var entries := _project_entries(project_dir)
	if not entries.is_empty():
		return "project directory is not empty (found %s): %s" % [entries[0], project_dir]
	var write_error := _write_new_file(PROJECT_FILE_PATH, PROJECT_SETTINGS_TEXT)
	if not write_error.is_empty():
		return "project.godot: " + write_error
	write_error = _write_new_file(PLAYER_SCRIPT_PATH, PLAYER_SCRIPT_TEXT)
	if not write_error.is_empty():
		return "player.gd: " + write_error
	var player_script := load(PLAYER_SCRIPT_PATH) as GDScript
	if player_script == null:
		return "cannot load res://player.gd as a GDScript"
	var main := Node2D.new()
	main.name = "Main"
	var backdrop := _add_group(main, "Backdrop", main)
	_build_backdrop(backdrop, main)
	var player := Node2D.new()
	player.name = "Player"
	player.position = START_POSITION
	player.set_script(player_script)
	main.add_child(player)
	player.owner = main
	var owner_error := _check_owners(main, main, "")
	if not owner_error.is_empty():
		main.free()
		return owner_error
	var packed := PackedScene.new()
	var pack_error := packed.pack(main)
	if pack_error != OK:
		main.free()
		return "PackedScene.pack failed: %s" % error_string(pack_error)
	var save_error := ResourceSaver.save(packed, MAIN_SCENE_PATH)
	main.free()
	if save_error != OK:
		return "ResourceSaver.save failed: %s" % error_string(save_error)
	var reload_error := _verify_saved_project(project_dir)
	if not reload_error.is_empty():
		return reload_error
	if not Engine.print_error_messages:
		return "Engine.print_error_messages became disabled during creation"
	return ""


func _write_new_file(path: String, text: String) -> String:
	if FileAccess.file_exists(path):
		return "refusing to overwrite existing file " + path
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		return "cannot open %s for writing: %s" % [path, error_string(FileAccess.get_open_error())]
	var stored: bool = file.store_string(text)
	file.flush()
	var write_error := file.get_error()
	file.close()
	if not stored:
		return "short write to " + path
	if write_error != OK:
		return "write failed on %s: %s" % [path, error_string(write_error)]
	var check := FileAccess.open(path, FileAccess.READ)
	if check == null:
		return "cannot reopen %s for verification: %s" % [path, error_string(FileAccess.get_open_error())]
	var written := check.get_as_text()
	check.close()
	if written != text:
		return "content mismatch after writing " + path
	return ""


func _project_entries(project_dir: String) -> Array:
	var entries := []
	var dir := DirAccess.open(project_dir)
	if dir == null:
		return entries
	dir.include_hidden = true
	for file_name in dir.get_files():
		entries.append(file_name)
	for dir_name in dir.get_directories():
		entries.append(dir_name + "/")
	entries.sort()
	return entries


func _check_owners(node: Node, root: Node, path: String) -> String:
	for child in node.get_children():
		var child_path := String(child.name) if path.is_empty() else path + "/" + String(child.name)
		if child.owner != root:
			return "node %s has no owner set to the scene root" % child_path
		var nested := _check_owners(child, root, child_path)
		if not nested.is_empty():
			return nested
	return ""


func _scripted_nodes(node: Node, path: String, found: Array) -> void:
	for child in node.get_children():
		var child_path := String(child.name) if path.is_empty() else path + "/" + String(child.name)
		if child.get_script() != null:
			found.append(child_path)
		_scripted_nodes(child, child_path, found)


func _verify_saved_project(project_dir: String) -> String:
	var entries := _project_entries(project_dir)
	if entries != EXPECTED_PROJECT_FILES:
		return "unexpected project directory contents %s, expected %s" % [entries, EXPECTED_PROJECT_FILES]
	var scene_file := FileAccess.open(MAIN_SCENE_PATH, FileAccess.READ)
	if scene_file == null:
		return "cannot open res://main.tscn after saving"
	var scene_size := scene_file.get_length()
	scene_file.close()
	if scene_size <= 0:
		return "res://main.tscn is empty"
	var reloaded := ResourceLoader.load(MAIN_SCENE_PATH, "", ResourceLoader.CACHE_MODE_IGNORE) as PackedScene
	if reloaded == null:
		return "cannot reload res://main.tscn as a PackedScene"
	var instance := reloaded.instantiate()
	if instance == null:
		return "reloaded res://main.tscn could not be instantiated"
	var reload_error := _check_reloaded_scene(instance)
	instance.free()
	return reload_error


func _check_reloaded_scene(instance: Node) -> String:
	if String(instance.name) != "Main":
		return "reloaded scene root is %s, expected Main" % instance.name
	var player := instance.get_node_or_null("Player") as Node2D
	if player == null:
		return "reloaded scene is missing Main/Player"
	if player.owner != instance:
		return "reloaded Main/Player owner is not Main"
	if player.position != START_POSITION:
		return "reloaded Main/Player position is %s, expected %s" % [player.position, START_POSITION]
	var script := player.get_script() as Script
	if script == null or script.resource_path != PLAYER_SCRIPT_PATH:
		return "reloaded Main/Player script is not res://player.gd"
	var backdrop := instance.get_node_or_null("Backdrop")
	if backdrop == null or backdrop.get_child_count() == 0:
		return "reloaded scene is missing the static Backdrop"
	var scripted := []
	_scripted_nodes(instance, "Main", scripted)
	if scripted != ["Main/Player"]:
		return "reloaded scene scripts are %s, expected only Main/Player" % [scripted]
	return ""


func _build_backdrop(backdrop: Node2D, root: Node) -> void:
	var sky := _add_group(backdrop, "Sky", root)
	for i in SKY_BANDS.size():
		var band: Array = SKY_BANDS[i]
		_add_rect(sky, "Sky%d" % i, 0, band[0], VIEWPORT_SIZE.x, band[1], Color(band[2]), root)

	var stars := _add_group(backdrop, "Stars", root)
	for i in SMALL_STARS.size():
		var star: Array = SMALL_STARS[i]
		_add_rect(stars, "Star%d" % i, star[0], star[1], 2, 2, Color(star[2]), root)
	for i in SPARKLE_STARS.size():
		var sparkle: Array = SPARKLE_STARS[i]
		_add_poly(stars, "Sparkle%d" % i, _sparkle_points(sparkle[0], sparkle[1]), Color(sparkle[2]), root)

	var clouds := _add_group(backdrop, "Clouds", root)
	for i in CLOUD_RECTS.size():
		var cloud: Array = CLOUD_RECTS[i]
		_add_rect(clouds, "Cloud%d_%d" % [cloud[0], i], cloud[1], cloud[2], cloud[3], cloud[4], Color(cloud[5]), root)

	var moon := _add_group(backdrop, "Moon", root)
	_add_disc(moon, "MoonHalo", MOON_HALO, root)
	_add_disc(moon, "MoonDisc", MOON_DISC, root)
	for i in MOON_CRATERS.size():
		_add_disc(moon, "Crater%d" % i, MOON_CRATERS[i], root)

	var mountains := _add_group(backdrop, "Mountains", root)
	_add_poly(mountains, "FarRange", FAR_RANGE, Color("#2a3a7e"), root)
	_add_poly(mountains, "NearRange", NEAR_RANGE, Color("#202c66"), root)

	var hills := _add_group(backdrop, "Hills", root)
	_add_poly(hills, "FarHill", _hill_points(FAR_HILL_TOPS, 40, 220), Color("#1d4d6a"), root)
	_add_poly(hills, "NearHill", _hill_points(NEAR_HILL_TOPS, 40, 220), Color("#19435f"), root)

	var pines := _add_group(backdrop, "Pines", root)
	for i in PINES.size():
		var pine: Array = PINES[i]
		var offset := Vector2(pine[0], pine[1])
		var canopy := []
		for point in PINE_CANOPY:
			canopy.append(point + offset)
		_add_poly(pines, "Pine%dCanopy" % i, canopy, Color("#0f3a4a"), root)
		_add_rect(pines, "Pine%dTrunk" % i, pine[0] - 2, pine[1] - 2, 4, 8, Color("#0b2a36"), root)

	var meadow := _add_group(backdrop, "Meadow", root)
	for i in MEADOW_BANDS.size():
		var band: Array = MEADOW_BANDS[i]
		_add_rect(meadow, "MeadowBand%d" % i, band[0], band[1], band[2], band[3], Color(band[4]), root)

	var details := _add_group(backdrop, "Details", root)
	for i in TUFTS.size():
		var tuft: Array = TUFTS[i]
		_add_poly(details, "Tuft%d" % i, _tuft_points(tuft[0], tuft[1], tuft[2]), Color(tuft[3]), root)
	for i in FLOWERS.size():
		var flower: Array = FLOWERS[i]
		var fx: int = flower[0]
		var fy: int = flower[1]
		_add_rect(details, "Flower%dStem" % i, fx, fy - 8, 2, 8, Color("#2f9c80"), root)
		_add_rect(details, "Flower%dBloomLow" % i, fx - 3, fy - 12, 8, 4, Color(flower[2]), root)
		_add_rect(details, "Flower%dBloomTop" % i, fx - 1, fy - 14, 4, 2, Color(flower[2]), root)
		_add_rect(details, "Flower%dHeart" % i, fx - 1, fy - 12, 2, 2, Color("#ffd66b"), root)
	for i in MUSHROOMS.size():
		var mushroom: Array = MUSHROOMS[i]
		var mx: int = mushroom[0]
		var my: int = mushroom[1]
		_add_rect(details, "Mushroom%dStem" % i, mx - 2, my - 8, 4, 8, Color("#eadfc6"), root)
		_add_rect(details, "Mushroom%dCap" % i, mx - 7, my - 12, 14, 4, Color("#e0607e"), root)
		_add_rect(details, "Mushroom%dCapTop" % i, mx - 5, my - 14, 10, 2, Color("#e0607e"), root)
		_add_rect(details, "Mushroom%dSpot0" % i, mx - 4, my - 11, 2, 2, Color("#ffe9d6"), root)
		_add_rect(details, "Mushroom%dSpot1" % i, mx + 2, my - 10, 2, 2, Color("#ffe9d6"), root)
	for i in FIREFLIES.size():
		var firefly: Array = FIREFLIES[i]
		_add_rect(details, "Firefly%d" % i, firefly[0], firefly[1], 2, 2, Color("#d9f27e"), root)


func _add_group(parent: Node, group_name: String, root: Node) -> Node2D:
	var node := Node2D.new()
	node.name = group_name
	parent.add_child(node)
	node.owner = root
	return node


func _add_poly(parent: Node, node_name: String, points: Array, color: Color, root: Node) -> void:
	var polygon := Polygon2D.new()
	polygon.name = node_name
	polygon.polygon = PackedVector2Array(points)
	polygon.color = color
	parent.add_child(polygon)
	polygon.owner = root


func _add_rect(parent: Node, node_name: String, x: int, y: int, w: int, h: int, color: Color, root: Node) -> void:
	_add_poly(parent, node_name, [Vector2(x, y), Vector2(x + w, y), Vector2(x + w, y + h), Vector2(x, y + h)], color, root)


func _add_disc(parent: Node, node_name: String, spec: Array, root: Node) -> void:
	_add_poly(parent, node_name, _disc_points(spec[0], spec[1], spec[2], spec[3]), Color(spec[4]), root)


func _disc_points(cx: int, cy: int, radius: int, step: int) -> Array:
	var rows: Array[Rect2i] = []
	var y := cy - radius
	while y < cy + radius:
		var dy: int = maxi(absi(y - cy), absi(y + step - cy))
		if dy < radius:
			var half_width: int = int(floor(sqrt(float(radius * radius - dy * dy)) / float(step))) * step
			if half_width > 0:
				rows.append(Rect2i(cx - half_width, y, half_width * 2, step))
		y += step
	var points := []
	var first := rows[0]
	points.append(Vector2(first.position.x, first.position.y))
	points.append(Vector2(first.end.x, first.position.y))
	for i in rows.size():
		var row := rows[i]
		points.append(Vector2(row.end.x, row.end.y))
		if i + 1 < rows.size():
			var next := rows[i + 1]
			if next.end.x != row.end.x:
				points.append(Vector2(next.end.x, row.end.y))
	var last := rows[rows.size() - 1]
	points.append(Vector2(last.position.x, last.end.y))
	for i in range(rows.size() - 1, 0, -1):
		var row := rows[i]
		points.append(Vector2(row.position.x, row.position.y))
		var previous := rows[i - 1]
		if previous.position.x != row.position.x:
			points.append(Vector2(previous.position.x, row.position.y))
	return points


func _hill_points(tops: Array, column_width: int, bottom: int) -> Array:
	var points := []
	for i in tops.size():
		points.append(Vector2(i * column_width, tops[i]))
		points.append(Vector2((i + 1) * column_width, tops[i]))
	points.append(Vector2(tops.size() * column_width, bottom))
	points.append(Vector2(0, bottom))
	return points


func _tuft_points(x: int, y: int, height: int) -> Array:
	var heights := [height, maxi(2, height - 2), maxi(2, height - 4)]
	var points := [Vector2(x, y)]
	var cursor := x
	for i in 3:
		var blade_height: int = heights[i]
		points.append(Vector2(cursor, y - blade_height))
		points.append(Vector2(cursor + 2, y - blade_height))
		points.append(Vector2(cursor + 2, y))
		cursor += 2
		if i < 2:
			points.append(Vector2(cursor, y))
			cursor += 2
	points.append(Vector2(cursor, y))
	return points


func _sparkle_points(x: int, y: int) -> Array:
	return [
		Vector2(x + 1, y - 2), Vector2(x + 3, y - 2), Vector2(x + 3, y),
		Vector2(x + 4, y), Vector2(x + 4, y + 1), Vector2(x + 6, y + 1),
		Vector2(x + 6, y + 3), Vector2(x + 4, y + 3), Vector2(x + 4, y + 4),
		Vector2(x + 3, y + 4), Vector2(x + 3, y + 6), Vector2(x + 1, y + 6),
		Vector2(x + 1, y + 4), Vector2(x, y + 4), Vector2(x, y + 3),
		Vector2(x - 2, y + 3), Vector2(x - 2, y + 1), Vector2(x, y + 1),
		Vector2(x, y), Vector2(x + 1, y),
	]
