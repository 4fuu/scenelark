# Installing Scenelark

The executable is `sclk`. The commands below require a [published release](https://github.com/4fuu/scenelark/releases).
The release workflow commits the generated Homebrew formula and Scoop manifest
to `main` before publishing; see [Releasing sclk](release.md).

## Linux x86-64

The Linux build targets glibc 2.27, so it runs on distributions with glibc
2.27 or newer, such as Debian 10 or Ubuntu 18.04. The installer requires
`curl`, `tar`, and `sha256sum` or `shasum`. Download and inspect the installer,
then run it:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/4fuu/scenelark/main/scripts/install.sh -o install-sclk.sh
sh install-sclk.sh
export PATH="$HOME/.local/bin:$PATH"
```

The script installs the latest release to `~/.local/bin/sclk` and writes the
license to `~/.local/bin/sclk.LICENSE`. Set `SCLK_INSTALL_DIR` to change the
directory or pass a release tag as the first argument to pin a version. It
checks the archive against `SHA256SUMS` from the same release and verifies the
binary version before replacing an existing executable. These hashes detect
corruption; they are not independent signatures.

## macOS on Apple Silicon

```sh
brew tap 4fuu/scenelark https://github.com/4fuu/scenelark
brew install 4fuu/scenelark/sclk
```

The tap installs `Formula/sclk.rb` from `main`, which the release workflow
updates to the published archive URL and hash. The formula keeps the license at
`$(brew --prefix sclk)/LICENSE`.

## Windows x64

In PowerShell with Scoop installed:

```powershell
scoop bucket add scenelark https://github.com/4fuu/scenelark
scoop install scenelark/sclk
```

The bucket installs `bucket/sclk.json` from `main`, which the release workflow
updates to the published archive URL and hash. Scoop extracts `LICENSE` into
the app directory alongside `sclk.exe`.

## From source

With Rust 1.85 or newer, run `cargo install --locked --path .` in the
repository root. Put Cargo's `bin` directory on `PATH`.

## Godot 4.8

The archives do not include Godot. A command that runs a project or script
selects, in order, a nonempty `GODOT_BIN` (trusted for runs), a verified managed
cache, or a compatible official Godot 4.8 stable `godot` on `PATH`; otherwise it
downloads and verifies the official editor on first use. Managed installs cover
Linux x86-64, macOS arm64 and Windows x86-64.

The cache root is the first nonempty absolute `XDG_CACHE_HOME`, then on Windows
an absolute `LOCALAPPDATA`, then `$HOME/.cache` with an absolute `HOME`.
Managed files live under `<cache>/scenelark/4.8-stable`. Downloads need `curl`
and `unzip` on Linux and macOS, or `curl.exe` and `tar.exe` on Windows. The
archive and extracted executable (or macOS app bundle) are checked against
pinned SHA-256 digests and published atomically. During a project command, a
cache destination that resolves inside the project is rejected before creating
directories.

`sclk engine status` only locates the selected path: it still SHA-256 checks a
managed cache, but it does not launch, version-check `GODOT_BIN` or `PATH`, or
download anything. `sclk engine install` installs explicitly; a valid cache is
reused, `--offline` uses the cache only, and a damaged cache fails so you can
move it aside before reinstalling. `sclk doctor` never downloads; it probes the
selected editor's version, reads a frame, and
`sclk doctor --renderer auto|gpu|software` checks a specific renderer. Runs
trust a nonempty `GODOT_BIN` without a version check, so a wrapper that does
not implement `--version` still runs; rendering still reads a frame when needed,
while `sclk doctor` reports the probe failure. `--offline` or `SCLK_OFFLINE=1`
forbids downloads by `sclk` only; it does not restrict Godot or project scripts.

## Verify

```sh
sclk --version
sclk --help
sclk init blank
```

Use a new directory name for `blank`. The archives include `sclk` and
`LICENSE`, but not Godot; the first engine command or `sclk engine install`
acquires it. After an editor is available, `sclk doctor` verifies the version
and rendering. See [usage](usage.md) for engine selection and supported game
workflows.

## License

Scenelark is licensed under the MIT + NO CLAUDE License (MITNC-1.0), SPDX
identifier `LicenseRef-MITNC-1.0`. See [LICENSE](../LICENSE).
