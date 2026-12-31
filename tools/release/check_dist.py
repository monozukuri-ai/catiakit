"""Check the release archives against the checkout and stage each wheel's CLI."""

import argparse
import re
import subprocess
import tarfile
import tomllib
import zipfile
from email.parser import BytesParser
from pathlib import Path

from packaging.version import Version

ROOT = Path(__file__).resolve().parents[2]
LICENSES = {"LICENSE", "COMMERCIAL-LICENSE.md", "THIRD_PARTY_NOTICES.md"} | {
    path.relative_to(ROOT).as_posix() for path in (ROOT / "LICENSES").iterdir()
}
MODULES = {"catiakit/__init__.py", "catiakit/occt.py"}
# Each wheel contains an executable, with no Python ABI dependency.
PLATFORMS = {
    "x86_64-unknown-linux-gnu": r"manylinux2014_x86_64\.manylinux_2_17_x86_64",
    "aarch64-unknown-linux-gnu": r"manylinux2014_aarch64\.manylinux_2_17_aarch64",
    "x86_64-apple-darwin": r"macosx_\d+_\d+_x86_64",
    "aarch64-apple-darwin": r"macosx_\d+_\d+_arm64",
    "x86_64-pc-windows-msvc": "win_amd64",
    "aarch64-pc-windows-msvc": "win_arm64",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_metadata(raw, version):
    data = BytesParser().parsebytes(raw)
    require(data["Name"] == "catiakit" and data["Version"] == version, "wrong package or version")
    require(data["Requires-Python"] == ">=3.10", "wrong Python requirement")
    require(data["License-Expression"] == "PolyForm-Noncommercial-1.0.0", "wrong license")
    require(set(data.get_all("License-File", [])) == LICENSES, "incorrect license list")
    require(data.get_all("Provides-Extra") == ["occt"], "missing occt extra")
    require(
        data.get_payload(decode=True).strip() == (ROOT / "README.md").read_bytes().strip(), "wrong README"
    )


def check_source(folder, version):
    prefix = f"catiakit-{version}"
    source = folder / f"{prefix}.tar.gz"
    paths = (
        subprocess.check_output(
            [
                "git",
                "ls-files",
                "-z",
                "Cargo.toml",
                "Cargo.lock",
                "crates",
                "rust-toolchain.toml",
                "python",
                "pyproject.toml",
                "tests/fixtures",
                "README.md",
                *LICENSES,
            ],
            cwd=ROOT,
        )
        .decode()
        .split("\0")
    )
    expected = {f"{prefix}/{name}" for name in paths if name} | {f"{prefix}/PKG-INFO"}
    with tarfile.open(source, "r:gz") as archive:
        require(sorted(archive.getnames()) == sorted(expected), "unexpected or missing sdist files")
        for member in archive:
            require(member.isfile(), f"not a regular file: {member.name}")
            name = member.name.split("/", 1)[1]
            content = archive.extractfile(member).read()
            if name == "PKG-INFO":
                check_metadata(content, version)
            else:
                require(content == (ROOT / name).read_bytes(), f"sdist differs from checkout: {name}")
    print(f"Checked {source.name} ({len(expected)} files)")


def check_wheel(path, version, target):
    prefix = f"catiakit-{version}"
    info = f"{prefix}.dist-info"
    platform = path.stem.removeprefix(f"{prefix}-py3-none-")
    require(path.stem == f"{prefix}-py3-none-{platform}", f"wrong wheel name: {path.name}")
    require(re.fullmatch(PLATFORMS[target], platform), f"wrong platform for {target}: {platform}")
    exe = "catiakit.exe" if target.endswith("-windows-msvc") else "catiakit"
    script = f"{prefix}.data/scripts/{exe}"
    expected = MODULES | {
        script,
        f"{info}/METADATA",
        f"{info}/WHEEL",
        f"{info}/RECORD",
        f"{info}/sboms/catiakit-cli.cyclonedx.json",
    }
    expected |= {f"{info}/licenses/{name}" for name in LICENSES}
    with zipfile.ZipFile(path) as wheel:
        require(sorted(wheel.namelist()) == sorted(expected), f"unexpected or missing files: {path.name}")
        check_metadata(wheel.read(f"{info}/METADATA"), version)
        tags = BytesParser().parsebytes(wheel.read(f"{info}/WHEEL")).get_all("Tag", [])
        require(set(tags) == {f"py3-none-{tag}" for tag in platform.split(".")}, "wrong wheel tags")
        for name in MODULES:
            require(wheel.read(name) == (ROOT / "python" / name).read_bytes(), f"wrong module: {name}")
        for name in LICENSES:
            require(
                wheel.read(f"{info}/licenses/{name}") == (ROOT / name).read_bytes(), f"wrong notice: {name}"
            )
        binary = wheel.read(script)
        require(binary, f"empty CLI: {path.name}")
    print(f"Checked {path.name}")
    return exe, binary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path, help="directory containing the source distribution")
    parser.add_argument("--wheels", type=Path, help="directory of wheel-<target> artifacts")
    args = parser.parse_args()
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]
    version = str(Version(cargo["version"]))
    require(len(list(args.dist.iterdir())) == 1, "expected only the sdist initially")
    check_source(args.dist, version)
    if args.wheels:
        for target in PLATFORMS:
            (wheel,) = (args.wheels / f"wheel-{target}").glob("*.whl")
            exe, binary = check_wheel(wheel, version, target)
            out = Path("binaries") / f"binary-{target}"
            out.mkdir(parents=True)
            (out / exe).write_bytes(binary)
            (args.dist / wheel.name).write_bytes(wheel.read_bytes())


if __name__ == "__main__":
    main()
