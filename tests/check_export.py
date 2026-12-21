#!/usr/bin/env python3
"""Independent Linux release export acceptance for a Scenelark-created project."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

EXPECTED_SOURCE_FILES = ["main.tscn", "player.gd", "project.godot"]
EXPECTED_SOURCE_SCRIPTS = {"player.gd"}
PLAYER_READY = "PLAYER_READY"
ERROR_HEADER = re.compile(r"^(?:ERROR|SCRIPT ERROR|SHADER ERROR):")

LINUX_PRESET = """[preset.0]

name="Linux"
platform="Linux"
runnable=true
advanced_options=false
dedicated_server=false
custom_features=""
export_filter="all_resources"
include_filter=""
exclude_filter=""
export_path=""
encryption_include_filters=""
encryption_exclude_filters=""
encrypt_pck=false
encrypt_directory=false
script_export_mode=2

[preset.0.options]

custom_template/debug=""
custom_template/release=""
debug/export_console_wrapper=0
binary_format/embed_pck=false
texture_format/s3tc_bptc=true
texture_format/etc2_astc=false
binary_format/architecture="x86_64"
"""

PCK_PROBE = """extends SceneTree

var failed := false

func _initialize() -> void:
    var raw := []
    _walk_raw("res://", raw)
    raw.sort()
    var logical := []
    _walk_logical("res://", logical)
    logical.sort()
    if failed:
        quit(1)
        return
    var out_path := OS.get_environment("SCLK_EXPORT_AUDIT_OUT")
    var output := FileAccess.open(out_path, FileAccess.WRITE)
    if output == null:
        printerr("cannot write PCK audit result")
        quit(1)
        return
    output.store_string(JSON.stringify({"raw": raw, "logical": logical}))
    output.close()
    quit(0)

func _join(base: String, name: String) -> String:
    return "res://" + name if base == "res://" else base.path_join(name)

func _walk_raw(base: String, out: Array) -> void:
    var directory := DirAccess.open(base)
    if directory == null:
        printerr("cannot open " + base)
        failed = true
        return
    directory.include_hidden = true
    directory.list_dir_begin()
    var name := directory.get_next()
    while name != "":
        if name != "." and name != "..":
            var path := _join(base, name)
            if directory.current_is_dir():
                _walk_raw(path, out)
            else:
                out.append(path)
        name = directory.get_next()
    directory.list_dir_end()

func _walk_logical(base: String, out: Array) -> void:
    for entry in ResourceLoader.list_directory(base):
        if entry.ends_with("/"):
            _walk_logical(_join(base, entry.left(entry.length() - 1)), out)
        else:
            out.append(_join(base, entry))
