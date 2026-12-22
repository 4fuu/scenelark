#!/bin/sh
set -eu

fail() { echo "sclk installer: $*" >&2; exit 1; }
fetch() { curl --proto '=https' --tlsv1.2 -fsSL "$@"; }

command -v curl >/dev/null 2>&1 || fail 'curl is required'
command -v tar >/dev/null 2>&1 || fail 'tar is required'
if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum < "$1"; }
elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 < "$1"; }
else
    fail 'sha256sum or shasum is required'
fi

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64 | Linux-amd64) ;;
    *) fail 'requires x86-64 Linux' ;;
esac

releases=https://github.com/4fuu/scenelark/releases
version=${1:-latest}
if [ "$version" = latest ]; then
    url=$(fetch -o /dev/null -w '%{url_effective}' "$releases/latest")
    version=${url##*/}
fi
version=${version#v}
case $version in *[!0-9.]*) fail 'invalid version' ;; esac
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || fail 'invalid version'
asset="sclk-$version-x86_64-unknown-linux-gnu.tar.gz"
base="$releases/download/v$version"
dest=${SCLK_INSTALL_DIR:-"$HOME/.local/bin"}
mkdir -p -- "$dest"
[ ! -d "$dest/sclk" ] || fail "$dest/sclk is a directory"
[ ! -d "$dest/sclk.LICENSE" ] || fail "$dest/sclk.LICENSE is a directory"
stage=$(mktemp -d "$dest/.sclk.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM
fetch -o "$stage/SHA256SUMS" "$base/SHA256SUMS"
expected=$(awk -v asset="$asset" '$2 == asset || $2 == "*" asset { if (NF != 2 || seen++) exit 1; print $1 }' \
    "$stage/SHA256SUMS") || fail 'invalid or duplicate checksum'
printf '%s\n' "$expected" | grep -Eq '^[a-f0-9]{64}$' || fail "missing or invalid checksum for $asset"
fetch -o "$stage/archive" "$base/$asset"
actual=$(sha256 "$stage/archive")
[ "${actual%% *}" = "$expected" ] || fail 'checksum mismatch'
tar -xOzf "$stage/archive" sclk > "$stage/sclk"
chmod 755 "$stage/sclk"
if ! tar -xOzf "$stage/archive" LICENSE > "$stage/sclk.LICENSE"; then
    fail 'archive does not contain LICENSE'
fi
[ -s "$stage/sclk.LICENSE" ] || fail 'archive LICENSE is empty'
[ "$("$stage/sclk" --version)" = "sclk $version" ] || fail 'binary version mismatch'
mv -f -- "$stage/sclk.LICENSE" "$dest/sclk.LICENSE"
mv -f -- "$stage/sclk" "$dest/sclk"
printf 'Installed sclk %s to %s/sclk\n' "$version" "$dest"
printf 'Installed license to %s/sclk.LICENSE\n' "$dest"
