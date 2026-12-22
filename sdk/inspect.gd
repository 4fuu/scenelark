extends SceneTree
## Inspect a saved scene off-tree or a live scene after change_scene_to_packed.
## Arguments: [scene, node, "saved"|"runtime", search]

const MAX_NODES := 512
const MAX_PROPERTIES := 256
const MAX_GROUPS := 32
const MAX_TEXT := 512
const MAX_MATCHES := 128
const MAX_SCENES := 64

var sdk = load(OS.get_environment("SCLK_SDK"))
var truncated := false
var reasons := []
var last_node := ""


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 3 or args.size() > 4:
		sdk.fail(self, "expected scene, node, mode and optional search")
		return
	var path := args[0]
	var node_path := args[1]
	var mode := args[2]
	var search := args[3] if args.size() > 3 else ""
	if mode != "saved" and mode != "runtime":
		sdk.fail(self, "inspect mode must be saved or runtime: " + mode)
		return
	if path.is_empty():
		path = String(ProjectSettings.get_setting("application/run/main_scene", ""))
	if path.is_empty():
		var scenes := _find_scenes()
		var message := "application/run/main_scene is not configured"
		if scenes.is_empty():
			message += "; no .tscn or .scn files found under res://; create a scene or see sclk guide edit"
		elif scenes.size() == 1:
			message += "; rerun with --scene " + scenes[0]
		else:
			message += "; rerun with --scene PATH. Found scenes: " + ", ".join(scenes.slice(0, 8))
			if scenes.size() > 8:
				message += ", ..."
		sdk.fail(self, message)
		return
	if not ResourceLoader.exists(path, "PackedScene"):
		sdk.fail(
			self,
			"cannot load scene: %s (check the res:// path; run sclk import PROJECT after adding assets, or sclk api --project PROJECT to list scenes)"
			% path
		)
		return
	var packed: PackedScene = sdk.load_scene(path)
	if packed == null:
		sdk.fail(self, "cannot load scene: " + path)
		return
	var scene: Node
	if mode == "runtime":
		var change_error := change_scene_to_packed(packed)
		if change_error != OK:
			sdk.fail(self, "cannot instantiate scene %s: %s" % [path, error_string(change_error)])
			return
		await scene_changed
		scene = current_scene
		if scene == null:
			sdk.fail(self, "scene did not become current: " + path)
			return
	else:
		scene = packed.instantiate()
		if scene == null:
			sdk.fail(self, "cannot instantiate scene: " + path)
			return
	var result := {"scene": _text(path), "runtime": mode == "runtime"}
	if not search.is_empty():
		var scope := scene
		if not node_path.is_empty():
			var path_error := _validate_node_path(node_path)
			if not path_error.is_empty():
				_release(scene, mode)
				sdk.fail(self, path_error)
				return
			scope = _resolve_node(scene, node_path)
			if scope == null:
				_release(scene, mode)
				sdk.fail(self, _missing_node_message(node_path))
				return
		var matches := []
		_search(scene, scope, search, matches)
		result["search"] = _text(search)
		result["matches"] = matches
	elif not node_path.is_empty():
		var path_error := _validate_node_path(node_path)
		if not path_error.is_empty():
			_release(scene, mode)
			sdk.fail(self, path_error)
			return
		var node := _resolve_node(scene, node_path)
		if node == null:
			_release(scene, mode)
			sdk.fail(self, _missing_node_message(node_path))
			return
		result["node"] = _describe(scene, node)
		result["properties"] = _properties(scene, node)
	else:
		var nodes := []
		_collect(scene, nodes)
		result["nodes"] = nodes
	result["truncated"] = truncated
	if truncated:
		result["hint"] = _hint(path)
	_release(scene, mode)
	sdk.succeed(self, result)


func _release(scene: Node, mode: String) -> void:
	if mode != "runtime" and is_instance_valid(scene):
		scene.free()


func _validate_node_path(path: String) -> String:
	if path.is_empty():
		return "node path must not be empty"
	var target := NodePath(path)
	if target.is_absolute():
		return "node path must be relative to the scene root: " + path
	if target.get_subname_count() > 0:
		return "node path must not include a subname: " + path
	for part in path.split("/", false):
		if part == "..":
			return "node path must not contain '..': " + path
	return ""


func _resolve_node(scene: Node, path: String) -> Node:
	var node := scene.get_node_or_null(NodePath(path))
	if node != null:
		return node
	var root_name := String(scene.name)
	if path == root_name:
		return scene
	var prefix := root_name + "/"
	if path.begins_with(prefix):
		return scene.get_node_or_null(NodePath(path.substr(prefix.length())))
	return null


func _missing_node_message(path: String) -> String:
	return (
		"node not found: %s; use --node . for the scene root, omit a leading root name, "
		+ "or add --search NAME to find nodes by name, path, type or script"
	) % path


func _find_scenes() -> Array:
	var scenes := []
	_walk_scenes("res://", scenes)
	scenes.sort()
	return scenes


