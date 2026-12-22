#!/usr/bin/env bash
set -euo pipefail

root=$PWD
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
tar -xzf "$1" -C "$work"
cd "$work"
mkdir game
./sclk run game "$root/examples/create.gd"
./sclk snapshot game backup
./sclk run game "$root/examples/edit.gd"
./sclk restore backup restored
./sclk play restored "$root/examples/playtest.gd" -- "$work/right" right
python3 "$root/tests/check_export.py" restored
