# Releasing sclk

Use `YYYY.MDD.REVISION` in **Asia/Hong_Kong**. Month has no leading zero,
day always has two digits, and the first revision each day is `0`. For
example September 1, 2026 starts at `2026.901.0`, then `2026.901.1`.
Use Python 3.11+ with timezone data, Git, and an authenticated GitHub CLI.

## Prepare and authorize

1. Run `python3 scripts/release.py set-version 2026.901.0` with the actual
   release version. Review both Cargo files. Run `python3 scripts/release.py
   validate` to check the date and matching lockfile. Merge through normal
   review and wait for green CI on `main`. Do **not** create a tag yet.
2. From `main`, run `gh workflow run release.yml --ref main`. This is a
   **live publish**. The workflow refuses to run from another ref and fails
   if the version's tag or GitHub release already exists.

## What the release workflow does

1. It validates the calendar version and confirms that `v<version>` is
   unpublished, then runs the three [CI jobs](../.github/workflows/check.yml).
   The Linux job tests and builds the release binary with `cargo-zigbuild`
   0.21.5 (the newest release compatible with Rust 1.85) against glibc 2.27,
   then checks the binary's maximum required glibc version with `readelf`.
   The Windows job runs native `cargo test`, packages the executable, and
   runs `tests/windows.ps1 -Binary <unpacked exe>` from the repository root.
2. It downloads the tested archives from the same workflow run and stages
   `SHA256SUMS`, `sclk.rb`, and `sclk.json` from those exact files. It
   verifies the checksums and manifest JSON. It stops if `main` moved.
3. It copies the generated `Formula/sclk.rb` and `bucket/sclk.json` into
   `main`, commits them as `github-actions[bot]` when they changed, and tags
   `v<version>` on the metadata commit. It pushes the metadata commit and tag
   together with one non-force, atomic push. The publish job needs
   `contents: write`; branch protection must allow the workflow token to push
   to `main`.
4. It creates the GitHub release with the archives, `SHA256SUMS`, `sclk.rb`,
   and `sclk.json`. It never overwrites or moves an existing tag or release
   and never replaces published assets. Fix a bad release with a new revision.
5. After publication it runs the [installer smoke tests](../.github/workflows/smoke-installers.yml).
   They check out `main` and actually install the published version with the
   Linux script, the Homebrew tap formula, and the Scoop bucket manifest,
   then verify version, help, and a disposable `init`. To repeat them, run
   `gh workflow run smoke-installers.yml --ref main -f version=2026.901.0`.
   These run **after publication**, not as a rollback mechanism.

The release workflow updates the tap and bucket automatically; do not edit
`Formula/sclk.rb` or `bucket/sclk.json` by hand. Only the `.in` templates are
tracked before the first release. If a release run is interrupted, first
inspect the remote state read-only: the current `main` commit, whether the tag
exists and where it points, whether a GitHub release or draft exists for that
tag, and which assets were uploaded. Do not delete or move a tag as a first
response. If the interrupted release cannot be completed safely, publish a new
revision instead. Never move a tag that already has a release or replace
published assets.

## Local dry run (no publication)

Use a successful **Check and package** run for the exact checkout, with a
calendar version in Cargo. Replace `RUN_ID` with its numeric Actions run ID:

```sh
work=$(mktemp -d)
gh run download RUN_ID --dir "$work/artifacts"
python3 scripts/release.py stage "$work/artifacts" "$work/release"
(cd "$work/release" && sha256sum -c SHA256SUMS)
```

Staging verifies each archive contains `LICENSE` and the binary, computes
SHA-256, and renders `sclk.rb` and `sclk.json`. The archives contain `sclk`
(Unix) or `sclk.exe` (Windows) plus `LICENSE`:
`sclk-<version>-x86_64-unknown-linux-gnu.tar.gz`,
`sclk-<version>-aarch64-apple-darwin.tar.gz` and
`sclk-<version>-x86_64-pc-windows-msvc.zip`.

To test only the Linux installer offline after `cargo build --release --locked`:

```sh
work=$(mktemp -d)
mkdir "$work/package"
cp target/release/sclk LICENSE "$work/package/"
tar -czf "$work/linux.tar.gz" -C "$work/package" sclk LICENSE
bash tests/install.sh "$work/linux.tar.gz"
```
