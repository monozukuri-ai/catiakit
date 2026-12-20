#!/usr/bin/env python3
"""Check document kind, storage, property sets, product attributes and links.

Every CATPart in the manifest must declare `CATPart`, decode all admitted
metadata scopes and expose its own locator in the link table. The optional
`--extra` globs add local files whose hashes are not pinned; they are reported
separately and never fail the check on their own kind.
"""
import argparse
import glob
import hashlib
import json
import platform
import subprocess
import tomllib
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inspect(cli, path):
    result = subprocess.run([str(cli), "inspect", str(path), "--json"], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60, check=False)
    return json.loads(result.stdout)


def source_bytes(data, stream, span):
    """Recompute every physical piece from the reported logical interval."""
    assert span["stream_id"] == stream["id"]
    begin = span["logical_offset"]
    end = begin + span["length"]
    assert 0 <= begin <= end <= stream["logical_length"]
    pieces = []
    for extent in stream["extents"]:
        base = extent["logical_offset"]
        left = max(begin, base)
        right = min(end, base + extent["logical_length"])
        if left < right:
            offset = extent["file_range"]["offset"] + left - base
            assert 0 <= offset <= len(data) - (right - left)
            pieces.append({"offset": offset, "length": right - left})
    assert pieces == span["file_ranges"]
    assert sum(p["length"] for p in pieces) == span["length"]
    return b"".join(data[p["offset"]:p["offset"] + p["length"]] for p in pieces)


def check_catalog_text(data, stream, text):
    selector = source_bytes(data, stream, text["source"])
    if len(selector) == 5 and selector[0] == 0x32:
        ordinal = int.from_bytes(selector[1:], "little")
    else:
        assert len(selector) == 1 and 0x34 <= selector[0] <= 0xfd
        ordinal = selector[0] - 0x33
    assert ordinal == text["ordinal"] and ordinal > 0
    assert source_bytes(data, stream, text["dictionary_source"]).decode("utf-8") == text["value"]


def check_part(data, value):
    metadata = value["metadata"]
    product = metadata["product"]
    assert not product["instances"] and "drawing" not in metadata
    source = product["source"]
    stream = value["container"]["streams"][source["entity"]["stream_id"]]
    assert source["owner_id"] is None and stream["name"].startswith("Cont_")
    for name, tag in (("entity", 5), ("graph", 9)):
        frame = source_bytes(data, stream, source[name])
        assert frame[:2] == bytes([0x7c, tag])
        assert len(frame) == int.from_bytes(frame[2:6], "little")
    entity = source["entity"]
    for field in ("definition_name", "part_number", "revision", "nomenclature",
                  "description_ref", "definition", "source_value"):
        text = product[field]
        if text is not None:
            check_catalog_text(data, stream, text)
            start = text["source"]["logical_offset"] - entity["logical_offset"]
            assert 0 <= start <= entity["length"] - text["source"]["length"]
    name, part = product["definition_name"], product["part_number"]
    assert name["value"] == part["value"] and part["value"]
    assert name["ordinal"] == part["ordinal"]
    assert name["dictionary_source"] == part["dictionary_source"]
    assert name["source"]["logical_offset"] < part["source"]["logical_offset"]


def summarize(outcome):
    value = outcome["value"]
    metadata = value["metadata"]
    storage = metadata["storage"]
    links = metadata["links"]
    product = metadata.get("product") or {}
    drawing = metadata.get("drawing") or {}
    locators = [l["locator"] for l in links["items"] if l.get("locator")]
    own = [l for l in locators if l["kind"] == "GenericLocate" and l["document_type"] == value.get("declared_type")]
    return {
        "status": outcome["report"]["status"],
        "metadata_coverage": outcome["report"]["features"]["metadata"],
        "kind": value["kind"],
        "declared_type": value.get("declared_type"),
        "storage_state": storage["state"],
        "saved_name": (storage.get("saved_name") or {}).get("name"),
        "envelope_bytes": sorted({chr(d["envelope_byte"]) for d in storage["declarations"]}),
        "containers": [d["type_name"] for d in storage["declarations"] if d["role"] == "container"],
        "property_sets": [{"name": s["name"], "inline": s["inline"], "properties": [p["name"] for p in s["properties"]]} for s in metadata["property_sets"]],
        "scope_states": dict(Counter(f"{s['grammar']}:{s['state']}" for s in metadata["scopes"])),
        "links_state": links["state"],
        "link_count": len(links["items"]),
        "undecoded_links": sum(1 for l in links["items"] if not l.get("locator")),
        "link_types": dict(Counter(l["document_type"] for l in locators)),
        "part_number": (product.get("part_number") or {}).get("value"),
        "instance_count": len(product.get("instances", [])),
        "linked_instances": sum(i["link_ordinal"] is not None for i in product.get("instances", [])),
        "position_candidates": sum(len(i["position_candidates"]) for i in product.get("instances", [])),
        "drawing_texts": len(drawing.get("texts", [])),
        "own_locator_path": own[0].get("path") if own else None,
        "external_documents": sorted({l["path"] for l in locators if l["document_type"] not in ("feat", "CATUnloadable") and l.get("path") and l not in own}),
        "diagnostics": sorted({d["code"] for d in outcome["report"]["diagnostics"] if d["code"].startswith("metadata")}),
    }


