# Roadmap

catiakit is developed as a read-only CATIA V5 reader that needs neither CATIA
nor a commercial SDK at runtime. Support is added only where native files and
independent checks qualify it; see [compatibility](compatibility.md) for the
current scope.

## Current state

- Inspection of CATPart, CATProduct and CATDrawing containers: directories,
  streams and extents, the declared document type, saved-by versions, typed
  property sets, application containers, the document link table and JPEG
  previews.
- Part numbers and optional product fields, named CATProduct instances with
  document-link ordinals, nested references and stored position candidates.
- CATDrawing text with sheet, view and table ownership, raw rich text and
  display strings for the supported formatting subset.
- Decoding of the standard CATPart geometry grammar for analytic carriers
  (points, lines, circles, planes, cylinders, cones, spheres, tori) and of
  qualified native NURBS, ruled and rolling-ball records.
- Indexed B-rep recovery with ordered loops, coedges, seams, polar connectors
  and pcurves. Of the sixteen development models in the public NIST corpus,
  eleven produce a complete shell; five freeform models retain their boundary
  evidence and partial UV without a body.
- Fixed-width freeform records with source-bound NURBS sides, paired UV
  curves in a shared parameter interval and two-patch revolutions. The
  [edge sampler](development.md#sampling-a-shared-edge) evaluates the saved
  curves independently.
- Stable JSON reports with per-feature coverage, diagnostic codes and source
  positions, a fuzz harness, and corpus checks that run in CI, including a
  decoded-topology regression for the sixteen development models.
- An Open CASCADE adapter, separate from the parser, that rebuilds the
  complete development models, checks them with the kernel and compares them
  with the published STEP exports. Six of the eleven as-built models meet
  the comparison tolerances. Repair results are measured separately.
- Transfer bodies for a geometric kernel (`catiakit transfer`): the display
  boundary joined to the supports and parametric curves that the face and
  loop records reference, or a completed strict derivation. Each of the
  sixteen development models produces a body.
- A Python module, separate from the parser, that builds transfer bodies in
  Open CASCADE without repair, measures edge and vertex tolerances and checks
  every built face against the display triangles of the same file. The
  sixteen development models and the five public propellers build as valid
  solids; see [compatibility](compatibility.md#transfer-bodies).

## Next

- Close the remaining freeform trimming cases of the strict derivation. The
  transfer keeps the distance between the two saved sides of an edge as a
  measured tolerance; the strict derivation still withholds those bodies.
- Read the support and loop record forms that the transfer does not cover
  yet: further rolling-ball tails, alias records with a parameter map,
  revolutions, several record runs in one document, and the body list. Find
  what tells the two readings of an omitted line coordinate apart.
- Compare transfer bodies with the STEP references point by point in place
  of global measures, and extend the comparison to open shells.
- Qualify the reserved evaluation models of the corpus after the development
  models are complete.
- Check stored positions against native examples with asymmetric rotations,
  repeated components and nested assemblies. Qualify older product layouts
  and additional drawing text controls on independently labelled examples.

## Later

- Multiple bodies, attributes (colors, layers, names) and further storage
  layouts.
- Cross-document assembly resolution, verified placement composition,
  drawing graphics, PMI and design history, each with its own corpus and
  completion criteria.
- Python bindings that carry the parser, in place of the command line that
  `catiakit.read_transfer` runs, and package publication after the Rust API
  stabilizes.

CATIA V4, native writing and 3DEXPERIENCE formats are out of scope.
