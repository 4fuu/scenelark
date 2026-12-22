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


## Load a PackedScene with deep cache refresh for editing and post-save reloads.
## Use load_runtime_scene() for runtime scenes that share resources with autoloads.
static func load_scene(path: String) -> PackedScene:
	if path.is_empty():
		return null
	return ResourceLoader.load(path, "PackedScene", ResourceLoader.CACHE_MODE_IGNORE_DEEP) as PackedScene


## Load a PackedScene with Godot's default cache semantics for runtime use.
static func load_runtime_scene(path: String) -> PackedScene:
	if path.is_empty():
		return null
	return ResourceLoader.load(path, "PackedScene", ResourceLoader.CACHE_MODE_REUSE) as PackedScene


static func find_node(root: Node, path: String) -> Node:
	if root == null or path.is_empty():
		return null
	return root.get_node_or_null(path)


static func save_scene(root: Node, path: String) -> Error:
	if root == null or path.is_empty():
		return ERR_INVALID_PARAMETER
	var existing := _existing_scene_uid(path)
	if not existing["error"].is_empty():
		return ERR_INVALID_DATA
	if existing["uid"] != ResourceUID.INVALID_ID:
		var extension := path.get_extension().to_lower()
		if extension != "tscn" and extension != "scn":
			return ERR_INVALID_DATA
	var packed := PackedScene.new()
	var pack_error := packed.pack(root)
	if pack_error != OK:
		return pack_error
	var save_error := ResourceSaver.save(packed, path)
	if save_error != OK:
		return save_error
	if existing["uid"] != ResourceUID.INVALID_ID:
		return ResourceSaver.set_uid(path, existing["uid"])
	return OK


static func press_key(keycode: Key) -> void:
	_send_key(keycode, true)


static func release_key(keycode: Key) -> void:
	_send_key(keycode, false)


