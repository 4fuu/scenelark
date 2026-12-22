extends RefCounted
## Optional Scenelark SDK for external SceneTree scripts.
## Load it at runtime from the path in SCLK_SDK; do not add it to the project:
##   var Sdk = load(OS.get_environment("SCLK_SDK"))
##   Sdk.succeed(self, {"value": 1})

const RESULT_ENV := "SCLK_RESULT"


static func succeed(tree: SceneTree, payload: Dictionary = {}) -> void:
	if not Engine.print_error_messages:
		fail(tree, "Engine.print_error_messages is disabled; error diagnostics cannot be trusted")
		return
	var outcome := {"ok": true}
	for key in payload:
		if key != "ok":
			outcome[key] = payload[key]
	_finish(tree, outcome)


static func fail(tree: SceneTree, message: String) -> void:
	var detail := message.strip_edges()
	if detail.is_empty():
		detail = "check failed"
	_finish(tree, {"ok": false, "error": detail})


static func load_scene(path: String) -> PackedScene:
	if path.is_empty():
		return null
	return ResourceLoader.load(path, "PackedScene", ResourceLoader.CACHE_MODE_IGNORE) as PackedScene


static func find_node(root: Node, path: String) -> Node:
	if root == null or path.is_empty():
		return null
	return root.get_node_or_null(path)


static func save_scene(root: Node, path: String) -> Error:
	if root == null or path.is_empty():
		return ERR_INVALID_PARAMETER
	var packed := PackedScene.new()
	var pack_error := packed.pack(root)
	if pack_error != OK:
		return pack_error
	return ResourceSaver.save(packed, path)


static func press_key(keycode: Key) -> void:
	_send_key(keycode, true)


static func release_key(keycode: Key) -> void:
	_send_key(keycode, false)


static func wait_physics_steps(tree: SceneTree, steps: int) -> void:
	if tree == null or steps <= 0:
		return
	if not Engine.is_in_physics_frame():
		await tree.physics_frame
	for i in steps:
		await tree.physics_frame


static func capture_image(tree: SceneTree) -> Image:
	if tree == null or DisplayServer.get_name() == "headless":
		return null
	await RenderingServer.frame_post_draw
	var texture := tree.root.get_texture()
	if texture == null:
		return null
	return texture.get_image()


static func _send_key(keycode: Key, pressed: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = keycode
	event.physical_keycode = keycode
	event.pressed = pressed
	Input.parse_input_event(event)
	Input.flush_buffered_events()


static func _finish(tree: SceneTree, outcome: Dictionary) -> void:
	if tree == null:
		printerr("SCLK_SDK_RESULT_FAILED: SceneTree is null")
		return
	var resolved := _resolve_result_path(OS.get_environment(RESULT_ENV))
	if not resolved["error"].is_empty():
		printerr("SCLK_SDK_RESULT_FAILED: " + resolved["error"])
		tree.quit(1)
		return
	var write_error := _write_result(resolved["path"], outcome)
	if not write_error.is_empty():
		printerr("SCLK_SDK_RESULT_FAILED: " + write_error)
		tree.quit(1)
		return
	tree.quit(0)


static func _resolve_result_path(path: String) -> Dictionary:
	if path.is_empty():
		return {"error": "SCLK_RESULT is not set", "path": ""}
	if not path.begins_with("/"):
		return {"error": "SCLK_RESULT must be an absolute Linux path: " + path, "path": ""}
	if path.contains("\\"):
		return {"error": "SCLK_RESULT must not contain backslashes: " + path, "path": ""}
	var trimmed := path
	while trimmed.length() > 1 and trimmed.ends_with("/"):
		trimmed = trimmed.left(trimmed.length() - 1)
	if trimmed == "/":
		return {"error": "SCLK_RESULT must not exist yet: " + path, "path": ""}
	var parts := trimmed.split("/", false)
	for part in parts:
		if part == "." or part == "..":
			return {"error": "SCLK_RESULT must not contain . or .. components: " + path, "path": ""}
	var parent_parts := parts.slice(0, parts.size() - 1)
	var parent_error := _check_existing_dir(parent_parts, "SCLK_RESULT")
	if not parent_error.is_empty():
		return {"error": parent_error, "path": ""}
	var parent_path := "/"
	if parent_parts.size() > 0:
		parent_path = "/" + "/".join(parent_parts)
	var name := parts[parts.size() - 1]
	var target := parent_path.path_join(name)
	var project_dir := _normalized_project_dir()
	var project_error := _check_project_path(project_dir, "SCLK_RESULT")
	if not project_error.is_empty():
		return {"error": project_error, "path": ""}
	if target == project_dir or target.begins_with(project_dir + "/"):
		return {"error": "SCLK_RESULT must be outside the project directory: " + path, "path": ""}
	var parent_dir := DirAccess.open(parent_path)
	if (
		FileAccess.file_exists(target)
		or DirAccess.dir_exists_absolute(target)
		or (parent_dir != null and parent_dir.is_link(name))
	):
		return {"error": "SCLK_RESULT must not exist yet: " + path, "path": ""}
	return {"error": "", "path": target}


static func _check_existing_dir(parts: PackedStringArray, label: String) -> String:
	var current := "/"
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


static func _check_project_path(project_dir: String, label: String) -> String:
	if not project_dir.begins_with("/") or project_dir.contains("\\"):
		return label + " cannot be validated against ambiguous project path: " + project_dir
	var parts := project_dir.split("/", false)
	for part in parts:
		if part == "." or part == "..":
			return label + " cannot be validated against ambiguous project path: " + project_dir
	return _check_existing_dir(parts, label)


static func _normalized_project_dir() -> String:
	var project_dir := ProjectSettings.globalize_path("res://").simplify_path()
	while project_dir.length() > 1 and project_dir.ends_with("/"):
		project_dir = project_dir.left(project_dir.length() - 1)
	return project_dir


static func _write_result(path: String, outcome: Dictionary) -> String:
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
