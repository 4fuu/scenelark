extends SceneTree
## Run the scene normally and capture the root viewport after drawing.

var sdk = load(OS.get_environment("SCLK_SDK"))


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 3 or not args[2].is_valid_int() or args[2].to_int() < 0:
		sdk.fail(self, "expected scene, absolute PNG path and nonnegative physics steps")
		return
	if DisplayServer.get_name() == "headless":
		sdk.fail(self, "capture requires rendering; rerun with --render")
		return
	var output := args[1]
	var steps := args[2].to_int()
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
	var error := change_scene_to_packed(packed)
	if error != OK:
		sdk.fail(self, "cannot instantiate scene: " + path + ": " + error_string(error))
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
