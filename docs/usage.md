# Running Scenelark

Scenelark is self-guiding for agents: `--help`, guide topics and example scripts are built into the binary, and missing-scene failures and truncation hints name the next step. Default `inspect` loads a saved scene off-tree without starting it; `inspect --runtime` starts the scene, and `api --project` loads project settings, autoloads and scripts even though it does not start the main scene. Snapshot first and keep other writers out. Result commands print one JSON object on stdout and forward Godot logs to stderr; help, version, guide and example print text. Treat exit 0 with `"ok":true` as success. On failure, read `error` and stderr, then inspect the disk before retrying. Writes are not rolled back.

## Get guidance from the binary

No external guide or repository checkout is needed; the binary embeds the guides and can acquire Godot 4.8 stable on first need:

- `sclk --help` prints the embedded start guide, including a full demo workflow, the command list and the output contract. Every subcommand has `--help` with its flags and usage; several embed the matching focused guide.
- `sclk guide` prints the start guide. Topics are `start`, `api`, `inspect`, `capture`, `import`, `eval`, `run`, `edit`, `play`, `export` and `sdk`; `sdk` prints the exact bundled SDK source.
- `sclk example create`, `edit` and `playtest` print complete external GDScript files to stdout.

## Choose the editor

A command that runs a project or script selects, in order, a nonempty `GODOT_BIN` (trusted for runs), a verified managed cache, or a compatible Godot 4.8 stable `godot` on `PATH`. If none is usable, the first command downloads and verifies the official editor for Linux x86-64, macOS arm64 or Windows x86-64, then publishes it atomically into the user cache. An invalid explicit override or corrupt managed cache fails instead of silently selecting another editor. Managed installs support those three targets.

The cache root is the first nonempty absolute `XDG_CACHE_HOME`, then on Windows an absolute `LOCALAPPDATA`, then `$HOME/.cache` with an absolute `HOME`; relative values are ignored. Managed files live under `<cache>/scenelark/4.8-stable`. Downloads use `curl` plus `unzip` on Linux and macOS, or `curl.exe` plus `tar.exe` on Windows. Both the archive and the extracted executable (or macOS app bundle) are checked against pinned SHA-256 digests. During commands that run a project, a cache destination that resolves inside that project is rejected before creating directories.

`sclk engine status` only locates the selected executable path: it still SHA-256 checks a managed cache, but it does not launch Godot, version-check `GODOT_BIN` or `PATH`, or download anything. Runs trust a nonempty `GODOT_BIN` without a version check, so a wrapper that does not implement `--version` still runs; when rendering is requested, the renderer still reads a frame. `sclk doctor` probes the version and reports a probe failure. `sclk doctor [--renderer MODE]` never downloads; it verifies the selected editor's version, checks platform tools and the requested renderer, reads a frame, and prints one diagnostic JSON object with `engine`, `dependencies`, `renderer`, `failures` and `next_steps`, exiting nonzero when `ok` is false. `sclk engine install` explicitly installs the pinned editor for the current platform; a valid cache is reused, `--offline` uses the cache only, and a damaged cache fails so you can move it aside before reinstalling.

`--offline` (accepted anywhere before `--`) or `SCLK_OFFLINE=1` disables downloads by `sclk` only: a usable editor (`GODOT_BIN`, verified cache or compatible `PATH`) must already be available, and export additionally needs an existing template. It does not block network access from Godot or project scripts.

## Choose rendering

`--renderer auto|gpu|software` is accepted by `run`, `eval`, `play`, `capture` and `doctor`. Passing `--renderer` enables rendering for `run` and `eval`; `--render` is shorthand for `--renderer auto`. Default `run` and `eval` are headless, while `play` and `capture` always render and `doctor` diagnoses rendering by default. `--renderer` after `--` is forwarded to the script.

`auto` prefers an available native rendering context on all three platforms, including native software rendering. On Linux, when there is no display or the native context fails, it falls back to `xvfb-run` with Mesa software OpenGL, GL Compatibility and dummy audio; that fallback needs `xvfb-run`, `Xvfb`, `xauth`, Mesa OpenGL (`libgl1-mesa-dri`, `libglx-mesa0`) and a `TMPDIR` without spaces. macOS and Windows rendering needs a graphical session. Explicit `software` is Linux only and uses the Xvfb and Mesa path. `gpu` rejects a software renderer or a context it cannot classify as GPU, and reports the probe failure.

