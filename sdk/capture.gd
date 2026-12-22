extends SceneTree
## Run the scene normally and capture the root viewport after drawing.
## Arguments: [scene, absolute staging PNG path, physics steps]

const MAX_SCENES := 64

var sdk = load(OS.get_environment("SCLK_SDK"))


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 3 or not args[2].is_valid_int() or args[2].to_int() < 0:
		sdk.fail(self, "expected scene, absolute PNG path and nonnegative physics steps")
		return
	if DisplayServer.get_name() == "headless":
		sdk.fail(self, "capture requires a display and renderer; Linux needs xvfb-run, xauth and Mesa")
		return
	var output := args[1]
	var steps := args[2].to_int()
	var path := args[0]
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
	var error := change_scene_to_packed(packed)
	if error != OK:
		sdk.fail(self, "cannot instantiate scene %s: %s" % [path, error_string(error)])
		return
	await scene_changed
	if steps > 0:
		# physics_frame precedes gameplay. Draw after the last requested tick,
		# without letting a slow renderer batch additional ticks into that frame.
		Engine.max_physics_steps_per_frame = 1
		await physics_frame
		await sdk.wait_physics_steps(self, steps - 1)
	var image: Image = await sdk.capture_image(self)
	if image == null or image.is_empty():
		sdk.fail(self, "cannot capture root viewport")
		return
	# Rust provides a private staging directory and publishes the finished PNG
	# with an atomic no-replace hard link. Do not reuse even a staging file.
	var parent := DirAccess.open(output.get_base_dir())
	if (
		not output.is_absolute_path() or parent == null
		or parent.is_link(output.get_file())
		or FileAccess.file_exists(output) or DirAccess.dir_exists_absolute(output)
	):
		sdk.fail(self, "expected a new PNG file in an existing directory: " + output)
		return
	error = image.save_png(output)
	if error != OK:
		sdk.fail(self, "cannot save PNG: " + error_string(error))
		return
	sdk.succeed(self, {
		"scene": path, "output": output, "physics_steps": steps,
		"width": image.get_width(), "height": image.get_height(),
	})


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
