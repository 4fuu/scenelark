extends SceneTree
## Query ClassDB metadata or project script metadata without loading the game.
## Arguments: [class-or-script, search-text, "engine"|"project"]

const API_NOTE := "ClassDB metadata; not guaranteed available in a game SceneTree; excludes project scripts"
const MAX_SCRIPTS := 256
const MAX_SCENES := 256
const MAX_MATCH_LINES := 5

var sdk = load(OS.get_environment("SCLK_SDK"))
var scan = load(OS.get_environment("SCLK_SCAN"))


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 3:
		sdk.fail(self, "expected class, query and mode")
		return
	if args[2] == "project":
		_project(args[0], args[1])
	else:
		_engine(args[0], args[1])


func _engine(target: String, query: String) -> void:
	if target.is_empty():
		if query.strip_edges().is_empty():
			sdk.fail(self, "expected a class name or --search TEXT")
			return
		var matches := []
		for item in ClassDB.get_class_list():
			if String(item).findn(query) >= 0:
				matches.append(String(item))
		matches.sort()
		sdk.succeed(self, {"source": "ClassDB", "note": API_NOTE, "classes": matches})
		return
	if not ClassDB.class_exists(target):
		sdk.fail(
			self,
			"Unknown ClassDB class %s. Try sclk api --search %s, or sclk api --project PROJECT for project scripts"
			% [target, target]
		)
		return
	var own_only := query.is_empty()
	var properties := {}
	for prop in ClassDB.class_get_property_list(target, own_only):
		if prop.usage & (PROPERTY_USAGE_GROUP | PROPERTY_USAGE_SUBGROUP | PROPERTY_USAGE_CATEGORY):
			continue
		if not query.is_empty() and String(prop.name).findn(query) < 0:
			continue
		properties[String(prop.name)] = _type(prop)
	var constants := {}
	for key in ClassDB.class_get_integer_constant_list(target, own_only):
		if not query.is_empty() and String(key).findn(query) < 0:
			continue
		constants[String(key)] = ClassDB.class_get_integer_constant(target, key)
	sdk.succeed(self, {
		"source": "ClassDB",
		"note": API_NOTE,
		"class": target,
		"parent": ClassDB.get_parent_class(target),
		"instantiable": ClassDB.can_instantiate(target),
		"inherited": not own_only,
		"properties": properties,
		"constants": constants,
		"methods": _signatures(ClassDB.class_get_method_list(target, own_only), query),
		"signals": _signatures(ClassDB.class_get_signal_list(target, own_only), query),
	})


func _project(target: String, query: String) -> void:
	if not FileAccess.file_exists("res://project.godot"):
		sdk.fail(self, "api --project requires a Godot project with project.godot")
		return
	var project := _scan_project()
	var all_scripts: Array = project["scripts"]
	var all_scenes: Array = project["scenes"]
	if target.is_empty():
		if query.is_empty():
			var cut := all_scripts.size() > MAX_SCRIPTS or all_scenes.size() > MAX_SCENES
			sdk.succeed(self, _listing(
				all_scripts.slice(0, MAX_SCRIPTS),
				all_scenes.slice(0, MAX_SCENES),
				cut,
				"Listing truncated at %d scripts or %d scenes; narrow with --search TEXT" % [MAX_SCRIPTS, MAX_SCENES]
			))
			return
		var matched_scripts := []
		for entry in all_scripts:
			var lines := _match_lines(_read_text(entry["path"]), query)
			if not _entry_matches(entry, query) and lines.is_empty():
				continue
			var item: Dictionary = entry.duplicate()
			if not lines.is_empty():
				item["lines"] = lines
			matched_scripts.append(item)
		var matched_scenes := []
		for path in all_scenes:
			if _scene_matches(path, query):
				matched_scenes.append(path)
		var cut := matched_scripts.size() > MAX_SCRIPTS or matched_scenes.size() > MAX_SCENES
		sdk.succeed(self, _listing(
			matched_scripts.slice(0, MAX_SCRIPTS),
			matched_scenes.slice(0, MAX_SCENES),
			cut,
			"Search matched more than %d scripts or %d scenes; refine --search TEXT" % [MAX_SCRIPTS, MAX_SCENES]
		))
		return
	var resolved := _resolve_script(target, all_scripts)
	if not resolved["error"].is_empty():
		sdk.fail(self, resolved["error"])
		return
	var path: String = resolved["path"]
	var script := ResourceLoader.load(path, "Script", ResourceLoader.CACHE_MODE_IGNORE) as Script
	if script == null:
		sdk.fail(self, "Cannot load project script: %s (see stderr for parse errors)" % path)
		return
	var properties := {}
	var exported := []
	var constant_map: Dictionary = script.get_script_constant_map()
	for info in script.get_script_property_list():
		if not (info.usage & PROPERTY_USAGE_SCRIPT_VARIABLE):
			continue
		if not query.is_empty() and String(info.name).findn(query) < 0:
			continue
		var property_name := String(info.name)
		properties[property_name] = _type(info)
		if info.usage & PROPERTY_USAGE_EDITOR:
			exported.append(property_name)
	exported.sort()
	var constants := {}
	for key in constant_map:
		var constant_name := String(key)
		if not query.is_empty() and constant_name.findn(query) < 0:
			continue
		constants[constant_name] = _safe(constant_map[key])
	sdk.succeed(self, {
		"source": "project",
		"path": path,
		"class_name": String(script.get_global_name()),
		"base": String(script.get_instance_base_type()),
		"tool": script.is_tool(),
		"properties": properties,
		"exported": exported,
		"constants": constants,
		"methods": _signatures(script.get_script_method_list(), query),
		"signals": _signatures(script.get_script_signal_list(), query),
	})


