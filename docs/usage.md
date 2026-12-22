# Running Scenelark

Result commands print one JSON object on stdout and forward Godot logs to stderr; help, version, guide and example print text. Treat exit 0 with `"ok":true` as success. On failure, read `error` and stderr, then inspect the disk before retrying. Writes are not rolled back.

## Get guidance from the binary

No external guide or repository checkout is needed once `sclk` and Godot are installed:

- `sclk --help` prints the offline start guide, including a full demo workflow, the command list and the output contract. Every subcommand also has `--help` with its flags and usage.
- `sclk guide` prints the same start guide. `sclk guide eval`, `run`, `edit`, `play`, `export` and `sdk` print focused recipes; `sdk` prints the exact bundled SDK source.
- `sclk example create`, `edit` and `playtest` print complete external GDScript files to stdout.

## Choose the editor

`sclk engine status` shows the selected executable path without launching or downloading anything. Selection order is a nonempty `GODOT_BIN`, a verified managed installation, then `godot` on `PATH`. An invalid explicit override or corrupt managed binary fails instead of silently selecting another editor.

`sclk engine install` explicitly installs the Linux x86-64 editor under `$XDG_CACHE_HOME/scenelark/4.8-stable` (default `~/.cache/scenelark/4.8-stable`). It requires `curl` and `unzip`, verifies both the archive and the executable against pinned SHA-256 digests, and publishes atomically. A valid install works offline. If the cached binary is damaged, move it aside before reinstalling. Export templates are separate. macOS and Windows need a separately installed official Godot 4.8 stable editor. The real-engine game workflow targets Linux x86-64.

## Create, import and inspect

`sclk init PROJECT` creates a minimal standard project in a new or empty directory and refuses existing content.

`sclk import PROJECT [--timeout SECONDS]` requires `project.godot` and runs Godot's import pass in place. It writes caches and sidecars, so snapshot first and keep other writers out. The timeout defaults to 300 seconds. `run`, `play`, `eval`, `inspect` and `capture` never import for you; run `sclk import` first when a project needs assets, UIDs or global classes.

```text
sclk inspect PROJECT [--scene res://...] [--node PATH]
```

`inspect` loads the saved scene, defaulting to `application/run/main_scene`, and instantiates it off-tree. It does not add the scene to the tree, so `_ready`, physics and gameplay do not run. `_init`, property getters and project autoloads can still execute while the scene is instantiated or properties are read, so `inspect` is not guaranteed to be side-effect free. Without `--node` it lists the node hierarchy. With `--node` it reports one node and its editor-visible properties. Use a path relative to the scene root, such as `Player`, `Player/Sprite2D`, or `.` for the root. Output is capped at 512 nodes, 32 groups per node, 256 properties and 512 characters per text value; the `truncated` field reports when a cap applied.

`inspect` describes the saved scene. To observe state after `_ready` or simulation, use `sclk eval` or a `run` or `play` script. Verify saved edits with a fresh `inspect`.

## Discover engine API

```text
sclk api --search camera
sclk api Camera3D
sclk api Camera3D --search position
```

`sclk api` starts the installed editor headless in an empty temporary project and queries engine class metadata. It never loads your game. A search-only query lists matching classes. A class query without `--search` lists that class's own members; with `--search` it includes inherited members and filters by name.

This is engine metadata, not a guarantee that every listed member is callable from an ordinary game `SceneTree`, and it does not include project scripts, autoloads or global classes. For example, `EditorInterface` appears in the class list but its editor-only methods are not available in a game scene. Use `inspect` for project nodes and `eval` or a `run` or `play` script to test what actually works at runtime.

## Run an external script

```text
sclk run PROJECT EXTERNAL.gd [--render] [--timeout SECONDS] [-- args...]
sclk play PROJECT EXTERNAL.gd [--timeout SECONDS] [-- args...]
```

`PROJECT` must be an existing empty directory or one containing `project.godot`; `res://` resolves there. Keep the entry script outside the project, including its resolved symlink target. Paths that Godot would reinterpret, such as leading or trailing whitespace, newlines, `%20` or non-UTF-8 bytes, are rejected, as are backslashes on Unix. `run` launches headless by default. `run --render` and `play` enable rendering. The timeout defaults to 60 seconds and accepts positive values up to 86,400. Arguments after `--` are forwarded without shell evaluation and read with `OS.get_cmdline_user_args()`; Godot's own whitespace and `%20` transformations still apply.

