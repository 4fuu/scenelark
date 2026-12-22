# Running Scenelark

## Choose the editor

`sclk engine status` shows the selected executable path without launching it. Selection order is a nonempty `GODOT_BIN`, a verified managed installation, then `godot` on `PATH`. Invalid overrides and corrupt managed files fail rather than silently selecting another editor. Use the official Godot 4.8 stable editor; external editors are your responsibility.

`sclk engine install` explicitly installs the Linux x86-64 editor under `$XDG_CACHE_HOME/scenelark/4.8-stable` (default `~/.cache/scenelark/4.8-stable`). It verifies both archive and executable against pinned SHA-256 digests. A valid install works offline. Inspect and move a damaged cached binary aside before reinstalling. Templates are separate. The macOS build requires a separately installed editor; the real-engine checks target Linux.

## Run an external script

```text
sclk run PROJECT EXTERNAL.gd [--render] [--timeout SECONDS] [-- args...]
sclk play PROJECT EXTERNAL.gd [--timeout SECONDS] [-- args...]
```

Use an existing empty directory or one containing `project.godot`. `res://` resolves there. If you need imported assets or global classes, run `godot --headless --import` there first. This writes caches and sidecars. `run` and `play` never perform that import for you.

Keep scripts outside the project, including symlinks. Save this as `inspect.gd` outside the game and run `sclk run "$demo/game" inspect.gd` after the README example:

```gdscript
extends SceneTree

func _initialize():
    var sdk = load(OS.get_environment("SCLK_SDK"))
    var scene = ProjectSettings.get_setting("application/run/main_scene")
    if not scene:
        sdk.fail(self, "missing main scene")
        return
    sdk.succeed(self, {"scene": scene})
```

The optional [SDK](../sdk/scenelark.gd) lives in a temporary directory for this invocation only. To edit an existing scene, load it fresh with `sdk.load_scene(path)` and call **`source.instantiate(PackedScene.GEN_EDIT_STATE_MAIN)`** as in [edit.gd](../examples/edit.gd). Ordinary runtime instances can accidentally pin inherited scripts when saved. Use `find_node` on the instance, set `owner` on new nodes you want to keep, and check the `Error` from `save_scene`. Godot may omit unpinned overrides equal to inherited values. The SDK rejects compressed binary scenes on overwrite. Keep automation off game nodes and use ordinary `instantiate()` for playtests.

For input, call `press_key(KEY_RIGHT)`, `await sdk.wait_physics_steps(self, 30)` and `release_key(KEY_RIGHT)` on the SDK. Start at `process_frame` or `physics_frame` boundaries. `await sdk.capture_image(self)` waits for drawing and returns an image, or null without rendering. Save persistent results outside the temporary directory and the game. The playtest example expects a fresh absolute directory under an existing parent without symlinks, backslashes or dot components. Same-name projects can share Godot's `user://` and shader cache; give parallel Linux runs separate absolute `XDG_DATA_HOME` directories to isolate them.

On Debian 13, `xvfb-run` can fail with `X11 Display is not available` if `TMPDIR` contains spaces. For `sclk play` or `sclk run --render`, prefix the command with `TMPDIR=/tmp` or choose another writable temporary directory without spaces.

Plain scripts can write one UTF-8 JSON object directly to `SCLK_RESULT`, close the file and call `quit(0)`. Use `{"ok":true}` for success or `{"ok":false,"error":"reason"}` for failure. The CLI sends logs to stderr and one JSON result to stdout. Missing or invalid results, nonzero exits, detected errors and timeouts fail the command. Keep diagnostics enabled and report failures explicitly: log matching can miss suppressed errors or long messages without a backtrace.

The timeout defaults to 60 seconds and accepts positive values up to 86,400. Read arguments after `--` with `OS.get_cmdline_user_args()`. Godot trims whitespace and converts `%20` to spaces. Background jobs are unsupported. A nonblocking directory lock excludes competing Scenelark commands on the same project, including aliases.

## Copy and export

`snapshot PROJECT DIR` and `restore SNAPSHOT NEW_PROJECT` copy ordinary files, hidden and untracked files, and UID sidecars. They omit `.git` and `.godot`, reject links and special files in the copied tree, and never replace a destination. Use fresh external destinations with existing, symlink-free parents. Snapshots can contain private files; review before sharing.

For `sclk export PROJECT --preset Linux --output DIR`, configure a Linux x86-64 preset named `Linux` in `export_presets.cfg`, disable embedded PCK and install the matching 4.8 release template. Godot imports and exports a disposable copy with a 120-second engine timeout. Keep `game.x86_64` and `game.pck` together. Test the executable separately: export success does not establish game startup or gameplay correctness.

## Verify a build

On Debian 13 x86-64, [the orb setup](../.agents/setup) installs the build tools, Godot editor, Linux template and test dependencies. Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` and `python3 tests/verify.py`. The last command uses Cargo's reported binary and requires the official editor on `PATH` or in `GODOT_BIN`, Python 3.10+, Pillow and rendering dependencies. Python is not required to run `sclk`.

Run `python3 tests/check_export.py "$demo/game"` on the original three-file example before importing it. This independent check exports copies, launches the executable and rejects unexpected scripts in the pack. CI also runs the [packaged CLI check](../tests/package.sh) outside the checkout. The archives contain only `sclk`, including the embedded SDK. No release is published automatically.