func _listing(scripts: Array, scenes: Array, cut: bool, hint: String) -> Dictionary:
	var result := {
		"source": "project",
		"main_scene": String(ProjectSettings.get_setting("application/run/main_scene", "")),
		"autoloads": _autoloads(),
		"scenes": scenes,
		"scripts": scripts,
		"truncated": cut,
	}
	if cut:
		result["hint"] = hint
	return result


func _scan_project() -> Dictionary:
	var scripts := []
	var scenes := []
	_walk("res://", scripts, scenes)
	scripts.sort_custom(func(first, second): return first["path"] < second["path"])
	scenes.sort()
	return {"scripts": scripts, "scenes": scenes}


func _walk(directory: String, scripts: Array, scenes: Array) -> void:
	var dir := DirAccess.open(directory)
	if dir == null:
		return
	dir.list_dir_begin()
	var entry := dir.get_next()
	while not entry.is_empty():
		if scan.skip_entry(dir, entry):
			entry = dir.get_next()
			continue
		var path := directory.path_join(entry)
		if dir.current_is_dir():
			_walk(path, scripts, scenes)
		elif scan.is_script(entry):
			scripts.append(_script_entry(path))
		elif scan.is_scene(entry):
			scenes.append(path)
		entry = dir.get_next()
	dir.list_dir_end()


func _script_entry(path: String) -> Dictionary:
	var info := {"path": path, "class_name": "", "base": "", "tool": false}
	var lines := _read_text(path).split("\n")
	var inspected := 0
	for line in lines:
		inspected += 1
		if inspected > 200:
			break
		var trimmed := line.strip_edges()
		if trimmed.begins_with("@tool"):
			info["tool"] = true
			continue
		if line.length() > 0 and (line[0] == " " or line[0] == "\t"):
			continue
		if trimmed.is_empty() or trimmed.begins_with("#") or trimmed.begins_with("@"):
			continue
		if trimmed.begins_with("class_name "):
			var rest := trimmed.substr("class_name ".length()).strip_edges()
			var parts := rest.split(" ", false)
			if parts.size() > 0:
				info["class_name"] = parts[0]
				if parts.size() > 2 and parts[1] == "extends":
					info["base"] = parts[2].trim_prefix("\"").trim_suffix("\"")
			continue
		if trimmed.begins_with("extends "):
			info["base"] = trimmed.substr("extends ".length()).strip_edges().trim_prefix("\"").trim_suffix("\"")
			continue
		if (
			trimmed.begins_with("func ")
			or trimmed.begins_with("static func ")
			or trimmed.begins_with("var ")
			or trimmed.begins_with("const ")
			or trimmed.begins_with("signal ")
			or trimmed.begins_with("enum ")
			or trimmed.begins_with("class ")
		):
			break
	return info


func _autoloads() -> Dictionary:
	var autoloads := {}
	for info in ProjectSettings.get_property_list():
		var name := String(info.name)
		if not name.begins_with("autoload/"):
			continue
		var value := String(ProjectSettings.get_setting(name))
		if value.begins_with("*"):
			value = value.substr(1)
		autoloads[name.substr("autoload/".length())] = value
	return autoloads


