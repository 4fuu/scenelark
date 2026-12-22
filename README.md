<p align="center">
  <img src="docs/assets/scenelark.jpg" alt="Scenelark icon: a blue and white bird with a yellow sparkle on a dark navy background" width="140">
</p>

<h1 align="center">Scenelark</h1>

<p align="center">Inspect, edit and playtest Godot 4.8 projects from the terminal.</p>

<p align="center">
  <img src="docs/assets/demo.png" alt="Moonlit Clover Meadow demo: a 640 by 360 pixel-art night meadow with a fox-like player, stars, moon and pines" width="640">
</p>

<p align="center"><em>The Moonlit Clover Meadow demo created by <code>sclk example create</code>, captured with <code>sclk capture</code>.</em></p>

**Start with `sclk --help`.** It prints the complete offline workflow. `sclk guide` adds focused recipes for api, inspect, capture, import, eval, run, edit, play, export and sdk, and `sclk example` prints complete external GDScript. Commands that run a project start a fresh official Godot 4.8 editor process and report one JSON object; missing-scene failures and truncation hints name the next step. Discovery commands avoid starting the main scene, but project settings, autoloads and script initialization can still run, so snapshot first. The game needs no plugin, SDK or running service.

**Use trusted projects and scripts only.** Scenelark has no sandbox or rollback; scripts and autoloads run with your permissions, and failed edits persist. Snapshot first and keep other writers out.

## Install

If no release has been published yet, build from source:

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
sclk engine status
```

Requires Rust 1.85 or newer and the official [Godot 4.8 stable editor](https://github.com/godotengine/godot/releases/tag/4.8-stable). Point `sclk` at it with `GODOT_BIN`, `godot` on `PATH`, or `sclk engine install` (Linux x86-64 only). `cargo install --locked --path .` also works.

After a release is published, install with the Linux script, Homebrew on Apple Silicon, or Scoop on Windows x64.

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

Each archive contains only `sclk`, not Godot. See [installation](docs/installation.md) for verification and version pinning, and [releasing sclk](docs/release.md) for the release flow.

## Try it offline

In a fresh working directory:

```sh
work=$(mktemp -d)
cd "$work"
mkdir game
sclk example create > create.gd
sclk run game create.gd
sclk api --project game
sclk inspect game --node Player
sclk snapshot game backup
sclk example edit > edit.gd
sclk run game edit.gd
sclk inspect game --node Player
sclk inspect game --node Player --runtime
sclk restore backup original
```

`run` writes the demo and returns `"ok":true`. `api --project game` lists the main scene, scenes, autoloads and project scripts without starting the main scene; `--search` matches script and scene text before output limits. The first inspect shows the saved player at `(100.0, 180.0)`; after `edit.gd`, a fresh inspect shows `(137.0, 180.0)`. `--runtime` loads the scene and observes state after `_ready`; `--search NAME` finds nodes in larger scenes. `restore` creates `original` without overwriting `game`. `sclk init` writes only `project.godot`, and `sclk import` imports assets, UIDs and global classes in place.

## Playtest and capture

Rendered runs on Linux need `xvfb`, `xauth`, `libgl1-mesa-dri` and `libglx-mesa0`; macOS and Windows need a graphical session. Continue in the same shell:

```sh
sclk capture original play_frame.png
sclk example playtest > playtest.gd
sclk play original playtest.gd -- "$work/right" right
sclk play original playtest.gd -- "$work/idle" idle
```

With right input the player moves from x=100 to x=160; idle stays at x=100. Compare `before.png` and `after.png` in each output directory. `capture` saves one frame and restarts the scene; for input, assertions and a screenshot in one process, use `play` or `eval`. These commands use POSIX shell expansion; on Windows, pass local drive paths such as `C:/work/right`.

## Boundaries

- **Linux x86-64 is the tested game workflow.** macOS and Windows builds are packaged; rendering there needs a graphical session. `engine install` and `export` are Linux x86-64 only.
- **Saved state is not runtime state.** `inspect` defaults to off-tree saved state, where constructors, `_init`, property getters, autoloads and script static initialization can still run; `--runtime` loads the scene and observes state after `_ready`. `api` reports ClassDB metadata unless `--project`, and ClassDB is not a runtime availability guarantee; `--project` does not start the main scene but still loads project settings, autoloads and script initialization, so snapshot first. Use `eval` or a script to verify runtime behavior.
- **Writes are explicit.** Check script errors and verify in a fresh command. `snapshot` and `restore` never overwrite an existing directory, and export success does not prove the game starts.

## Documentation

- [Command guide](docs/usage.md): project and engine discovery, saved and runtime inspection, external scripts, the result protocol, SDK editing, evaluation, capture, playtesting, snapshots, export and build verification.
- [Architecture](docs/architecture.md): process ownership, isolation, the agent-facing CLI, SDK boundaries, packaging and verification.
- [Installation](docs/installation.md): source build, release installers, version pinning and engine setup.
- [Releasing sclk](docs/release.md): calendar versions, CI packaging, release publication and package metadata updates.