## Create and import

`sclk init PROJECT` writes only `project.godot` in a new or empty directory and refuses existing content. It does not create a main scene; use `sclk example create` for a complete game.

`sclk import PROJECT [--timeout SECONDS]` requires `project.godot` and runs the selected Godot editor with `--headless --path . --import`. It writes `.godot` caches and `.uid` sidecars inside the project, so close the editor and take a snapshot first. Run it after adding assets or scripts with `class_name`, before `play`, `eval`, `inspect` or `capture` need them. Output is `{"ok":true,"project":...}` with the canonical project path. The timeout defaults to 300 seconds and accepts up to 86,400. Import does not edit scripts or scenes, but a failed import can leave partial cache files. Other commands never import for you.

## Inspect saved and runtime scenes

```text
sclk inspect PROJECT [--scene res://...] [--node PATH] [--search QUERY] [--runtime]
```

By default `inspect` instantiates the saved scene from `application/run/main_scene` off-tree. This skips the inspected scene's `_ready` and physics callbacks. Project autoloads can still run `_ready`, and constructors, `_init`, property getters and setters and static initialization can write files. Snapshot before inspecting. Run `sclk import` before inspecting scenes with imported assets.

`--runtime` loads the scene with `change_scene_to_packed` and awaits `scene_changed`, so `_ready` changes, `current_scene` and runtime children are visible after `_ready`. Use it to observe live scene state without writing a script; use `sclk eval` or `play` when you also need input, simulation or assertions.

Without `--node` or `--search`, `inspect` lists the node hierarchy. `--node` reports one node and its editor-visible properties. Paths resolve relative to the scene root first; a root-name prefix is optional, so `Player` and `Main/Player` both work, and `.` is the root. Absolute paths, subnames and `..` are rejected. `--search QUERY` finds nodes by name, path, type or script instead of listing all nodes; combine it with `--node` to search within a subtree. A missing main scene error lists found scenes and tells you to rerun with `--scene`; a missing node suggests `--search`.

Output is JSON for the hierarchy, one node or a search, with `scene`, `runtime` and `truncated` fields. Properties are editor-visible values; objects show resource or node paths, collections show type and size, and non-finite floats show as strings. Limits are 512 nodes, 256 properties, 32 groups per node, 512 characters per text value and 128 search matches. `truncated` is true when a limit was hit; it is a hint, not an error, and `hint` names the next step, such as adding `--search NAME` or `--node PATH`.

Verify saved edits with a fresh `inspect`; `inspect --runtime` shows `_ready` changes.

## Discover engine API and project scripts

Engine metadata:

```text
sclk api --search camera
sclk api Camera3D
sclk api Camera3D --search position
sclk api Node2D --search add_child
```

Without `--project`, `sclk api` starts the installed editor headless in an empty temporary project and queries ClassDB without opening your project. A search-only query lists matching classes. A class query without `--search` lists that class's own properties, constants, methods and signals; with `--search` it includes inherited members and filters by name. Output has `source:"ClassDB"`, `parent`, `instantiable`, `inherited`, `properties`, `constants`, `methods`, `signals` and a note.

This is ClassDB metadata, not a runtime availability check: editor or server classes such as `EditorInterface` may be listed even though a game `SceneTree` cannot call them. It excludes project scripts. Verify an API with `sclk eval` before relying on it at runtime.

Project discovery:

```text
sclk api --project game
sclk api --project game --search fire
sclk api --project game player.gd
sclk api --project game player.gd --search speed
```

