"""Compare PyPI's public file list with the verified release artifacts."""

import argparse
import hashlib
import json
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen


def fetch(version):
    url = f"https://pypi.org/pypi/catiakit/{version}/json?check={time.time_ns()}"
    try:
        with urlopen(Request(url, headers={"Cache-Control": "no-cache"}), timeout=15) as response:
            files = json.load(response)["urls"]
    except HTTPError as error:
        if error.code == 404:
            return {}
        raise
    return {item["filename"]: item["digests"]["sha256"] for item in files}


def check(dist, *, allow_missing=False):
    (source,) = dist.glob("catiakit-*.tar.gz")
    version = source.name.removeprefix("catiakit-").removesuffix(".tar.gz")
    expected = {file.name: hashlib.sha256(file.read_bytes()).hexdigest() for file in dist.iterdir()}
    # PyPI may briefly return an incomplete listing just after an upload.
    attempts = 1 if allow_missing else 12
    for attempt in range(attempts):
        try:
            actual = fetch(version)
        except (URLError, TimeoutError):
            if attempt + 1 == attempts:
                raise
        else:
            for name, digest in actual.items():
                if expected.get(name) != digest:
                    raise ValueError(f"Unexpected file or SHA256 mismatch on PyPI: {name}")
            missing = expected.keys() - actual.keys()
            if allow_missing or not missing:
                print(f"Matched {len(actual)} of {len(expected)} files on PyPI for catiakit {version}")
                return
            if attempt + 1 == attempts:
                raise ValueError(f"Files missing from PyPI: {sorted(missing)}")
        time.sleep(5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    parser.add_argument("--allow-missing", action="store_true", help="preflight before uploading")
    args = parser.parse_args()
    check(args.dist, allow_missing=args.allow_missing)
