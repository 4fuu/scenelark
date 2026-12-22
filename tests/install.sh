#!/usr/bin/env bash
set -euo pipefail

# Serve the actual CI tarball without touching GitHub or a user's installation.
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
export SCLK_INSTALL_DIR="$work/local bin" PATH="$work:$PATH"
tar -xOzf "$1" sclk > "$work/reference"
tar -xOzf "$1" LICENSE > "$work/reference.LICENSE"
chmod 755 "$work/reference"
version=$("$work/reference" --version)
export tag="v${version#sclk }" mirror="$work/release"
mkdir "$mirror"
asset="sclk-${tag#v}-x86_64-unknown-linux-gnu.tar.gz"
cp "$1" "$mirror/$asset"
(cd "$mirror" && sha256sum "$asset" > SHA256SUMS)
cat > "$work/curl" <<'EOF'
#!/bin/bash
set -eu
[[ "$1 $2 $3 $4 $5" == '--proto =https --tlsv1.2 -fsSL -o' ]]
base=https://github.com/4fuu/scenelark/releases
case ${!#} in
    "$base/latest") echo "$base/tag/$tag" ;;
    "$base/download/$tag/"*) url=${!#}; cp "$mirror/${url##*/}" "$6" ;;
    *) exit 1 ;;
esac
EOF
chmod +x "$work/curl"
sh scripts/install.sh
sh scripts/install.sh "$tag"
python3 tests/smoke-install.py "$SCLK_INSTALL_DIR/sclk" "${tag#v}"
cmp "$work/reference.LICENSE" "$SCLK_INSTALL_DIR/sclk.LICENSE"

reject() {
    if sh scripts/install.sh "$tag"; then
        echo 'accepted a bad release' >&2
        exit 1
    fi
    cmp "$work/reference" "$SCLK_INSTALL_DIR/sclk"
    cmp "$work/reference.LICENSE" "$SCLK_INSTALL_DIR/sclk.LICENSE"
}
cp "$mirror/SHA256SUMS" "$work/original"
cp "$mirror/$asset" "$work/archive"
cat "$work/original" >> "$mirror/SHA256SUMS"
reject
: > "$mirror/SHA256SUMS"
reject
cp "$work/original" "$mirror/SHA256SUMS"
printf 'corrupt' >> "$mirror/$asset"
reject
cp "$work/archive" "$mirror/$asset"
mkdir "$work/only-sclk"
cp "$work/reference" "$work/only-sclk/sclk"
tar -czf "$mirror/$asset" -C "$work/only-sclk" sclk
(cd "$mirror" && sha256sum "$asset" > SHA256SUMS)
reject
