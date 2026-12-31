#!/usr/bin/env python3
"""Write the transfer documents that the Python tests build (Python 3.11+).

Runs `catiakit transfer --json --grid 3 3` on constructed topology fixtures
and stores each document under `python/tests/documents`. The small grid keeps
the documents short; the builder does not read it for these fixtures. The
documents come from constructed
fixtures; they are not CATIA exports. `cargo test -p catiakit-core --test
transfer` fails while a stored document differs from the current transfer.
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests" / "fixtures" / "topology"
DEST = ROOT / "python" / "tests" / "documents"
CASES = (
    "box",
    "cylinder",
    "through-hole",
    "slanted-cylinder",
    "cone-pole",
    "cone-corner",
    "sphere-pole",
    "coordinate-sphere-seam",
    "native-meridian-tilted-sphere",
    "rolling-ball-patch",
    "fixed-closed",
    "fixed-pair",
)


def document(name, executable):
    command = [executable] if executable else ["cargo", "run", "--quiet", "--locked", "-p", "catiakit-cli", "--"]
    done = subprocess.run(
        [*command, "transfer", str(FIXTURES / f"{name}.cfv2"), "--json", "--grid", "3", "3"], cwd=ROOT, capture_output=True, check=False
    )
    try:
        value = json.loads(done.stdout).get("value")
    except json.JSONDecodeError:
        value = None
    if not value or not value["bodies"]:
        raise SystemExit(f"{name}: no transfer body\n{done.stderr.decode(errors='replace')}")
    return json.dumps(value, separators=(",", ":")) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executable", help="a built catiakit command line to run instead of cargo run")
    args = parser.parse_args()
    DEST.mkdir(parents=True, exist_ok=True)
    for name in CASES:
        (DEST / f"{name}.json").write_text(document(name, args.executable))
    for stale in sorted(p for p in DEST.glob("*.json") if p.stem not in CASES):
        stale.unlink()
        print(f"removed {stale.relative_to(ROOT)}")
    print(f"{len(CASES)} transfer documents written under {DEST.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
