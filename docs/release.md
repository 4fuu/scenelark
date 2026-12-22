# Releasing sclk

Use `YYYY.MDD.REVISION` in **Asia/Hong_Kong**. Month has no leading zero,
day always has two digits, and the first revision each day is `0`. For
example September 1, 2026 starts at `2026.901.0`, then `2026.901.1`.
Use Python 3.11+ with timezone data, Git, and an authenticated GitHub CLI.

1. Run `python3 scripts/release.py set-version 2026.901.0` with the actual
   release version. Review both Cargo files. Run `python3 scripts/release.py
   validate` to check the date and matching lockfile. Merge through normal
   review and wait for green CI on `main`. Do **not** create a tag yet.
2. From `main`, run `gh workflow run release.yml --ref main`. This is a
   **live publish**. The workflow validates the version, runs all three
   [CI jobs](../.github/workflows/check.yml), then stages the same tested
   archives without rebuilding. It stops if `main` moved or the tag exists.
   Only the publish job needs `contents: write`. GitHub creates the tag
   `v<version>` on the tested commit and publishes the release. No branch
   is pushed.
3. Check the automatic installer smoke jobs. To repeat them, run
   `gh workflow run smoke-installers.yml --ref main -f version=2026.901.0`
   with the released version. These run **after publication**, not as a
   rollback mechanism. They install via the Linux script, install the
   release formula in a runner-local Homebrew tap, and verify and extract
   the ZIP specified by the Scoop manifest (not Scoop itself). All three
   check version, help and a disposable `init`. Never move a published tag
   or replace assets; fix a bad release with a new revision.
4. Update the tap and bucket via a reviewed change to `main`. From the
   repository root on Linux, download the **published** metadata, not the
   output of a rebuild:

   ```sh
   version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')
   assets=$(mktemp -d)
   gh release download "v$version" -D "$assets"
   (cd "$assets" && sha256sum -c SHA256SUMS)
   cp "$assets/sclk.rb" Formula/sclk.rb
   cp "$assets/sclk.json" bucket/sclk.json
   ```

   Review both URLs and hashes against `SHA256SUMS` and submit those two
   files together. Only `.in` templates exist before the first release.
   The [tap and bucket commands](installation.md) use the last merged
   metadata, not necessarily the newest release.

## Local dry run (no publication)

Use a successful **Check and package** run for the exact checkout, with a
calendar version in Cargo. Replace `RUN_ID` with its numeric Actions run ID:

```sh
work=$(mktemp -d)
gh run download RUN_ID --dir "$work/artifacts"
python3 scripts/release.py stage "$work/artifacts" "$work/release"
(cd "$work/release" && sha256sum -c SHA256SUMS)
```

Staging computes SHA-256 from each actual archive and renders `sclk.rb`
and `sclk.json`. The archives contain only `sclk` (Unix) or `sclk.exe`
(Windows): `sclk-<version>-x86_64-unknown-linux-gnu.tar.gz`,
`sclk-<version>-aarch64-apple-darwin.tar.gz` and
`sclk-<version>-x86_64-pc-windows-msvc.zip`.

To test only the Linux installer offline after `cargo build --release --locked`:

```sh
work=$(mktemp -d)
tar -czf "$work/linux.tar.gz" -C target/release sclk
bash tests/install.sh "$work/linux.tar.gz"
```
