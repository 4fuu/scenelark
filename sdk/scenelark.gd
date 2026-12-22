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
	_own_descendants(root, root)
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
	for i in steps + 1:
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


static func _own_descendants(node: Node, root: Node) -> void:
	for child in node.get_children():
		child.owner = root
		_own_descendants(child, root)


static func _finish(tree: SceneTree, outcome: Dictionary) -> void:
	if tree == null:
		printerr("SCLK_SDK_RESULT_FAILED: SceneTree is null")
		return
	var path := OS.get_environment(RESULT_ENV)
	var path_error := _validate_result_path(path)
	if not path_error.is_empty():
		printerr("SCLK_SDK_RESULT_FAILED: " + path_error)
		tree.quit(1)
		return
	var write_error := _write_result(path, outcome)
	if not write_error.is_empty():
		printerr("SCLK_SDK_RESULT_FAILED: " + write_error)
		tree.quit(1)
		return
	tree.quit(0)


static func _validate_result_path(path: String) -> String:
	if path.is_empty():
		return "SCLK_RESULT is not set"
	if not path.is_absolute_path():
		return "SCLK_RESULT must be an absolute path: " + path
	if path.contains("\\"):
		return "SCLK_RESULT must not contain backslashes: " + path
	if path.ends_with("/"):
		return "SCLK_RESULT must name a file: " + path
	for part in path.split("/", false):
		if part == "." or part == "..":
			return "SCLK_RESULT must not contain . or .. components: " + path
	var project_dir := ProjectSettings.globalize_path("res://").simplify_path()
	while project_dir.length() > 1 and project_dir.ends_with("/"):
		project_dir = project_dir.left(project_dir.length() - 1)
	var normalized := path.simplify_path()
	if normalized == project_dir or normalized.begins_with(project_dir + "/"):
		return "SCLK_RESULT must be outside the project directory: " + path
	if FileAccess.file_exists(path) or DirAccess.dir_exists_absolute(path):
		return "SCLK_RESULT must not exist yet: " + path
	if not DirAccess.dir_exists_absolute(path.get_base_dir()):
		return "SCLK_RESULT parent directory does not exist: " + path
	return ""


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
