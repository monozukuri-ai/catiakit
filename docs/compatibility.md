# Inspection compatibility

catiakit currently provides the v0.1 inspection surface in an unpublished alpha
workspace. It reads supported CFV2 structures without CATIA, a commercial SDK,
or a geometry kernel.

| Source family | Container | Document kind and properties | Preview | Links |
| --- | --- | --- | --- | --- |
| NIST STC, V5-6R2023 files; stored release 33 | Outer and owned nested directories | `part`; typed summary sets, containers, empty saved name | First framed JPEG; opaque trailing data reported | Own locator, feature catalogs, related documents |
| NIST FTC/CTC, V5-6R2019 files; stored release 29 | Same | Same | Framed JPEG | Same |
| NIST FTC files in the V5-6R2021 subfolder; stored release 31 | Same | Same | Framed JPEG | Same |
| NIST HTC, V5-6R2023 file; stored release 33 | Same | Same | Framed JPEG | Same |
| Locally examined CATPart, CATProduct and CATDrawing samples, V5R12 to V5R21 (not redistributed) | Same; V5R12 directories are zero-padded after the sentinel | `part`, `product`, `drawing`; `N` envelopes and saved file names in V5R14 to V5R19; one unsupported container variant | Framed JPEG | Same; component paths for assemblies |
| Other producers, versions, and layouts | Inspectable when the admitted CFV2 grammar matches; support unconfirmed | Unconfirmed | Unconfirmed | Unconfirmed |

These rows describe the examined files, not every file saved by those releases.
Stored version fields are reported as recorded; filename years do not override
them. Unknown directory bytes and metadata fields keep coverage partial. The
locally examined samples are third-party sample models that are not
redistributed; their hashes are not pinned and they are summarized, not
asserted, by the corpus checks.

Saved-by observations come from `LastSaveVersion` in a `CATSummaryInformation`
set of an outer `CATPropertySets` stream. Equal tuples share a governing value;
conflicting, invalid, or unsupported summary candidates have no governing value.
V5R12 tuples have no `HotFix` field. Every property set is decoded with its
typed values (`u16`, `i32`, lists, bytes, printable ASCII text); non-ASCII text
is retained as bytes. Nested lists and other type codes are unsupported.

The document kind comes from the kind-2 declaration in an outer
`CATStorageProperty` stream (`CATPart`, `CATProduct`, `CATDrawing`, `CATShape`
map to a kind; other type strings are retained as `declared_type`). The kind-1
declaration holds the document name recorded at save time: the file name in
V5R14 to V5R19 samples and an empty string in V5R21 and later files. Kind-3
declarations list the application containers. A V5R14 kind-0 variant remains an
unsupported scope. Document links come from the `CATDocumentProperty` table:
the document's own save path, feature catalogs, and related documents such as
assembly components. Locator paths remain stored strings, including Windows
paths; no path resolution, filesystem access, or network access follows them.
See the [metadata notes](format-notes/metadata.md) for these streams.

## Product attributes and drawing text

For OSMX layouts `a4`, `a5` and `a7` the reader checks the document owner,
frame boundaries, local entity ids, attribute tags and dictionary references.
These checks apply per stream. A matching saved release by itself does not
qualify a document. Earlier SPEC layouts and OSMX layouts `9d`, `9f` and `a0`
remain unsupported for this step.

| Document | Optional inspection result | Limits |
| --- | --- | --- |
| CATPart, CATProduct | `product.part_number` and stored `revision`, `nomenclature`, `description_ref`, `definition` and `source_value` | The definition and part number must select the same dictionary entry. Missing values stay absent. |
| CATProduct | Named `instances` in stored component order, link ordinals, nested reference ids and position candidates | A matching link key and identifier locate a stored link. No external document is opened. Units, axes and composition of positions are unverified. |
| CATDrawing | Sheets, views, tables, text records, explicit names and raw rich text | Stored field results and a subset of text runs can be read. Controls outside this subset produce a null `text`. Coordinates, table layout and rendering are unavailable. |