`--project` does not start the main scene, but project mode is not guaranteed side-effect-free: Godot loads project settings and autoloads, and loading a script can run static initialization or constructors. Snapshot first and keep other writers out. It requires `project.godot` and reports the main scene, scenes, autoloads and scripts. Listing scans real `.gd` and scene files under `res://`, skipping hidden entries and symlinks, and reports script `path`, `class_name`, `base` and `tool` plus scene paths and autoloads. Matching happens before output limits: `--search` matches script path, class name, base and file text (adding matching line numbers, at most 5 per script), plus scene paths and `.tscn` text. At most 256 scripts and 256 scenes are printed per result; `truncated` is true only when matched output was cut, with a `hint` to refine the search. It is a hint, not an error. Script targets are selected only from traversed real project files; `res://` paths, relative paths and symlinks cannot load files outside the project. A script detail query accepts a path, `class_name` or unique basename and reports path, class name, base, tool, properties, exported values, constants, methods and signals; `--search` filters members. Base-class engine members are available through `sclk api <base>`. Parse errors in a loaded script print on stderr and fail the command. For runtime script methods on a scene instance, use `sclk eval` with `get_script().get_script_method_list()`. Run `sclk import` before using global classes or project scripts in a game run.

## Run an external script

```text
sclk run PROJECT EXTERNAL.gd [--render] [--renderer MODE] [--timeout SECONDS] [-- args...]
sclk play PROJECT EXTERNAL.gd [--renderer MODE] [--timeout SECONDS] [-- args...]
```

`PROJECT` must be an existing empty directory or one containing `project.godot`; `res://` resolves there. Keep the entry script outside the project, including its resolved symlink target. Paths that Godot would reinterpret, such as leading or trailing whitespace, newlines, `%20` or non-UTF-8 bytes, are rejected, as are backslashes on Unix. `run` launches headless by default; `--render` or `--renderer MODE` enables rendering, while `play` always renders and accepts `--renderer`. The timeout defaults to 60 seconds and accepts positive values up to 86,400. Arguments after `--` are forwarded without shell evaluation and read with `OS.get_cmdline_user_args()`; Godot's own whitespace and `%20` transformations still apply.

A nonblocking directory lock excludes competing Scenelark commands on the same project, including aliases. Unrelated projects run in parallel. The lock does not coordinate with the Godot editor or other filesystem writers. Background jobs are unsupported. Scenelark is not a GUI controller: it runs `SceneTree` scripts headless or with rendering (`--render` or `--renderer`); `--editor --script` is unsupported.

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

Save this outside the game as `probe.gd` and run `sclk run game probe.gd -- res://main.tscn`. `sclk guide run` contains the same probe between copy markers.

The optional [SDK](../sdk/scenelark.gd) lives in a private temporary directory for the invocation and is passed in `SCLK_SDK`. Load it at runtime; do not add it to `res://` or attach it to saved nodes. It provides scene loading and saving, node lookup, key and mouse input, physics waits, capture and explicit result reporting. Scripts must release keys they hold. Use `sclk guide sdk` for the exact source.

## Evaluate a function body

```text
sclk eval PROJECT [CODE] [--render] [--renderer MODE] [--timeout SECONDS]
```

`eval` runs a GDScript function body, passed as an argument or read from stdin. `self` is a fresh `SceneTree` and `sdk` is preloaded. Use `return`, not `quit` or `sdk.succeed`. The JSON result is `{"ok":true,"value":...}`. Convert vectors to arrays and objects to fields; other types stringify. A returned `false` is a value, not a failed check. For a failed assertion, call `push_error("reason")` and return; runtime and parse errors fail the command with diagnostics on stderr. There is no sandbox or rollback. The timeout defaults to 60 seconds and accepts up to 86,400; `--render` or `--renderer MODE` enables rendering for GPU resources, and the default is headless.

Start the first line of the body at column 1. The body is reindented one level (leading tabs become four spaces), but lines inside triple-quoted strings are kept verbatim, so multiline text is not rewritten; escaped newlines such as `\n` are also safe. Generated `task.gd` starts your body at line 3: subtract 2 from `task.gd` line numbers in diagnostics. `await` works.

To run a scene, use Godot's default cached loader, `load("res://main.tscn")` or `ResourceLoader.load(path, "PackedScene")`, call `change_scene_to_packed(packed)`, check the returned `Error`, then `await scene_changed`. Keep `sdk.load_scene` for editing: it deep-refreshes resources and can replace objects preloaded by autoloads. Adding a scene with `root.add_child(scene)` does not set `current_scene`.

```sh
sclk eval game 'return ProjectSettings.get_setting("application/run/main_scene")'
sclk eval game <<'GD'
var err = change_scene_to_packed(load("res://main.tscn"))
if err != OK:
    push_error(error_string(err))
    return
await scene_changed
return {"scene": String(current_scene.name), "children": current_scene.get_child_count()}
GD
```

