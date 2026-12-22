"""Validate or set the calendar version, or stage CI archives for a release."""

import argparse
import hashlib
import re
import shutil
import tarfile
import tomllib
import zipfile
from datetime import date, datetime
from pathlib import Path
from string import Template
from zoneinfo import ZoneInfo

ROOT = Path(__file__).resolve().parents[1]


def calendar_version(version):
    if not re.fullmatch(r"[1-9][0-9]{3}\.[1-9][0-9]{2,3}\.(0|[1-9][0-9]*)", version):
        raise SystemExit("expected YYYY.MDD.REVISION (e.g. 2026.901.0)")
    year, month_day, _ = version.split(".")
    try:
        date(int(year), int(month_day[:-2]), int(month_day[-2:]))
    except ValueError as error:
        raise SystemExit(f"invalid calendar version {version}: {error}")
    return version


def crate_version():
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    if [p["version"] for p in packages if p["name"] == "sclk"] != [version]:
        raise SystemExit("sclk version mismatch in Cargo.lock")
    return version


def set_version(version):
    old = crate_version()
    updates = {}
    for filename in ("Cargo.toml", "Cargo.lock"):
        path = ROOT / filename
        text = path.read_text()
        field = f'name = "sclk"\nversion = "{old}"'
        if text.count(field) != 1:
            raise SystemExit(f"expected one sclk version in {filename}")
        updates[path] = text.replace(field, field.replace(old, version))
    for path, text in updates.items():
        path.write_text(text)


def archive_members(path):
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            return {name.removeprefix("./") for name in archive.namelist()}
    with tarfile.open(path, "r:gz") as archive:
        return {member.name.removeprefix("./") for member in archive.getmembers()}


def archive_license(path):
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            names = {name.removeprefix("./"): name for name in archive.namelist()}
            if "LICENSE" not in names:
                return None
            return archive.read(names["LICENSE"])
    with tarfile.open(path, "r:gz") as archive:
        members = {member.name.removeprefix("./"): member for member in archive.getmembers()}
        member = members.get("LICENSE")
        if member is None or not member.isfile():
            return None
        stream = archive.extractfile(member)
        return None if stream is None else stream.read()


def stage(version, artifacts, output):
    # Never mix leftover files from an earlier build into a release.
    output.mkdir()
    fields = {"version": version}
    sums = []
    expected_license = (ROOT / "LICENSE").read_bytes()
    for platform, target, extension in (
        ("linux-x86_64", "x86_64-unknown-linux-gnu", "tar.gz"),
        ("macos-arm64", "aarch64-apple-darwin", "tar.gz"),
        ("windows-x64", "x86_64-pc-windows-msvc", "zip"),
    ):
        name = f"sclk-{version}-{target}.{extension}"
        source = artifacts / f"sclk-{platform}" / f"sclk-{platform}.{extension}"
        archive = output / name
        shutil.copyfile(source, archive)
        binary = "sclk.exe" if extension == "zip" else "sclk"
        if binary not in archive_members(archive):
            raise SystemExit(f"{name} is missing {binary}")
        license_bytes = archive_license(archive)
        if license_bytes is None:
            raise SystemExit(f"{name} is missing LICENSE")
        if license_bytes != expected_license:
            raise SystemExit(f"{name} LICENSE does not match repository LICENSE")
        with archive.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        sums.append(f"{digest}  {name}\n")
        system = platform.split("-")[0]
        fields[f"{system}_hash"] = digest
        fields[f"{system}_url"] = f"https://github.com/4fuu/scenelark/releases/download/v{version}/{name}"
    (output / "SHA256SUMS").write_text("".join(sums))
    for path in (ROOT / "Formula/sclk.rb.in", ROOT / "bucket/sclk.json.in"):
        (output / path.stem).write_text(Template(path.read_text()).substitute(fields))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("set-version").add_argument("version", type=calendar_version)
    commands.add_parser("validate")
    prepare = commands.add_parser("stage")
    prepare.add_argument("artifacts", type=Path)
    prepare.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.command == "set-version":
        set_version(args.version)
    version = calendar_version(crate_version())
    if args.command == "validate":
        today = datetime.now(ZoneInfo("Asia/Hong_Kong"))
        if not version.startswith(f"{today.year}.{today.month}{today.day:02d}."):
            raise SystemExit(f"{version} does not match today's Hong Kong date {today.date()}")
    elif args.command == "stage":
        stage(version, args.artifacts, args.output)
    print(version)
