#!/usr/bin/env python3
"""Acceptance gate: build sclk and run the original 33 tests against that binary."""

import importlib.util
import os
import shutil
import subprocess
import sys
import traceback
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
BINARY = REPO_ROOT / "target" / "debug" / "sclk"
ORIGINAL_SUITES = (
    ("test_runner.py", 23),
    ("test_edit.py", 1),
    ("test_playtest.py", 9),
)
REGRESSION_SUITES = (("test_isolation.py", 4),)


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
    return godot


def check_python_dependencies():
    try:
        import PIL.Image  # noqa: F401
    except ImportError as exc:
        raise RuntimeError(f"Pillow is required: {exc}")


def check_render_dependencies():
    missing = [tool for tool in ("xvfb-run", "xauth") if not shutil.which(tool)]
    if missing:
        raise RuntimeError(f"missing render dependencies: {', '.join(missing)}")


def newest_build_input(repo_root):
    candidates = [
        repo_root / "Cargo.toml",
        repo_root / "Cargo.lock",
        repo_root / "build.rs",
    ]
    for dirname in ("src", "sdk"):
        directory = repo_root / dirname
        if directory.is_dir():
            candidates.extend(path for path in directory.rglob("*") if path.is_file())
    existing = [path for path in candidates if path.is_file()]
    if not existing:
        return 0
    return max(path.stat().st_mtime_ns for path in existing)


def build_sclk(cargo):
    result = subprocess.run([cargo, "build", "--locked"], cwd=REPO_ROOT)
    if result.returncode != 0:
        raise RuntimeError("cargo build --locked failed")
    if not BINARY.is_file() or not os.access(BINARY, os.X_OK):
        raise RuntimeError(f"built executable missing: {BINARY}")
    with BINARY.open("rb") as handle:
        if handle.read(4) != b"\x7fELF":
            raise RuntimeError(f"{BINARY} is not a compiled Linux executable")
    if BINARY.stat().st_mtime_ns < newest_build_input(REPO_ROOT):
        raise RuntimeError(f"stale executable: {BINARY} is older than its build inputs")


def load_test_module(path):
    spec = importlib.util.spec_from_file_location(path.stem, path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[path.stem] = module
    spec.loader.exec_module(module)
    return module


def run_suite(filename, expected, binary):
    path = REPO_ROOT / "tests" / filename
    print(f"\n== {filename}: {expected} tests ==", flush=True)
    try:
        module = load_test_module(path)
    except BaseException as exc:
        print(f"verify: failed to import {filename}: {exc}", file=sys.stderr)
        traceback.print_exc()
        return False
    if Path(module.SCLK).resolve() != binary.resolve():
        print(
            f"verify: {filename} resolves sclk to {module.SCLK}, expected {binary}",
            file=sys.stderr,
        )
        return False
    suite = unittest.TestLoader().loadTestsFromModule(module)
    result = unittest.TextTestRunner(stream=sys.stdout, verbosity=2).run(suite)
    ok = result.wasSuccessful()
    if result.testsRun != expected:
        print(
            f"verify: {filename} ran {result.testsRun} tests, expected {expected}",
            file=sys.stderr,
        )
        ok = False
    if result.skipped:
        print(
            f"verify: {filename} skipped {len(result.skipped)} tests; zero skips allowed",
            file=sys.stderr,
        )
        ok = False
    print(f"verify: {filename}: {'PASS' if ok else 'FAIL'}", flush=True)
    return ok


def main():
    try:
        cargo = find_cargo()
        godot = find_godot()
        check_python_dependencies()
        check_render_dependencies()
        build_sclk(cargo)
    except RuntimeError as exc:
        return fail(str(exc))

    os.environ["SCLK_BIN"] = str(BINARY)
    os.environ["GODOT_BIN"] = godot
    print(f"verify: testing built binary {BINARY}", flush=True)

    results = []
    for filename, expected in ORIGINAL_SUITES:
        results.append(run_suite(filename, expected, BINARY))
    original_ok = all(results)

    print("\n== Regression tests (separate from original 33) ==", flush=True)
    regression_results = []
    for filename, expected in REGRESSION_SUITES:
        regression_results.append(run_suite(filename, expected, BINARY))
    regression_ok = all(regression_results)

    if original_ok and regression_ok:
        print(
            f"\nverify: OK: original 33 tests and 4 regression tests ran against {BINARY}",
            flush=True,
        )
        return 0
    return fail("acceptance gate failed")


if __name__ == "__main__":
    sys.exit(main())