A nonblocking directory lock excludes competing Scenelark commands on the same project, including aliases. Unrelated projects run in parallel. The lock does not coordinate with the Godot editor or other filesystem writers. Background jobs are unsupported.

The script runs as an `extends SceneTree` entry point, not an `EditorPlugin`. Finish exactly once. With the SDK, call `sdk.succeed` or `sdk.fail`. Without it, write one UTF-8 JSON object directly to `SCLK_RESULT`, close the file and call `quit(0)`: `{"ok":true}` for success, or `{"ok":false,"error":"reason"}` for failure. The CLI forwards the trimmed original result plus a newline, preserving number formatting and key order. Missing or invalid results, nonzero exits, detected engine errors and timeouts fail the command. Keep diagnostics enabled; log scanning can miss suppressed errors or long messages without a backtrace.

```gdscript
extends SceneTree

func _initialize():
    var sdk = load(OS.get_environment("SCLK_SDK"))
    var args = OS.get_cmdline_user_args()
    if args.is_empty():
        sdk.fail(self, "expected a resource path")
        return
    sdk.succeed(self, {"exists": ResourceLoader.exists(args[0])})
```

Save this outside the game as `probe.gd` and run `sclk run game probe.gd -- res://main.tscn`.

The optional [SDK](../sdk/scenelark.gd) lives in a private temporary directory for the invocation and is passed in `SCLK_SDK`. Load it at runtime; do not add it to `res://` or attach it to saved nodes. It provides scene loading and saving, node lookup, key and mouse input, physics waits, capture and explicit result reporting. Scripts must release keys they hold. Use `sclk guide sdk` for the exact source.

## Evaluate a function body

```text
sclk eval PROJECT [CODE] [--render] [--timeout SECONDS]
```

`eval` runs a GDScript function body, passed as an argument or read from stdin. `self` is a fresh `SceneTree` and `sdk` is preloaded. Use `return`, not `quit` or `sdk.succeed`. The JSON result is `{"ok":true,"value":...}`. Convert vectors to arrays and objects to fields. A returned `false` is a value, not a failed check. For a failed assertion, call `push_error("reason")` and return; the detected engine error fails the command. Start the first line of the body at column 1. `await` works. There is no sandbox or rollback. The timeout defaults to 60 seconds; use `--render` for GPU resources.

To run a scene, call `change_scene_to_packed(packed)`, check the returned `Error`, then `await scene_changed`. Adding a scene with `root.add_child(scene)` does not set `current_scene`.

```sh
sclk eval game 'return ProjectSettings.get_setting("application/run/main_scene")'
sclk eval game <<'GD'
var packed = sdk.load_scene("res://main.tscn")
var err = change_scene_to_packed(packed)
if err != OK:
    push_error(error_string(err))
    return err
await scene_changed
await sdk.wait_physics_steps(self, 3)
return current_scene.get_child_count()
GD
```

For top-level functions, custom classes or a custom exit protocol, use `sclk guide run` and an external script.

## Capture a frame

```text
sclk capture PROJECT OUTPUT.png [--scene res://...] [--steps N]
```

`capture` runs the scene normally, waits `--steps` physics steps (default 5) and saves the root viewport after drawing. `OUTPUT.png` must be a new `.png` file outside the project, in an existing directory without symlink components. `--scene` defaults to the main scene. Rendering is required: on Linux `sclk` uses `xvfb-run` with Mesa software OpenGL, GL Compatibility and dummy audio, so install `xvfb`, `xauth`, `libgl1-mesa-dri` and `libglx-mesa0` alongside Godot's X11 dependencies. On Debian 13, keep temporary directories free of spaces if `xvfb-run` reports `X11 Display is not available`. macOS and Windows need a graphical session. `capture` uses a 60-second timeout.

## Edit and save

Close the editor and take a snapshot first: `sclk snapshot game backup`. Use `sclk inspect game` to find node paths, and pass `--scene res://other.tscn` for another scene. Use a fresh name for each new child. To edit through the SDK:

