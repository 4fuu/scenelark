# Scenelark

<p align="center"><img src="docs/assets/scenelark.jpg" alt="Scenelark icon: a blue and white bird with a yellow sparkle on a dark navy background" width="160"></p>

Scenelark (`sclk`) lets coding agents inspect, edit and playtest standard Godot projects from the terminal. Commands that run a project start a fresh official Godot 4.8 editor process, execute external GDScript or a built-in task, and print one JSON object. The game needs no plugin, SDK or running service, and runs without Scenelark.

![Moonlit Clover Meadow demo: a 640 by 360 pixel-art night meadow with a fox-like player, stars, moon and pines](docs/assets/demo.png)

*The Moonlit Clover Meadow demo created by `sclk example create`, captured with `sclk capture`.*

**Status:** Scenelark is pre-release, so build from source until a release is published. Linux x86-64 is the tested game workflow. **Use trusted projects and scripts only.** Autoloads and external scripts run with your permissions, and failed edits persist. Take a snapshot first, and keep the editor and other writers out of the project during a run.

## Use it from an agent

Run `sclk --help`. Its output is the complete offline start guide: engine selection, a full demo workflow, the command list and the output contract. Every subcommand has `--help` with its own flags and failure rules. Two more commands supply detail without network access or a repository checkout:

- `sclk guide [eval|run|edit|play|export|sdk]` prints a focused recipe, or the exact bundled SDK source.
- `sclk example create|edit|playtest` prints a complete external GDScript to stdout.

Result commands print one JSON object on stdout and logs on stderr; help, version, guide and example print text. Treat exit 0 with `"ok":true` as success. On failure, read `error` and stderr, then inspect the disk before retrying. Writes are not rolled back.

## Install

### Before the first release: build from source

Requires Rust 1.85 or newer and the official [Godot 4.8 stable editor](https://github.com/godotengine/godot/releases/tag/4.8-stable).

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
sclk --version
sclk engine status
```

`cargo install --locked --path .` works too; put Cargo's `bin` directory on `PATH`. Point `sclk` at the editor with `GODOT_BIN=/absolute/path/to/godot`, with `godot` on `PATH`, or by running `sclk engine install` after building (Linux x86-64 only; requires `curl` and `unzip`; verifies pinned SHA-256 digests).

### After a release is published

These commands fetch a published release. Until one exists, use the source build above. Each archive contains only the `sclk` executable, not Godot.

Linux x86-64:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/4fuu/scenelark/main/scripts/install.sh -o install-sclk.sh
sh install-sclk.sh
export PATH="$HOME/.local/bin:$PATH"
```

macOS on Apple Silicon:

```sh
brew tap 4fuu/scenelark https://github.com/4fuu/scenelark
brew install 4fuu/scenelark/sclk
```

Windows x64 in PowerShell with Scoop:

```powershell
scoop bucket add scenelark https://github.com/4fuu/scenelark
scoop install scenelark/sclk
```

See [installation](docs/installation.md) for verification, version pinning and engine setup, and [releasing sclk](docs/release.md) for the release flow.

## Try it offline

In a fresh working directory, after installing `sclk` and selecting Godot 4.8:

```sh
work=$(mktemp -d)
cd "$work"
mkdir game
sclk example create > create.gd
sclk run game create.gd
sclk inspect game --node Player
sclk snapshot game backup
sclk example edit > edit.gd
sclk run game edit.gd
sclk inspect game --node Player
sclk restore backup original
sclk inspect original --node Player
```

`run` returns `"ok":true` and writes `project.godot`, `main.tscn` and `player.gd`. The first inspect reports the player at `(100.0, 180.0)`. After `edit.gd`, a fresh inspect reports `(137.0, 180.0)`. `restore` creates `original` at the saved position without overwriting `game`. `inspect` loads the saved scene off-tree without running gameplay; `run` executes the scene tree.

The creation script needs an empty directory. For a blank project instead, use `sclk init blank`. Run `sclk import game` when a project needs assets, UIDs or global classes imported in place.

## Playtest and capture

`play` enables rendering, and `capture` runs the main scene, waits physics steps and saves a new PNG outside the project. Linux needs `xvfb`, `xauth`, `libgl1-mesa-dri` and `libglx-mesa0` alongside Godot's X11 dependencies. macOS and Windows need a graphical session.

Continue in the same shell:

```sh
sclk capture original frame.png
sclk example playtest > playtest.gd
sclk play original playtest.gd -- "$work/right" right
sclk play original playtest.gd -- "$work/idle" idle
```

The playtest holds the right arrow for 30 physics steps, then checks that the player stops. With input the player moves from x=100 to x=160; idle stays at x=100. Compare `before.png` and `after.png` in each output directory.

## Boundaries

- **Trusted input only.** Scenelark is not a sandbox and has no rollback. Scripts and autoloads run with your permissions, and a failed script can leave edits behind. Snapshot first and keep other writers, including the Godot editor, out of the project. The project lock coordinates Scenelark commands only.
- **Linux x86-64 is the tested game workflow.** macOS (Apple Silicon) and Windows x64 builds are packaged, and their native paths and process cleanup are implemented, but full real-engine game verification targets Linux. `engine install` and `export` are Linux x86-64 only. Rendering on macOS and Windows requires a graphical session.
- **Godot does the engine work.** Scenelark drives the official Godot 4.8 editor as a child process. It does not embed an engine, provide an editor GUI or replace Godot's behavior. `run` and `play` never auto-import assets; run `sclk import` first when a project needs imports.
- **Metadata and state are different.** `sclk api` reports installed engine class metadata, not a guarantee that every member is callable from a game `SceneTree`, and it does not include project scripts. `sclk inspect` reads a saved scene off-tree without running `_ready` or physics. Use `sclk eval` or a `run` or `play` script to observe runtime state.
- **Writes are explicit.** Edits are saved by the script; check returned errors and verify in a fresh command. `snapshot` and `restore` never overwrite an existing directory. Export requires a configured Linux preset and matching Godot 4.8 template, and export success does not prove the game starts or plays correctly.

## Documentation

- [Command guide](docs/usage.md): external scripts, the result protocol, SDK editing, evaluation, inspection, capture, playtesting, snapshots, export and build verification.
- [Architecture](docs/architecture.md): process ownership, isolation, the agent-facing CLI, SDK boundaries, packaging and verification.
- [Installation](docs/installation.md): source build, release installers, version pinning and engine setup.
- [Releasing sclk](docs/release.md): calendar versions, CI packaging, release publication and package metadata updates.