"""


class CheckError(Exception):
    pass


def is_within(path, root):
    try:
        return os.path.commonpath([path, root]) == root
    except ValueError:
        return False


def read_source(project):
    try:
        with os.scandir(project) as scan:
            entries = {entry.name: entry.is_file(follow_symlinks=False) for entry in scan}
    except OSError as exc:
        raise CheckError(f"cannot list project directory: {exc}")
    if sorted(entries) != EXPECTED_SOURCE_FILES:
        raise CheckError(
            f"source project must contain exactly regular non-link files "
            f"{EXPECTED_SOURCE_FILES}; found {sorted(entries)}"
        )
    non_files = [name for name, regular in entries.items() if not regular]
    if non_files:
        raise CheckError(
            f"source project entries are not regular non-link files: {sorted(non_files)}"
        )
    scripts = {name for name in entries if name.endswith(".gd")}
    if scripts != EXPECTED_SOURCE_SCRIPTS:
        raise CheckError(f"unexpected source scripts: {sorted(scripts)}")
    contents = {}
    for name in EXPECTED_SOURCE_FILES:
        try:
            with open(os.path.join(project, name), "rb") as handle:
                contents[name] = handle.read()
        except OSError as exc:
            raise CheckError(f"cannot read source file {name}: {exc}")
    return contents


def find_godot():
    raw = os.environ.get("GODOT_BIN") or "godot"
    found = shutil.which(raw)
    if found is None:
        raise CheckError(f"Godot binary not found: {raw} (set GODOT_BIN or add it to PATH)")
    return os.path.realpath(found)


def run_command(argv, cwd, timeout, env=None):
    try:
        return subprocess.run(
            argv,
            cwd=cwd,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
        )
    except OSError as exc:
        raise CheckError(f"cannot run {argv[0]}: {exc}")
    except subprocess.TimeoutExpired:
        raise CheckError(f"timed out after {timeout}s: {' '.join(argv)}")


def log_snippet(proc, limit=1600):
    text = ((proc.stderr or "") + "\n" + (proc.stdout or "")).strip()
    return text[-limit:] if text else "(no output)"


def check_process(proc, what, require_ready=False):
    if proc.returncode != 0:
        raise CheckError(f"{what} exited with status {proc.returncode}: {log_snippet(proc)}")
    errors = [
        line
        for line in (proc.stdout + "\n" + proc.stderr).splitlines()
        if ERROR_HEADER.match(line)
    ]
    if errors:
        raise CheckError(f"{what} reported engine errors: {errors[0]} ({log_snippet(proc)})")
    if require_ready:
        lines = {line.strip() for line in proc.stdout.splitlines()}
        if PLAYER_READY not in lines:
            raise CheckError(f"{what} did not print {PLAYER_READY}: {log_snippet(proc)}")


def check_source_startup(godot, project, work):
    copy = work / "source-startup"
    shutil.copytree(project, copy)
    proc = run_command(
        [godot, "--headless", "--path", ".", "--quit-after", "4"],
        cwd=copy,
        timeout=60,
    )
    check_process(proc, "source project startup", require_ready=True)


def export_release(godot, project, work, label, extra_files=None):
    copy = work / f"{label}-project"
    shutil.copytree(project, copy)
    (copy / "export_presets.cfg").write_text(LINUX_PRESET, encoding="utf-8")
    for name, content in (extra_files or {}).items():
        target = copy / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8")

    out_dir = work / f"{label}-export"
    out_dir.mkdir()
    executable = out_dir / "game.x86_64"
    proc = run_command(
        [godot, "--headless", "--path", ".", "--export-release", "Linux", str(executable)],
        cwd=copy,
        timeout=120,
    )
    check_process(proc, f"{label} Linux release export")

    pck = out_dir / "game.pck"
    if not executable.is_file() or not os.access(executable, os.X_OK):
        raise CheckError(f"{label} export did not produce an executable: {executable}")
    if not pck.is_file():
        raise CheckError(f"{label} export did not produce a companion PCK: {pck}")
    with open(pck, "rb") as handle:
        magic = handle.read(4)
    if magic != b"GDPC":
        raise CheckError(f"{label} companion PCK has unexpected header: {magic!r}")
    exported = sorted(path.name for path in out_dir.iterdir())
    if exported != ["game.pck", "game.x86_64"]:
        raise CheckError(f"{label} export produced unexpected files: {exported}")
    return executable, pck


def check_isolated_startup(executable, pck, work, label):
    isolated = work / f"{label}-isolated"
    isolated.mkdir()
    isolated_exe = isolated / executable.name
    shutil.copy2(executable, isolated_exe)
    shutil.copy2(pck, isolated / pck.name)
    contents = sorted(path.name for path in isolated.iterdir())
    if contents != ["game.pck", "game.x86_64"]:
        raise CheckError(f"{label} isolated directory contains unexpected files: {contents}")

    proc = run_command(
        [str(isolated_exe), "--headless", "--quit-after", "4"],
        cwd=isolated,
        timeout=60,
    )
    check_process(proc, f"{label} isolated executable", require_ready=True)

    without_pck = work / f"{label}-without-pck"
    without_pck.mkdir()
    bare_exe = without_pck / executable.name
    shutil.copy2(executable, bare_exe)
    bare = run_command(
        [str(bare_exe), "--headless", "--quit-after", "4"],
        cwd=without_pck,
        timeout=60,
    )
    if bare.returncode == 0 or PLAYER_READY in {
        line.strip() for line in bare.stdout.splitlines()
    }:
        raise CheckError(
            f"{label} executable started without its companion PCK; expected a non-embedded PCK"
        )


def inspect_pck(godot, pck, probe, work, label):
    result_path = work / f"{label}-pck.json"
    env = os.environ.copy()
    env["SCLK_EXPORT_AUDIT_OUT"] = str(result_path)
    proc = run_command(
        [godot, "--headless", "--main-pack", str(pck), "--script", str(probe)],
        cwd=work,
        timeout=60,
        env=env,
    )
    check_process(proc, f"{label} PCK inspection")
    try:
        data = json.loads(result_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise CheckError(f"{label} PCK inspection produced no valid result: {exc}")
    if (
        not isinstance(data, dict)
        or not isinstance(data.get("raw"), list)
        or not isinstance(data.get("logical"), list)
    ):
        raise CheckError(f"{label} PCK inspection returned malformed data")
    return data["raw"], data["logical"]


def script_name(path):
    if path.endswith(".gd.remap"):
        return path[: -len(".remap")]
    if path.endswith(".gdc"):
        return path[:-1]
    if path.endswith(".gd"):
        return path
    return None


def audit_pck(raw, logical, whitelist):
    problems = []
    for kind, paths in (("logical", logical), ("raw", raw)):
        scripts = set()
        for item in paths:
            if not isinstance(item, str) or not item.startswith("res://"):
                raise CheckError(f"PCK probe returned an unexpected {kind} path: {item!r}")
            name = script_name(item[len("res://") :])
            if name is not None:
                scripts.add(name)
        extra = sorted(scripts - whitelist)
        missing = sorted(whitelist - scripts)
        if extra:
            problems.append(f"unexpected {kind} scripts: {', '.join(extra)}")
        if missing:
            problems.append(f"missing {kind} scripts: {', '.join(missing)}")
    return problems


def run_acceptance(project_arg):
    project = os.path.realpath(project_arg)
    if not os.path.isdir(project):
        raise CheckError(f"project is not a directory: {project_arg}")

    before = read_source(project)
    whitelist = set(EXPECTED_SOURCE_SCRIPTS)
    try:
        temp_root = os.path.realpath(tempfile.gettempdir())
        if is_within(temp_root, project):
            raise CheckError(f"temporary directory root is inside the project: {temp_root}")
        godot = find_godot()
        try:
            temp = tempfile.mkdtemp(prefix="sclk-export-", dir=temp_root)
        except OSError as exc:
            raise CheckError(f"cannot create temporary directory under {temp_root}: {exc}")
        try:
            work = Path(temp)
            probe = work / "pck_probe.gd"
            probe.write_text(PCK_PROBE, encoding="utf-8")

            check_source_startup(godot, project, work)
            print("source startup: PLAYER_READY, exit 0, clean logs")

            executable, pck = export_release(godot, project, work, "release")
            print(f"export: {executable.name} + {pck.name} (GDPC)")

            check_isolated_startup(executable, pck, work, "release")
            print("isolated startup: PLAYER_READY, exit 0, clean logs, companion PCK required")

            raw, logical = inspect_pck(godot, pck, probe, work, "release")
            problems = audit_pck(raw, logical, whitelist)
            if problems:
                raise CheckError("release PCK audit failed: " + "; ".join(problems))
            print(
                f"pck audit: scripts {sorted(whitelist)}, "
                f"{len(raw)} raw files, {len(logical)} logical files"
            )

            injected = "nested/renamed.gd"
            _, injected_pck = export_release(
                godot,
                project,
                work,
                "renamed",
                extra_files={injected: "extends Node\n"},
            )
            injected_raw, injected_logical = inspect_pck(
                godot, injected_pck, probe, work, "renamed"
            )
            injected_problems = audit_pck(injected_raw, injected_logical, whitelist)
            if not any(injected in problem for problem in injected_problems):
                raise CheckError(
                    f"PCK audit did not reject injected {injected}: "
                    + (", ".join(injected_problems) or "no problems reported")
                )
            print(f"injected {injected} audit: rejected")
            print("ok")
        finally:
            shutil.rmtree(temp, ignore_errors=True)
    finally:
        try:
            after = read_source(project)
        except CheckError:
            after = None
        if after != before:
            raise CheckError("source project was modified during acceptance")


def main(argv):
    if len(argv) != 1:
        print("usage: python3 tests/check_export.py PROJECT", file=sys.stderr)
        return 2
    try:
        run_acceptance(argv[0])
    except CheckError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