func _walk_scenes(directory: String, scenes: Array) -> void:
	if scenes.size() >= MAX_SCENES:
		return
	var dir := DirAccess.open(directory)
	if dir == null:
		return
	dir.list_dir_begin()
	var entry := dir.get_next()
	while not entry.is_empty():
		if scenes.size() >= MAX_SCENES:
			break
		if entry.begins_with(".") or dir.is_link(entry):
			entry = dir.get_next()
			continue
		var path := directory.path_join(entry)
		if dir.current_is_dir():
			_walk_scenes(path, scenes)
		elif entry.to_lower().ends_with(".tscn") or entry.to_lower().ends_with(".scn"):
			scenes.append(path)
		entry = dir.get_next()
	dir.list_dir_end()


func _collect(scene: Node, nodes: Array) -> void:
	var stack := [scene]
	while not stack.is_empty():
		if nodes.size() >= MAX_NODES:
			_mark("nodes")
			return
		var node: Node = stack.pop_back()
		var description := _describe(scene, node)
		nodes.append(description)
		last_node = description["path"]
		for index in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(index))


func _search(scene: Node, scope: Node, query: String, matches: Array) -> void:
	var stack := [scope]
	while not stack.is_empty():
		var node: Node = stack.pop_back()
		if _matches(scene, node, query):
			if matches.size() >= MAX_MATCHES:
				_mark("search")
				return
			matches.append(_describe(scene, node))
		for index in range(node.get_child_count() - 1, -1, -1):
			stack.append(node.get_child(index))


func _matches(scene: Node, node: Node, query: String) -> bool:
	var script := node.get_script() as Script
	var values := [
		String(node.name), String(scene.get_path_to(node)), node.get_class(),
		node.scene_file_path, script.resource_path if script != null else "",
	]
	for value in values:
		if value.findn(query) >= 0:
			return true
	return false


func _describe(scene: Node, node: Node) -> Dictionary:
	var script := node.get_script() as Script
	var groups := []
	for group in node.get_groups():
		if groups.size() >= MAX_GROUPS:
			_mark("groups")
			break
		groups.append(_text(group))
	groups.sort()
	return {
		"path": _text(str(scene.get_path_to(node))),
		"name": _text(node.name),
		"type": node.get_class(),
		"scene_file_path": _text(node.scene_file_path),
		"script": _text(script.resource_path) if script != null else null,
		"groups": groups,
		"child_count": node.get_child_count(),
	}


func _properties(scene: Node, node: Node) -> Dictionary:
	var properties := {}
	for info in node.get_property_list():
		if not (info.usage & PROPERTY_USAGE_EDITOR):
			continue
		if properties.size() >= MAX_PROPERTIES:
			_mark("properties")
			break
		if info.name.length() > MAX_TEXT:
			_mark("text")
			continue
		properties[info.name] = _value(scene, node.get(info.name))
	return properties


func _value(scene: Node, value: Variant) -> Variant:
	match typeof(value):
		TYPE_NIL, TYPE_BOOL, TYPE_INT:
			return value
		TYPE_FLOAT:
			return value if is_finite(value) else str(value)
		TYPE_OBJECT:
			if not is_instance_valid(value):
				return null
			if value is Resource and not value.resource_path.is_empty():
				return _text(value.resource_path)
			if value is Node and (scene == value or scene.is_ancestor_of(value)):
				return _text(str(scene.get_path_to(value)))
			return value.get_class()
		TYPE_ARRAY, TYPE_DICTIONARY:
			return "%s[%d]" % [type_string(typeof(value)), value.size()]
	if typeof(value) >= TYPE_PACKED_BYTE_ARRAY:
		return "%s[%d]" % [type_string(typeof(value)), value.size()]
	return _text(str(value))


func _text(value: String) -> String:
	if value.length() <= MAX_TEXT:
		return value
	_mark("text")
	return value.left(MAX_TEXT) + "…"


func _mark(reason: String) -> void:
	truncated = true
	if not reasons.has(reason):
		reasons.append(reason)


func _hint(path: String) -> String:
	var parts := []
	if reasons.has("nodes"):
		var last := last_node if not last_node.is_empty() else "."
		parts.append(
			"Hierarchy truncated at %d nodes (last: %s); add --search NAME to locate a node by name, path, type or script, or target it with --node PATH"
			% [MAX_NODES, last]
		)
	if reasons.has("search"):
		parts.append(
			"Search truncated at %d matches; refine --search TEXT or restrict with --node PATH"
			% MAX_MATCHES
		)
	if reasons.has("properties"):
		parts.append(
			"Properties truncated at %d entries; read a specific value with sclk eval (see sclk guide eval)"
			% MAX_PROPERTIES
		)
	if reasons.has("groups"):
		parts.append(
			"Groups truncated at %d entries; read node.get_groups() with sclk eval" % MAX_GROUPS
		)
	if reasons.has("text"):
		parts.append(
			"Text values clipped at %d characters; read the full value with sclk eval" % MAX_TEXT
		)
	if parts.is_empty():
		return "Result truncated; see sclk guide inspect for limits"
	return "Scene %s: %s" % [path, " ".join(parts)]
