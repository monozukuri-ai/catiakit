# catiakit

A read-only Rust library, CLI and Python package for inspecting CATIA V5 files.

catiakit reads the CFV2 container of CATPart, CATProduct and CATDrawing
documents without CATIA, a commercial SDK, or a geometry kernel. It reports
directories, named streams and physical extents, the declared document type,
saved-by versions, typed property sets, application containers, the document
link table, and stored JPEG previews. For supported object streams it also
reads product attributes, named assembly instances and drawing text. It can
reconstruct a stream, extract a preview and decode a subset of CATPart
geometry and indexed B-rep topology.

Every report separates what was admitted from what remains unknown. Unknown
fields and byte ranges stay visible, coverage is reported per feature, and
diagnostics carry stable codes and byte positions. Overall coverage remains
`partial`. See [compatibility](https://github.com/monozukuri-ai/catiakit/blob/main/docs/compatibility.md) for the exact scope and
limitations, and the [roadmap](https://github.com/monozukuri-ai/catiakit/blob/main/docs/roadmap.md) for planned work.

## Install

Use Python 3.10 or later. The wheels include the `catiakit` executable for
Linux (glibc 2.17+), macOS and Windows on x86-64 and ARM64. A source build
requires Rust 1.93 or later.

```sh
python -m pip install --pre catiakit
catiakit --version
```

For Open CASCADE solids, install the [optional Python dependencies](#python).
Standalone CLI archives are available on [GitHub Releases](https://github.com/monozukuri-ai/catiakit/releases).

## CLI

Run the installed command, or use `cargo run -p catiakit-cli --` in its place
from a source checkout.

```sh
catiakit inspect path/to/model.CATPart
catiakit inspect path/to/model.CATPart --json
catiakit inspect path/to/assembly.CATProduct --json
catiakit inspect path/to/sheet.CATDrawing --json
catiakit dump-stream path/to/model.CATPart --stream-id 0 -o stream.bin
catiakit extract-preview path/to/model.CATPart -o preview.jpg
catiakit decode path/to/model.CATPart --json -o geometry.json
catiakit decode path/to/model.CATPart --topology --require topology --json -o brep.json
catiakit transfer path/to/model.CATPart --json -o transfer.json
```

Use `-` as the input path to read standard input. File extensions do not
determine the document kind; the kind follows the root storage declaration
(`part`, `product`, `drawing`, `shape`), and other declared types stay `unknown`
with the declared string retained.

`inspect` lists directories, streams and metadata. Select a stream by its
numeric ID from `inspect` on the same input; names can repeat. `dump-stream`
creates a new file and preserves existing output files; `--json` reports the
result without embedding the stream payload.

`extract-preview` also preserves existing files. Specify `--preview-id ID` if
several previews are listed. It copies the framed JPEG through its end marker;
trailing bytes in its source stream remain opaque and produce a warning. JPEG
marker framing is checked without decoding pixels.

Saved-by versions retain every admitted observation. Conflicting or malformed
observations have no governing value. The saved document name and every link
locator path are reported as stored strings and are never opened or resolved.
The link table lists the document's own save path, its feature catalogs, and
for assemblies the saved paths of their components. `not_found` means no value
was admitted in the inspected scopes; it does not establish absence throughout
an unknown native document.

In `inspect --json`, read `value.metadata` for the following optional fields.

| JSON path under `value.metadata` | Meaning |
| --- | --- |
| `product.part_number.value` | Stored CATPart or CATProduct number. Optional attributes include `revision` and `nomenclature`. |
| `product.instances[]` | Named children in component order. A verified `link_ordinal` indexes `links.items`. |
| `product.instances[].position_candidates[]` | Twelve finite `components` in stored order. Units and coordinate convention remain unverified. |
| `drawing.texts[]` | Texts in native record order. Join `view_id` to `drawing.views[].source.entity_id` and `sheet_id` to `drawing.sheets[].source.entity_id`. |

Each stored string includes the original selector and dictionary byte ranges.
Drawing text includes `rtf.value` and a plain `text` for supported formatting.
A null `text` indicates unsupported formatting. An empty string represents
an empty text run. See the [object format notes](https://github.com/monozukuri-ai/catiakit/blob/main/docs/format-notes/objects.md)
for the supported layouts and ownership checks.

`inspect` keeps geometry `not_requested`. Use `decode` to request the supported
carrier subset. Its JSON separates definitions, serialized uses, native tags,
table ordinals, and source ranges. Unresolved carriers and references remain
explicit. `-o` creates a new JSON report file, including partial or rejected
outcomes. `--require geometry` returns a nonzero status while complete geometry
and required topology are unavailable.

`--topology` also requests ordered loops, oriented coedges, endpoint
identities, and pcurves for supported analytic and qualified native NURBS
boundaries. `--require topology` implies this request and fails if any selected
population remains unresolved. Closed and open shells are explicit; neither is
certified as a solid. `--topology --expect-closure closed` adds a
caller-supplied closure condition. Incomplete bodies have
`export_eligible: false`, and partial populations retain their boundary
evidence instead of a body.

`transfer` writes each body in the form a geometric kernel needs: surfaces,
vertices, edges, and faces with their loops and edge uses. A body takes its
topology from the display boundary. Its geometry comes from the records that
its face and loop records reference, or from a completed strict derivation
where those do not cover the boundary; `--route references` and
`--route derivation` restrict the output to one source. Parametric curves of
referenced records are written as untrimmed loci, with the display vertices
and edge polylines that say where each edge runs. Each body also carries the
display triangle count, area and sample points of every face, so that a built
shape can be checked against the same file. A body that cannot be written is
listed under `skipped` with the reason for each route. The parser does not
build or certify a solid; the [Python module](#python) does that with a
kernel.

Input is limited to 64 MiB by default. Input, directory, stream, metadata,
preview, nesting, geometry, topology and scan limits are configurable; see a
subcommand's `--help`.

| Exit code | Meaning |
| --- | --- |
| 0 | Inspection returned a report; coverage can still be partial |
| 1 | Input or a completeness requirement was rejected, or a configured limit was exceeded |
| 2 | Usage, input I/O, or output I/O failed |

## Rust API

```rust
use catiakit_core::{inspect_file, ParseOptions};

let outcome = inspect_file("model.CATPart", &ParseOptions::default());
println!("{:?}", outcome.report.status);
```

`ParseOutcome<DocumentInfo>` contains optional document information and a
`ParseReport`. `DocumentInfo` carries the derived `kind` and the
`declared_type` string; its `MetadataInfo` separates `saved_by`, `storage`
(document declaration, saved name, containers), `property_sets`, `links`,
`product`, `drawing`, `previews` and per-stream `scopes`. JSON reports include a schema version,
per-feature coverage, stable diagnostic codes, and byte positions where
available. Branch on diagnostic codes and coverage rather than message text or
the presence of a value.

Report schema 5 adds fixed-width edge trims, a revolution support and the
`native_jet` pcurve. Completed populations in this profile also retain
their indexed boundaries for source replay. Schema 4 added the two optional
object records. The directory-local
`entry` on counted stream descriptors was introduced in schema 3.
Use `stream.id` for extraction. For a native lookup, pass the directory id,
parent entry id, `EntryKind` and exact raw name to `ContainerInfo::child`.
The display name omits the optional control prefix. Existing consumers that
keyed on a spurious leading length character should rebuild their name indexes.

The core also accepts byte slices and `Read` sources through `inspect` and
`inspect_reader`. `binary::ByteReader` provides bounded borrowed reads with
explicit endianness and checked offsets.

`extract_stream`, `extract_stream_reader`, and `extract_stream_file` inspect
and extract from one source image. `container::reconstruct_stream` accepts an
admitted `StreamInfo` and the same source bytes used for inspection, and
revalidates ranges and lengths before copying.

`extract_preview`, `extract_preview_reader`, and `extract_preview_file` return
`ParseOutcome<PreviewImage>`. Pass `None` to select a unique admitted preview or
`Some(id)` to select explicitly. `PreviewImage` contains the JPEG bytes and its
`PreviewInfo`. Metadata sources include logical ranges and physical pieces in
logical order, including fragmented records.

`decode_geometry`, `decode_geometry_reader`, and `decode_geometry_file` return
`ParseOutcome<GeometryDocument>`. Resolved lines, circles, planes, cylinders,
cones, spheres, and tori expose bounded evaluation APIs. Their domains describe
canonical carriers; serialized edge intervals, face trimming, and body
assignment are resolved only by the topology request. Unit context records the
selected grammar convention and whether a native declaration was found.

`decode_brep` and `decode_brep_with_options` add an optional `TopologyModel`
to that document. Reader/file variants also accept `TopologyOptions`, including
an optional closure expectation. Recovered populations contain derived carrier
intervals and body assignments. `validate_topology`, `validate_boundaries` and
`validate_analytic_partial` recheck public or deserialized references and
boundary embeddings. Native face signs and derived chart senses remain
separate. Unsupported and degenerate boundaries retain diagnostics and source
ranges. `topology.native_uv` and `topology.native_boundary_uv` retain the
stored UV programs, parameter maps and their source bindings with evaluation
helpers. [Sampling a shared edge](https://github.com/monozukuri-ai/catiakit/blob/main/docs/development.md#sampling-a-shared-edge)
shows how to compare its 3D curve with each face's saved UV curve.

See [development](https://github.com/monozukuri-ai/catiakit/blob/main/docs/development.md) for build checks, fixtures and the
corpus checks, and the [changelog](https://github.com/monozukuri-ai/catiakit/blob/main/CHANGELOG.md) for report schema changes.

## Python

The base package reads transfer documents using the bundled CLI.

```python
import catiakit

document = catiakit.read_transfer("model.CATPart")
print(len(document["bodies"]))
```

The `occt` extra builds Open CASCADE solids through the OCP bindings.
It requires a Python version and platform supported by
[`cadquery-ocp-novtk`](https://pypi.org/project/cadquery-ocp-novtk/).

```sh
python -m pip install --pre "catiakit[occt]"
```

```python
from catiakit import occt

results, skipped = occt.build_file("model.CATPart")
for index, result in enumerate(results):
    if result.accepted:
        occt.write_step(result.shape, f"body-{index}.step")
```

Surfaces and curves are exact kernel primitives where the kernel has one;
rolling-ball surfaces are interpolated to a measured error and offset surfaces
are kernel offsets. Parametric curves are the stored loci or projections of
the 3D curve, edge and vertex tolerances are measured, and no kernel repair
runs. Separate parts of a body become separate solids. A result is accepted
when the kernel finds the shape valid, every shell is closed and every built
face agrees with the display triangles of the same file; its report counts
what was approximated. A body from referenced records that is not accepted is
built again from its completed derivation. `catiakit.read_transfer` returns
the transfer document itself. See
[development](https://github.com/monozukuri-ai/catiakit/blob/main/docs/development.md#building-solids).

## License

catiakit is offered under [PolyForm Noncommercial 1.0.0](https://github.com/monozukuri-ai/catiakit/blob/main/LICENSES/PolyForm-Noncommercial-1.0.0.md).
[Commercial licenses](https://github.com/monozukuri-ai/catiakit/blob/main/COMMERCIAL-LICENSE.md) are available from
[UnRobotics Inc.](https://www.un-robotics.com/#contact).
Dependencies retain their own licenses and copyright notices. Read the
[licensing guide](https://github.com/monozukuri-ai/catiakit/blob/main/docs/license.md), [license notice](https://github.com/monozukuri-ai/catiakit/blob/main/LICENSE) and
[third-party notices](https://github.com/monozukuri-ai/catiakit/blob/main/THIRD_PARTY_NOTICES.md) for details.

Required Notice: catiakit is licensed by UnRobotics Inc. (https://www.un-robotics.com/).

Required Notice: catiakit is offered under PolyForm Noncommercial 1.0.0; separate commercial licenses are available.
