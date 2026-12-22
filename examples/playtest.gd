extends SceneTree
## Scenelark playtest example for the "Moonlit Clover Meadow" sample game.
## Run with:
##   sclk play PROJECT examples/playtest.gd -- ABS_OUTPUT_DIR right|idle
## Writes one JSON result object to the new file named by SCLK_RESULT and saves
## before.png/after.png in the new external ABS_OUTPUT_DIR.

const RESULT_ENV := "SCLK_RESULT"
const PLAYER_NODE_PATH := "Main/Player"
const PLAYER_SCRIPT_PATH := "res://player.gd"
const EXPECTED_START := Vector2(100, 180)
const STEP_PIXELS := 2.0
const MOVE_STEPS := 30
const RELEASE_STEPS := 5
const VIEWPORT_SIZE := Vector2i(640, 360)
const BODY_R := 255
const BODY_G := 90
const BODY_B := 54
const BODY_PIXEL_AREA := 320
const CENTROID_TOLERANCE := 0.01


func _initialize() -> void:
	var result_path := OS.get_environment(RESULT_ENV)
	var result_check := _validate_result_path(result_path)
	if not result_check["error"].is_empty():
		printerr("SCLK_PLAYTEST_FAILED: " + result_check["error"])
		quit(1)
		return
	var result_target: String = result_check["path"]
	var outcome: Dictionary = await _playtest()
	if outcome.get("ok", false) and not Engine.print_error_messages:
		outcome = _failure("Engine.print_error_messages is disabled; error diagnostics cannot be trusted")
	var write_error := _write_result(result_target, outcome)
	if not write_error.is_empty():
		printerr("SCLK_PLAYTEST_FAILED: " + write_error)
		quit(1)
		return
	quit(0)


