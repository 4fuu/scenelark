<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Scenelark" width="440">
  </picture>
</p>

Scenelark lets coding agents inspect, edit and playtest Godot 4.8 projects from the terminal. It runs native GDScript outside your game, with no plugin or project dependency.

Start with `sclk --help`, `sclk guide` or `sclk example create`. The guides and scripts are built into the binary.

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

Each run starts a fresh Godot process. Project commands print one JSON result on stdout and send logs to stderr. Check for exit code 0 and `"ok":true`. Help, guides and examples print plain text.

## Boundaries

- Use trusted projects only. Scripts run with your permissions and failed edits persist. Close the Godot editor and take a snapshot before edits or imports.
- If no local editor is available, `sclk` downloads and verifies Godot 4.8 on first use. `--offline` blocks downloads by `sclk` only. Run `sclk doctor` to check the editor and renderer without downloading.
- `play` and `capture` render by default. Linux can fall back to Xvfb and Mesa; macOS and Windows need a graphical session. `export` supports Linux x86-64 only and may download a 1.35 GB template archive on first use.
- `inspect` reads saved state. Use `sclk inspect game --runtime` to see the scene after `_ready`.

Docs: [installation](docs/installation.md), [command guide](docs/usage.md), [architecture](docs/architecture.md), [releasing sclk](docs/release.md).

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE), SPDX `LicenseRef-MITNC-1.0`, with the NO CLAUDE exclusion.
