"""Run with python -I after installing the release in a clean environment."""

import argparse
import os
import shutil
import subprocess
from importlib import metadata
from pathlib import Path

import catiakit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="expected Cargo version")
    parser.add_argument("--occt", action="store_true")
    args = parser.parse_args()
    fixture = Path(__file__).resolve().parents[2] / "tests/fixtures/topology/box.cfv2"
    cli = shutil.which("catiakit")
    installed = Path(catiakit._default_executable())
    if not cli or not installed.is_file() or not installed.samefile(cli):
        raise RuntimeError(f"CLI mismatch between PATH ({cli}) and {catiakit.__file__} ({installed})")
    if metadata.version("catiakit") != catiakit.__version__:
        raise RuntimeError("Python module and distribution versions disagree")
    if subprocess.check_output([cli, "--version"], text=True).strip() != f"catiakit {args.version}":
        raise RuntimeError("installed executable has the wrong version")
    subprocess.run(
        [cli, "decode", fixture, "--topology", "--require", "topology", "--json"],
        stdout=subprocess.DEVNULL,
        check=True,
    )
    # Invoking a venv's interpreter directly does not put its scripts on PATH.
    os.environ["PATH"] = ""
    document = catiakit.read_transfer(fixture)
    if document["skipped"] or len(document["bodies"]) != 1 or len(document["bodies"][0]["faces"]) != 6:
        raise RuntimeError("expected one six-face box")
    if args.occt:
        from catiakit import occt

        results, skipped = occt.build_file(fixture)
        if skipped or len(results) != 1 or not results[0].accepted:
            raise RuntimeError("expected one accepted solid")
    print(f"Verified catiakit {catiakit.__version__} with {cli}")


if __name__ == "__main__":
    main()