func _playtest() -> Dictionary:
	if not Engine.print_error_messages:
		return _failure("Engine.print_error_messages is disabled; error diagnostics cannot be trusted")
	var project_dir := _normalized_project_dir()
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		return _failure("expected ABS_OUTPUT_DIR and mode (right|idle), got %s" % [args])
	var output_dir := args[0]
	var mode := args[1]
	if mode != "right" and mode != "idle":
		return _failure("mode must be right or idle: " + mode)
	var output_check := _validate_output_dir(output_dir, project_dir)
	if not output_check["error"].is_empty():
		return _failure(output_check["error"])
	if DisplayServer.get_name() == "headless":
		return _failure("playtest requires rendering; rerun with --render")
	var output_path: String = output_check["path"]
	var main_scene_path := str(ProjectSettings.get_setting("application/run/main_scene", ""))
	if main_scene_path.is_empty():
		return _failure("application/run/main_scene is not configured")
	# Use Godot's default cache so shared resources match a direct game run.
	var packed := ResourceLoader.load(
		main_scene_path, "PackedScene", ResourceLoader.CACHE_MODE_REUSE
	) as PackedScene
	if packed == null:
		return _failure("cannot load configured main scene: " + main_scene_path)
	var scene := packed.instantiate()
	if scene == null:
		return _failure("cannot instantiate configured main scene: " + main_scene_path)
	root.add_child(scene)
	current_scene = scene
	await process_frame
	if OS.get_name() == "macOS":
		# Window activation can briefly lose focus and release injected keys.
		await create_timer(0.5).timeout
		if not root.has_focus():
			await root.focus_entered
	var player := root.get_node_or_null(PLAYER_NODE_PATH) as Node2D
	if player == null:
		return _failure("missing Node2D player at " + PLAYER_NODE_PATH)
	var script := player.get_script() as Script
	if script == null or script.resource_path != PLAYER_SCRIPT_PATH:
		return _failure("player script is not " + PLAYER_SCRIPT_PATH)
	var viewport_size := _configured_viewport_size()
	if viewport_size != VIEWPORT_SIZE:
		return _failure("configured viewport is %s, expected %s" % [viewport_size, VIEWPORT_SIZE])
	var make_error := DirAccess.make_dir_absolute(output_path)
	if make_error != OK:
		return _failure("cannot create output directory %s: %s" % [output_dir, error_string(make_error)])
	var initial_position := player.position
	var before_image := await _capture_image()
	if before_image == null:
		return _failure("cannot capture before image from root viewport")
	if before_image.get_size() != VIEWPORT_SIZE:
		return _failure("before image size %s does not match viewport %s" % [before_image.get_size(), VIEWPORT_SIZE])
	var before_error := _save_png(before_image, output_path.path_join("before.png"))
	if not before_error.is_empty():
		return _failure(before_error)
	var before_stats := _body_stats(before_image)
	await process_frame
	if mode == "right":
		_inject_right(true)
		if not Input.is_action_pressed("ui_right"):
			return _failure("ui_right is not pressed after injecting KEY_RIGHT press")
	elif Input.is_action_pressed("ui_right"):
		return _failure("ui_right is unexpectedly pressed before idle run")
	for i in range(MOVE_STEPS + 1):
		await physics_frame
	var moved_position := player.position
	var action_after_move := Input.is_action_pressed("ui_right")
	if mode == "right" and not action_after_move:
		return _failure("ui_right was not held during the 30 physics steps")
	if mode == "right":
		_inject_right(false)
		if Input.is_action_pressed("ui_right"):
			return _failure("ui_right is still pressed after injecting KEY_RIGHT release")
	elif action_after_move:
		return _failure("ui_right became pressed during idle run")
	var action_after_release := Input.is_action_pressed("ui_right")
	if action_after_release:
		return _failure("ui_right is pressed after release boundary")
	for i in range(RELEASE_STEPS):
		await physics_frame
	var final_position := player.position
	var after_image := await _capture_image()
	if after_image == null:
		return _failure("cannot capture after image from root viewport")
	if after_image.get_size() != VIEWPORT_SIZE:
		return _failure("after image size %s does not match viewport %s" % [after_image.get_size(), VIEWPORT_SIZE])
	var after_error := _save_png(after_image, output_path.path_join("after.png"))
	if not after_error.is_empty():
		return _failure(after_error)
	var after_stats := _body_stats(after_image)
	var identical := _images_identical(before_image, after_image)
	if initial_position != EXPECTED_START:
		return _failure("initial position is %s, expected %s" % [initial_position, EXPECTED_START])
	var expected_move := Vector2.ZERO if mode == "idle" else Vector2(STEP_PIXELS * MOVE_STEPS, 0)
	if moved_position != initial_position + expected_move:
		return _failure("%s mode moved to %s, expected %s" % [mode, moved_position, initial_position + expected_move])
	if final_position != moved_position:
		return _failure("player did not stop after release: moved %s, final %s" % [moved_position, final_position])
	var before_count: int = before_stats["count"]
	var after_count: int = after_stats["count"]
	if before_count != BODY_PIXEL_AREA or after_count != BODY_PIXEL_AREA:
		return _failure("body pixel area before=%d after=%d, expected %d" % [before_count, after_count, BODY_PIXEL_AREA])
	var before_centroid: Vector2 = before_stats["centroid"]
	var after_centroid: Vector2 = after_stats["centroid"]
	if not _centroid_matches(before_centroid, initial_position):
		return _failure("before centroid %s does not match initial position %s" % [before_centroid, initial_position])
	if not _centroid_matches(after_centroid, final_position):
		return _failure("after centroid %s does not match final position %s" % [after_centroid, final_position])
	if mode == "idle":
		if not identical:
			return _failure("idle before/after images differ")
	else:
		if identical:
			return _failure("right before/after images are identical")
		var shift := Vector2i(int(STEP_PIXELS * MOVE_STEPS), 0)
		var move_error := _check_body_shift(before_stats, after_stats, shift)
		if not move_error.is_empty():
			return _failure(move_error)
	if not Engine.print_error_messages:
		return _failure("Engine.print_error_messages is disabled; error diagnostics cannot be trusted")
	return {
		"ok": true,
		"mode": mode,
		"engine_version": str(Engine.get_version_info().get("string", "unknown")),
		"main_scene": main_scene_path,
		"player_node": PLAYER_NODE_PATH,
		"player_script": PLAYER_SCRIPT_PATH,
		"viewport": [viewport_size.x, viewport_size.y],
		"physics_steps": MOVE_STEPS,
		"release_steps": RELEASE_STEPS,
		"initial_position": _vec2_array(initial_position),
		"moved_position": _vec2_array(moved_position),
		"final_position": _vec2_array(final_position),
		"stopped": final_position == moved_position,
		"action_pressed_after_move": action_after_move,
		"action_pressed_after_release": action_after_release,
		"before": {
			"file": "before.png",
			"size": [before_image.get_width(), before_image.get_height()],
			"body_pixels": before_count,
			"centroid": _vec2_array(before_centroid),
		},
		"after": {
			"file": "after.png",
			"size": [after_image.get_width(), after_image.get_height()],
			"body_pixels": after_count,
			"centroid": _vec2_array(after_centroid),
		},
		"images_identical": identical,
	}


