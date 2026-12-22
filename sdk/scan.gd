extends RefCounted
## Shared project discovery helpers for built-in CLI scripts.

const MAX_HINT_SCENES := 64


static func is_scene(entry: String) -> bool:
	var lower := entry.to_lower()
	return lower.ends_with(".tscn") or lower.ends_with(".scn")


static func is_script(entry: String) -> bool:
	return entry.to_lower().ends_with(".gd")


static func skip_entry(dir: DirAccess, entry: String) -> bool:
	return entry.begins_with(".") or dir.is_link(entry)


static func find_scenes(limit: int = MAX_HINT_SCENES) -> Array:
	var scenes := []
	_walk_scenes("res://", scenes, limit)
	scenes.sort()
	return scenes


static func _walk_scenes(directory: String, scenes: Array, limit: int) -> void:
	if scenes.size() >= limit:
		return
	var dir := DirAccess.open(directory)
	if dir == null:
		return
	dir.list_dir_begin()
	var entry := dir.get_next()
	while not entry.is_empty():
		if scenes.size() >= limit:
			break
		if skip_entry(dir, entry):
			entry = dir.get_next()
			continue
		var path := directory.path_join(entry)
		if dir.current_is_dir():
			_walk_scenes(path, scenes, limit)
		elif is_scene(entry):
			scenes.append(path)
		entry = dir.get_next()
	dir.list_dir_end()


static func missing_main_scene_error(limit: int = MAX_HINT_SCENES) -> String:
	var scenes := find_scenes(limit)
	var message := "application/run/main_scene is not configured"
	if scenes.is_empty():
		message += "; no .tscn or .scn files found under res://; see sclk guide edit to create the first scene"
	elif scenes.size() == 1:
		message += "; rerun with --scene " + scenes[0]
	else:
		message += "; rerun with --scene PATH. Found scenes: " + ", ".join(scenes.slice(0, 8))
		if scenes.size() > 8:
			message += ", ..."
	return message
