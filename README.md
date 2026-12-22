<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Scenelark" width="440">
  </picture>
</p>

Scenelark runs native GDScript against standard Godot 4.8 projects from the terminal. Coding agents and developers can inspect saved or runtime scenes, discover engine and project scripts, edit and save scenes, evaluate GDScript, capture frames and playtest with real input, without a plugin, daemon or project dependency. Scripts are ordinary external `extends SceneTree` GDScript files, so the game remains a standard Godot project.

The binary embeds its guides and complete examples: start with `sclk --help`, `sclk guide`, and `sclk example`. Result commands print one JSON object on stdout and forward Godot logs to stderr; require exit 0 and `"ok":true`.

Use trusted projects and scripts only. Take a snapshot before edits or imports and keep the Godot editor closed; failed writes persist.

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

Each archive contains `sclk` and `LICENSE`, not Godot; the first command that needs an editor acquires and verifies Godot 4.8 automatically unless a compatible editor is already available. To build from source instead, use Rust 1.85 or newer and run `cargo install --locked --path .`. See [installation](docs/installation.md) for glibc requirements, cache roots, download tools and version pinning.

## Quick start

In a fresh POSIX shell directory:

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
```

`sclk example create` is a complete native GDScript file; `run` writes `main.tscn`, `player.gd` and `project.godot` and returns `"ok":true`. The first `inspect` reports `Player` at `"(100.0, 180.0)"`; after `edit.gd`, a fresh `inspect` reports `"(137.0, 180.0)"`. `restore` creates `original/` without overwriting `game/`.

`sclk api --project game` lists the main scene, scenes, autoloads and project scripts without starting the main scene; `--search` matches script and scene text. `sclk inspect --runtime` loads the scene and observes state after `_ready`, while default `inspect` reads saved scene state. Project-mode commands can load settings, autoloads and script initialization even without starting gameplay, so snapshot first.

## Playtest and capture

Continue in the same shell:

```sh
sclk capture original frame.png
sclk example playtest > playtest.gd
sclk play original playtest.gd -- "$PWD/right" right
sclk play original playtest.gd -- "$PWD/idle" idle
```

With right input the demo player moves from x=100 to x=160; idle stays at x=100. Each output directory contains `before.png` and `after.png`. `capture` saves one frame and restarts the scene; for input, assertions and a screenshot in one process, use `play` or `eval` with `sdk.capture_image`. On Windows, pass local drive paths such as `C:/work/right` with forward slashes instead of POSIX shell expansion.

## Embedded guidance

The binary carries its guides and complete scripts; no repository checkout or network access is needed:

- `sclk --help` prints the start guide, command list and JSON output contract. Every subcommand has `--help`.
- `sclk guide [TOPIC]` prints the start guide or a focused recipe for `api`, `inspect`, `capture`, `import`, `eval`, `run`, `edit`, `play`, `export` or `sdk`. `sclk guide sdk` prints the exact bundled SDK source.
- `sclk example create|edit|playtest` prints complete external GDScript files.

Other commands include `sclk eval` for GDScript function bodies, `sclk import` for assets, UIDs and global classes, `sclk snapshot`/`restore` for copies, and Linux `sclk export` for builds. See the [command guide](docs/usage.md) for side effects and limits.

## Boundaries

Scenelark is an early release and may change between dated versions.

- **Trusted projects and scripts only.** Scenelark is not a sandbox. Godot, project autoloads and external scripts run with your permissions. Writes are not rolled back, so verify changes in a fresh command.
- **Godot is acquired on demand.** A command that runs a project or script selects a nonempty `GODOT_BIN`, a verified managed cache, or a compatible Godot 4.8 stable editor on `PATH`; otherwise it downloads and verifies the official editor for Linux x86-64, macOS arm64 or Windows x86-64. `--offline` or `SCLK_OFFLINE=1` forbids downloads by `sclk` only; Godot and project scripts keep network access. `sclk doctor` verifies the selected editor and a rendered frame without downloading; `sclk engine install` installs explicitly.
- **Rendering is explicit.** `--renderer auto|gpu|software` is accepted by `run`, `eval`, `play`, `capture` and `doctor`. `play` and `capture` render by default; `run` and `eval` stay headless unless `--render` or `--renderer` is given. `auto` prefers a native context and on Linux falls back to Xvfb with Mesa software OpenGL when there is no display or native setup fails; `software` is Linux only and `gpu` rejects software or an undetermined context. Linux fallback needs `xvfb` (`xvfb-run` and `Xvfb`), `xauth`, `libgl1-mesa-dri` and `libglx-mesa0`; macOS and Windows need a graphical session.
- **Platform coverage.** Linux x86-64 is the tested game workflow. macOS and Windows builds are packaged; rendering there needs a graphical session. `export` is Linux x86-64 only; it uses a configured custom template or the standard export template, otherwise downloads the official 1.35 GB template archive once and caches only `linux_release.x86_64`.
- **Inspection defaults to saved state.** `inspect` reads saved scene state off-tree; `--runtime` loads the scene and observes state after `_ready`. `api` reports ClassDB metadata unless `--project` is given; `--project` loads settings, autoloads and scripts without starting the main scene.

## Documentation

| Task | Document |
| --- | --- |
| Install, verify and configure Godot | [Installation](docs/installation.md) |
| Use commands, engine selection, rendering, side effects and limits | [Command guide](docs/usage.md) |
| Understand process ownership, isolation and packaging | [Architecture](docs/architecture.md) |
| Inspect versions, release artifacts and the publication flow | [Releasing sclk](docs/release.md) |

## License

Scenelark is licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE), SPDX identifier `LicenseRef-MITNC-1.0`. This is a modified MIT license with the NO CLAUDE exclusion in Section 2, not the standard MIT license.