## Dispatch a synthetic mouse move, press and release through Input so GUI
## controls and Input polling/actions observe one click. Does not move the OS cursor.
## Position is in window pixels. For an ordinary root-canvas control in a scaled
## root viewport (for example CONTENT_SCALE_MODE_VIEWPORT), pass
## root.get_final_transform() * control.get_global_rect().get_center().
static func click(tree: SceneTree, position: Vector2, button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = position
	motion.global_position = position
	Input.parse_input_event(motion)
	Input.flush_buffered_events()
	await tree.process_frame
	for pressed in [true, false]:
		var event := InputEventMouseButton.new()
		event.position = position
		event.global_position = position
		event.button_index = button
		event.pressed = pressed
		Input.parse_input_event(event)
		Input.flush_buffered_events()
		await tree.process_frame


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


static func _existing_scene_uid(path: String) -> Dictionary:
	if DirAccess.dir_exists_absolute(path):
		return {"error": "target is a directory: " + path, "uid": ResourceUID.INVALID_ID}
	if not FileAccess.file_exists(path):
		return {"error": "", "uid": ResourceUID.INVALID_ID}
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return {"error": "cannot read existing scene: " + path, "uid": ResourceUID.INVALID_ID}
	var magic_bytes := file.get_buffer(4)
	if magic_bytes.size() < 4:
		file.close()
		return {"error": "cannot inspect existing scene: " + path, "uid": ResourceUID.INVALID_ID}
	var magic := magic_bytes.get_string_from_ascii()
	if magic == "RSCC":
		file.close()
		return {"error": "compressed binary scene UID cannot be preserved: " + path, "uid": ResourceUID.INVALID_ID}
	if magic == "RSRC":
		var result := _binary_scene_uid(file, path)
		file.close()
		return result
	file.seek(0)
	var header := file.get_line().strip_edges()
	file.close()
	return _text_scene_uid(header, path)


static func _text_scene_uid(header: String, path: String) -> Dictionary:
	if not header.begins_with("[gd_scene") or not header.ends_with("]"):
		return {"error": "existing file is not a text scene: " + path, "uid": ResourceUID.INVALID_ID}
	var inner := header.substr(1, header.length() - 2)
	if inner.length() > 8 and not _is_space(inner[8]):
		return {"error": "existing file is not a text scene: " + path, "uid": ResourceUID.INVALID_ID}
	var index := 8
	var uid := ResourceUID.INVALID_ID
	var found_uid := false
	while index < inner.length():
		if not _is_space(inner[index]):
			return {"error": "malformed scene header in " + path, "uid": ResourceUID.INVALID_ID}
		while index < inner.length() and _is_space(inner[index]):
			index += 1
		if index >= inner.length():
			break
		var name_start := index
		while index < inner.length() and not _is_space(inner[index]) and inner[index] != "=":
			index += 1
		var attr_name := inner.substr(name_start, index - name_start)
		if attr_name.is_empty() or not _valid_attr_name(attr_name):
			return {"error": "malformed scene header in " + path, "uid": ResourceUID.INVALID_ID}
		while index < inner.length() and _is_space(inner[index]):
			index += 1
		if index >= inner.length() or inner[index] != "=":
			return {"error": "malformed scene header in " + path, "uid": ResourceUID.INVALID_ID}
		index += 1
		while index < inner.length() and _is_space(inner[index]):
			index += 1
		if index >= inner.length():
			return {"error": "malformed scene header in " + path, "uid": ResourceUID.INVALID_ID}
		var attr_value := ""
		var quoted := false
		if inner[index] == "\"":
			quoted = true
			index += 1
			var value_start := index
			var escaped := false
			while index < inner.length():
				var character := inner[index]
				if escaped:
					escaped = false
				elif character == "\\":
					escaped = true
				elif character == "\"":
					break
				index += 1
			if index >= inner.length() or inner[index] != "\"":
				return {"error": "malformed scene header in " + path, "uid": ResourceUID.INVALID_ID}
			attr_value = inner.substr(value_start, index - value_start)
			index += 1
		else:
			var value_start := index
			while index < inner.length() and not _is_space(inner[index]):
				index += 1
			attr_value = inner.substr(value_start, index - value_start)
		if attr_name == "uid":
			if found_uid or not quoted:
				return {"error": "ambiguous scene UID in " + path, "uid": ResourceUID.INVALID_ID}
			found_uid = true
			uid = ResourceUID.text_to_id(attr_value)
			if uid == ResourceUID.INVALID_ID:
				return {"error": "invalid scene UID in " + path, "uid": ResourceUID.INVALID_ID}
	return {"error": "", "uid": uid if found_uid else ResourceUID.INVALID_ID}


static func _is_space(character: String) -> bool:
	return character == " " or character == "\t" or character == "\n" or character == "\r"


static func _valid_attr_name(attr_name: String) -> bool:
	for index in attr_name.length():
		var code := attr_name.unicode_at(index)
		var letter := (code >= 65 and code <= 90) or (code >= 97 and code <= 122)
		var digit := code >= 48 and code <= 57
		if not letter and not digit and code != 95:
			return false
	return true


static func _binary_scene_uid(file: FileAccess, path: String) -> Dictionary:
	var big_endian := file.get_32()
	file.get_32()
	file.big_endian = big_endian != 0
	var version_major := file.get_32()
	file.get_32()
	file.get_32()
	var type_length := file.get_32()
	if type_length < 0 or type_length > 1024:
		return {"error": "invalid binary scene header: " + path, "uid": ResourceUID.INVALID_ID}
	var type_bytes := file.get_buffer(type_length)
	if type_bytes.size() != type_length:
		return {"error": "truncated binary scene header: " + path, "uid": ResourceUID.INVALID_ID}
	if version_major != 4 or type_length != 12 or not type_bytes.get_string_from_utf8().begins_with("PackedScene"):
		return {"error": "unsupported binary scene header: " + path, "uid": ResourceUID.INVALID_ID}
	file.get_64()
	var flags := file.get_32()
	var uid_raw := file.get_64()
	if file.get_error() != OK:
		return {"error": "truncated binary scene header: " + path, "uid": ResourceUID.INVALID_ID}
	if (flags & 2) == 0 or uid_raw == -1:
		return {"error": "", "uid": ResourceUID.INVALID_ID}
	return {"error": "", "uid": uid_raw}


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


static func _local_root(path: String) -> String:
	if OS.get_name() == "Windows":
		if path.length() >= 3 and path.substr(1, 2) == ":/" and path[0].to_lower() >= "a" and path[0].to_lower() <= "z":
			return path.left(3)
		return ""
	return "/" if path.begins_with("/") else ""


static func _resolve_result_path(path: String) -> Dictionary:
	if path.is_empty():
		return {"error": "SCLK_RESULT is not set", "path": ""}
	var base := _local_root(path)
	if base.is_empty():
		if OS.get_name() == "Windows":
			return {"error": "SCLK_RESULT must use a local drive path", "path": ""}
		return {"error": "SCLK_RESULT must be an absolute Linux path: " + path, "path": ""}
	if path.contains("\\"):
		return {"error": "SCLK_RESULT must not contain backslashes: " + path, "path": ""}
	if path.ends_with("/"):
		return {"error": "SCLK_RESULT must name a file: " + path, "path": ""}
	var parts := path.trim_prefix(base).split("/", false)
	for part in parts:
		if part == "." or part == "..":
			return {"error": "SCLK_RESULT must not contain . or .. components: " + path, "path": ""}
	var parent_parts := parts.slice(0, parts.size() - 1)
	var parent_error := _check_existing_dir(parent_parts, "SCLK_RESULT", base)
	if not parent_error.is_empty():
		return {"error": parent_error, "path": ""}
	var parent_path := base + "/".join(parent_parts)
	var name := parts[parts.size() - 1]
	var target := parent_path.path_join(name)
	var project_dir := _normalized_project_dir()
	var project_error := _check_project_path(project_dir, "SCLK_RESULT")
	if not project_error.is_empty():
		return {"error": project_error, "path": ""}
	if _path_within(target, project_dir):
		return {"error": "SCLK_RESULT must be outside the project directory: " + path, "path": ""}
	var parent_dir := DirAccess.open(parent_path)
	if (
		FileAccess.file_exists(target)
		or DirAccess.dir_exists_absolute(target)
		or (parent_dir != null and parent_dir.is_link(name))
	):
		return {"error": "SCLK_RESULT must not exist yet: " + path, "path": ""}
	return {"error": "", "path": target}


static func _check_existing_dir(parts: PackedStringArray, label: String, current: String) -> String:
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
	var base := _local_root(project_dir)
	if base.is_empty() or project_dir.contains("\\"):
		return label + " cannot be validated against ambiguous project path: " + project_dir
	var parts := project_dir.trim_prefix(base).split("/", false)
	for part in parts:
		if part == "." or part == "..":
			return label + " cannot be validated against ambiguous project path: " + project_dir
	return _check_existing_dir(parts, label, base)


static func _path_within(path: String, directory: String) -> bool:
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


static func _normalized_project_dir() -> String:
	var project_dir := ProjectSettings.globalize_path("res://").replace("\\", "/").simplify_path()
	var root := _local_root(project_dir)
	if root.is_empty():
		return project_dir
	while project_dir.length() > root.length() and project_dir.ends_with("/"):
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