For top-level functions, custom classes or a custom exit protocol, use `sclk guide run` and an external script. For project scripts use `sclk api --project game`; for native APIs use `sclk api AnimationPlayer --search play`.

## Capture a frame

```text
sclk capture PROJECT OUTPUT.png [--scene res://...] [--steps N] [--renderer MODE]
```

`capture` loads the scene with `change_scene_to_packed`, awaits `scene_changed`, runs `--steps` physics steps (default 5) and saves the root viewport after drawing. Each capture restarts the scene. For input, waiting, assertions and a screenshot in one process, use `sclk play` or `sclk eval --render` with `await sdk.capture_image(self)`. Check for `null` before reading pixels. Headless eval cannot capture a frame.

`OUTPUT.png` must end with `.png` and name a new file outside the project, with no existing file or symlink, an existing parent directory and no `.` or `..` components. Parent paths that Godot would rewrite, such as `%20`, backslashes on Unix, edge spaces or newlines, are rejected. The CLI writes a private staging file in that parent and publishes with a no-replace hard link only after success, so failures leave no output. Output is `{"ok":true,"scene":...,"output":...,"physics_steps":...,"width":...,"height":...}` with the absolute published path. If `application/run/main_scene` is not configured, the error lists found scenes and tells you to rerun with `--scene`.

