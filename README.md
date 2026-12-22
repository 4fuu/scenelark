<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Scenelark" width="440">
  </picture>
</p>

Scenelark lets coding agents inspect, edit and playtest Godot 4.8 projects from the terminal. It runs native GDScript against a standard project, with no editor GUI, plugin, or project dependency.

## Features

- **Agent first:** `sclk --help`, `sclk guide` and `sclk example create` provide offline guidance and runnable code. Project commands write one JSON result to stdout and Godot logs to stderr.
- **Fully headless by default:** `run`, `eval`, `inspect`, `api` and `import` need no display or GPU. Use `--render` with `run` or `eval` when your script needs rendered frames.
- **Screenshots and playtests without a GPU on Linux:** If no display is available or native OpenGL fails, `play` and `capture` automatically use a virtual display and Mesa software rendering. See [rendering requirements](docs/usage.md#choose-rendering) for Xvfb, xauth and Mesa.
- **Godot on demand:** The CLI ships without Godot. By default, if no local Godot 4.8 is found, `sclk` downloads the editor, verifies its SHA-256 checksum and caches it. `--offline` blocks downloads by `sclk` only.

## Install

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

Build from source with Rust 1.85+: `cargo install --locked --path .`. See [installation](docs/installation.md).

## Quick start

In a fresh POSIX shell directory:

```sh
work=$(mktemp -d)
cd "$work"
mkdir game
sclk example create > create.gd
sclk run game create.gd
sclk inspect game --node Player
sclk example playtest > playtest.gd
sclk play game playtest.gd -- "$PWD/right" right
sclk play game playtest.gd -- "$PWD/idle" idle
sclk snapshot game backup
sclk example edit > edit.gd
sclk run game edit.gd
sclk inspect game --node Player
```

`run` creates the demo and returns `"ok":true`. `inspect` shows `Player` at `"(100.0, 180.0)"`; playtest with right input moves it from x=100 to x=160, idle stays at x=100, and each output directory contains `before.png` and `after.png`. After `edit.gd`, a fresh `inspect` shows `"(137.0, 180.0)"`. On Windows use `C:/work/right`.

## Tasks and commands

| Task | Command |
| --- | --- |
| Inspect or discover | `sclk inspect game --runtime`, `sclk api --project game` |
| Run or evaluate GDScript | `sclk run game script.gd`, `sclk eval game CODE` |
| Capture or playtest | `sclk capture game out.png`, `sclk play game script.gd` |
| Prepare a Web build | `sclk engine install-templates`, `sclk guide export` |
| Read embedded guidance | `sclk guide TOPIC`, `sclk example NAME` |

## Boundaries

- Use trusted projects only. Scripts and autoloads run with your permissions and failed edits persist. Close the Godot editor and take a snapshot before edits or imports.
- `inspect` reads saved scene state. Use `sclk inspect game --runtime` to observe the scene after `_ready`. Off-tree instantiation, `api --project` and property reads can still run constructors, getters, autoloads and script initialization, so they are not guaranteed side-effect-free.
- Export with Godot's own CLI. Scenelark installs the single-threaded Web release template (9.7 MB) by default. Use `sclk engine install-templates --all` for the standard pack (1.35 GB). Rendering on macOS and Windows needs a graphical session.

Docs: [installation](docs/installation.md), [command guide](docs/usage.md), [architecture](docs/architecture.md), [releasing sclk](docs/release.md).

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE), SPDX `LicenseRef-MITNC-1.0`, with the NO CLAUDE exclusion.