An object stream with invalid framing or inconsistent ownership cannot supply
attributes. Other metadata remains available. An unresolved external link or
unsupported display string marks the object scope `incomplete` and preserves
the local records. See the [object format notes](format-notes/objects.md).

## Preview and scope states

Previews come from outer `CATPreview` streams. Supported images use 8-bit
baseline or progressive Huffman JPEG marker framing. The parser checks lengths,
frame/scan structure, dimensions, byte stuffing, and the EOI boundary. It does
not decode entropy-coded coefficients or establish intended image appearance.
Unknown bytes after a framed JPEG remain visible as source ranges and a warning.
Several preview streams require selection by ID.

`not_found` applies to admitted scopes. `invalid`, `unsupported`, `conflicting`,
and `incomplete` distinguish malformed values, unsupported framing, contradictory
versions, and partially interpreted results or work stopped by a resource
limit. Inspect `scopes` and diagnostics
before treating any empty result as a statement about an entire native document.

Full assembly resolution, world-space placements, drawing graphics, complete
native geometry inventory, manufacturing readiness, design history, native
application loading and native writing are outside current support. Usage
examples are in the [README](../README.md).

## Analytic geometry subset

`decode` requests the analytic subset separately from inspection. Counted
directories identify the two geometry streams by their common parent, the
root's `SceneGraph` storage. Admission requires a single face population with
complete edge and vertex tables, a complete trim chain and a unique matching
surface and support roster. When several groups pass the table checks, each
candidate retains its source range and the group remains unresolved.
One-byte handles support a single kind-1 table or a kind-1 and kind-2 pair.
Two-byte tables and the compact three-byte single table remain supported.
Index counts and the auxiliary value each use a byte or an extended integer.

| Definition | Current admission |
| --- | --- |
| Points | Finite coordinates in the counted vertex table; allocation IDs require a complete matching trailing roster |
| Plane | Complete trim frame plus a geometrically admitted incident circle supplying the location |
| Cylinder, cone, sphere, torus | Finite, valid inline binary32 carrier parameters in an admitted surface roster |
| Circle | Inline center/radius and one consistent plane normal from admitted adjacent carrier relations |
| Line | Intersection of two resolved, nonparallel incident planes |
| Freeform or unresolved carrier | Identity, source, and unresolved reason retained |

Plane bounds and visualization data are retained as opaque data. Canonical
carrier charts and natural periodic domains are derived explicitly; native UV
charts, trimmed edge intervals, endpoint assignment, loops, and body membership
are not assigned. Face orientation signs and serialized incidence slots remain
separate from carrier definitions. Duplicate native tags retain all candidates.

Known world coordinates and binary32 precision are preserved. Millimeters and
radians are the selected standard grammar's convention; this is recorded as
convention evidence with no claimed native unit declaration. Other placements
and assembly transforms are unconfirmed.

Development geometry is qualified on CTC03 and synthetic dimension/placement
fixtures. The remaining development samples have a population census; the
reserved evaluation group of the corpus has not been decoded during
development. Carrier comparisons do not establish complete geometry, valid
trimming, a closed body, or STEP shape equivalence.

## Indexed topology subset

`decode --topology` additionally admits plane/cylinder faces bounded by supported
lines/circles when a unique indexed table binds all endpoints to counted native
vertices exactly and complete trim boundaries match serialized edge incidence.
Recovered topology includes ordered outer/inner loops, opposite radial coedges,
seam branches, directed parameter intervals, and derived pcurves. Closed and open
shell groups are distinguished. A body's native identity, material nesting, and
native UV charts remain undeclared.

This subset is qualified on CTC01, CTC02, CTC03, CTC05, STC06, STC09, FTC09, two FTC06 variants, and two FTC11 variants, all within the default record and work limits. The defaults are sized about three times above the largest development model; smaller limits remain configurable.

