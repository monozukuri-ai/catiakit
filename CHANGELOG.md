# Changelog

All notable changes to catiakit are recorded here. The project is in alpha.
The JSON report schema version changes whenever the report shape changes.

## 0.1.0-alpha.1

### Added

- PyPI package `catiakit` (`0.1.0a1`) with the command line bundled in
  platform wheels. Python uses that executable by default and accepts an
  explicit `executable` path for custom builds.
- `decode_transfer` and the `catiakit transfer` command write bodies for a
  geometric kernel. A body takes its faces, loops, edge uses and vertices from
  the display boundary and its geometry either from the records that the face
  and loop records reference, or from a completed strict derivation. The
  referenced parametric curves are written as untrimmed loci; the display
  vertices and edge polylines say where each edge runs. Every body carries the
  display triangle count, area and sample points of each face for checking a
  built shape. `--route` restricts the output to one of the two sources.
- Readers for the records a transfer needs outside the strict decoders: planes
  with packed or origin-first headers, chart scales and limits; cylinders with
  angular and axial factors; cones whose interval starts at the apex; tori
  whose tube crosses the axis; cones and tori stored in a left-handed frame;
  offset surfaces as a source and a distance; rolling-ball surfaces, also in
  the fixed-width layout, and ruled surfaces as face supports; fixed-width
  parametric lines. An omitted coordinate of a constant parametric line is
  read as the lower bound of the parameter rectangle of its support. Where
  that rectangle has zero strictly inside, the line at zero is written as a
  second locus, because some records mean it; the display polyline of the
  edge follows one of the two. See the
  [format notes](docs/format-notes/topology.md#transfer).
- `python/catiakit/occt.py` builds Open CASCADE solids from transfer bodies
  through the OCP bindings (`cadquery-ocp-novtk`), without kernel repair:
  exact surfaces and curves, offset surfaces, rolling-ball surfaces
  interpolated to a measured error, parametric curves by projection, measured
  edge and vertex tolerances, seams and degenerated edges at poles, apexes
  and the ends of vanishing blends, separate solids for the separate parts of
  a body, and a check of every built face against the display triangles of
  the same file. `build_file` does this for the bodies of one file and builds
  a body again from its derivation when the one from referenced records is
  not accepted. `read_transfer` runs the command line from Python;
  `pyproject.toml` declares the package with the `occt` extra.
- Fixed-width quintic UV jets and tensor NURBS patches, vertex-first edge
  records, shared boundary rows and paired half-turn surfaces of revolution.
  The `sample_native_edges` example evaluates the 3D edge and each saved
  face-side curve in indexed vertex order.
- Product attributes from the document's OSMX object stream, including part
  number, revision, nomenclature and reference description. Each text value
  carries the selector and dictionary locations.
- Named CATProduct instances in component order, checked document-link
  ordinals, nested reference ids and stored 12-component position candidates.
- CATDrawing sheets, views, tables and text records with their original rich
  text, explicit aliases and display strings for supported formatting.
- Counted CFV2 directories with UTF-16 names, validated storage child lists,
  and `ContainerInfo::child` for directory-local lookup. Child stream
  extents can cross physical fragments of their owner.
- Independently short or extended index counts, compressed first coordinates,
  one-byte handle tables in kind 1 then 2 order, a second table delimiter,
  and validated variants of the face and surface records.
- The optional OCCT comparison accepts `--no-repair`. Its own report schema
  is now 2 and records the repair mode and any repair failures. An array
  range error during auxiliary adaptive integration is recorded separately
  so that the fixed-order measurements remain available.

- License notice set: PolyForm Noncommercial 1.0.0 with separate commercial
  licensing by UnRobotics Inc. (`LICENSE`, `COMMERCIAL-LICENSE.md`,
  `THIRD_PARTY_NOTICES.md`, `LICENSES/`, `docs/license.md`) and
  `tools/license/check_license.py`, which CI runs and which regenerates the
  dependency ledger with `--write`.
- Document kind detection from the kind-2 root storage declaration
  (`CATPart`, `CATProduct`, `CATDrawing`, `CATShape`); other declared types stay
  `unknown` with `declared_type` retained.
- Document metadata: the saved document name (kind-1 declaration), the
  application container inventory (kind-3 declarations), fully typed property
  sets including name-only sets, and the `CATDocumentProperty` link table with
  `GenericLocate`, `CATIA` and `CATWin` locators.
- Container: zero padding after the directory sentinel is accepted and
  retained as an opaque range (`container.directory_padding`), which admits
  V5R12 documents.
- Older forms: storage envelopes starting with `N` (V5R14 to V5R19), the
  length-free `20` string atom, version tuples without `HotFix` and
  `22`-tagged link index words (V5R12).
- `tools/corpus/check_document_properties.py` and a CI `corpus` job that
  fetches the pinned NIST archives and runs the container, metadata and document checks.
- `sample_geometry` example: evaluates the edge curves, pcurves and
  rolling-ball surfaces of a decoded document for external adapters.
- `tools/occt/`: an Open CASCADE adapter that rebuilds decoded bodies,
  checks them with `BRepCheck` and compares them with the STEP references of
  the corpus (`compare_step.py`).
- `tools/corpus/check_topology.py` with `tests/corpus/topology-expectations.json`:
  decoded-topology regression for the sixteen development models under the
  default budgets, run by the CI `corpus` job.

### Changed

- JSON report schema 5 adds `native_jet` pcurves, `revolution` supports,
  a `fixed_width` marker on native NURBS carriers and revision 4 bindings
  with `fixed_trim`. A single UV program omits
  `parameter_map`. Completed populations in this profile keep their
  `boundaries` and `native_boundary_uv` for validation. Check feature
  coverage and body status when deciding whether a graph is complete.
- JSON report schema 4 adds optional `metadata.product` and `metadata.drawing`,
  per-stream object scopes and diagnostics for invalid frames, references,
  attributes, unresolved links and unsupported text formatting. The default
  metadata record limit increases from 4,096 to 8,192 to cover dictionary
  entries and object pairs. Explicit limits still apply.
- JSON report schema 3 adds `entry` on counted streams and empty declarations,
  `counted_utf16_le` as a name form, `raw_face_payload_hex` on surface uses,
  and the diagnostic `container.directory_hierarchy_invalid`. The global
  stream id remains the extraction key. `max_streams` includes empty declarations.
- Counted geometry streams must be unique siblings under the root
  `SceneGraph` storage. Competing face groups retain their source ranges.
  An unresolved nested directory prevents export of a partial document.

- Default topology budgets are 2,000,000 records and 2,000,000,000 work
  steps (previously 250,000 and 50,000,000), so every development model of
  the corpus decodes with the defaults; CTC02 needed explicit flags before.

- Repository layout for publication: milestone records, validation reports,
  reference-implementation and research tooling, and research examples are
  kept outside the public tree. The frozen corpus inventory moved to
  `tests/corpus/`, default report outputs go to an ignored local directory, and
  `tools/check_public_tree.py` guards the published set.

- JSON report schema version 2. `metadata.external_references` is replaced by
  `metadata.storage`, `metadata.property_sets` and `metadata.links`; the
  kind-1 storage slot is the saved document name, not an external reference.
  `saved_by.value.hot_fix` is optional. `DocumentInfo` gains `declared_type`.
- Diagnostics: `metadata.reference_invalid` is replaced by
  `metadata.storage_invalid`; `metadata.storage_conflict`,
  `metadata.link_invalid` and `container.directory_padding` are new.

### Fixed

- Counted names no longer include a printable byte-length word. The
  metadata display name still omits the optional leading control character.
- ShapeFix operates on an independent copy. Comparing the unchanged shapes
  with NIST STEP references gives six matches in eleven rebuilt models.
  The previous count of nine included changes made by the repair process.

- `tools/corpus/corpus.py fetch` re-extracts the preview images recorded in
  `tests/corpus/inventory.json` from the native files, and `verify` rebuilds
  them from the recorded stream extents before comparing. A fresh checkout no
  longer needs the survey outputs; their absence made the CI `corpus` job fail
  at `verify`.
