#!/usr/bin/env python3
"""Acceptance gate: build sclk and run tests against that compiled binary."""

import importlib.util
import json
import os
import shutil
import subprocess
import sys
import traceback
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
TESTS_DIR = REPO_ROOT / "tests"
ORIGINAL_SUITES = (
    ("test_runner.py", 23),
    ("test_edit.py", 1),
    ("test_playtest.py", 9),
)


def fail(message):
    print(f"verify: {message}", file=sys.stderr, flush=True)
    return 1


def find_cargo():
    cargo = shutil.which("cargo")
    if not cargo:
        raise RuntimeError("cargo not found in PATH")
    return cargo


def find_godot():
    candidate = os.environ.get("GODOT_BIN") or "godot"
    godot = shutil.which(candidate)
    if not godot:
        raise RuntimeError(f"Godot binary not found: {candidate}")
    try:
        result = subprocess.run(
            [godot, "--version"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=False,
        )
    except OSError as exc:
        raise RuntimeError(f"cannot run Godot {godot}: {exc}")
    version = (result.stdout or result.stderr).strip()
    if not (version.startswith("4.8.") and ".official." in version):
        raise RuntimeError(f"official Godot 4.8 required, found {version!r}")


def check_python_dependencies():
    try:
        import PIL.Image  # noqa: F401
    except ImportError as exc:
        raise RuntimeError(f"Pillow is required: {exc}")


def check_render_dependencies():
    missing = [tool for tool in ("xvfb-run", "xauth") if not shutil.which(tool)]
    if missing:
        raise RuntimeError(f"missing render dependencies: {', '.join(missing)}")


def cargo_diagnostics(stdout):
    rendered = []
    for line in stdout.splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            rendered.append(line)
            continue
        if message.get("reason") == "compiler-message":
            text = (message.get("message") or {}).get("rendered")
            if text:
                rendered.append(text)
    return "".join(rendered)


def build_sclk(cargo):
    result = subprocess.run(
        [cargo, "build", "--locked", "--message-format=json"],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    if result.returncode != 0:
        diagnostics = cargo_diagnostics(result.stdout)
        if diagnostics:
            sys.stderr.write(diagnostics)
        if result.stderr:
            sys.stderr.write(result.stderr)
        raise RuntimeError("cargo build --locked failed")
    executable = None
    for line in result.stdout.splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if message.get("reason") != "compiler-artifact":
            continue
        target = message.get("target") or {}
        candidate = message.get("executable")
        if target.get("name") == "sclk" and "bin" in (target.get("kind") or []) and candidate:
            executable = Path(candidate)
    if executable is None:
        raise RuntimeError("cargo build did not report an sclk executable")
    executable = executable.resolve()
    if not executable.is_file() or not os.access(executable, os.X_OK):
        raise RuntimeError(f"built executable missing: {executable}")
    return executable


def load_test_module(path):
    spec = importlib.util.spec_from_file_location(path.stem, path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[path.stem] = module
    spec.loader.exec_module(module)
    return module


def run_suite_child(path, expected):
    try:
        module = load_test_module(path)
    except BaseException as exc:
        print(f"verify: failed to import {path.name}: {exc}", file=sys.stderr)
        traceback.print_exc()
        return 1
    binary = Path(os.environ["SCLK_BIN"]).resolve()
    module_sclk = getattr(module, "SCLK", None)
    if module_sclk is not None and Path(module_sclk).resolve() != binary:
        print(
            f"verify: {path.name} resolves sclk to {module_sclk}, expected {binary}",
            file=sys.stderr,
        )
        return 1
    suite = unittest.TestLoader().loadTestsFromModule(module)
    result = unittest.TextTestRunner(stream=sys.stdout, verbosity=2).run(suite)
    ok = result.wasSuccessful()
    if expected is not None and result.testsRun != expected:
        print(
            f"verify: {path.name} ran {result.testsRun} tests, expected {expected}",
            file=sys.stderr,
        )
        ok = False
    if result.skipped:
        print(
            f"verify: {path.name} skipped {len(result.skipped)} tests; zero skips allowed",
            file=sys.stderr,
        )
        ok = False
    return 0 if ok else 1


def run_suite(path, expected, binary):
    label = f"{path.name}: {expected} tests" if expected is not None else path.name
    print(f"\n== {label} ==", flush=True)
    env = os.environ.copy()
    env["SCLK_BIN"] = str(binary)
    expected_arg = "none" if expected is None else str(expected)
    result = subprocess.run(
        [sys.executable, "-B", __file__, "--suite", str(path), expected_arg],
        cwd=REPO_ROOT,
        env=env,
    )
    ok = result.returncode == 0
    print(f"verify: {path.name}: {'PASS' if ok else 'FAIL'}", flush=True)
    return ok


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "--suite":
        expected = None if sys.argv[3] == "none" else int(sys.argv[3])
        return run_suite_child(Path(sys.argv[2]), expected)

    try:
        cargo = find_cargo()
        find_godot()
        check_python_dependencies()
        check_render_dependencies()
        binary = build_sclk(cargo)
    except RuntimeError as exc:
        return fail(str(exc))

    print(f"verify: testing built binary {binary}", flush=True)

    original_names = {name for name, _ in ORIGINAL_SUITES}
    original_results = []
    for filename, expected in ORIGINAL_SUITES:
        original_results.append(run_suite(TESTS_DIR / filename, expected, binary))
    original_ok = all(original_results)

    discovered = sorted(
        path for path in TESTS_DIR.glob("test_*.py") if path.name not in original_names
    )
    print("\n== Discovered test_*.py ==", flush=True)
    discovered_results = []
    for path in discovered:
        discovered_results.append(run_suite(path, None, binary))
    discovered_ok = all(discovered_results)

    if original_ok and discovered_ok:
        print(
            f"\nverify: OK: original 33 tests and {len(discovered)} discovered test modules ran against {binary}",
            flush=True,
        )
        return 0
    return fail("acceptance gate failed")


if __name__ == "__main__":
    sys.exit(main())