Source-closed parameter-map contexts retain the two immediately following counted reference frames, including their allocation wire forms and opaque tails. Their numeric relations do not assign endpoint, support, face or edge identities.
Other development models retain indexed boundary incidence and individually
validated analytic occurrences while complete UV remains unavailable; release
year alone never selects topology support.
Synthetic box, cylinder, through-hole, and open-sheet cases exercise the same
grammar without establishing native application support. Analytic inverse charts
also cover cones, spheres, and ring tori. Explicit collapsed polar line uses on
cones/spheres are qualified by constructed fixtures; an explicit collapsed
physical edge has no native positive qualification. Native CTC01 qualifies
derived apex UV connectors between noncollapsed generators, preserving the
physical edge set. Cylinder-plane ellipses and qualified cylinder-cylinder
intersection branches are supported, including a primary-cylinder switch when one angular branch cannot span the native interval. A source-closed saved sphere meridian can resolve an antipodal circle plane, and a stereographic chart can avoid poles on spherical trims. Native clamped NURBS rectangles require unique corners, complete side coverage and all boundary samples within the existing tolerance. Fit-free rolling-ball jets and qualified saved surface-jet boundary curves are supported. Source-defined limiting curves and qualified rolling-ball/analytic intersections extend trimming. General freeform trimming, other intersection supports, multiple
polar runs, and horn/spindle torus charts remain unsupported. Coincident native
vertex identities are never merged.

