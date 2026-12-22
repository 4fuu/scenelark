# Scenelark

Scenelark (`sclk`) lets coding agents edit and playtest standard Godot projects from the command line. A Rust executable starts a fresh Godot editor process for each external GDScript and returns JSON. The game needs no plugin, SDK or running service.

Linux x86-64 is the tested game workflow. **Use trusted scripts and projects only.** Autoloads and scripts run with your permissions. Failed edits can persist. Take a snapshot first and keep other writers, including the editor, out of the project during a run.

## Create a game

Build from the repository root with Rust 1.85 or newer. Use the [Godot 4.8 stable editor](https://github.com/godotengine/godot/releases/tag/4.8-stable) on `PATH` as `godot`, set `GODOT_BIN` to its absolute path, or run `sclk engine install` after building (requires `curl` and `unzip`).

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
sclk engine status
demo=$(mktemp -d)
mkdir "$demo/game"
sclk run "$demo/game" examples/create.gd
```

Expect `"ok":true` and three files: `project.godot`, `main.tscn` and `player.gd`. Open the game in Godot or run it independently with `godot --headless --path "$demo/game" --quit-after 5` using your editor executable. Look for `PLAYER_READY`.

The [creation script](examples/create.gd) needs an empty directory. For a blank project instead, use `sclk init "$demo/blank"`.

## Playtest without a desktop

On Debian, install `xvfb`, `xauth`, `libgl1-mesa-dri` and `libglx-mesa0` alongside Godot's X11 dependencies. `play` enables rendering just like `run --render`.

```sh
sclk play "$demo/game" examples/playtest.gd -- "$demo/right" right
sclk play "$demo/game" examples/playtest.gd -- "$demo/idle" idle
```

The [playtest](examples/playtest.gd) holds the right arrow for 30 physics steps, then checks that the player stops. Compare `before.png` and `after.png` in each output directory. The player moves from x=100 to x=160 with input and stays at x=100 without it.

## Edit without losing the original

```sh
sclk snapshot "$demo/game" "$demo/backup"
sclk run "$demo/game" examples/edit.gd
sclk restore "$demo/backup" "$demo/restored"
```

The [edit script](examples/edit.gd) uses the bundled SDK to move the player to x=137. Restore creates another project at the original position without overwriting the edited game.

See the [command guide](docs/usage.md) to write external scripts, choose an engine and export a Linux game. See the [architecture and acceptance criteria](docs/architecture.md) for process isolation, diagnostics and verification.
