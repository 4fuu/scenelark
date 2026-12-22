#!/usr/bin/env bash
set -euo pipefail

root=$PWD
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
tar -xzf "$1" -C "$work"
test -s "$work/LICENSE"
cp examples/{create,edit,playtest}.gd "$work"
cd "$work"
python3_bin=$(command -v python3)

without_godot_path() {
    local -a out=()
    local IFS=:
    local dir
    for dir in $PATH; do
        [[ -n $dir ]] || continue
        if [[ -x "$dir/godot" || -x "$dir/Godot" ]]; then
            continue
        fi
        out+=("$dir")
    done
    local IFS=:
    printf '%s' "${out[*]}"
}

clean_path=$(without_godot_path)
if PATH=$clean_path command -v godot >/dev/null 2>&1; then
    echo "godot is still visible on PATH" >&2
    exit 1
fi
no_tools=$work/no-tools
mkdir -p "$no_tools"
export XDG_CACHE_HOME="$work/cache"
unset GODOT_BIN
unset SCLK_OFFLINE

json_check() {
    local file=$1
    local mode=$2
    local expected=${3:-}
    "$python3_bin" - "$file" "$mode" "$expected" <<'PY'
import json
import sys

path, mode, expected = sys.argv[1], sys.argv[2], sys.argv[3]
raw = open(path, encoding="utf-8").read()
if len(raw.splitlines()) != 1:
    raise SystemExit(f"expected one JSON line in {path}, got {raw!r}")
data = json.loads(raw)
if mode == "missing-doctor":
    assert data.get("ok") is False, data
    engine = data.get("engine") or {}
    assert engine.get("source") == "missing", data
    assert engine.get("cache_status") == "missing", data
    renderer = data.get("renderer") or {}
    assert renderer.get("probe_ok") is False, data
elif mode == "missing-status":
    assert data.get("ok") is False, data
    assert isinstance(data.get("error"), str) and data["error"].strip(), data
elif mode == "managed":
    assert data.get("ok") is True, data
    assert data.get("path") == expected, (data, expected)
elif mode == "eval42":
    assert data.get("ok") is True, data
    assert data.get("value") == 42, data
elif mode == "doctor-software":
    assert data.get("ok") is True, data
    engine = data.get("engine") or {}
    assert engine.get("source") == "managed", data
    assert engine.get("path") == expected, (data, expected)
    renderer = data.get("renderer") or {}
    assert renderer.get("mode") == "software", data
    assert renderer.get("probe_ok") is True, data
    frame = renderer.get("frame")
    assert isinstance(frame, list) and len(frame) == 2, data
    assert all(isinstance(value, (int, float)) and value > 0 for value in frame), data
else:
    raise SystemExit(f"unknown check mode: {mode}")
PY
}

set +e
PATH="$no_tools" ./sclk doctor >"$work/doctor-missing.json" 2>"$work/doctor-missing.err"
missing_status=$?
set -e
test "$missing_status" -eq 1
json_check "$work/doctor-missing.json" missing-doctor
test ! -e "$work/cache"

set +e
PATH="$no_tools" ./sclk engine status >"$work/status-missing.json" 2>"$work/status-missing.err"
missing_status=$?
set -e
test "$missing_status" -eq 1
json_check "$work/status-missing.json" missing-status
test ! -e "$work/cache"

fake_godot=$work/fake-godot
cat > "$fake_godot" <<'EOF'
#!/bin/sh
: > "$FAKE_LAUNCH_MARKER"
exit 99
EOF
chmod +x "$fake_godot"
launch_marker=$work/status-launched
GODOT_BIN="$fake_godot" FAKE_LAUNCH_MARKER="$launch_marker" PATH="$clean_path" \
    ./sclk engine status >"$work/status-fake.json"
json_check "$work/status-fake.json" managed "$fake_godot"
test ! -e "$launch_marker"
test ! -e "$work/cache"

mkdir game
PATH="$clean_path" ./sclk eval game 'return 42' >"$work/first-eval.json"
json_check "$work/first-eval.json" eval42
managed=$work/cache/scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64
test -x "$managed"

PATH="$no_tools" ./sclk engine status >"$work/result.json"
json_check "$work/result.json" managed "$managed"
PATH="$no_tools" ./sclk --offline engine status >"$work/result.json"
json_check "$work/result.json" managed "$managed"
SCLK_OFFLINE=1 PATH="$no_tools" ./sclk engine status >"$work/result.json"
json_check "$work/result.json" managed "$managed"
PATH="$no_tools" ./sclk --offline engine install >"$work/result.json"
json_check "$work/result.json" managed "$managed"
SCLK_OFFLINE=1 PATH="$no_tools" ./sclk engine install >"$work/result.json"
json_check "$work/result.json" managed "$managed"
PATH="$no_tools" ./sclk --offline eval game 'return 42' >"$work/result.json"
json_check "$work/result.json" eval42
SCLK_OFFLINE=1 PATH="$no_tools" ./sclk eval game 'return 42' >"$work/result.json"
json_check "$work/result.json" eval42

PATH="$clean_path" ./sclk --offline doctor --renderer software >"$work/doctor-software.json"
json_check "$work/doctor-software.json" doctor-software "$managed"

export PATH="$clean_path"
./sclk run game create.gd
./sclk snapshot game backup
./sclk run game edit.gd
./sclk restore backup restored
./sclk play restored playtest.gd --renderer software -- "$work/right" right
GODOT_BIN="$managed" "$python3_bin" "$root/tests/check_export.py" restored
