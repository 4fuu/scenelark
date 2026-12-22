#!/usr/bin/env bash
set -euo pipefail

root=$PWD
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
tar -xzf "$1" -C "$work"
test -s "$work/LICENSE"
cp examples/{create,edit,playtest}.gd "$work"
cd "$work"
export XDG_CACHE_HOME="$work/cache"
unset GODOT_BIN
./sclk engine install
PATH=/nonexistent ./sclk engine install
PATH=/nonexistent ./sclk engine status
mkdir game
./sclk run game create.gd
./sclk snapshot game backup
./sclk run game edit.gd
./sclk restore backup restored
./sclk play restored playtest.gd -- "$work/right" right
python3 "$root/tests/check_export.py" restored
