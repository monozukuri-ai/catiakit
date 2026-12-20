#!/usr/bin/env python3
"""Compare catiakit's admitted streams with the frozen byte inventory.

No corpus download or reference implementation is invoked by this command.
"""
import argparse
import hashlib
import json
import platform
import struct
import subprocess
from datetime import datetime, timezone
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def counted_names(data, header):
    """Read native names independently of the frozen ASCII suffix scanner."""
    names = {}
    directories = [header] + [c for c in header["nested_candidates"] if c["directory_valid"]]
    for directory in directories:
        start = directory["directory_offset"]
        count = struct.unpack_from(">H", data, start + 23)[0]
        row = start + 72 + struct.unpack_from(">I", data, start + 64)[0]
        for index in range(2, count + 2):
            parent, kind, size = struct.unpack_from(">III", data, row)
            length = struct.unpack_from("<H", data, row + 79)[0]
            pos = row + 81
            descriptor = pos + length + 1
            if length < 4 or length % 2 or data[descriptor-3:descriptor] != bytes(3):
                raise ValueError(f"invalid counted name at {pos}")
            raw = data[pos:descriptor-3].decode("utf-16-le")
            name = raw[1:] if raw[0] in ("\x03", "\x05") else raw
            # The frozen scanner consumed a printable length word before an
            # unmarked ASCII name. Reproduce that exact spelling for the audit.
            frozen = chr(length) + raw if raw == name and 32 <= length < 127 else name
            if size:
                entry = {
                    "id": index, "parent_id": parent, "kind": {1: "storage", 2: "stream"}[kind],
                    "raw_name": raw, "name_range": {"offset": pos, "length": length - 2},
                }
                names[descriptor] = (name, frozen, entry)
            row = descriptor + struct.unpack_from(">H", data, descriptor)[0] - 2
        if data[row+4:row+12] != b"CB__END\0":
            raise ValueError(f"invalid counted directory at {start}")
    return names


def check_file(record, binary):
    path = ROOT / record["path"]
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != record["sha256"]:
        raise ValueError(f"input hash changed: {record['path']}")
    actual = json.loads(subprocess.check_output([str(binary), str(path)], timeout=30))
    outcome = actual["inspection"]
    if outcome["report"]["status"] == "rejected":
        raise ValueError(f"rejected: {record['path']}")
    container = outcome["value"]["container"]
    streams = container["streams"]
    expected = record["stream_audit"]["streams"]
    by_descriptor = {s["descriptor_file_offset"]: s for s in streams}
    expected_offsets = {s["descriptor_file_offset"] for s in expected}
    names = counted_names(data, record["header"])
    if len(by_descriptor) != len(streams) or set(by_descriptor) != expected_offsets or set(names) != expected_offsets:
        raise ValueError(f"descriptor set mismatch: {record['path']}")
    hashes = {s["stream_id"]: s["sha256"] for s in actual["stream_hashes"]}
    fragmented = 0
    corrected = 0
    extents = 0
    for reference in expected:
        stream = by_descriptor[reference["descriptor_file_offset"]]
        directory = container["directories"][stream["directory_id"]]
        directory_kind = "outer" if directory["kind"] == "outer" else "inner"
        rows = [{
            "file_offset": e["file_range"]["offset"],
            "size_bytes": e["file_range"]["length"],
            "logical_offset": e["logical_offset"],
            "trailing_word": e["trailing_word"],
        } for e in stream["extents"]]
        name, frozen, entry = names[reference["descriptor_file_offset"]]
        comparisons = {
            "frozen_spelling": frozen == reference["name"],
            "name": stream["name"] == name and stream["name_form"] == "counted_utf16_le",
            "entry": stream.get("entry") == entry,
            "directory": directory_kind == reference["directory"],
            "length": stream["logical_length"] == reference["size_bytes"],
            "extents": rows == reference["extents"],
            "payload_sha256": hashes[stream["id"]] == reference["sha256"],
        }
        if not all(comparisons.values()):
            raise ValueError(f"{record['path']} at {stream['descriptor_file_offset']}: {comparisons}")
        extents += len(rows)
        fragmented += len(rows) > 1
        corrected += name != frozen
    directories = container["directories"]
    observed = [(d["container_offset"], d["file_range"]["offset"], d["file_range"]["length"])
                for d in directories if d["kind"] == "nested"]
    expected_inner = [(c["offset"], c["directory_offset"], c["directory_length"])
                      for c in record["header"]["nested_candidates"] if c["directory_valid"]]
    if observed != expected_inner:
        raise ValueError(f"nested directory bounds mismatch: {record['path']}")
    return {
        "path": record["path"], "sha256": record["sha256"], "status": "matched",
        "directories": len(directories), "streams": len(streams),
        "extents": extents, "fragmented_streams": fragmented, "corrected_names": corrected,
        "unadmitted_declarations": sum(len(d["unadmitted_descriptors"]) for d in directories),
        "layout": container["layout"], "coverage": outcome["report"]["features"]["container"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/examples/stream_inventory")
    parser.add_argument("--output", type=Path, default=ROOT / ".internal/reports/m2/corpus-check.json")
    args = parser.parse_args()
    inventory = ROOT / "tests/corpus/inventory.json"
    records = [r for r in json.loads(inventory.read_text())["files"] if r["kind"] == "catpart"]
    files = [check_file(record, args.binary.resolve()) for record in records]
    report = {
        "schema_version": 2, "checked_at": datetime.now(timezone.utc).isoformat(),
        "scope": "counted directory names, admitted stream descriptors and reconstructed bytes",
        "source_inventory_sha256": sha256(inventory),
        "reference_commit": "6289a0d31901aae9445fb99c4bbf7c8effd1d3f1",
        "binary_sha256": sha256(args.binary), "cargo_lock_sha256": sha256(ROOT / "Cargo.lock"),
        "platform": platform.platform(),
        "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "totals": {key: sum(f[key] for f in files) for key in (
            "directories", "streams", "extents", "fragmented_streams", "unadmitted_declarations", "corrected_names")},
        "file_count": len(files), "status": "matched", "files": files,
        "not_validated": ["remote CI", "CATIA application loading", "metadata semantics", "geometry", "topology"],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps({"status": report["status"], "files": len(files), **report["totals"]}))


if __name__ == "__main__":
    main()
