#!/usr/bin/env bash
set -euo pipefail

platform=$(uname -s)
case "$platform" in
    Linux) platform=linux ;;
    Darwin) platform=macos ;;
    *)
        echo "unsupported platform: $platform" >&2
        exit 1
        ;;
esac

root=$PWD
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
tar -xzf "$1" -C "$work"
test -s "$work/LICENSE"
cp examples/create.gd examples/edit.gd "$work"
if [[ $platform == linux ]]; then
    cp examples/playtest.gd "$work"
fi
cd "$work"
python3_bin=$(command -v python3)

without_godot_path() {
    local -a out=()
    local IFS=:
    local dir
    for dir in $PATH; do
        [[ -n $dir ]] || continue
        if [[ -x "$dir/godot" || -x "$dir/Godot" || -e "$dir/Godot.app" ]]; then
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
fake_tools=$work/fake-tools
mkdir -p "$fake_tools"
cat > "$fake_tools/curl" <<'EOF'
#!/bin/sh
: > "$FAKE_CURL_MARKER"
exit 99
EOF
chmod +x "$fake_tools/curl"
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
elif mode == "failure":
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
elif mode == "ok":
    assert data.get("ok") is True, data
elif mode == "version48":
    assert data.get("ok") is True, data
    assert str(data.get("value", "")).startswith("4.8"), data
else:
    raise SystemExit(f"unknown check mode: {mode}")
PY
}

run_cold_curl_case() {
    local label=$1
    local cache=$2
    local switch=$3
    shift 3
    local marker=$work/curl-marker-$label
    rm -f -- "$marker"
    rm -rf -- "$cache"
    local status
    set +e
    if [[ $switch == env ]]; then
        SCLK_OFFLINE=1 XDG_CACHE_HOME="$cache" FAKE_CURL_MARKER="$marker" \
            PATH="$fake_tools:$clean_path" "$@" >"$work/$label.json" 2>"$work/$label.err"
        status=$?
    else
        (
            unset SCLK_OFFLINE
            export XDG_CACHE_HOME="$cache"
            export FAKE_CURL_MARKER="$marker"
            export PATH="$fake_tools:$clean_path"
            "$@"
        ) >"$work/$label.json" 2>"$work/$label.err"
        status=$?
    fi
    set -e
    if [[ $status -eq 0 ]]; then
        echo "cold $label unexpectedly succeeded" >&2
        exit 1
    fi
    json_check "$work/$label.json" failure
    if [[ $switch == none ]]; then
        if [[ ! -e $marker ]]; then
            echo "cold $label did not invoke fake curl" >&2
            exit 1
        fi
    else
        if [[ -e $marker ]]; then
            echo "offline $label invoked fake curl" >&2
            exit 1
        fi
        if [[ -e "$cache/scenelark" ]]; then
            echo "offline $label created managed cache" >&2
            exit 1
        fi
    fi
}

if [[ $platform == linux ]]; then
    set +e
    PATH="$no_tools" ./sclk doctor >"$work/doctor-missing.json" 2>"$work/doctor-missing.err"
    missing_status=$?
    set -e
    test "$missing_status" -eq 1
    json_check "$work/doctor-missing.json" missing-doctor
    test ! -e "$work/cache"
fi

set +e
PATH="$no_tools" ./sclk engine status >"$work/status-missing.json" 2>"$work/status-missing.err"
missing_status=$?
set -e
test "$missing_status" -eq 1
json_check "$work/status-missing.json" failure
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
run_cold_curl_case cold-flag-install "$work/cold-flag-install" flag ./sclk --offline engine install
run_cold_curl_case cold-env-install "$work/cold-env-install" env ./sclk engine install
run_cold_curl_case cold-flag-eval "$work/cold-flag-eval" flag ./sclk --offline eval game 'return 42'
run_cold_curl_case cold-env-eval "$work/cold-env-eval" env ./sclk eval game 'return 42'
run_cold_curl_case control-install "$work/control-install" none ./sclk engine install
run_cold_curl_case control-eval "$work/control-eval" none ./sclk eval game 'return 42'

PATH="$clean_path" ./sclk eval game 'return 42' >"$work/first-eval.json"
json_check "$work/first-eval.json" eval42
if [[ $platform == linux ]]; then
    managed=$work/cache/scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64
    test -x "$managed"
else
    managed=$work/cache/scenelark/4.8-stable/Godot.app/Contents/MacOS/Godot
    test -x "$managed"
    test -d "$work/cache/scenelark/4.8-stable/Godot.app"
fi

PATH="$no_tools" ./sclk engine status >"$work/result.json"
json_check "$work/result.json" managed "$managed"
unset SCLK_OFFLINE
PATH="$no_tools" ./sclk --offline engine status >"$work/result.json"
json_check "$work/result.json" managed "$managed"
PATH="$no_tools" ./sclk --offline engine install >"$work/result.json"
json_check "$work/result.json" managed "$managed"
PATH="$no_tools" ./sclk --offline eval game 'return 42' >"$work/result.json"
json_check "$work/result.json" eval42
SCLK_OFFLINE=1 PATH="$no_tools" ./sclk engine status >"$work/result.json"
json_check "$work/result.json" managed "$managed"
SCLK_OFFLINE=1 PATH="$no_tools" ./sclk engine install >"$work/result.json"
json_check "$work/result.json" managed "$managed"
SCLK_OFFLINE=1 PATH="$no_tools" ./sclk eval game 'return 42' >"$work/result.json"
json_check "$work/result.json" eval42

if [[ $platform == linux ]]; then
    PATH="$clean_path" ./sclk --offline doctor --renderer software >"$work/doctor-software.json"
    json_check "$work/doctor-software.json" doctor-software "$managed"
fi

PATH="$no_tools" ./sclk run game create.gd >"$work/result.json"
json_check "$work/result.json" ok
PATH="$no_tools" ./sclk snapshot game backup >"$work/result.json"
json_check "$work/result.json" ok
PATH="$no_tools" ./sclk run game edit.gd >"$work/result.json"
json_check "$work/result.json" ok
PATH="$no_tools" ./sclk restore backup restored >"$work/result.json"
json_check "$work/result.json" ok

if [[ $platform == linux ]]; then
    PATH="$clean_path" ./sclk play restored playtest.gd --renderer software -- "$work/right" right
    PATH="$clean_path" GODOT_BIN="$managed" "$python3_bin" "$root/tests/check_export.py" restored
    export XDG_DATA_HOME="$work/web-data"
    ./sclk engine install-templates >"$work/templates.json"
    json_check "$work/templates.json" managed "$XDG_DATA_HOME/godot/export_templates/4.8.stable"
    PATH="$no_tools" ./sclk --offline engine install-templates
    ./sclk snapshot game export-copy
    ./sclk guide export | awk '/^\[preset.0\]$/{p=1} /^$/{p=0} p' > export-copy/export_presets.cfg
    mkdir build
    "$managed" --headless --path export-copy --import
    "$managed" --headless --path export-copy --export-release Web "$PWD/build/index.html"
    for ext in html js wasm pck; do test -s "build/index.$ext"; done
else
    PATH="$no_tools" ./sclk eval restored 'return Engine.get_version_info().get("string", "")' >"$work/result.json"
    json_check "$work/result.json" version48
    PATH="$no_tools" ./sclk inspect restored --node Player >"$work/result.json"
    json_check "$work/result.json" ok
fi
