//! Kernel-neutral transfer bodies.
//!
//! A transfer body lists faces, loops and edge uses with their supports and
//! curves, in the form a modeling kernel needs to build a solid. Two routes
//! fill the same form. The native-reference route takes the topology from the
//! display boundary and the geometry from the records each face references:
//! its binary64 support, and the parametric curve of each loop as an untrimmed
//! locus. The derivation route restates a strictly derived body, with its
//! exact 3D curves. Neither route certifies a shared-edge gap here: a consumer
//! measures the distance between the two sides of an edge and chooses its own
//! tolerance. The stored display triangles and edge polylines accompany the
//! body as independent evidence.
use super::*;

/// Schema of [`TransferDocument`].
pub const TRANSFER_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferRoute {
    /// Faces, loops, edges and vertices joined by native allocation references.
    NativeReferences,
    /// A body completed by the strict derivation.
    Derivation,
}

/// Which route a transfer may use.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferPreference {
    /// Native references where they cover the boundary, else the derivation.
    #[default]
    Auto,
    NativeReferences,
    Derivation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferOptions {
    pub route: TransferPreference,
    /// Samples along a curved parametric program.
    pub samples_per_curve: u32,
    /// Samples along a parametric line.
    pub samples_per_line: u32,
    /// Samples along a 3D curve that has no exact kernel counterpart.
    pub samples_per_procedural_curve: u32,
    /// Sample grid of a surface that has no exact kernel counterpart.
    pub grid: [u32; 2],
    /// Display triangle vertices retained per face.
    pub display_points_per_face: u32,
}
impl Default for TransferOptions {
    fn default() -> Self {
        Self {
            route: TransferPreference::Auto,
            samples_per_curve: 65,
            samples_per_line: 9,
            samples_per_procedural_curve: 257,
            grid: [81, 41],
            display_points_per_face: 24,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferDocument {
    pub schema: u32,
    pub units: UnitContext,
    pub bodies: Vec<TransferBody>,
    /// Populations without a transferable body, with the reason of each route.
    pub skipped: Vec<TransferSkip>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferSkip {
    pub population_id: u32,
    pub native_references: String,
    pub derivation: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferBody {
    pub id: String,
    pub population_id: u32,
    pub route: TransferRoute,
    /// Why the native-reference route was not used, for a derived body.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub native_references: String,
    pub surfaces: Vec<TransferSurface>,
    pub vertices: Vec<TransferVertex>,
    pub edges: Vec<TransferEdge>,
    pub faces: Vec<TransferFace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<TransferDisplay>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferSurface {
    pub id: String,
    pub geometry: SurfaceGeometry,
    /// The surface is `geometry` moved by this distance along its normal, the
    /// cross product of its first derivatives in u and v. It keeps the chart
    /// of `geometry`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    /// Samples of a surface without an exact kernel counterpart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<TransferGrid>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferGrid {
    pub u_range: [f64; 2],
    pub v_range: [f64; 2],
    /// Rows along u, columns along v, uniform in both parameters.
    pub points: Vec<Vec<Vec3>>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferVertex {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_tag: Option<u32>,
    /// The display vertex, a binary32 value. A consumer may prefer the curve ends.
    pub position: Vec3,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferEdge {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_tag: Option<u32>,
    pub vertices: [String; 2],
    pub degenerate: bool,
    /// An exact 3D curve, when the route has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<CurveGeometry>,
    /// Parameters of `curve` at the first and second vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter_range: Option<[f64; 2]>,
    /// Samples from the first to the second vertex, uniform in the curve
    /// parameter, for a 3D curve without an exact kernel counterpart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Vec3>,
    /// The display polyline from the first to the second vertex, binary32
    /// values. It locates an edge whose curve is given only as a locus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub witness: Vec<Vec3>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferFace {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_tag: Option<u32>,
    /// Ordinal of the face in its population and of its display packet.
    pub ordinal: u32,
    pub surface: String,
    pub loops: Vec<TransferLoop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<TransferFaceDisplay>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferLoop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<LoopRole>,
    pub coedges: Vec<TransferCoedge>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferCoedge {
    pub edge: String,
    /// The loop traverses the edge from its first to its second vertex.
    pub forward: bool,
    /// Samples in the chart of the face's surface, uniform in the edge
    /// parameter over `parameter_range`.
    pub uv: Vec<[f64; 2]>,
    /// Edge parameters of the first and the last sample of `uv`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter_range: Option<[f64; 2]>,
    /// The same samples lifted through the surface, when the route has no
    /// separate 3D curve.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Vec3>,
    /// The locus of the use in the chart of the face's surface, untrimmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<NativeProgram>,
    /// A second locus, where the record of the use leaves its coordinate to
    /// one of two values. The display polyline of the edge follows one of
    /// `program` and `alternative`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternative: Option<NativeProgram>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferFaceDisplay {
    pub triangles: u32,
    pub area: f64,
    /// A subset of the triangle vertices, binary32 values.
    pub points: Vec<Vec3>,
    /// Centroid of the largest triangle: a point of the face's interior, up
    /// to the chordal deviation of the display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior: Option<Vec3>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferDisplay {
    pub triangles: u64,
    pub area: f64,
    /// Signed volume of the triangle set; meaningful for a closed body only.
    pub volume: f64,
}

fn fraction(i: usize, n: usize) -> f64 {
    // The end stations are exact; the linear form can round past the domain.
    if i == 0 {
        0.
    } else if i + 1 == n {
        1.
    } else {
        i as f64 / (n - 1) as f64
    }
}

fn count(value: u32) -> usize {
    (value as usize).clamp(2, 4097)
}

/// Display evidence of one population: triangles of each face packet and the
/// polyline of each edge.
struct Witness {
    faces: Vec<TransferFaceDisplay>,
    total: TransferDisplay,
    edges: Vec<Vec<Vec3>>,
}

/// Topology from the display boundary; supports and parametric curves from
/// the native records the faces reference.
fn from_references(
    geometry: &GeometryModel,
    boundary: &BoundaryPopulation,
    mut programs: BTreeMap<u32, native_uv::allocations::FacePrograms>,
    witness: &Witness,
) -> std::result::Result<TransferBody, String> {
    let pid = boundary.population_id;
    let name = |kind: &str, ordinal: u32| format!("p{pid}:transfer:{kind}{ordinal}");
    let mut vertices = Vec::with_capacity(boundary.vertex_points.len());
    for (ordinal, id) in boundary.vertex_points.iter().enumerate() {
        let point = geometry
            .points
            .iter()
            .find(|p| p.id == *id)
            .ok_or_else(|| format!("vertex {ordinal}: no display point"))?;
        vertices.push(TransferVertex {
            id: name("vertex", ordinal as u32),
            native_tag: point.native_allocation_id,
            position: point.position,
        });
    }
    let mut tags = BTreeMap::new();
    let mut edges = Vec::with_capacity(boundary.edges.len());
    for e in &boundary.edges {
        let tag = geometry
            .curves
            .iter()
            .find(|c| c.id == e.curve)
            .ok_or_else(|| format!("edge {}: no display curve", e.native_ordinal))?
            .native_allocation_tag;
        let polyline = witness
            .edges
            .get(e.native_ordinal as usize)
            .filter(|w| w.len() >= 2)
            .ok_or_else(|| format!("edge {}: no display polyline", e.native_ordinal))?;
        if e.vertices.iter().any(|v| *v as usize >= vertices.len()) {
            return Err(format!("edge {}: vertex out of range", e.native_ordinal));
        }
        tags.insert(e.native_ordinal, tag);
        edges.push(TransferEdge {
            id: name("edge", e.native_ordinal),
            native_tag: Some(tag),
            vertices: e.vertices.map(|v| name("vertex", v)),
            degenerate: false,
            curve: None,
            parameter_range: None,
            points: Vec::new(),
            witness: polyline.clone(),
        });
    }
    let mut unsupported = BTreeMap::<String, usize>::new();
    let mut surfaces = Vec::new();
    let mut faces = BTreeMap::<u32, TransferFace>::new();
    let mut with_program = BTreeSet::new();
    let mut unread = BTreeMap::<u32, Vec<u8>>::new();
    for wire in &boundary.loops {
        let ordinal = wire.face_ordinal;
        let Some(face) = programs.get_mut(&ordinal) else {
            return Err(format!("face {ordinal}: no native face record"));
        };
        if !faces.contains_key(&ordinal) {
            match &face.support {
                Ok(geometry) => surfaces.push(TransferSurface {
                    id: name("surface", ordinal),
                    geometry: geometry.clone(),
                    offset: (face.offset != 0.).then_some(face.offset),
                    grid: None,
                }),
                Err(reason) => *unsupported.entry(reason.clone()).or_default() += 1,
            }
        }
        let mut coedges = Vec::with_capacity(wire.occurrences.len());
        for o in &wire.occurrences {
            let tag = *tags
                .get(&o.edge_ordinal)
                .ok_or_else(|| format!("face {ordinal}: edge out of range"))?;
            // Two uses of one edge on one face are the sides of a seam. Their
            // programs are the same locus one period apart; a consumer places
            // each use by the continuity of its loop.
            let (program, alternative) = match face
                .programs
                .get_mut(&tag)
                .filter(|p| !p.is_empty())
                .map(|p| p.remove(0))
            {
                Some(Ok((program, alternative))) => {
                    with_program.insert(o.edge_ordinal);
                    (Some(program), alternative)
                }
                Some(Err(class)) => {
                    unread.entry(o.edge_ordinal).or_default().push(class);
                    (None, None)
                }
                None => (None, None),
            };
            coedges.push(TransferCoedge {
                edge: name("edge", o.edge_ordinal),
                forward: o
                    .forward
                    .ok_or_else(|| format!("face {ordinal}: an edge use has no direction"))?,
                uv: Vec::new(),
                parameter_range: None,
                points: Vec::new(),
                program,
                alternative,
            });
        }
        faces
            .entry(ordinal)
            .or_insert_with(|| TransferFace {
                id: name("face", ordinal),
                native_tag: geometry
                    .surfaces
                    .iter()
                    .find(|s| s.population_id == pid && s.record_ordinal == ordinal)
                    .map(|s| s.native_carrier_tag),
                ordinal,
                surface: name("surface", ordinal),
                loops: Vec::new(),
                display: None,
            })
            .loops
            .push(TransferLoop {
                role: None,
                coedges,
            });
    }
    if !unsupported.is_empty() {
        let list: Vec<_> = unsupported
            .iter()
            .map(|(reason, n)| format!("{reason} ({n})"))
            .collect();
        return Err(format!("faces without a support: {}", list.join("; ")));
    }
    let bare = edges.len() - with_program.len();
    if bare > 0 {
        // Classes of the records that did not read, over the edges left bare.
        let mut classes = BTreeMap::<u8, usize>::new();
        for (edge, list) in &unread {
            if !with_program.contains(edge) {
                for class in list {
                    *classes.entry(*class).or_default() += 1;
                }
            }
        }
        let list: Vec<_> = classes
            .iter()
            .map(|(class, n)| format!("class {class:02x} ({n})"))
            .collect();
        return Err(format!(
            "{bare} edges have no parametric curve on either face: unread records of {}",
            if list.is_empty() {
                "no class".to_string()
            } else {
                list.join(", ")
            }
        ));
    }
    Ok(TransferBody {
        id: format!("p{pid}:transfer:body"),
        population_id: pid,
        route: TransferRoute::NativeReferences,
        native_references: String::new(),
        surfaces,
        vertices,
        edges,
        faces: faces.into_values().collect(),
        display: None,
    })
}

fn grid(
    surface: &SurfaceGeometry,
    options: &TransferOptions,
) -> std::result::Result<Option<TransferGrid>, String> {
    let SurfaceGeometry::RollingBall { surface: jet } = surface else {
        return Ok(None);
    };
    let (nu, nv) = (count(options.grid[0]), count(options.grid[1]));
    let [u0, u1] = jet.parameter_range;
    let mut points = Vec::with_capacity(nu);
    for i in 0..nu {
        let q = fraction(i, nu);
        let u = if q == 0. {
            u0
        } else if q == 1. {
            u1
        } else {
            u0 + (u1 - u0) * q
        };
        let mut row = Vec::with_capacity(nv);
        for j in 0..nv {
            row.push(
                surface
                    .evaluate([u, fraction(j, nv)])
                    .map_err(|e| format!("{e:?} on a rolling-ball surface"))?,
            );
        }
        points.push(row);
    }
    Ok(Some(TransferGrid {
        u_range: jet.parameter_range,
        v_range: [0., 1.],
        points,
    }))
}

fn from_derivation(
    geometry: &GeometryModel,
    topology: &TopologyModel,
    body: &Body,
    options: &TransferOptions,
) -> std::result::Result<TransferBody, String> {
    let pid = body.population_id;
    let missing = |kind: &str, id: &str| format!("{kind} {id} is not in the model");
    let face_ids: Vec<&String> = topology
        .regions
        .iter()
        .filter(|r| body.regions.contains(&r.id))
        .flat_map(|r| &r.shells)
        .filter_map(|id| topology.shells.iter().find(|s| s.id == *id))
        .flat_map(|s| &s.faces)
        .collect();
    let by_id = |id: &str| topology.pcurves.iter().find(|p| p.coedge == id);
    let mut surfaces = BTreeMap::new();
    let mut edges = BTreeMap::new();
    let mut vertices = BTreeMap::new();
    let mut faces = Vec::new();
    for id in face_ids {
        let face = topology
            .faces
            .iter()
            .find(|f| f.id == *id)
            .ok_or_else(|| missing("face", id))?;
        let surface = geometry
            .surfaces
            .iter()
            .find(|s| s.id == face.surface)
            .ok_or_else(|| missing("surface", &face.surface))?;
        if !surfaces.contains_key(&surface.id) {
            surfaces.insert(
                surface.id.clone(),
                TransferSurface {
                    id: surface.id.clone(),
                    geometry: surface.geometry.clone(),
                    offset: None,
                    grid: grid(&surface.geometry, options)?,
                },
            );
        }
        let mut loops = Vec::new();
        for loop_id in &face.loops {
            let boundary = topology
                .loops
                .iter()
                .find(|l| l.id == *loop_id)
                .ok_or_else(|| missing("loop", loop_id))?;
            let mut coedges = Vec::new();
            for coedge_id in &boundary.coedges {
                let coedge = topology
                    .coedges
                    .iter()
                    .find(|c| c.id == *coedge_id)
                    .ok_or_else(|| missing("coedge", coedge_id))?;
                let edge = topology
                    .edges
                    .iter()
                    .find(|e| e.id == coedge.edge)
                    .ok_or_else(|| missing("edge", &coedge.edge))?;
                if !edges.contains_key(&edge.id) {
                    let curve = geometry
                        .curves
                        .iter()
                        .find(|c| c.id == edge.curve)
                        .ok_or_else(|| missing("curve", &edge.curve))?;
                    let exact = matches!(
                        curve.geometry,
                        CurveGeometry::Line { .. }
                            | CurveGeometry::Circle { .. }
                            | CurveGeometry::Ellipse { .. }
                            | CurveGeometry::Nurbs { .. }
                    );
                    let mut points = Vec::new();
                    if !exact && !edge.degenerate {
                        let n = count(options.samples_per_procedural_curve);
                        let [a, z] = edge.parameter_range;
                        for k in 0..n {
                            let q = fraction(k, n);
                            let t = if q == 0. {
                                a
                            } else if q == 1. {
                                z
                            } else {
                                a + (z - a) * q
                            };
                            points.push(curve.geometry.evaluate(t).map_err(|e| {
                                format!("edge {}: {e:?} at parameter {t}", edge.id)
                            })?);
                        }
                    }
                    for vertex_id in &edge.vertices {
                        if vertices.contains_key(vertex_id) {
                            continue;
                        }
                        let vertex = topology
                            .vertices
                            .iter()
                            .find(|v| v.id == *vertex_id)
                            .ok_or_else(|| missing("vertex", vertex_id))?;
                        let point = geometry
                            .points
                            .iter()
                            .find(|p| p.id == vertex.point)
                            .ok_or_else(|| missing("point", &vertex.point))?;
                        vertices.insert(
                            vertex.id.clone(),
                            TransferVertex {
                                id: vertex.id.clone(),
                                native_tag: vertex.native_allocation_id,
                                position: point.position,
                            },
                        );
                    }
                    edges.insert(
                        edge.id.clone(),
                        TransferEdge {
                            id: edge.id.clone(),
                            native_tag: Some(edge.native_allocation_tag),
                            vertices: edge.vertices.clone(),
                            degenerate: edge.degenerate,
                            curve: exact.then(|| curve.geometry.clone()),
                            parameter_range: Some(edge.parameter_range),
                            points,
                            witness: Vec::new(),
                        },
                    );
                }
                let mut uv = Vec::new();
                let mut parameter_range = None;
                if let Some(pcurve) = by_id(&coedge.id) {
                    parameter_range = Some(pcurve.edge_parameter_range);
                    let n = count(match pcurve.geometry {
                        PcurveGeometry::Line { .. } => options.samples_per_line,
                        _ => options.samples_per_curve,
                    });
                    for k in 0..n {
                        match pcurve.geometry.evaluate(fraction(k, n)) {
                            Ok(p) => uv.push(p),
                            Err(_) => {
                                uv.clear();
                                break;
                            }
                        }
                    }
                }
                coedges.push(TransferCoedge {
                    edge: edge.id.clone(),
                    forward: coedge.forward,
                    parameter_range: parameter_range.filter(|_| !uv.is_empty()),
                    uv,
                    points: Vec::new(),
                    program: None,
                    alternative: None,
                });
            }
            loops.push(TransferLoop {
                role: Some(boundary.role),
                coedges,
            });
        }
        faces.push(TransferFace {
            id: face.id.clone(),
            native_tag: Some(surface.native_carrier_tag),
            ordinal: face.native_ordinal,
            surface: surface.id.clone(),
            loops,
            display: None,
        });
    }
    if faces.is_empty() {
        return Err("the body has no face".into());
    }
    Ok(TransferBody {
        id: body.id.clone(),
        population_id: pid,
        route: TransferRoute::Derivation,
        native_references: String::new(),
        surfaces: surfaces.into_values().collect(),
        vertices: vertices.into_values().collect(),
        edges: edges.into_values().collect(),
        faces,
        display: None,
    })
}

fn packet_triangles(packet: &RawPacket) -> Option<Vec<[u32; 3]>> {
    let [independent, strips, _] = packet.counts;
    let h = &packet.handles;
    let mut out = Vec::new();
    for t in h.get(..independent.checked_mul(3)?)?.chunks_exact(3) {
        out.push([t[0], t[1], t[2]]);
    }
    let mut cursor = 3 * independent;
    for (i, &n) in packet.lengths.iter().enumerate() {
        let values = h.get(cursor..cursor.checked_add(n)?)?;
        cursor += n;
        for j in 0..n.saturating_sub(2) {
            out.push(if i >= strips {
                [values[0], values[j + 1], values[j + 2]]
            } else if j % 2 == 0 {
                [values[j], values[j + 1], values[j + 2]]
            } else {
                [values[j + 1], values[j], values[j + 2]]
            });
        }
    }
    (cursor == h.len()).then_some(out)
}

/// Display triangles of each face packet and the polyline of each edge, as
/// evidence independent of both routes. A population whose display source
/// does not read has none.
fn display(
    data: &[u8],
    container: &ContainerInfo,
    geometry: &GeometryModel,
    pop: &GeometryPopulation,
    limits: &ParseLimits,
    options: &TransferOptions,
) -> Option<Witness> {
    let raw = crate::native::topology_source(data, container, pop, limits).ok()?;
    let points: Vec<_> = geometry
        .points
        .iter()
        .filter(|p| p.population_id == pop.id)
        .cloned()
        .collect();
    let mut b = Budget {
        limits,
        steps: 0,
        elements: 0,
        bytes: 0,
    };
    let (table, _, _) = choose_index(&raw, &points, &mut b).ok()?;
    let sub = |a: Vec3, c: Vec3| [a[0] - c[0], a[1] - c[1], a[2] - c[2]];
    let cross = |a: Vec3, c: Vec3| {
        [
            a[1] * c[2] - a[2] * c[1],
            a[2] * c[0] - a[0] * c[2],
            a[0] * c[1] - a[1] * c[0],
        ]
    };
    let dot = |a: Vec3, c: Vec3| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
    let mut faces = Vec::with_capacity(raw.packets.len());
    let mut total = TransferDisplay {
        triangles: 0,
        area: 0.,
        volume: 0.,
    };
    for packet in &raw.packets {
        let mut face = TransferFaceDisplay {
            triangles: 0,
            area: 0.,
            points: Vec::new(),
            interior: None,
        };
        let mut largest = 0.;
        let mut used = BTreeSet::new();
        for t in packet_triangles(packet)? {
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                continue;
            }
            let [a, c, d] = [
                *table.coords.get(t[0] as usize)?,
                *table.coords.get(t[1] as usize)?,
                *table.coords.get(t[2] as usize)?,
            ];
            let normal = cross(sub(c, a), sub(d, a));
            let area = dot(normal, normal).sqrt() / 2.;
            face.triangles += 1;
            face.area += area;
            if area > largest {
                largest = area;
                face.interior = Some(std::array::from_fn(|i| (a[i] + c[i] + d[i]) / 3.));
            }
            total.volume += dot(a, cross(c, d)) / 6.;
            used.extend(t);
        }
        let used: Vec<u32> = used.into_iter().collect();
        let keep = used.len().min(options.display_points_per_face as usize);
        for k in 0..keep {
            let at = if keep == 1 {
                0
            } else {
                k * (used.len() - 1) / (keep - 1)
            };
            face.points.push(table.coords[used[at] as usize]);
        }
        total.triangles += u64::from(face.triangles);
        total.area += face.area;
        faces.push(face);
    }
    let mut edges = Vec::with_capacity(raw.edges.len());
    for edge in &raw.edges {
        edges.push(
            edge.handles
                .iter()
                .map(|h| table.coords.get(*h as usize).copied())
                .collect::<Option<Vec<_>>>()?,
        );
    }
    Some(Witness {
        faces,
        total,
        edges,
    })
}

/// Transfer bodies of every population. The native-reference route is used
/// when it covers the whole boundary; a strictly derived body is the fallback.
pub(crate) fn build(
    data: &[u8],
    container: &ContainerInfo,
    geometry: &GeometryModel,
    topology: &TopologyModel,
    limits: &ParseLimits,
    options: &TransferOptions,
) -> TransferDocument {
    let mut document = TransferDocument {
        schema: TRANSFER_SCHEMA,
        units: geometry.units.clone(),
        bodies: Vec::new(),
        skipped: Vec::new(),
    };
    for pop in &geometry.populations {
        let witness = display(data, container, geometry, pop, limits, options);
        let boundary = topology
            .boundaries
            .iter()
            .find(|b| b.population_id == pop.id);
        let native = match (topology.native_uv.as_ref(), boundary, witness.as_ref()) {
            _ if options.route == TransferPreference::Derivation => {
                Err("the derivation route was requested".into())
            }
            (Some(native), Some(boundary), Some(witness)) => {
                let mut b = Budget {
                    limits,
                    steps: 0,
                    elements: 0,
                    bytes: 0,
                };
                match native_uv::allocations::recover_programs(
                    data, geometry, boundary, native, &mut b,
                ) {
                    Ok(Ok(programs)) => from_references(geometry, boundary, programs, witness),
                    Ok(Err(reason)) => Err(reason),
                    Err(e) => Err(format!("{:?}", e.code)),
                }
            }
            (None, _, _) => Err("the document has no native record run".into()),
            (_, None, _) => Err("the display boundary is not complete".into()),
            (_, _, None) => Err("the display triangles do not read".into()),
        };
        let mut body = match native {
            Ok(body) => body,
            Err(native_reason) => {
                let derived = if options.route == TransferPreference::NativeReferences {
                    Err("the native-reference route was requested".to_string())
                } else {
                    topology
                        .bodies
                        .iter()
                        .find(|b| b.population_id == pop.id && b.export_eligible)
                        .ok_or_else(|| "the strict derivation is not complete".to_string())
                        .and_then(|body| from_derivation(geometry, topology, body, options))
                };
                match derived {
                    Ok(mut body) => {
                        body.native_references = native_reason;
                        body
                    }
                    Err(derivation) => {
                        document.skipped.push(TransferSkip {
                            population_id: pop.id,
                            native_references: native_reason,
                            derivation,
                        });
                        continue;
                    }
                }
            }
        };
        if let Some(witness) = &witness {
            for face in &mut body.faces {
                face.display = witness.faces.get(face.ordinal as usize).cloned();
            }
            body.display = Some(witness.total.clone());
        }
        document.bodies.push(body);
    }
    document
}