func _inject_right(pressed: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = KEY_RIGHT
	event.physical_keycode = KEY_RIGHT
	event.pressed = pressed
	Input.parse_input_event(event)
	Input.flush_buffered_events()


func _capture_image() -> Image:
	await RenderingServer.frame_post_draw
	return root.get_texture().get_image()


func _configured_viewport_size() -> Vector2i:
	return Vector2i(
		int(ProjectSettings.get_setting("display/window/size/viewport_width", 0)),
		int(ProjectSettings.get_setting("display/window/size/viewport_height", 0))
	)


func _body_stats(image: Image) -> Dictionary:
	var rgba := image.duplicate() as Image
	if rgba.get_format() != Image.FORMAT_RGBA8:
		rgba.convert(Image.FORMAT_RGBA8)
	var width := rgba.get_width()
	var height := rgba.get_height()
	var data := rgba.get_data()
	var count := 0
	var sum_x := 0.0
	var sum_y := 0.0
	var pixels := PackedInt32Array()
	for y in height:
		for x in width:
			var offset := (y * width + x) * 4
			if data[offset] == BODY_R and data[offset + 1] == BODY_G and data[offset + 2] == BODY_B:
				count += 1
				sum_x += float(x) + 0.5
				sum_y += float(y) + 0.5
				pixels.append(x)
				pixels.append(y)
	var centroid := Vector2.ZERO
	if count > 0:
		centroid = Vector2(sum_x / float(count), sum_y / float(count))
	return {"count": count, "centroid": centroid, "pixels": pixels}


func _centroid_matches(centroid: Vector2, position: Vector2) -> bool:
	return (
		absf(centroid.x - position.x) <= CENTROID_TOLERANCE
		and absf(centroid.y - position.y) <= CENTROID_TOLERANCE
	)


func _images_identical(first: Image, second: Image) -> bool:
	if first.get_size() != second.get_size():
		return false
	var a := first.duplicate() as Image
	var b := second.duplicate() as Image
	if a.get_format() != Image.FORMAT_RGBA8:
		a.convert(Image.FORMAT_RGBA8)
	if b.get_format() != Image.FORMAT_RGBA8:
		b.convert(Image.FORMAT_RGBA8)
	return a.get_data() == b.get_data()


func _check_body_shift(before_stats: Dictionary, after_stats: Dictionary, shift: Vector2i) -> String:
	var before_pixels: PackedInt32Array = before_stats["pixels"]
	var after_pixels: PackedInt32Array = after_stats["pixels"]
	var before_set := {}
	var after_set := {}
	for i in range(0, before_pixels.size(), 2):
		before_set[Vector2i(before_pixels[i], before_pixels[i + 1])] = true
	for i in range(0, after_pixels.size(), 2):
		after_set[Vector2i(after_pixels[i], after_pixels[i + 1])] = true
	for old in before_set:
		if not after_set.has(old + shift):
			return "missing body pixel at shifted position %s" % [old + shift]
		if after_set.has(old):
			return "old body position %s still has body color" % [old]
	return ""


func _save_png(image: Image, path: String) -> String:
	if FileAccess.file_exists(path) or DirAccess.dir_exists_absolute(path):
		return "refusing to overwrite existing file " + path
	var error := image.save_png(path)
	if error != OK:
		return "cannot save %s: %s" % [path, error_string(error)]
	if not FileAccess.file_exists(path):
		return "saved file is missing: " + path
	return ""


func _validate_output_dir(output_dir: String, project_dir: String) -> Dictionary:
	return _validate_new_path(output_dir, project_dir, "output directory")


func _validate_result_path(path: String) -> Dictionary:
	if path.is_empty():
		return {"error": "SCLK_RESULT is not set", "path": ""}
	return _validate_new_path(path, _normalized_project_dir(), "SCLK_RESULT")


func _validate_new_path(path: String, project_dir: String, label: String) -> Dictionary:
	var normalized := path
	if OS.get_name() == "Windows":
		normalized = normalized.replace("\\", "/")
	if normalized.contains("\\"):
		return {"error": label + " must not contain backslashes: " + path, "path": ""}
	var base := _local_root(normalized)
	if base.is_empty():
		if OS.get_name() == "Windows":
			return {"error": label + " must use a local drive path: " + path, "path": ""}
		return {"error": label + " must be an absolute Linux path: " + path, "path": ""}
	var trimmed := normalized
	while trimmed.length() > base.length() and trimmed.ends_with("/"):
		trimmed = trimmed.left(trimmed.length() - 1)
	if trimmed == base:
		return {"error": label + " must not exist yet: " + path, "path": ""}
	var parts := trimmed.trim_prefix(base).split("/", false)
	for part in parts:
		if part == "." or part == "..":
			return {"error": label + " must not contain . or .. components: " + path, "path": ""}
	var parent_parts := parts.slice(0, parts.size() - 1)
	var parent_error := _check_existing_dir(parent_parts, label, base)
	if not parent_error.is_empty():
		return {"error": parent_error, "path": ""}
	var parent_path := base + "/".join(parent_parts)
	var name := parts[parts.size() - 1]
	var target := parent_path.path_join(name)
	var project_error := _check_project_path(project_dir, label)
	if not project_error.is_empty():
		return {"error": project_error, "path": ""}
	if _path_within(target, project_dir):
		return {"error": label + " must be outside the project: " + path, "path": ""}
	var parent_dir := DirAccess.open(parent_path)
	if (
		FileAccess.file_exists(target)
		or DirAccess.dir_exists_absolute(target)
		or (parent_dir != null and parent_dir.is_link(name))
	):
		return {"error": label + " must not exist yet: " + path, "path": ""}
	return {"error": "", "path": target}


func _local_root(path: String) -> String:
	if OS.get_name() == "Windows":
		if (
			path.length() >= 3
			and path.substr(1, 2) == ":/"
			and path[0].to_lower() >= "a"
			and path[0].to_lower() <= "z"
		):
			return path.left(3)
		return ""
	return "/" if path.begins_with("/") else ""


func _path_within(path: String, directory: String) -> bool:
	var target := path
	var root := directory
	if OS.get_name() == "Windows":
		target = target.to_lower()
		root = root.to_lower()
	if target == root:
		return true
	if not root.ends_with("/"):
		root += "/"
	return target.begins_with(root)


func _check_existing_dir(parts: PackedStringArray, label: String, base: String) -> String:
	var current := base
	for part in parts:
		var parent := DirAccess.open(current)
		if parent == null:
			return label + " parent directory does not exist: " + current
		if parent.is_link(part):
			return label + " must not contain symlink components: " + current.path_join(part)
		current = current.path_join(part)
		if not DirAccess.dir_exists_absolute(current):
			return label + " parent directory does not exist: " + current
	return ""


func _check_project_path(project_dir: String, label: String) -> String:
	var base := _local_root(project_dir)
	if base.is_empty() or project_dir.contains("\\"):
		return label + " cannot be validated against ambiguous project path: " + project_dir
	var parts := project_dir.trim_prefix(base).split("/", false)
	for part in parts:
		if part == "." or part == "..":
			return label + " cannot be validated against ambiguous project path: " + project_dir
	return _check_existing_dir(parts, label, base)


func _normalized_project_dir() -> String:
	var project_dir := ProjectSettings.globalize_path("res://").replace("\\", "/").simplify_path()
	var root := _local_root(project_dir)
	if root.is_empty():
		return project_dir
	while project_dir.length() > root.length() and project_dir.ends_with("/"):
		project_dir = project_dir.left(project_dir.length() - 1)
	return project_dir


func _write_result(path: String, outcome: Dictionary) -> String:
	if FileAccess.file_exists(path) or DirAccess.dir_exists_absolute(path):
		return "refusing to overwrite existing result path " + path
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		return "cannot open result file for writing: %s" % error_string(FileAccess.get_open_error())
	var stored: bool = file.store_string(JSON.stringify(outcome))
	file.flush()
	var write_error := file.get_error()
	file.close()
	if not stored:
		return "short write to result file"
	if write_error != OK:
		return "write failed on result file: %s" % error_string(write_error)
	if not FileAccess.file_exists(path):
		return "result file is missing after writing"
	return ""


func _failure(message: String) -> Dictionary:
	return {"ok": false, "error": message}


func _vec2_array(value: Vector2) -> Array:
	return [value.x, value.y]
