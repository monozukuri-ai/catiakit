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
    # PyPI's file listing can lag by over a minute after the first upload.
    # Allow 4m30s of backoff plus request time within the 10-minute job.
    attempts = 1 if allow_missing else 16
    for attempt in range(attempts):
        try:
            actual = fetch(version)
        except (URLError, TimeoutError) as error:
            if attempt + 1 == attempts:
                raise
            reason = f"PyPI request failed ({error})"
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
            reason = f"PyPI lists {len(actual)} of {len(expected)} files for catiakit {version}"
        delay = min(5 * (attempt + 1), 20)
        print(f"{reason}. Retrying in {delay}s.", flush=True)
        time.sleep(delay)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    parser.add_argument("--allow-missing", action="store_true", help="preflight before uploading")
    args = parser.parse_args()
    check(args.dist, allow_missing=args.allow_missing)