The fixed-width profile also supports a face bound through a single NURBS
wrapper, an edge shared by matching control rows, and a saved pair of UV jets
with an identity parameter map. Each assembled loop must agree with the
indexed cycle, allowing rotation and reversal of the entire cycle. A bounded
revolution profile can supply two rational half-turn patches, two shared
meridians and a polar connector. See the
[fixed-width admission rules](format-notes/topology.md#fixed-width).

The five [public propeller pairs](https://github.com/alejandro-rivera-miguez/CFD-analysis-of-twisted-and-untwisted-propeller-geometries/tree/1ddc6ed13efef3fda1f2c6e02738d29f24c5b098/cad)
each yield one closed shell. The comparison matched 219 vertices, 326 edges
and 137 faces by position and connectivity. Sampling 1,025 stations in each
direction between the bounded STEP 3D curves and their native counterparts
gave maximum distances below 0.000971 mm for the 3D edges and 0.0009721 mm
for the 652 lifted face uses. These observations cover related designs and
leave the distances between stations unchecked. The STEP files omit explicit
pcurves. The side curves constructed by the importer can differ by more than
0.001 mm from the STEP 3D curves.

`features.topology: complete` describes the admitted populations' graph and
sampled boundary consistency. Overall and geometry coverage remain `partial`.
`closed_shell` is not a validated solid; `solid_validated` remains false because
the parser contains no geometry kernel. `export_eligible` marks a complete
candidate for an external adapter. A supplied closure expectation can withhold
export of an otherwise valid open shell. See
[topology admission rules](format-notes/topology.md).

## Transfer bodies

`catiakit transfer` and the
[Python builder](development.md#building-solids) were checked with OCP
7.9.3.1 on the sixteen development files and the five public propellers. No
kernel repair ran. The four reserved evaluation models were excluded.

Each development file gives one body: fifteen from referenced records, and
CTC02 from its completed derivation. All sixteen build every face, close and
pass the kernel analyzer as solids. Every built face holds the retained
display triangle vertices of the same file within 0.01 mm; the largest
distance is 0.0059 mm. Each STEP file written from them reads back as one
valid solid.

Eleven bodies have vertex tolerances below 0.0007 mm. The five models whose
strict derivation stays partial have larger ones: 0.0028 mm for STC10 and
both FTC10 files, and 0.0065 mm for STC07 and FTC07. These are measured
distances between an edge curve lifted from one face and the surface of the
other face.

Against the published STEP reference candidates, ten bodies agree with the
nearest candidate in volume and area within a relative 1e-4. Six differ:
STC07, STC10, CTC02, CTC05 and the release 31 files of FTC10 and FTC11. The
candidates are not verified to be the same revision of each case, and
differences alone do not identify their cause.

The five propellers give one body each from their completed derivation. All
five are accepted, with vertex tolerances up to 0.0002 mm.

The display check covers up to 24 triangle vertices per face. It does not
measure the surface between them. Rolling-ball surfaces are interpolated to
within 10⁻⁶ mm of their definition at the points checked; other surfaces and
all lines, circles and ellipses are exact kernel geometry. Other edge curves
are interpolated, from a stored locus lifted through its surface or from the
samples of a derived curve, and their measured distance from both faces is
the edge tolerance.

## External validation

The [OCCT adapter](development.md#external-validation) rebuilt eleven of the
sixteen development files with OCP 7.8.1.1, 65 samples per edge and a
41 × 21 surface grid. All eleven produced closed shells with no free edges.
The other five had partial topology and were skipped. The four reserved
evaluation models were excluded from geometry decoding.

Six as-built shapes agree with a published STEP reference, including placement.
Five differ beyond tolerance (STC06, both FTC06 files, the release 31 FTC11
file and CTC05). Differences alone do not identify their cause. Volume, area
and principal moments use a relative tolerance of 1e-4. Centroid and bounding
box checks use 0.01 mm. The result is identical with optional repair disabled.

At this sampling density, the kernel analyzer flags all eleven as-built
shapes. Eight of the eleven independent repaired copies pass the analyzer.
The adapter approximates procedural curves and rolling-ball surfaces.
The global measurements, shell closure and analyzer verdict are separate
observations. The parser keeps `solid_validated` false.

The five propellers were checked separately with OCP 7.8.1.1. Before
repair, the standard analyzer passed four at 1,025 samples per edge and
all five at 2,049. At 4,097 samples the standard analyzer passed all five
and its exact mode passed four. On Helice1 two interpolated pcurves exceeded
their edge tolerances between samples. The original STEP imports passed
five standard checks and zero exact checks. The adapter's fixed-order
integrals and placement-independent measurements agreed with the STEP
references within the thresholds above for two of the five reconstructions
at 4,097 samples.

`topology.native_uv` additionally decodes supported consolidated class-20 UV
jets, selected binary64 analytic carriers, and standalone class-34 clamped
NURBS carriers, selected scaled-reference class-39 ruled jets, and supported compressed cylinder frames. Stored bytes and source scopes remain attached. These records
can belong to historical geometry. Unique rectangular boundary incidence can qualify a NURBS carrier. A triangular trim or supported ruled patch can use a unique carrier qualified by native vertices, every boundary point and interior witnesses, with bounded inversion in the source domain. Ruled jets convert exactly to a tensor NURBS surface without fitting. A monotone polynomial NURBS boundary can qualify an individual edge against its endpoints, all occurrence paths and at least one resolved incident carrier; other resolved incident carriers must also agree. This does not qualify the entire source rectangle. Other native vertices on the same ellipse can select a sparse arc interval. Constant-station rolling-ball sections can supply circular edges after full path and incident-carrier checks. Coincident contact limits at a source-boundary rolling-ball tip can qualify a derived UV connector without adding a physical edge. Native cone charts retain reference-radius offsets separately from angular scaling, including zero-reference-radius charts. Cylinder charts support source-closed full and zero-elided frames, with explicit shifts or full-period closure. General persistent support and jet-to-coedge relations remain unresolved. Partial UV is retained when every edge curve is known but a face carrier remains unknown.

Native parameter relations additionally admit selected class-23 affine maps,
closed class-24/25 scalar maps and long class-25 sampled maps. Source-local
allocation encodings, signed accuracy, fit words and exact sampled pairs
remain distinct. Standalone class-18 parameter lines require a closed
NURBS-adjacent frame sequence. A current use requires a separate allocation
binding. Sampled relations imply no interpolation or extrapolation, and
stored fit words do not widen the spatial gate.
