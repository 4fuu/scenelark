# Scenelark

Scenelark (`sclk`) lets coding agents edit and playtest Godot projects from the command line. Each run starts a fresh Godot process and runs a native GDScript file outside the game project. No editor UI or project plugin is required.

This is a **Linux x86-64 proof of concept**. Run only trusted projects and scripts. Both have your account's permissions, including project autoloads. Failed runs can leave changes on disk. Inspect them before retrying and run only one writer per project.

## Create a game

From the repository root, use Python 3.10 or later and the [Godot 4.8 stable editor binary](https://github.com/godotengine/godot/releases/tag/4.8-stable). Put `godot` on `PATH` or set `GODOT_BIN` to its absolute path.

```sh
demo=$(mktemp -d)
mkdir "$demo/game"
./sclk run "$demo/game" examples/create.gd
"${GODOT_BIN:-godot}" --headless --path "$demo/game" --quit-after 5
```

The [creation script](examples/create.gd) refuses to overwrite a nonempty directory. Expect JSON with `"ok":true`, then `PLAYER_READY` from Godot running the game independently. The project contains only `project.godot`, `main.tscn` and `player.gd`.

For an example of editing an existing scene, the [edit test](tests/test_edit.py) moves the player to x=137, saves the scene and checks the position in a fresh process.

## Playtest without a desktop

Godot's `--headless` driver does not draw frames. For screenshots, `--render` runs Godot under Xvfb with Mesa software OpenGL. On Debian, install `xvfb`, `xauth`, `libgl1-mesa-dri` and `libglx-mesa0` alongside Godot's X11 dependencies.

```sh
./sclk run "$demo/game" examples/playtest.gd --render -- "$demo/right" right
./sclk run "$demo/game" examples/playtest.gd --render -- "$demo/idle" idle
```

The [playtest](examples/playtest.gd) injects a right-arrow event into Godot for 30 physics steps, releases it and checks that the player stops. The player moves from x=100 to x=160. The idle control stays at x=100. Compare `before.png` and `after.png` in each new output directory.

Choose a new directory outside the project under an existing parent. Pass its absolute path without symlinks, backslashes, `.` or `..` components.

## Run your own automation

```text
./sclk run PROJECT EXTERNAL.gd [--render] [--timeout SECONDS] [-- args...]
```

Use an existing empty directory or a directory containing `project.godot`. Godot resolves `res://` there. For imported assets or cross-file global classes, run `godot --headless --import` in the project first. This writes import caches and sidecar files. Scenelark never imports automatically.

Keep automation outside the project. Do not symlink it into the game: Godot can include linked scripts in exports. Save this as `inspect.gd` outside the project and run `./sclk run "$demo/game" inspect.gd`:

```gdscript
extends SceneTree

func _initialize():
    var result = FileAccess.open(OS.get_environment("SCLK_RESULT"), FileAccess.WRITE)
    if not result or not Engine.print_error_messages:
        quit(1)
        return
    var scene = ProjectSettings.get_setting("application/run/main_scene")
    result.store_string(JSON.stringify({"ok": true, "scene": scene}))
    result.close()
    quit(0)
```

Write one JSON object to the temporary `SCLK_RESULT` file, close it and call `quit(0)`. For a failed check, write `{"ok":false,"error":"reason"}` instead. Keep diagnostics enabled, but report failures explicitly: log matching can miss suppressed errors and long messages without a GDScript backtrace.

The CLI returns one JSON object on stdout and routes Godot logs to stderr. A missing or invalid result, nonzero exit, detected engine error or timeout fails the command. The timeout defaults to 60 seconds and accepts positive values up to 86,400 seconds.

Read arguments after `--` with `OS.get_cmdline_user_args()`. Godot trims surrounding whitespace and converts `%20` to spaces. Save persistent outputs outside both the game and the temporary result directory, which the CLI removes on exit.

## Verify a Linux export

Install the matching Godot 4.8 Linux x86-64 release template. Run `python3 tests/check_export.py "$demo/game"` on the original three-file example before importing it. The [export check](tests/check_export.py) works on copies, starts the standalone executable with its companion PCK, and checks that `player.gd` is the only GDScript in the pack. It prints `ok` on success and discards the temporary builds.

For the CLI, scene editing and visual regression tests, install Pillow in your Python environment and run `python3 -m unittest discover -s tests -v` with Godot 4.8 and the rendering dependencies above.
