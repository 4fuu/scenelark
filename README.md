<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Scenelark" width="440">
  </picture>
</p>

Scenelark lets coding agents inspect, edit, evaluate and playtest standard Godot 4.8 projects with native external GDScript, without plugins or project dependencies. Embedded guides and examples start with `sclk --help`, `sclk guide`, and `sclk example`.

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

Archives contain `sclk` and `LICENSE`, not Godot. Build from source with Rust 1.85+: `cargo install --locked --path .`. See [installation](docs/installation.md).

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

Each command starts a fresh process and prints one JSON result on stdout (Godot logs on stderr); success is exit 0 and `"ok":true`. `capture` saves one frame; use `play` or `eval` for input, assertions and screenshots. See the [command guide](docs/usage.md).

## Boundaries

Scenelark is an early release and may change between dated versions. It is not a sandbox: scripts run with your permissions and writes are not rolled back; snapshot before edits or imports and close the Godot editor. Commands use `GODOT_BIN`, a verified cache, or a compatible Godot 4.8 stable editor on `PATH`, otherwise they download and verify the official editor (Linux x86-64, macOS arm64, Windows x86-64); `--offline` or `SCLK_OFFLINE=1` blocks `sclk` downloads only. `play` and `capture` render by default, `run` and `eval` stay headless unless rendering is requested, and Linux can fall back to Xvfb + Mesa; macOS and Windows need a graphical session. Linux x86-64 is the tested workflow and the only export target. Default `inspect` reads saved state; `sclk inspect game --runtime` observes after `_ready`, and `api` reports ClassDB metadata unless `--project` is given.

Docs: [installation](docs/installation.md), [command guide](docs/usage.md), [architecture](docs/architecture.md), [releasing sclk](docs/release.md).

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE), SPDX `LicenseRef-MITNC-1.0`, with the NO CLAUDE exclusion.
