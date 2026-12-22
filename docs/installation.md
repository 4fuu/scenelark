# Installing Scenelark

The executable is `sclk`. The commands below require a [published release](https://github.com/4fuu/scenelark/releases).
Homebrew and Scoop also need the generated package files merged into `main`
as described in [Releasing sclk](release.md). Until then, use the source build.

## Linux x86-64

Use a recent glibc system (built on Debian 13), `curl`, `tar`, and
`sha256sum` or `shasum`. Download and inspect the installer, then run it:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/4fuu/scenelark/main/scripts/install.sh -o install-sclk.sh
sh install-sclk.sh
export PATH="$HOME/.local/bin:$PATH"
```

The script installs the latest release to `~/.local/bin/sclk`. Set
`SCLK_INSTALL_DIR` to change the directory or pass a release tag as the
first argument to pin a version. It checks the archive against `SHA256SUMS`
from the same release and verifies the binary version before replacing an
existing executable. These hashes detect corruption; they are not independent
signatures.

## macOS on Apple Silicon

```sh
brew tap 4fuu/scenelark https://github.com/4fuu/scenelark
brew install 4fuu/scenelark/sclk
```

## Windows x64

In PowerShell with Scoop installed:

```powershell
scoop bucket add scenelark https://github.com/4fuu/scenelark
scoop install scenelark/sclk
```

## From source

With Rust 1.85 or newer, run `cargo install --locked --path .` in the
repository root. Put Cargo's `bin` directory on `PATH`.

## Verify

```sh
sclk --version
sclk --help
sclk init blank
```

Use a new directory name for `blank`. The archives do not include Godot.
See [usage](usage.md) for engine setup and supported game workflows.
