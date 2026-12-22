"""Exercise an installed binary without Godot or a preexisting project."""

import subprocess
import sys
import tempfile
from pathlib import Path

binary = Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory() as directory:
    version = subprocess.check_output([binary, "--version"], text=True).strip()
    if len(sys.argv) > 2 and version != f"sclk {sys.argv[2]}":
        raise SystemExit(f"unexpected version: {version}")
    subprocess.run([binary, "--help"], check=True, cwd=directory)
    subprocess.run([binary, "init", "game"], check=True, cwd=directory)
    if not (Path(directory) / "game/project.godot").is_file():
        raise SystemExit("init did not create project.godot")
