extends SceneTree
## Scenelark SDK example: edits the saved main scene through the optional SDK.
## Run with:
##   sclk run PROJECT examples/edit.gd
## Moves Main/Player to x=137, saves res://main.tscn and reports one JSON result.

const SCENE_PATH := "res://main.tscn"
const PLAYER_NODE := "Player"
const TARGET_X := 137.0


func _initialize() -> void:
	var sdk_path := OS.get_environment("SCLK_SDK")
	if sdk_path.is_empty():
		printerr("SCLK_EDIT_FAILED: SCLK_SDK is not set")
		quit(1)
		return
	var sdk = load(sdk_path)
	if sdk == null:
		printerr("SCLK_EDIT_FAILED: cannot load SDK from " + sdk_path)
		quit(1)
		return
	var source = sdk.load_scene(SCENE_PATH)
	if source == null:
		sdk.fail(self, "cannot load " + SCENE_PATH)
		return
	var scene = source.instantiate(PackedScene.GEN_EDIT_STATE_MAIN)
	if scene == null:
		sdk.fail(self, "cannot instantiate " + SCENE_PATH)
		return
	var player = sdk.find_node(scene, PLAYER_NODE) as Node2D
	if player == null:
		scene.free()
		sdk.fail(self, "missing Node2D %s in %s" % [PLAYER_NODE, SCENE_PATH])
		return
	player.position.x = TARGET_X
	var saved_position: Vector2 = player.position
	var save_error: int = sdk.save_scene(scene, SCENE_PATH)
	scene.free()
	if save_error != OK:
		sdk.fail(self, "cannot save %s: %s" % [SCENE_PATH, error_string(save_error)])
		return
	sdk.succeed(self, {
		"scene": SCENE_PATH,
		"node": PLAYER_NODE,
		"position": [saved_position.x, saved_position.y],
	})