def check_manifest_file(record, cli):
    path = ROOT / record["path"]
    assert digest(path) == record["sha256"], f"input hash changed: {record['path']}"
    outcome = inspect(cli, path)
    assert outcome["report"]["schema_version"] == 5, record["path"]
    summary = summarize(outcome)
    assert summary["status"] == "partial", record["path"]
    assert summary["metadata_coverage"] == "partial", (record["path"], summary["diagnostics"])
    assert summary["kind"] == "part" and summary["declared_type"] == "CATPart", record["path"]
    assert summary["storage_state"] == "present" and summary["saved_name"] == "", record["path"]
    assert all(state.endswith(":present") for state in summary["scope_states"]), (record["path"], summary["scope_states"])
    names = {s["name"]: s for s in summary["property_sets"]}
    assert names["CATSummaryInformation"]["inline"] and "LastSaveVersion" in names["CATSummaryInformation"]["properties"]
    assert not names["CATPreview"]["inline"]
    assert summary["links_state"] == "present" and summary["undecoded_links"] == 0, record["path"]
    assert summary["own_locator_path"] and summary["own_locator_path"].lower().endswith(".catpart"), record["path"]
    assert "CATProdCont" in summary["containers"] and "CATPrtCont" in summary["containers"], record["path"]
    assert summary["scope_states"].get("product_objects:present") == 1, record["path"]
    check_part(path.read_bytes(), outcome["value"])
    return {"path": record["path"], "sha256": record["sha256"], "case_id": record.get("case_id"), **summary}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, default=ROOT / "target/debug/catiakit")
    parser.add_argument("--output", type=Path, default=ROOT / ".internal/reports/m3-document/corpus-check.json")
    parser.add_argument("--extra", action="append", default=[], help="glob of additional local files to summarize without hash pinning")
    args = parser.parse_args()
    manifest = tomllib.loads((ROOT / "tests/corpus-manifest.toml").read_text("utf-8"))
    records = [r for r in manifest["file"] if r["kind"] == "catpart"]
    cli = args.cli.resolve()
    files = [check_manifest_file(r, cli) for r in records]
    extra = []
    for pattern in args.extra:
        for path in sorted(glob.glob(pattern, recursive=True)):
            summary = summarize(inspect(cli, Path(path)))
            extra.append({"path": path, "size_bytes": Path(path).stat().st_size, **summary})
    report = {
        "schema_version": 1, "checked_at": datetime.now(timezone.utc).isoformat(), "status": "passed",
        "platform": platform.platform(), "cli_sha256": digest(cli), "cargo_lock_sha256": digest(ROOT / "Cargo.lock"),
        "totals": {
            "manifest_files": len(files),
            "kinds": dict(Counter(f["kind"] for f in files)),
            "part_numbers": sum(bool(f["part_number"]) for f in files),
            "containers": dict(Counter(c for f in files for c in f["containers"])),
            "link_types": dict(Counter(t for f in files for t in f["link_types"])),
            "extra_files": len(extra),
            "extra_kinds": dict(Counter(f["kind"] for f in extra)),
            "extra_part_numbers": sum(f["part_number"] is not None for f in extra),
            "extra_drawing_texts": sum(f["drawing_texts"] for f in extra),
            "extra_metadata_coverage": dict(Counter(f["metadata_coverage"] for f in extra)),
        },
        "files": files,
        "extra": extra,
        "evidence_limits": [
            "Document kind follows the kind-2 root storage declaration; no CATIA application confirmed the mapping.",
            "Saved names are empty in every manifest file; positive saved names come from synthetic fixtures and unpinned local samples.",
            "Link locators are stored strings; no path was resolved or opened.",
            "Definition name and part number use separate selectors in the same object and dictionary.",
            "Extra files are summarized without hash pinning and are not part of the pass/fail decision.",
        ],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report["totals"]))


if __name__ == "__main__":
    main()
