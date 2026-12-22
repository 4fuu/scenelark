extends SceneTree
## Inspect the instantiated scene off-tree, without running _ready or gameplay.

const MAX_NODES := 512
const MAX_PROPERTIES := 256
const MAX_GROUPS := 32
const MAX_TEXT := 512

var sdk = load(OS.get_environment("SCLK_SDK"))
var truncated := false


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		sdk.fail(self, "expected scene and node path")
		return
	var path := args[0]
	if path.is_empty():
		path = ProjectSettings.get_setting("application/run/main_scene", "")
	if path.is_empty():
		sdk.fail(self, "application/run/main_scene is not configured")
		return
	var packed: PackedScene = sdk.load_scene(path)
	if packed == null:
		sdk.fail(self, "cannot load scene: " + path)
		return
	var scene := packed.instantiate()
	if scene == null:
		sdk.fail(self, "cannot instantiate scene: " + path)
		return
	var result := {"scene": _text(path)}
	if args[1].is_empty():
		var nodes := []
		_collect(scene, scene, nodes)
		result["nodes"] = nodes
	else:
		var target := NodePath(args[1])
		if target.is_absolute() or target.get_subname_count() or target.is_empty():
			scene.free()
			sdk.fail(self, "expected a scene-relative node path: " + args[1])
			return
		var node: Node = sdk.find_node(scene, args[1])
		if node == null:
			scene.free()
			sdk.fail(self, "node not found: " + args[1])
			return
		result["node"] = _describe(scene, node)
		result["properties"] = _properties(scene, node)
	scene.free()
	result["truncated"] = truncated
	sdk.succeed(self, result)


func _collect(scene: Node, node: Node, nodes: Array) -> void:
	nodes.append(_describe(scene, node))
	for index in node.get_child_count():
		if nodes.size() >= MAX_NODES:
			truncated = true
			return
		_collect(scene, node.get_child(index), nodes)


func _describe(scene: Node, node: Node) -> Dictionary:
	var script := node.get_script() as Script
	var groups := []
	for group in node.get_groups():
		if groups.size() >= MAX_GROUPS:
			truncated = true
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
			truncated = true
			break
		if info.name.length() > MAX_TEXT:
			truncated = true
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
	truncated = true
	return value.left(MAX_TEXT) + "…"