`--scene` defaults to the main scene. `capture` renders with `--renderer auto` by default; see [Choose rendering](#choose-rendering) for `auto`, `gpu` and `software`. On Linux the `auto` fallback needs `xvfb-run`, `Xvfb`, `xauth`, Mesa OpenGL (`libgl1-mesa-dri`, `libglx-mesa0`) and a `TMPDIR` free of spaces. macOS and Windows need a graphical session; on Windows, output paths may use a local drive such as `C:/out/frame.png`. `capture` uses a 60-second timeout.

## Edit and save

Close the editor and take a snapshot first: `sclk snapshot game backup`. After `sclk init game`, follow `sclk guide edit` to create the first scene. Use `sclk inspect game` to find node paths (`Player` and `Main/Player` both work), `sclk inspect game --scene res://other.tscn` for another scene and `sclk api --project game player.gd` for script members. Use a fresh name for each new child. To edit through the SDK:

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

Use `PackedScene.GEN_EDIT_STATE_MAIN` when editing to preserve inherited scripts; an ordinary runtime instance can pin inherited scripts when saved. Set `owner` on every new node you intend to pack. `sdk.load_scene` deep-refreshes the scene for editing and saving; use Godot's native `load` cache in runtime eval and playtest scripts. `sdk.save_scene` preserves existing scene UIDs and rejects compressed binary scenes on overwrite. Check the returned error. For resources, use `ResourceSaver.save(resource, "res://item.tres")`; for settings, use `ProjectSettings.set_setting(key, value)` and then `ProjectSettings.save()`. Run `sclk import game` after adding assets. Verify saved changes in a fresh command; `sclk inspect --runtime` shows `_ready` changes. To recover, run `sclk restore backup clean-game` and inspect the new copy. There is no in-place undo.

## Playtest with input

Use the unedited game from `sclk --help` or a restored copy. `play` renders with `--renderer auto` by default and accepts `auto`, `gpu` or `software`; rendering prerequisites are the same as for `capture`. Output paths must be new absolute directories outside the game, under an existing parent without symlinks or `.` and `..` components. The example below uses POSIX shell expansion (`$PWD`) on Unix; on Windows pass local drive paths such as `C:/work/right` with forward slashes, not POSIX shell expansion or UNC paths.

```sh
sclk capture original play_frame.png --steps 10
sclk example playtest > playtest.gd
sclk play original playtest.gd -- "$PWD/right" right
sclk play original playtest.gd -- "$PWD/idle" idle
```

Compare `before.png` and `after.png`. With right input the player moves from x=100 to x=160; idle stays at x=100. The bundled example assumes the demo layout. For input and screenshots in one process use `play` or `eval --render` as shown in `sclk guide play`.

For another game, load its scene with Godot's default cached loader, `load(path)` or `ResourceLoader.load(path, "PackedScene")` (not `sdk.load_scene`, which deep-refreshes and is for editing), pass the `PackedScene` to `change_scene_to_packed(packed)`, check the returned `Error`, then `await scene_changed`. Adding a scene with `root.add_child(scene)` does not set `current_scene`. After `scene_changed`, call methods on the live node and use `sdk.press_key(KEY_RIGHT)`, `await sdk.wait_physics_steps(self, 30)` and `sdk.release_key(KEY_RIGHT)`. For UI clicks, `await sdk.click(self, Vector2(80, 40))`. Use `await sdk.capture_image(self)` after input and check both state and pixels. Hold and release every key you press. `sclk inspect game --runtime` reports live state without writing a script.

```sh
sclk eval original --render <<'GD'
var err = change_scene_to_packed(load("res://main.tscn"))
if err != OK:
    push_error(error_string(err))
    return
await scene_changed
var player = current_scene.get_node("Player")
sdk.press_key(KEY_RIGHT)
await sdk.wait_physics_steps(self, 30)
sdk.release_key(KEY_RIGHT)
return {"scene": String(current_scene.name), "x": player.position.x}
GD
```

Same-name projects can share Godot's `user://` and shader cache; give parallel Linux runs separate absolute `XDG_DATA_HOME` directories.

## Copy and export

`sclk snapshot PROJECT DIR` and `sclk restore SNAPSHOT NEW_PROJECT` copy ordinary files, hidden and untracked files, and UID sidecars. They omit `.git` and `.godot`, reject links and special files in the copied tree, and never replace a destination. Use fresh external destinations with existing, symlink-free parents. Staging happens on the destination filesystem and publication does not replace an existing target. Snapshots can contain private files; review before sharing.

`sclk export PROJECT --preset Linux --output DIR` is Linux x86-64 only. Configure a Linux x86-64 preset in `export_presets.cfg` with a separate PCK. Export validates the preset name, Linux platform and x86_64 architecture before looking up a template, and fails if the preset is missing or incompatible. If the preset sets a nonempty `custom_template/release`, its path must resolve to a file, either an absolute path or a path inside the project root (`res://` is also accepted). An invalid custom path fails the export instead of falling back to another template. Only when `custom_template/release` is unset or empty does export check the standard user template at `$XDG_DATA_HOME/godot/export_templates/4.8.stable/linux_release.x86_64` (default `~/.local/share/...`), then the managed cache at `<cache>/scenelark/4.8-stable/linux_release.x86_64`. If none exists, the first export downloads the official Godot 4.8 export templates archive (1.35 GB) and caches only `linux_release.x86_64` after SHA-256 verification. `--offline` or `SCLK_OFFLINE=1` forbids the download and requires a valid existing template; a corrupt cached template fails, so move it aside before reinstalling. Export checks for the Linux executable and separate PCK after the export run. Godot imports and exports a disposable copy with a 120-second engine timeout and never edits the source project. `DIR` must be a new directory outside the project. Output is `{"ok":true,"executable":...,"pck":...}`. Keep `game.x86_64` and `game.pck` together. Launch the result independently to verify startup; export success does not establish game startup or gameplay correctness. Do not put automation scripts under `res://`, even as symlinks.

## Verify a build

On Debian 13 x86-64, [the orb setup](../.agents/setup) installs the build tools, Godot editor, Linux template and test dependencies. Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` and `python3 tests/verify.py`. The last command builds the binary, runs the original 33 acceptance tests and every other discovered `test_*.py` module, including agent CLI tests, against that binary. It requires the official editor on `PATH` or in `GODOT_BIN`, Python 3.10+, Pillow and rendering dependencies. Python is not required to run `sclk`.

Run this independent check on the original three-file example before importing it. It exports copies, launches the executable and rejects unexpected scripts in the pack:

```sh
work=$(mktemp -d)
mkdir "$work/game"
sclk example create > "$work/create.gd"
sclk run "$work/game" "$work/create.gd"
python3 tests/check_export.py "$work/game"
```

CI also runs the [packaged CLI check](../tests/package.sh) outside the checkout. The archives contain `sclk` and `LICENSE`, including the embedded SDK. Publication is a separate authorized release step described in [releasing sclk](release.md) and [installation](installation.md).