```sh
sclk eval game <<'GD'
var scene = sdk.load_scene("res://main.tscn").instantiate(PackedScene.GEN_EDIT_STATE_MAIN)
var label = Label.new()
label.name = "Score"
label.text = "Score: 0"
scene.add_child(label)
label.owner = scene
var err = sdk.save_scene(scene, "res://main.tscn")
scene.free()
if err != OK:
    push_error(error_string(err))
return error_string(err)
GD
sclk inspect game --node Score
```

Use `PackedScene.GEN_EDIT_STATE_MAIN` when editing to preserve inherited scripts; an ordinary runtime instance can pin inherited scripts when saved. Set `owner` on every new node you intend to pack. `sdk.save_scene` preserves existing scene UIDs and rejects compressed binary scenes on overwrite. Check the returned error. For resources, use `ResourceSaver.save(resource, "res://item.tres")`; for settings, use `ProjectSettings.set_setting(key, value)` and then `ProjectSettings.save()`. Run `sclk import game` after adding assets. Verify saved changes in a fresh command. To recover, run `sclk restore backup clean-game` and inspect the new copy. There is no in-place undo.

## Playtest with input

Use the unedited game from `sclk --help` or a restored copy. Rendering prerequisites are the same as for `capture`. Output paths must be fresh absolute directories outside the game, under an existing parent without symlinks, backslashes or `.` and `..` components.

```sh
sclk capture original frame.png --steps 10
sclk example playtest > playtest.gd
sclk play original playtest.gd -- "$PWD/right" right
sclk play original playtest.gd -- "$PWD/idle" idle
```

Compare `before.png` and `after.png`. With right input the player moves from x=100 to x=160; idle stays at x=100. The bundled example assumes the demo layout and POSIX paths. For another game, load its scene with `sdk.load_scene(path)`, pass the `PackedScene` to `change_scene_to_packed(packed)`, check the returned `Error`, then `await scene_changed`. Adding a scene with `root.add_child(scene)` does not set `current_scene`. Use `sdk.press_key(KEY_RIGHT)`, `await sdk.wait_physics_steps(self, 30)` and `sdk.release_key(KEY_RIGHT)`. For UI clicks, `await sdk.click(self, Vector2(80, 40))`. Use `await sdk.capture_image(self)` after input and check both game state and pixels. Same-name projects can share Godot's `user://` and shader cache; give parallel Linux runs separate absolute `XDG_DATA_HOME` directories.

## Copy and export

`sclk snapshot PROJECT DIR` and `sclk restore SNAPSHOT NEW_PROJECT` copy ordinary files, hidden and untracked files, and UID sidecars. They omit `.git` and `.godot`, reject links and special files in the copied tree, and never replace a destination. Use fresh external destinations with existing, symlink-free parents. Staging happens on the destination filesystem and publication does not replace an existing target. Snapshots can contain private files; review before sharing.

`sclk export PROJECT --preset Linux --output DIR` is Linux x86-64 only. Configure a Linux x86-64 preset in `export_presets.cfg`, disable embedded PCK and install the matching Godot 4.8 release template. Godot imports and exports a disposable copy with a 120-second engine timeout. `DIR` must be a new directory outside the project. Keep `game.x86_64` and `game.pck` together. Test the executable separately: export success does not establish game startup or gameplay correctness.

## Verify a build

On Debian 13 x86-64, [the orb setup](../.agents/setup) installs the build tools, Godot editor, Linux template and test dependencies. Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` and `python3 tests/verify.py`. The last command uses Cargo's reported binary and requires the official editor on `PATH` or in `GODOT_BIN`, Python 3.10+, Pillow and rendering dependencies. Python is not required to run `sclk`.

Run this independent check on the original three-file example before importing it. It exports copies, launches the executable and rejects unexpected scripts in the pack:

```sh
work=$(mktemp -d)
mkdir "$work/game"
sclk example create > "$work/create.gd"
sclk run "$work/game" "$work/create.gd"
python3 tests/check_export.py "$work/game"
```

CI also runs the [packaged CLI check](../tests/package.sh) outside the checkout. The archives contain only `sclk`, including the embedded SDK. Publication is a separate authorized release step described in [releasing sclk](release.md) and [installation](installation.md).
