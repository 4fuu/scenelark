<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Scenelark" width="440">
  </picture>
</p>

Scenelark lets coding agents inspect, edit and playtest standard Godot 4.8 projects from the terminal.

Start with `sclk --help`; `sclk guide` and `sclk example` provide focused recipes and complete scripts embedded in the binary.

Use trusted projects and scripts only. Take a snapshot first and keep other writers out; failed edits persist.

## Install

If no release has been published yet, build from source:

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
sclk --help
```

Requires Rust 1.85 or newer. On first use, `sclk` uses a nonempty `GODOT_BIN`, a verified managed cache, or a compatible [Godot 4.8 stable editor](https://github.com/godotengine/godot/releases/tag/4.8-stable) on `PATH`; if none is available, it downloads and verifies the official editor for Linux x86-64, macOS arm64 or Windows x86-64. `sclk doctor` verifies the version and reads a frame without downloading, `sclk engine status` only locates the selected path (a managed cache is still SHA-256 checked), and `sclk engine install` installs explicitly. `--offline` or `SCLK_OFFLINE=1` forbids downloads by `sclk` only. `cargo install --locked --path .` also works. See [installation](docs/installation.md) for cache roots and download tools.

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

Each archive contains `sclk` and `LICENSE`, not Godot. See [installation](docs/installation.md) for verification and version pinning, and [releasing sclk](docs/release.md) for the release flow.

## Try it from the binary

In a fresh working directory. The examples and guides are embedded; if no Godot 4.8 stable is available, the first `run` downloads and verifies it unless `--offline` or `SCLK_OFFLINE=1` is set:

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

Rendering accepts `--renderer auto|gpu|software` on `run`, `eval`, `play`, `capture` and `doctor`; `play` and `capture` render by default, while `run` and `eval` stay headless unless `--render` or `--renderer` is given. `auto` prefers a native context (including native software) and Linux falls back to Xvfb with Mesa software OpenGL when there is no display or native setup fails; `software` is Linux only and `gpu` rejects software or an undetermined context. Linux fallback needs `xvfb` (`xvfb-run` and `Xvfb`), `xauth`, `libgl1-mesa-dri` and `libglx-mesa0`; macOS and Windows need a graphical session. Continue in the same shell:

```sh
sclk capture original play_frame.png
sclk example playtest > playtest.gd
sclk play original playtest.gd -- "$work/right" right
sclk play original playtest.gd -- "$work/idle" idle
```

With right input the player moves from x=100 to x=160; idle stays at x=100. Compare `before.png` and `after.png` in each output directory. `capture` saves one frame and restarts the scene; for input, assertions and a screenshot in one process, use `play` or `eval`. These commands use POSIX shell expansion; on Windows, pass local drive paths such as `C:/work/right`.

## Boundaries

- **Linux x86-64 is the tested game workflow.** macOS and Windows builds are packaged; rendering there needs a graphical session. `export` is Linux x86-64 only; it uses a configured custom template or the standard export template, otherwise downloads the official 1.35 GB template archive once and caches only `linux_release.x86_64`. Managed Godot downloads cover Linux x86-64, macOS arm64 and Windows x86-64.
- **`--offline` is narrow.** `--offline` or `SCLK_OFFLINE=1` only forbids downloads by `sclk` (editor and export template); Godot and project scripts keep network access.
- **Default `inspect` is saved state, not runtime state.** `--runtime` observes after `_ready`; `api` reports ClassDB metadata unless `--project`. See the [command guide](docs/usage.md) for side effects and limits.
- **Writes are explicit.** Check script errors and verify in a fresh command; `restore` never overwrites, and export success does not prove the game starts.

## Documentation

- [Command guide](docs/usage.md): editor selection, offline mode, renderer modes, saved and runtime inspection, external scripts, the result protocol, SDK editing, evaluation, capture, playtesting, snapshots, export and build verification.
- [Architecture](docs/architecture.md): process ownership, isolation, the agent-facing CLI, SDK boundaries, packaging and verification.
- [Installation](docs/installation.md): source build, release installers, version pinning and Godot cache setup.
- [Releasing sclk](docs/release.md): calendar versions, CI packaging, release publication and package metadata updates.

## License

Scenelark is licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE), SPDX identifier `LicenseRef-MITNC-1.0`. This is a modified MIT license with the NO CLAUDE exclusion in Section 2, not the standard MIT license.