func _resolve_script(target: String, scripts: Array) -> Dictionary:
	if target.is_empty():
		return {"path": "", "error": "Project script not found: empty path"}
	var extension := target.get_extension().to_lower()
	if not extension.is_empty() and extension != "gd":
		return {"path": "", "error": "Project script must be a .gd file: " + target}
	if target.begins_with("res://"):
		for entry in scripts:
			if entry["path"] == target:
				return {"path": target, "error": ""}
		return {"path": "", "error": "Project script not found: %s. Run sclk api --project PROJECT to list scripts" % target}
	var exact := _matching_scripts(target, scripts, false)
	if exact.size() == 1:
		return {"path": exact[0], "error": ""}
	if exact.size() > 1:
		return {"path": "", "error": "Ambiguous project script name: %s (matches %s); use a res:// path" % [target, ", ".join(exact.slice(0, 4))]}
	var loose := _matching_scripts(target, scripts, true)
	if loose.size() == 1:
		return {"path": loose[0], "error": ""}
	if loose.size() > 1:
		return {"path": "", "error": "Ambiguous project script name: %s (matches %s); use a res:// path" % [target, ", ".join(loose.slice(0, 4))]}
	return {"path": "", "error": "Project script not found: %s. Run sclk api --project PROJECT --search NAME to find scripts" % target}


func _matching_scripts(target: String, scripts: Array, fold_case: bool) -> Array:
	var matches := []
	var wanted := target.to_lower() if fold_case else target
	for entry in scripts:
		var path: String = entry["path"]
		var script_class: String = entry["class_name"]
		var candidates := [
			script_class, path.get_file(), path.get_file().get_basename(),
			path.trim_prefix("res://"), path.trim_prefix("res://").get_basename(),
		]
		for candidate in candidates:
			var value: String = candidate.to_lower() if fold_case else candidate
			if value == wanted and not matches.has(path):
				matches.append(path)
				break
	matches.sort()
	return matches


func _entry_matches(entry: Dictionary, query: String) -> bool:
	for key in ["path", "class_name", "base"]:
		if String(entry[key]).findn(query) >= 0:
			return true
	return false


func _scene_matches(path: String, query: String) -> bool:
	if path.findn(query) >= 0:
		return true
	if path.to_lower().ends_with(".tscn") and _read_text(path).findn(query) >= 0:
		return true
	return false


func _match_lines(text: String, query: String) -> Array:
	var lines := []
	if query.is_empty():
		return lines
	var number := 0
	for line in text.split("\n"):
		number += 1
		if line.findn(query) >= 0:
			lines.append(number)
			if lines.size() >= MAX_MATCH_LINES:
				break
	return lines


func _read_text(path: String) -> String:
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return ""
	var text := file.get_as_text()
	file.close()
	return text


func _safe(value: Variant, depth: int = 0) -> Variant:
	if depth > 4:
		return str(value)
	match typeof(value):
		TYPE_NIL, TYPE_BOOL, TYPE_INT:
			return value
		TYPE_FLOAT:
			return value if is_finite(value) else str(value)
		TYPE_STRING, TYPE_STRING_NAME:
			return String(value)
		TYPE_ARRAY:
			var items := []
			for item in value:
				items.append(_safe(item, depth + 1))
			return items
		TYPE_DICTIONARY:
			var entries := {}
			for key in value:
				entries[String(key)] = _safe(value[key], depth + 1)
			return entries
		TYPE_OBJECT:
			if not is_instance_valid(value):
				return null
			if value is Resource and not value.resource_path.is_empty():
				return value.resource_path
			return value.get_class()
	return str(value)


func _type(info: Dictionary) -> String:
	if info.class_name != &"":
		return String(info.class_name)
	if info.type == TYPE_NIL:
		return "Variant" if info.usage & PROPERTY_USAGE_NIL_IS_VARIANT else "void"
	return type_string(info.type)


func _signatures(items: Array, query: String) -> Array:
	var result := []
	for item in items:
		if not query.is_empty() and String(item.name).findn(query) < 0:
			continue
		var params := []
		var defaults: Array = item.get("default_args", [])
		for arg in item.args:
			var text := "%s: %s" % [arg.name, _type(arg)]
			var index: int = params.size() - item.args.size() + defaults.size()
			if index >= 0:
				text += " = " + var_to_str(defaults[index])
			params.append(text)
		if item.flags & METHOD_FLAG_VARARG:
			params.append("...")
		var signature := "%s(%s)" % [item.name, ", ".join(params)]
		if item.has("return"):
			signature += " -> " + _type(item["return"])
		result.append(signature)
	return result
