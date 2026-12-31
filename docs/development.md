# Development

The Cargo workspace contains `catiakit-core` and `catiakit-cli`. `rust-toolchain.toml` selects Rust 1.93.0 with rustfmt and Clippy. `Cargo.lock` fixes application and test dependencies. Publication to crates.io is disabled.

Run from the repository root:

```sh
cargo build --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo doc --workspace --no-deps --locked
python3 tools/license/check_license.py
python3 tools/check_public_tree.py
```

CI defines build and test jobs for Ubuntu 24.04, Windows Server 2025, and macOS 15. Formatting, Clippy, the license and public-tree checks, documentation checks, and the corpus tooling tests run on Linux. The matrix uses synthetic input and does not download the NIST corpus. A separate `corpus` job runs on pushes to `main`, on manual dispatch and weekly: it fetches the hash-pinned NIST archives, verifies them, and runs the container, metadata, document-property and topology checks, uploading the JSON reports as an artifact.

## Releases

Set the version in the root `Cargo.toml`, refresh the workspace lock file
and update `__version__` in `python/catiakit/__init__.py`. Maturin derives the
Python distribution version from the CLI crate. For example, Cargo
`0.1.0-alpha.1` corresponds to Python `0.1.0a1`.

Run [Release](https://github.com/monozukuri-ai/catiakit/actions/workflows/release.yml)
manually to check the archives without publishing. Each runner builds from
the same source distribution, tests the installed wheel and supplies its CLI
for the standalone archive. The Linux x86-64 job also tests the `occt` extra.

- Push `v<Cargo version>` for a GitHub Release and PyPI publication.
- To publish Python packages for an existing GitHub Release, push
  `pypi-v<Cargo version>` at the packaging commit. The workflow checks the
  original release and requires unchanged Rust sources, manifests, lock file
  and toolchain. It leaves that GitHub Release and its tag in place.

PyPI Trusted Publishing uses project `catiakit`, repository
`monozukuri-ai/catiakit`, workflow `release.yml` and environment `pypi`.
For the first upload, configure a [pending publisher](https://pypi.org/manage/account/publishing/).
After a partial upload, rerun the failed jobs of the original run to reuse
the tested distributions. The workflow compares filenames and SHA256
digests against PyPI before and after the upload.

## Inspection contract

Inspection validates the CFV2 outer directory pointer, directory signature and sentinel, and admitted descriptors and extent lists. Zero padding after the sentinel within the declared directory length is retained as an opaque range with a warning. Owned nested directories are inspected recursively. Outer named streams are decoded for property sets, storage declarations, the document link table, and JPEG previews. The document kind follows the unique kind-2 storage declaration. Overall status remains `partial`, and geometry and topology `not_requested` until `decode` requests them.

Metadata coverage is `unsupported` when no relevant stream was inspected, `partial` for the supported subset, and `invalid` when a typed scope or value is malformed. Metadata problems preserve container evidence; resource failures reject the request and mark metadata aggregates `incomplete`. Inspection can still return partial results for malformed metadata, while extraction requires an admitted candidate. See [metadata framing](format-notes/metadata.md).

Container coverage is `partial` when unknown directory ranges or warning diagnostics remain. It can be `complete` only for a fully consumed directory representation within the supported grammar. This describes container framing, not native document identity or geometry completeness. A recognized signature with an invalid directory is rejected.

Empty input, truncated recognizable input, and structural errors report `invalid` container coverage. Unknown formats report `unsupported`. Resource limits report `not_requested` before a directory is committed and `partial` if earlier directories were retained. A rejected inspection can retain valid outer evidence after a nested failure; extraction refuses rejected inspections.

After storage declarations are checked, the reader follows the document-owned [product or drawing stream](format-notes/objects.md). An object scope can be `incomplete` with its local values intact when a link or a display string remains unresolved. The default metadata budget includes 8,192 records across ordinary metadata, dictionary entries and object pairs. The byte budget also caps repeated copies of referenced text.

The JSON schema version is `5`. Diagnostics use explicit wire names such as `input.truncated_header`, `format.unsupported`, and `limits.input_bytes`. A file byte offset and a logical-stream offset are distinct location variants. Arrays and struct field order are deterministic. Reports omit timestamps, input paths and localized OS error messages. Paths embedded in a document can occur in metadata. I/O diagnostics retain the error kind. Schema changes are listed in the [changelog](../CHANGELOG.md).

## Binary input

The loader reads no more than the input limit plus one byte. The extra byte detects an over-limit stream, and the full input length then remains unknown. Memory reservation is incremental and fallible. Slice inputs enforce the same input cap.

`ByteReader` uses checked arithmetic for ranges and source positions. Failed reads and seeks preserve the cursor. Child views inherit the read cap and retain their file base position. Primitive reads explicitly select endianness. Floating-point reads preserve raw IEEE values; geometry validation decides whether a value is acceptable for a geometric field.

Per-read limits apply to borrowed binary reads, including child views, rather than the fixed-size I/O buffer used to load the file. Additional limits bound directory bytes, admitted streams, extent rows, individual and summed logical bytes, nesting depth, scan work, and name bytes. Summed lengths include aliases and nested streams. Metadata, geometry and topology have separate byte, record, and work limits. See `ParseLimits` for defaults. Serialized limit configurations may omit newly added fields and receive their defaults.

Descriptor IDs preserve duplicate names and are deterministic for the same input. Unknown fields are raw hex or source ranges; the original source must be retained to recover opaque bytes. Names outside the admitted ASCII subset of UTF-16LE remain unknown. See [container format notes](format-notes/container.md) for admission rules and unsupported layouts.

## Fixtures

Ordinary workspace tests use static fixtures and need no native corpus or reference tool. None of the fixtures is a CATIA-authored document.

| Directory | Content | Generator |
| --- | --- | --- |
| `tests/fixtures/synthetic/` | Container framing: duplicate names, reversed extents, a nested directory, inline names, a zero-padded directory | `tools/corpus/create_synthetic.py` |
| `tests/fixtures/metadata/` | Typed property sets, storage declarations, the link table, JPEG previews, conflicts and unsupported variants | `tools/corpus/create_metadata_fixtures.py` (needs Pillow) |
| `crates/catiakit-core/tests/catalog/objects.rs` | Object framing, product attributes and links, position candidates, drawing text, malformed records and resource limits | Constructed in memory by the tests |
| `tests/fixtures/geometry/` | Standard geometry populations: dimensions, placement, reversed extents, compact tables, unresolved relations, ambiguity | `tools/corpus/create_geometry_fixtures.py` |
| `tests/fixtures/topology/` | Box, cylinder/seam, through-hole, open shell, compressed tables, wide arities, polar cases, native UV records, bindings, parameter maps | `tools/corpus/create_topology_fixtures.py` and the other `create_*_fixtures.py` generators |

Each directory has a README describing its cases. The integration tests in `crates/catiakit-core/tests/catalog/` also construct counted UTF-16 directories in memory and exercise fragmented owners, duplicate names, compact table variants and competing geometry groups. Tests also mutate typed lengths, tags, values and budgets, and check that reports are deterministic under single-byte corruption.

## Corpus checks

The public NIST MBE PMI models are the native regression corpus. `tools/corpus/corpus.py fetch` downloads the hash-pinned archives into the ignored `data/` directory and re-extracts the recorded preview images from the native files, `verify` rechecks every extracted file and preview, and `tests/corpus-manifest.toml` records provenance, splits and expectations. The frozen byte inventory used by the checks is `tests/corpus/inventory.json`. See the [corpus tooling notes](../tools/corpus/README.md).

```sh
python3 tools/corpus/corpus.py fetch
python3 tools/corpus/corpus.py verify
cargo build --workspace --bins --examples --locked
python3 tools/corpus/check_m2.py
python3 tools/corpus/check_m3.py
python3 tools/corpus/check_document_properties.py
python3 tools/corpus/check_topology.py
```

`check_m2.py` compares descriptor positions, lengths, extents and reconstructed stream hashes with the frozen inventory. For each name it reads the native UTF-16 length independently, checks the corrected display name and directory identity, and verifies the spelling produced by the original inventory scanner. The frozen inventory is unchanged. `check_m3.py` compares saved-version values and positions, verifies extracted preview hashes and dimensions with Pillow as an independent JPEG decoder, and runs controlled byte mutations for absence, conflict and unsupported-owner cases. `check_document_properties.py` verifies the document kind, storage declarations, typed property sets, links and product attributes for every manifest CATPart. It checks both part number selectors and reconstructs the original string bytes from the recorded extents. `--extra` summarizes unpinned files separately. `check_topology.py` decodes every development CATPart with the default budgets and compares feature coverage, population counts, body kinds and diagnostic codes with `tests/corpus/topology-expectations.json`; `--write` regenerates the expectations after an intended change, and the reserved evaluation split is never decoded. Reports are written to an ignored local directory by default; pass `--output` to choose a path. CI writes them to the runner's temporary directory and uploads them as an artifact.

The research tooling behind the topology work is maintained outside the public tree. The comparison with the published STEP files is described under [external validation](#external-validation); the published scope of those features is stated in [compatibility](compatibility.md) and the [format notes](format-notes/topology.md).

## Geometry and topology

`decode_geometry*` performs a separate geometry request after bounded inspection. It returns carrier definitions and serialized uses with partial geometry coverage; topology remains `not_requested`. Invalid native parameters become unknown definitions with raw bytes and diagnostics. Resource failures reject the request while retaining previously committed populations.

`decode_brep*` adds an explicit topology request to the geometry route. It uses unique indexed endpoint bindings, complete trim paths, and native incidence to form derived shell groups. Work/record limits include handles, triangles, UV intersection checks, ownership, and public-model validation. Each population commits its geometry refinements and topology together. Unsupported populations remain explicit and cannot be exported. The `validate_brep_json` example revalidates CLI JSON from stdin with the public validators. The `sample_geometry` example evaluates the edge curves, pcurves and rolling-ball surfaces of such a document for external adapters.

### Sampling a shared edge

Build both the CLI and the examples, then pass the complete JSON outcome to
the sampler. The optional argument selects 2 to 4,097 stations per interval.

```sh
cargo build --release --workspace --bins --examples --locked
target/release/catiakit decode path/to/model.CATPart --topology --json -o model.json
target/release/examples/sample_native_edges 65 < model.json > edges.json
```

The sampler validates each binding and emits one row per indexed edge in
populations with source UV bindings. `points` follows the 3D curve. Each
entry of `sides` evaluates a saved program in its own chart, with its
parameter, UV position and lifted 3D position. Missing evaluations are
`null`. A file without a bound population yields an empty edge list.

The samples follow indexed vertex order. Equal fractions can select
different points on the same locus. Use the saved correspondence where it
defines a value, or measure distances to the bounded curve and check the
order of projected parameters. `traversal` reports a qualified map
direction. `endpoint_images` requires both UV point coordinates to have
been stored. Sampled distances give no bound between stations.

Run `cargo test -p catiakit-core --test fixed_bindings --locked` to check
these distinctions on synthetic models. The fixtures cover a shared
control row, a paired jet on a cylinder, a single UV program, a closed
shell with two revolved caps and four damaged inputs. Regenerate them with
`python3 tools/corpus/create_fixed_fixtures.py`.

## Building solids

`catiakit transfer --json` writes the bodies of a part for a geometric
kernel, and `python/catiakit/occt.py` builds them in Open CASCADE through the
OCP bindings (`cadquery-ocp-novtk`). The
[format notes](format-notes/topology.md#transfer) describe the two sources of
a body and the records read for it.

```sh
python3 -m pip install -e ".[occt]"
cargo build --release -p catiakit-cli
python3 -m unittest discover -s python/tests -t python
```

`build_body` follows these rules.

- A surface is an exact kernel primitive in the transferred chart. A
  rolling-ball surface is interpolated through points of the surface, with
  stations added until the interpolant stays within 10⁻⁶ mm at the points
  checked. An offset surface is the kernel offset of its source, on the side
  of the display points of the face.
- A sphere takes a kernel axis chosen for its face. With both poles outside
  the face, in one region of its complement, the boundary is used as it is.
  With one pole inside, the loop that winds around the axis is closed over
  the pole with a seam and a degenerated edge. The first kind is preferred
  while its poles stay 0.1 rad from the boundary; otherwise the axis farther
  from the boundary is taken.
- An edge of a derived body is its exact 3D curve. An edge of a body from
  referenced records is one stored locus lifted through its surface and
  trimmed between the display vertices; a locus that leaves the display
  polyline of the edge is not used, which also settles a use that carries
  two loci. Lines and circles stay exact.
- The parametric curve of an edge use is the stored locus the edge was lifted
  from, or the projection of the 3D curve onto the surface of the face. Where
  a loop passes through a singular point of its surface (an apex, a pole, the
  end of a vanishing blend) a degenerated edge takes the parametric jump.
- An edge tolerance is the largest distance measured between the 3D curve and
  each surface along its parametric curve. A vertex tolerance covers the ends
  of the curves and parametric curves that meet there, and the crossings of
  adjacent uses close to it. No kernel repair runs.
- Faces joined through shared edges make one shell. Closed shells become
  solids: separate parts of a body give a compound of solids, and an inward
  shell inside a solid is its cavity. A body stored facing inward is turned
  as a whole.
- `verify_display` accepts a face when its area is positive and its display
  triangle vertices lie on it within 0.01 mm. A body is accepted when the
  kernel finds it valid, every shell is closed and every face agrees.

`build_file` reads the transfer of a file through the command line and
returns a `BodyResult` for each body, with the shape, the build report, the
display check and the verdict. A body from referenced records that is not
accepted is built again from the completed derivation of the same
population, and that result is kept when it is accepted. The report counts
what was approximated or added: interpolated curves, approximated and offset
surfaces, seams, degenerated edges, cavities and the largest edge and vertex
tolerances.

The tests under `python/tests` build the transfer documents of constructed
fixtures stored under `python/tests/documents`. Write those documents again with
`python3 tools/corpus/create_transfer_documents.py` after a change to the
transfer; `cargo test -p catiakit-core --test transfer` fails while they are
out of date.

## External validation

`tools/occt/compare_step.py` rebuilds every complete development model in Open CASCADE through the `cadquery-ocp` Python bindings, checks the result with `BRepCheck`, and compares volume, surface area, centroid, bounding box and principal moments with every STEP candidate of the same case from the NIST archives. Analytic and NURBS carriers become exact kernel primitives with the decoded parameterization; rolling-ball surfaces and procedural curves are interpolated from the `sample_geometry` output and recorded as approximations. Comparisons and optional STEP exports use the original shape. ShapeFix receives a deep copy of the topology and geometry. The adapter keeps repair measurements and errors separate and leaves `solid_validated` false in parser reports. See the [adapter notes](../tools/occt/README.md) for the construction rules, the comparison tolerances and the status vocabulary, and [compatibility](compatibility.md) for the published result.

```sh
python3 -m pip install cadquery-ocp
cargo build --release --workspace --bins --examples --locked
python3 -m unittest discover -s tools/occt
python3 tools/occt/compare_step.py
python3 tools/occt/compare_step.py --no-repair --output path/to/as-built.json
```

## Fuzzing

The [fuzz harness](../fuzz/README.md) exercises directory inspection, stream reconstruction, metadata, JPEG framing, geometry and topology with bounded resources under AddressSanitizer. It is a separate Cargo workspace with its own lock file.

## License and public-tree checks

```sh
python3 tools/license/check_license.py
python3 tools/license/check_license.py --write
python3 tools/check_public_tree.py
```

The license check verifies the notice set (`LICENSE`, `COMMERCIAL-LICENSE.md`, `THIRD_PARTY_NOTICES.md`, `docs/license.md`), the pinned canonical license texts under `LICENSES/`, the `license` fields of every manifest, and that `LICENSES/rust-dependencies.txt` covers exactly the packages in `Cargo.lock`. `--write` regenerates that ledger from the locked registry sources; run it after changing dependencies and review any license expression the script does not already know.

The public-tree check lists the files Git would publish, rejects paths outside the allowed roots and known private names, and verifies that public documentation links resolve inside that set and contain no references to ignored directories or internal material.
