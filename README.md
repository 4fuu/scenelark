<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Scenelark" width="440">
  </picture>
</p>

Scenelark lets coding agents inspect, edit and playtest Godot 4.8 projects from the terminal. It runs native GDScript against a standard project, with no editor GUI, plugin, or project dependency.

## Features

- **Agent first.** `sclk --help` prints the embedded start guide, while `sclk guide TOPIC` and `sclk example NAME` print focused recipes and complete external scripts from the binary, with no repository checkout or network access. Project commands print one JSON object on stdout and send Godot logs to stderr; success is exit code 0 with `"ok":true`. Truncation and missing-scene errors include a concrete next-step hint.
- **No editor GUI or plugin.** Scenelark drives the official Godot executable with `SceneTree` scripts and installs nothing into the project. Each command starts a fresh Godot process; `--editor --script` is unsupported.
- **Headless by default.** `run` and `eval` launch Godot with `--headless`, which disables rendering and needs no display or GPU. `inspect`, `api` and `import` also run headless. `--render` or `--renderer MODE` enables rendering for `run` and `eval`.
- **Screenshots and playtests without a display or GPU.** `play` and `capture` always render, using `--renderer auto` by default. On Linux, when no display is available or the native OpenGL context fails, `auto` falls back to `xvfb-run` with Mesa software OpenGL (`LIBGL_ALWAYS_SOFTWARE=1`) and GL Compatibility, so frame capture and input playtests work headlessly without a GPU. Unlike `--headless`, which never renders, this path creates a virtual display and renders in software. The fallback needs `xvfb-run`, `Xvfb`, `xauth`, Mesa OpenGL (`libgl1-mesa-dri`, `libglx-mesa0`) and a `TMPDIR` without spaces. `--renderer software` forces it on Linux; `--renderer gpu` rejects software or unidentified renderers.
- **Godot acquired and cached on demand.** Archives ship `sclk` and `LICENSE`, not Godot. A project command uses `GODOT_BIN`, a verified managed cache, or a compatible Godot 4.8 stable on `PATH`; if none is usable, it downloads and SHA-256 verifies the official editor into `<cache>/scenelark/4.8-stable` (the first absolute `XDG_CACHE_HOME`, Windows `LOCALAPPDATA`, then `~/.cache`). `--offline` or `SCLK_OFFLINE=1` blocks downloads by `sclk` only. `sclk doctor` checks the editor and renderer without downloading.
- **No extra project dependencies.** Scenelark adds no plugin, daemon, or runtime dependency to the project, and requires no Python.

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
| Read embedded guidance | `sclk guide TOPIC`, `sclk example NAME` |

## Boundaries

- Use trusted projects only. Scripts and autoloads run with your permissions and failed edits persist. Close the Godot editor and take a snapshot before edits or imports.
- `inspect` reads saved scene state. Use `sclk inspect game --runtime` to observe the scene after `_ready`. Off-tree instantiation, `api --project` and property reads can still run constructors, getters, autoloads and script initialization, so they are not guaranteed side-effect-free.
- Platform limits: `export` supports Linux x86-64 only and may download a 1.35 GB template archive on first use. macOS and Windows rendering needs a graphical session.

Docs: [installation](docs/installation.md), [command guide](docs/usage.md), [architecture](docs/architecture.md), [releasing sclk](docs/release.md).

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE), SPDX `LicenseRef-MITNC-1.0`, with the NO CLAUDE exclusion.
