//! Face supports and loop programs reached by allocation references, for a
//! transfer. The parametric programs are read as loci: their stored intervals,
//! parameter maps and endpoint records are not consulted, so a consumer trims
//! each program between the vertices of its edge. Construction records are
//! followed to the result carrier they name.
use super::*;

/// A parametric curve of a loop, in the neutral chart of its face's support.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NativeProgram {
    /// `origin + t * direction`. The direction is not normalized.
    Line {
        origin: [f64; 2],
        direction: [f64; 2],
    },
    /// `center + (radii[0] * cos(rate * t), radii[1] * sin(rate * t))`.
    Circle {
        center: [f64; 2],
        radii: [f64; 2],
        rate: f64,
    },
    /// Piecewise quintic through positions and first and second derivatives.
    Jet { jet: Box<UvJet> },
}

pub(in crate::topology) struct FacePrograms {
    /// The support in its neutral chart, or why it has no transfer form.
    pub support: std::result::Result<SurfaceGeometry, String>,
    /// Distance of the face's surface from `support` along its normal; zero
    /// when the support is the surface itself.
    pub offset: f64,
    /// Programs of each edge tag, in the order the loops store them. A use
    /// whose record does not read keeps the class of that record.
    pub programs: BTreeMap<u32, Vec<std::result::Result<Candidates, u8>>>,
}

/// The locus of one use, and a second one where the record leaves its
/// coordinate to one of two values.
pub(in crate::topology) type Candidates = (NativeProgram, Option<NativeProgram>);

type Chart = ([f64; 2], [f64; 2]);

struct Context<'a> {
    bytes: &'a [u8],
    source: &'a StreamSpan,
    fs: &'a BTreeMap<u32, Frame>,
    carriers: BTreeMap<u64, &'a NativeCarrier>,
    nurbs: BTreeMap<u64, &'a NativeNurbsCarrier>,
    rolling: BTreeMap<u64, &'a NativeRollingBallCarrier>,
    ruled: BTreeMap<u64, &'a NativeRuledCarrier>,
    jets: BTreeMap<u64, &'a NativePcurve>,
}

fn is_surface(f: &Frame) -> bool {
    matches!(f.class, 0x27..=0x3b)
}

/// Counted references with the distance forms of the allocation journal. An
/// explicit distance does not say its direction; `accept` selects the one
/// target whose record can stand at that position.
fn references<'a>(
    payload: &'a [u8],
    tag: u32,
    fs: &BTreeMap<u32, Frame>,
    accept: impl Fn(usize, usize, u32, &Frame) -> bool,
) -> Option<(Vec<u32>, &'a [u8])> {
    let mut c = Cursor::new(payload);
    let n = c.byte()?.checked_sub(128)? as usize;
    if n == 0 || n >= payload.len() {
        return None;
    }
    let mut refs = Vec::with_capacity(n);
    for i in 0..n {
        let r = parameter_maps::reference(&mut c)?;
        let back = tag.checked_sub(r.value);
        let ahead = tag.checked_add(r.value).and_then(|v| v.checked_add(1));
        let target = match r.encoding {
            NativeAllocationEncoding::OwnedChild => ahead?,
            NativeAllocationEncoding::ExplicitU8 | NativeAllocationEncoding::ExplicitU16 => {
                let mut choices = [back, ahead]
                    .into_iter()
                    .flatten()
                    .filter(|t| fs.get(t).is_some_and(|f| accept(i, n, *t, f)));
                let first = choices.next()?;
                if choices.next().is_some() {
                    return None;
                }
                first
            }
            _ => back?,
        };
        if target == 0 {
            return None;
        }
        refs.push(target);
    }
    Some((refs, payload.get(c.p..)?))
}

/// The first reference of a construction or alias record: its result carrier.
/// An alias may store a bare reference without a cardinality.
fn first_surface(payload: &[u8], tag: u32, fs: &BTreeMap<u32, Frame>) -> Option<u32> {
    let mut c = Cursor::new(payload);
    if *payload.first()? >= 0x81 {
        c.byte()?;
    }
    let r = parameter_maps::reference(&mut c)?;
    let back = tag.checked_sub(r.value);
    let ahead = tag.checked_add(r.value).and_then(|v| v.checked_add(1));
    let surface = |t: &u32| fs.get(t).is_some_and(is_surface);
    match r.encoding {
        NativeAllocationEncoding::OwnedChild => ahead.filter(surface),
        NativeAllocationEncoding::ExplicitU8 | NativeAllocationEncoding::ExplicitU16 => {
            let mut choices = [back, ahead].into_iter().flatten().filter(surface);
            let first = choices.next()?;
            choices.next().is_none().then_some(first)
        }
        _ => back.filter(surface),
    }
}

impl Context<'_> {
    /// Geometry, native-to-neutral chart and offset distance of a support. A
    /// construction record names its result carrier first; the result
    /// supplies geometry and chart. An offset record without a result carrier
    /// names its source, whose chart it keeps, and stores the distance.
    fn support(
        &self,
        tag: u32,
        depth: u8,
    ) -> std::result::Result<(SurfaceGeometry, Chart, f64), String> {
        let f = self
            .fs
            .get(&tag)
            .ok_or_else(|| "support reference leaves the record run".to_string())?;
        let payload = &self.bytes[f.payload..f.end];
        match f.class {
            0x2e | 0x30 | 0x37 | 0x38 | 0x3b if depth < 6 => {
                match first_surface(payload, tag, self.fs) {
                    Some(result) => self.support(result, depth + 1),
                    None => Err(format!(
                        "class {:02x} record names no result carrier",
                        f.class
                    )),
                }
            }
            0x31 if depth < 6 => {
                let (source, distance, _) = offset_record(payload, tag, self.fs)
                    .ok_or_else(|| "class 31 record does not read".to_string())?;
                let (geometry, chart, inner) = self.support(source, depth + 1)?;
                Ok((geometry, chart, inner + distance))
            }
            _ => self
                .carrier(f)
                .map(|(geometry, chart)| (geometry, chart, 0.)),
        }
    }

    /// Geometry and native-to-neutral chart of a record that is a surface
    /// itself.
    fn carrier(&self, f: &Frame) -> std::result::Result<(SurfaceGeometry, Chart), String> {
        let address = self.source.logical_offset + f.start as u64;
        let identity = ([1.; 2], [0.; 2]);
        let stored = |hex: &str| matches_hex(&self.bytes[f.start..f.end], hex);
        match f.class {
            0x27..=0x2b => {
                if let Some(c) = self
                    .carriers
                    .get(&address)
                    .filter(|c| stored(&c.raw_frame_hex))
                {
                    let scale = if let SurfaceGeometry::Sphere { radius, .. } = &c.geometry {
                        [1. / radius, 1. / radius]
                    } else {
                        c.uv_scale
                    };
                    return Ok((c.geometry.clone(), (scale, c.uv_offset)));
                }
                if let Some(plane) = edge_trims::plane(self.bytes, f, self.source) {
                    return Ok((SurfaceGeometry::Plane { frame: plane.frame }, identity));
                }
                let payload = &self.bytes[f.payload..f.end];
                match f.class {
                    0x27 => plane_record(payload),
                    0x28 => cylinder_record(payload),
                    0x29 => cone_record(payload),
                    0x2b => torus_record(payload),
                    _ => None,
                }
                .map(|(geometry, chart, _)| (geometry, chart))
                .ok_or_else(|| format!("class {:02x} carrier is not decoded", f.class))
            }
            0x34 => self
                .nurbs
                .get(&address)
                .filter(|c| stored(&c.raw_frame_hex))
                .map(|c| {
                    (
                        SurfaceGeometry::Nurbs {
                            surface: c.geometry.clone(),
                        },
                        identity,
                    )
                })
                .ok_or_else(|| "class 34 carrier is not decoded".to_string()),
            // The arc of a rolling-ball surface runs over a stored interval;
            // the neutral chart measures it as a fraction.
            0x32 => self
                .rolling
                .get(&address)
                .filter(|c| stored(&c.raw_frame_hex))
                .map(|c| (c.geometry.clone(), c.tail.maximal_limits))
                .or_else(|| fixed_rolling(&self.bytes[f.payload..f.end]))
                .map(|(surface, [.., v0, v1])| {
                    let scale = 1. / (v1 - v0);
                    (
                        SurfaceGeometry::RollingBall { surface },
                        ([1., scale], [0., -v0 * scale]),
                    )
                })
                .ok_or_else(|| "class 32 carrier is not decoded".to_string()),
            // A ruled jet is a tensor NURBS in its own chart.
            0x39 => self
                .ruled
                .get(&address)
                .filter(|c| stored(&c.raw_frame_hex))
                .and_then(|c| c.geometry.surface())
                .map(|surface| (SurfaceGeometry::Nurbs { surface }, identity))
                .ok_or_else(|| "class 39 carrier is not decoded".to_string()),
            class => Err(format!("class {class:02x} support has no transfer form")),
        }
    }

    /// Parameter rectangle `[u0, u1, v0, v1]` of a support in the chart its
    /// programs are stored in. An offset record ends with its own rectangle;
    /// a fillet, chamfer or alias uses the rectangle of the carrier it names.
    fn bounds(&self, tag: u32, depth: u8) -> Option<[f64; 4]> {
        let f = self.fs.get(&tag)?;
        let address = self.source.logical_offset + f.start as u64;
        let stored = |hex: &str| matches_hex(&self.bytes[f.start..f.end], hex);
        let payload = &self.bytes[f.payload..f.end];
        let bounds = match f.class {
            0x27..=0x2b => {
                if let Some(c) = self
                    .carriers
                    .get(&address)
                    .filter(|c| stored(&c.raw_frame_hex))
                {
                    // A record stores an angular bound in radians; a program
                    // measures the same coordinate in the units of its chart.
                    let scale = match &c.geometry {
                        SurfaceGeometry::Cone { .. } => [c.uv_scale[0], 1.],
                        SurfaceGeometry::Sphere { radius, .. } => [1. / radius; 2],
                        SurfaceGeometry::Torus { .. } => c.uv_scale,
                        _ => [1.; 2],
                    };
                    let b = c.native_bounds;
                    [
                        b[0] / scale[0],
                        b[1] / scale[0],
                        b[2] / scale[1],
                        b[3] / scale[1],
                    ]
                } else {
                    match f.class {
                        0x27 => plane_record(payload)?.2?,
                        0x28 => cylinder_record(payload)?.2?,
                        0x29 => cone_record(payload)?.2?,
                        0x2b => torus_record(payload)?.2?,
                        _ => return None,
                    }
                }
            }
            0x34 => {
                self.nurbs
                    .get(&address)
                    .filter(|c| stored(&c.raw_frame_hex))?
                    .current_limits
            }
            0x32 => self
                .rolling
                .get(&address)
                .filter(|c| stored(&c.raw_frame_hex))
                .map(|c| c.tail.current_limits)
                .or_else(|| fixed_rolling(payload).map(|r| r.1))?,
            0x39 => {
                self.ruled
                    .get(&address)
                    .filter(|c| stored(&c.raw_frame_hex))?
                    .geometry
                    .current_limits
            }
            0x30 => {
                let mut c = Cursor::new(payload.get(payload.len().checked_sub(32)?..)?);
                [c.number()?, c.number()?, c.number()?, c.number()?]
            }
            0x31 => offset_record(payload, tag, self.fs)?.2,
            0x2e | 0x37 | 0x3b if depth < 6 => {
                return self.bounds(first_surface(payload, tag, self.fs)?, depth + 1);
            }
            _ => return None,
        };
        (bounds[0] < bounds[1] && bounds[2] < bounds[3]).then_some(bounds)
    }

    fn program(&self, tag: u32, chart: Chart, bounds: Option<[f64; 4]>) -> Option<Candidates> {
        let f = self.fs.get(&tag)?;
        let payload = &self.bytes[f.payload..f.end];
        let (scale, offset) = chart;
        let point = |p: [f64; 2]| std::array::from_fn(|i| p[i] * scale[i] + offset[i]);
        let vector = |p: [f64; 2]| std::array::from_fn(|i| p[i] * scale[i]);
        let single = |program| Some((program, None));
        match f.class {
            0x18 => {
                let (first, second) = line(payload, bounds)?;
                let program = |(origin, direction): Locus| NativeProgram::Line {
                    origin: point(origin),
                    direction: vector(direction),
                };
                Some((program(first), second.map(program)))
            }
            0x19 => {
                let c = parameter_circles::parse(payload)?;
                single(NativeProgram::Circle {
                    center: point(c.center),
                    radii: vector([c.radius; 2]),
                    rate: 1. / c.radius,
                })
            }
            0x20 => {
                let stored = self
                    .jets
                    .get(&(self.source.logical_offset + f.start as u64))
                    .filter(|j| matches_hex(&self.bytes[f.start..f.end], &j.raw_frame_hex))?;
                let mut jet = stored.jet.clone();
                jet.positions = jet.positions.into_iter().map(point).collect();
                jet.first = jet.first.into_iter().map(vector).collect();
                jet.second = jet.second.into_iter().map(vector).collect();
                single(NativeProgram::Jet { jet: Box::new(jet) })
            }
            _ => None,
        }
    }
}

/// A decoded analytic support: geometry, native-to-neutral chart, and the
/// parameter rectangle in the native chart when the record stores one.
type Support = (SurfaceGeometry, Chart, Option<[f64; 4]>);

/// A class-32 rolling-ball surface in the fixed-width layout: 32-bit knot
/// count, degree 5 and the count again; `04`, or `00` and four `ff` bytes; the
/// knots; `01`; positions, first and second derivatives of the ten channels;
/// then the station interval, a zero, the radius twice, a 32-bit one, the arc
/// interval from zero to the radius, and `01 00 00`. Returns the surface and
/// its parameter rectangle.
fn fixed_rolling(payload: &[u8]) -> Option<(crate::geometry::RollingBallJet, [f64; 4])> {
    let mut c = Cursor::new(payload);
    let n = c.u32()? as usize;
    if !(2..=8192).contains(&n) || c.u32()? != 5 || c.u32()? as usize != n {
        return None;
    }
    match c.byte()? {
        4 => {}
        0 if c.take(4)? == [0xff; 4] => {}
        _ => return None,
    }
    if n > payload.len().saturating_sub(c.p) / 248 {
        return None;
    }
    let mut knots = Vec::with_capacity(n);
    for _ in 0..n {
        knots.push(c.number()?);
    }
    if c.byte()? != 1 {
        return None;
    }
    let mut lanes: [Vec<[f64; 10]>; 3] = std::array::from_fn(|_| Vec::with_capacity(n));
    for lane in &mut lanes {
        for _ in 0..n {
            let mut row = [0.; 10];
            for value in &mut row {
                *value = c.number()?;
            }
            lane.push(row);
        }
    }
    let stations = [c.number()?, c.number()?];
    let zero = c.number()?;
    let radius = c.number()?;
    let again = c.number()?;
    let one = c.u32()?;
    let arc = [c.number()?, c.number()?];
    if c.take(3)? != [1, 0, 0]
        || !c.done()
        || zero != 0.
        || radius <= 0.
        || again.to_bits() != radius.to_bits()
        || one != 1
        || arc[0] != 0.
        || arc[1].to_bits() != radius.to_bits()
    {
        return None;
    }
    let [positions, first, second] = lanes;
    let surface = crate::geometry::RollingBallJet {
        knots,
        positions,
        first,
        second,
        parameter_range: stations,
    };
    surface
        .is_valid()
        .then_some((surface, [stations[0], stations[1], arc[0], arc[1]]))
}

/// A class-31 offset surface: the reference of its source surface, the
/// distance along the source normal, and its own parameter rectangle. It has
/// the chart of its source.
fn offset_record(
    payload: &[u8],
    tag: u32,
    fs: &BTreeMap<u32, Frame>,
) -> Option<(u32, f64, [f64; 4])> {
    let source = first_surface(payload, tag, fs)?;
    let mut c = Cursor::new(payload);
    parameter_maps::reference(&mut c)?;
    let distance = c.number()?;
    let bounds = [c.number()?, c.number()?, c.number()?, c.number()?];
    (c.done() && distance != 0. && bounds[0] < bounds[1] && bounds[2] < bounds[3])
        .then_some((source, distance, bounds))
}

fn plane_frame(
    origin: Vec3,
    u: Vec3,
    v: Vec3,
    scale: [f64; 2],
    limits: Option<[f64; 4]>,
) -> Option<Support> {
    let frame = Frame3 {
        origin,
        x_axis: u,
        y_axis: v,
        z_axis: cross(u, v),
    };
    (frame.is_valid() && scale.iter().all(|s| s.is_finite() && *s > 0.)).then_some((
        SurfaceGeometry::Plane { frame },
        (scale, [0.; 2]),
        limits,
    ))
}

/// A class-27 plane with a packed header. The header elides zero components
/// of the origin and of both axes, and a remaining unit component:
///
/// - `lo` bits 0..=2: origin X, Y, Z are zero; bit 3: the one stored U
///   component is +1; bits 4..=6: U's X, Y, Z are zero; bit 7: the one stored
///   V component is +1.
/// - a two-byte header `<v|4> <lo>` keeps V's zero mask and the scale flag in
///   its high nibble and is followed by four limits; a three-byte header
///   `08 <lo> <hi>` keeps them in `hi`, whose bit 4 omits the limits.
///
/// The scalars follow in the order origin, U, V, two chart scales (when
/// stored), limits. The chart is `origin + scale_u·U·u_axis + scale_v·V·v_axis`.
fn plane_record(payload: &[u8]) -> Option<Support> {
    // The first byte of an origin can look like a packed header, so the
    // layout that reads to the end with an orthonormal frame decides.
    packed_plane(payload).or_else(|| spatial_plane(payload))
}

fn packed_plane(payload: &[u8]) -> Option<Support> {
    let mut c = Cursor::new(payload);
    let head = c.byte()?;
    let (lo, v_mask, scaled, limited) = if head & 0x0f == 4 {
        (c.byte()?, (head >> 4) & 7, head & 0x80 == 0, true)
    } else if head == 8 {
        let lo = c.byte()?;
        let hi = c.byte()?;
        if hi >> 5 != 0 {
            return None;
        }
        (lo, hi & 7, hi & 8 == 0, hi & 0x10 == 0)
    } else {
        return None;
    };
    let mut origin = [0.; 3];
    for (i, value) in origin.iter_mut().enumerate() {
        if lo & (1 << i) == 0 {
            *value = c.number()?;
        }
    }
    let mut axis = |mask: u8, unit: bool| -> Option<Vec3> {
        let mut v = [0.; 3];
        if unit {
            let mut free = (0..3).filter(|i| mask & (1 << i) == 0);
            let only = free.next()?;
            if free.next().is_some() {
                return None;
            }
            v[only] = 1.;
        } else {
            for (i, value) in v.iter_mut().enumerate() {
                if mask & (1 << i) == 0 {
                    *value = c.number()?;
                }
            }
        }
        Some(v)
    };
    let u = axis((lo >> 4) & 7, lo & 8 != 0)?;
    let v = axis(v_mask, lo & 0x80 != 0)?;
    let scale = if scaled {
        [c.number()?, c.number()?]
    } else {
        [1.; 2]
    };
    let limits = if limited {
        Some([c.number()?, c.number()?, c.number()?, c.number()?])
    } else {
        None
    };
    c.done()
        .then(|| plane_frame(origin, u, v, scale, limits))
        .flatten()
}

/// A class-27 plane that stores its origin first, then one byte and the
/// stored axis components. Bits 0..=5 of the byte mark the zero components of
/// U and V; bit 6 omits the two chart scales and bit 7 the four limits, which
/// otherwise follow the components in that order.
fn spatial_plane(payload: &[u8]) -> Option<Support> {
    let mut c = Cursor::new(payload);
    let origin = c.vector()?;
    let mask = c.byte()?;
    let mut axes = [0.; 6];
    for (i, value) in axes.iter_mut().enumerate() {
        if mask & (1 << i) == 0 {
            *value = c.number()?;
        }
    }
    let scale = if mask & 0x40 == 0 {
        [c.number()?, c.number()?]
    } else {
        [1.; 2]
    };
    let limits = if mask & 0x80 == 0 {
        Some([c.number()?, c.number()?, c.number()?, c.number()?])
    } else {
        None
    };
    c.done()
        .then(|| {
            plane_frame(
                origin,
                [axes[0], axes[1], axes[2]],
                [axes[3], axes[4], axes[5]],
                scale,
                limits,
            )
        })
        .flatten()
}

/// A class-28 cylinder: origin, a zero mask of the six components of two
/// radial directions, the stored components, the radius and four limits. The
/// axis is the cross product of the radial directions. The terminal selects
/// the chart: azimuth is `U·turn/radius` and the axial coordinate `V·axial`,
/// with both factors one unless the terminal stores them.
fn cylinder_record(payload: &[u8]) -> Option<Support> {
    let mut c = Cursor::new(payload);
    let origin = c.vector()?;
    let mask = c.byte()?;
    if mask > 0x3f {
        return None;
    }
    let mut axes = [0.; 6];
    for (i, value) in axes.iter_mut().enumerate() {
        if mask & (1 << i) == 0 {
            *value = c.number()?;
        }
    }
    let x = [axes[0], axes[1], axes[2]];
    let y = [axes[3], axes[4], axes[5]];
    let frame = Frame3 {
        origin,
        x_axis: x,
        y_axis: y,
        z_axis: cross(x, y),
    };
    let radius = c.number()?;
    let limits = [c.number()?, c.number()?, c.number()?, c.number()?];
    let tail = payload.get(c.p..)?;
    let number = |at: usize| {
        tail.get(at..at + 8)
            .and_then(|b| b.try_into().ok())
            .map(f64::from_le_bytes)
    };
    let (turn, axial) = match (tail.len(), *tail.first()?) {
        (1, 7) | (9, 3) => (1., 1.),
        (9, 6) => (number(1)?, 1.),
        (17, 4) | (25, 0) => (number(1)?, number(9)?),
        _ => return None,
    };
    let scale = [turn / radius, axial];
    (frame.is_valid()
        && radius > 0.
        && limits[0] < limits[1]
        && limits[2] < limits[3]
        && scale.iter().all(|s| s.is_finite() && *s > 0.))
    .then_some((
        SurfaceGeometry::Cylinder { frame, radius },
        (scale, [0.; 2]),
        Some(limits),
    ))
}

/// A stored frame can be left-handed. The same surface has a right-handed
/// frame with the second axis reversed, in which its azimuth runs the other
/// way. Returns that frame and the sign of the azimuth.
fn handed(frame: Frame3) -> Option<(Frame3, f64)> {
    if frame.is_valid() {
        return Some((frame, 1.));
    }
    let mirrored = Frame3 {
        y_axis: crate::geometry::scale(frame.y_axis, -1.),
        ..frame
    };
    mirrored.is_valid().then_some((mirrored, -1.))
}

/// A class-29 cone: origin, three axes, the angle between the surface and
/// the plane normal to the axis, the radius at the origin, an angular and an
/// axial interval, the length that measures the azimuth in programs, and the
/// angular window, one turn centred on the interval. The neutral chart has
/// its origin at the apex. The interval may start at the apex itself, where
/// rounding can leave it a few units in the last place beyond.
fn cone_record(payload: &[u8]) -> Option<Support> {
    if payload.len() != 184 {
        return None;
    }
    let mut c = Cursor::new(payload);
    let origin = c.vector()?;
    let (mut frame, sign) = handed(Frame3 {
        origin,
        x_axis: c.vector()?,
        y_axis: c.vector()?,
        z_axis: c.vector()?,
    })?;
    let angle = c.number()?;
    let radius = c.number()?;
    let bounds = [c.number()?, c.number()?, c.number()?, c.number()?];
    let length = c.number()?;
    if radius < 0. || length <= 0. || c.number()? != 1. || c.number()? != 0. {
        return None;
    }
    let window = [c.number()?, c.number()?];
    if !angular_domain([bounds[0], bounds[1]], window)
        || !(0. ..std::f64::consts::FRAC_PI_2).contains(&angle)
        || angle == 0.
        || bounds[0] >= bounds[1]
        || bounds[2] >= bounds[3]
    {
        return None;
    }
    let shift = radius / angle.cos();
    if !shift.is_finite() || bounds[2] + shift < -1e-9 * shift.max(1.) {
        return None;
    }
    frame.origin = sub(
        origin,
        crate::geometry::scale(frame.z_axis, shift * angle.sin()),
    );
    Some((
        SurfaceGeometry::Cone {
            frame,
            half_angle: std::f64::consts::FRAC_PI_2 - angle,
        },
        ([sign / length, 1.], [0., shift]),
        Some([bounds[0] * length, bounds[1] * length, bounds[2], bounds[3]]),
    ))
}

/// A class-2b torus: origin, three axes, both radii, each angular interval
/// with its window, and the two lengths that measure the angles in programs.
/// A torus whose tube crosses its axis keeps the outer part of the tube only,
/// so its minor window is narrower than a turn.
fn torus_record(payload: &[u8]) -> Option<Support> {
    if payload.len() != 200 {
        return None;
    }
    let mut c = Cursor::new(payload);
    let (frame, sign) = handed(Frame3 {
        origin: c.vector()?,
        x_axis: c.vector()?,
        y_axis: c.vector()?,
        z_axis: c.vector()?,
    })?;
    let major_radius = c.number()?;
    let minor_radius = c.number()?;
    let u = [c.number()?, c.number()?];
    let u_window = [c.number()?, c.number()?];
    let v = [c.number()?, c.number()?];
    let v_window = [c.number()?, c.number()?];
    let lengths = [c.number()?, c.number()?];
    let inside = |r: [f64; 2], w: [f64; 2]| {
        r[0] < r[1]
            && r[0] >= w[0] - 1e-12
            && r[1] <= w[1] + 1e-12
            && w[1] - w[0] <= std::f64::consts::TAU + 1e-10
    };
    (c.number()? == 0.
        && c.done()
        && major_radius > 0.
        && minor_radius > 0.
        && lengths.iter().all(|l| *l > 0.)
        && inside(u, u_window)
        && inside(v, v_window))
    .then_some((
        SurfaceGeometry::Torus {
            frame,
            major_radius,
            minor_radius,
        },
        ([sign / lengths[0], 1. / lengths[1]], [0.; 2]),
        Some([
            u[0] * lengths[0],
            u[1] * lengths[0],
            v[0] * lengths[1],
            v[1] * lengths[1],
        ]),
    ))
}

/// Origin and direction of a line in a parameter chart.
type Locus = ([f64; 2], [f64; 2]);

/// The locus of a class-18 line. A constant-coordinate line stores the tuple
/// (coordinate, interval start, interval end) and can omit each field. An
/// omitted coordinate is the lower bound of that coordinate in the parameter
/// rectangle of the support the line is stored on. Where that rectangle has
/// zero strictly inside, some records mean zero instead; nothing read here
/// tells the two apart, so the second locus is returned as well. The interval
/// is not part of the locus, so it is not required.
fn line(payload: &[u8], bounds: Option<[f64; 4]>) -> Option<(Locus, Option<Locus>)> {
    use NativeParameterLineGeometry::*;
    let mut c = Cursor::new(payload);
    parameter_maps::reference(&mut c)?;
    let control = c.byte()?;
    if control < 0x20 && matches!(control % 4, 1 | 2) {
        let mut constant = || {
            let axis = usize::from(control % 4 - 1);
            let locus = |constant: f64| -> Locus {
                if axis == 0 {
                    ([constant, 0.], [0., 1.])
                } else {
                    ([0., constant], [1., 0.])
                }
            };
            let (first, second) = if control & 0x10 == 0 {
                (c.number()?, None)
            } else {
                let bounds = bounds?;
                let (lower, upper) = (bounds[2 * axis], bounds[2 * axis + 1]);
                (lower, (lower < 0. && 0. < upper).then_some(0.))
            };
            for bit in [0x04, 0x08] {
                if control & bit == 0 {
                    c.number()?;
                }
            }
            c.done().then_some((locus(first), second.map(locus)))
        };
        // The low byte of a fixed-width control can look like this form.
        return constant().or_else(|| fixed_line(payload).map(|locus| (locus, None)));
    }
    let locus = match parameter_lines::parse(payload).map(|fields| fields.geometry) {
        Some(Directed {
            origin, direction, ..
        }) => (origin, direction),
        // The omitted sense does not change the locus.
        Some(UndirectedAxis { origin, axis, .. }) => {
            (origin, if axis == 0 { [1., 0.] } else { [0., 1.] })
        }
        Some(ConstantU { .. } | ConstantV { .. }) => return None,
        None => fixed_line(payload)?,
    };
    Some((locus, None))
}

/// The locus of a class-18 line in the fixed-width layout: the reference, a
/// 16-bit control and every value. Control 0 stores an origin, a direction
/// and an interval; 1 and 2 store a constant U or V and an interval. The
/// interval is read and not used.
fn fixed_line(payload: &[u8]) -> Option<Locus> {
    let mut c = Cursor::new(payload);
    parameter_maps::reference(&mut c)?;
    let locus = match c.u16()? {
        0 => {
            let origin = [c.number()?, c.number()?];
            let direction = [c.number()?, c.number()?];
            if direction == [0.; 2] {
                return None;
            }
            (origin, direction)
        }
        1 => ([c.number()?, 0.], [0., 1.]),
        2 => ([0., c.number()?], [1., 0.]),
        _ => return None,
    };
    c.number()?;
    c.number()?;
    c.done().then_some(locus)
}

/// Supports and loop programs of every face of one population, keyed by face
/// ordinal. The record run must hold every display face and edge under its
/// native tag; face, loop and program records are otherwise read leniently.
pub(in crate::topology) fn recover(
    data: &[u8],
    geometry: &GeometryModel,
    boundary: &BoundaryPopulation,
    native: &NativeUvModel,
    b: &mut Budget<'_>,
) -> Result<std::result::Result<BTreeMap<u32, FacePrograms>, String>> {
    let pid = boundary.population_id;
    let faces: BTreeMap<u32, u32> = geometry
        .surfaces
        .iter()
        .filter(|s| s.population_id == pid)
        .map(|s| (s.record_ordinal, s.native_carrier_tag))
        .collect();
    let edges: BTreeSet<u32> = geometry
        .curves
        .iter()
        .filter(|c| c.population_id == pid)
        .map(|c| c.native_allocation_tag)
        .collect();
    // Edge tags of each face in the display boundary. They settle a loop
    // reference whose stored distance fits an edge in either direction.
    let curve_tags: BTreeMap<&str, u32> = geometry
        .curves
        .iter()
        .filter(|c| c.population_id == pid)
        .map(|c| (c.id.as_str(), c.native_allocation_tag))
        .collect();
    let edge_curves: BTreeMap<u32, &str> = boundary
        .edges
        .iter()
        .map(|e| (e.native_ordinal, e.curve.as_str()))
        .collect();
    let mut face_edges = BTreeMap::<u32, BTreeSet<u32>>::new();
    for wire in &boundary.loops {
        for o in &wire.occurrences {
            if let Some(tag) = edge_curves
                .get(&o.edge_ordinal)
                .and_then(|curve| curve_tags.get(curve))
            {
                face_edges
                    .entry(wire.face_ordinal)
                    .or_default()
                    .insert(*tag);
            }
        }
    }
    let mut found = Vec::new();
    for (run, record) in native.runs.iter().enumerate() {
        b.bytes = b.bytes.saturating_add(record.source.length);
        if b.bytes > b.limits.max_topology_bytes {
            return Err(fail(
                Code::TopologyByteLimitExceeded,
                "allocation source bytes",
            ));
        }
        let mut bytes = Vec::new();
        for range in &record.source.file_ranges {
            let raw = range
                .offset
                .checked_add(range.length)
                .and_then(|end| data.get(range.offset as usize..end as usize));
            if let Some(raw) = raw {
                bytes.extend_from_slice(raw);
            }
        }
        if bytes.len() as u64 != record.source.length {
            continue;
        }
        let Some(fs) = registry(&bytes, b)? else {
            continue;
        };
        if faces
            .values()
            .all(|t| fs.get(t).is_some_and(|f| f.class == 0x5f))
            && edges
                .iter()
                .all(|t| fs.get(t).is_some_and(|f| f.class == 0x5e))
        {
            found.push((run as u32, bytes, fs));
        }
    }
    if faces.is_empty() || found.len() != 1 {
        return Ok(Err(format!(
            "{} record runs hold every face and edge",
            found.len()
        )));
    }
    let (run, bytes, fs) = found.remove(0);
    let source = &native.runs[run as usize].source;
    let context = Context {
        bytes: &bytes,
        source,
        fs: &fs,
        carriers: native
            .carriers
            .iter()
            .filter(|c| c.run == run)
            .map(|c| (c.source.logical_offset, c))
            .collect(),
        nurbs: native
            .nurbs_carriers
            .iter()
            .filter(|c| c.run == run)
            .map(|c| (c.source.logical_offset, c))
            .collect(),
        rolling: native
            .rolling_ball_carriers
            .iter()
            .filter(|c| c.run == run)
            .map(|c| (c.source.logical_offset, c))
            .collect(),
        ruled: native
            .ruled_carriers
            .iter()
            .filter(|c| c.run == run)
            .map(|c| (c.source.logical_offset, c))
            .collect(),
        jets: native
            .pcurves
            .iter()
            .filter(|c| c.run == run)
            .map(|c| (c.source.logical_offset, c))
            .collect(),
    };
    let mut result = BTreeMap::new();
    for (ordinal, face_tag) in faces {
        let face = &fs[&face_tag];
        b.work((face.end - face.start) as u64 * 4)?;
        let refs = references(
            &bytes[face.payload..face.end],
            face_tag,
            &fs,
            |i, _, _, f| {
                if i == 0 {
                    is_surface(f)
                } else {
                    f.class == 0x62
                }
            },
        );
        let Some((refs, _)) = refs else {
            result.insert(
                ordinal,
                FacePrograms {
                    support: Err("the face record does not read".into()),
                    offset: 0.,
                    programs: BTreeMap::new(),
                },
            );
            continue;
        };
        let support_tag = refs[0];
        let support = context.support(support_tag, 0);
        let chart = support.as_ref().map_or(([1.; 2], [0.; 2]), |s| s.1);
        let offset = support.as_ref().map_or(0., |s| s.2);
        let bounds = context.bounds(support_tag, 0);
        let mut programs = BTreeMap::<u32, Vec<std::result::Result<Candidates, u8>>>::new();
        for loop_tag in &refs[1..] {
            let Some(lf) = fs.get(loop_tag).filter(|f| f.class == 0x62) else {
                continue;
            };
            b.work((lf.end - lf.start) as u64 * 4)?;
            // Pairs of a program and its edge, then the support once more.
            let own = face_edges.get(&ordinal);
            let pairs = references(&bytes[lf.payload..lf.end], *loop_tag, &fs, |i, n, t, f| {
                if i + 1 == n {
                    t == support_tag
                } else if i % 2 == 1 {
                    f.class == 0x5e && own.is_none_or(|edges| edges.contains(&t))
                } else {
                    matches!(f.class, 0x18..=0x21)
                }
            });
            let Some((pairs, _)) = pairs else {
                continue;
            };
            if pairs.len() % 2 != 1 || pairs.last() != Some(&support_tag) {
                continue;
            }
            b.add(pairs.len())?;
            for pair in pairs[..pairs.len() - 1].chunks_exact(2) {
                if edges.contains(&pair[1]) {
                    b.work(64)?;
                    programs.entry(pair[1]).or_default().push(
                        support
                            .is_ok()
                            .then(|| context.program(pair[0], chart, bounds))
                            .flatten()
                            .ok_or_else(|| fs.get(&pair[0]).map_or(0, |f| f.class)),
                    );
                }
            }
        }
        result.insert(
            ordinal,
            FacePrograms {
                support: support.map(|s| s.0),
                offset,
                programs,
            },
        );
    }
    Ok(Ok(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_4, SQRT_2, TAU};

    fn numbers(values: &[f64]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn plane(payload: &[u8]) -> (Frame3, Chart, Option<[f64; 4]>) {
        match plane_record(payload).expect("the plane reads") {
            (SurfaceGeometry::Plane { frame }, chart, limits) => (frame, chart, limits),
            other => panic!("not a plane: {other:?}"),
        }
    }

    #[test]
    fn packed_plane_elides_zero_and_unit_components() {
        // Origin (0, 0, 5), U = +X, V = +Y, no scales, four limits.
        let mut payload = vec![0xd4, 0xeb];
        payload.extend(numbers(&[5., -1., 2., -3., 4.]));
        let (frame, chart, limits) = plane(&payload);
        assert_eq!(frame.origin, [0., 0., 5.]);
        assert_eq!(frame.x_axis, [1., 0., 0.]);
        assert_eq!(frame.y_axis, [0., 1., 0.]);
        assert_eq!(frame.z_axis, [0., 0., 1.]);
        assert_eq!(chart, ([1.; 2], [0.; 2]));
        assert_eq!(limits, Some([-1., 2., -3., 4.]));

        // The same plane with stored chart scales.
        let mut payload = vec![0x54, 0xeb];
        payload.extend(numbers(&[5., 0.91, 0.91, -1., 2., -3., 4.]));
        let (_, chart, limits) = plane(&payload);
        assert_eq!(chart, ([0.91; 2], [0.; 2]));
        assert_eq!(limits, Some([-1., 2., -3., 4.]));

        // The three-byte header without scales and without limits.
        let mut payload = vec![0x08, 0xeb, 0x1d];
        payload.extend(numbers(&[5.]));
        let (frame, chart, limits) = plane(&payload);
        assert_eq!(frame.y_axis, [0., 1., 0.]);
        assert_eq!(chart, ([1.; 2], [0.; 2]));
        assert_eq!(limits, None);

        // A stored component that leaves the frame skew is not a plane.
        let mut payload = vec![0xd4, 0xe3];
        payload.extend(numbers(&[5., 0.5, -1., 2., -3., 4.]));
        assert!(plane_record(&payload).is_none());
        // Trailing bytes are not ignored.
        let mut payload = vec![0xd4, 0xeb];
        payload.extend(numbers(&[5., -1., 2., -3., 4., 0.]));
        assert!(plane_record(&payload).is_none());
    }

    #[test]
    fn spatial_plane_reads_its_flags_from_the_mask() {
        // U = +X, V = -Y; bit 6 omits the scales and bit 7 the limits.
        let mut payload = numbers(&[1., 2., 3.]);
        payload.push(0xee);
        payload.extend(numbers(&[1., -1.]));
        let (frame, chart, limits) = plane(&payload);
        assert_eq!(frame.origin, [1., 2., 3.]);
        assert_eq!(frame.x_axis, [1., 0., 0.]);
        assert_eq!(frame.y_axis, [0., -1., 0.]);
        assert_eq!(frame.z_axis, [0., 0., -1.]);
        assert_eq!(chart, ([1.; 2], [0.; 2]));
        assert_eq!(limits, None);

        let mut payload = numbers(&[1., 2., 3.]);
        payload.push(0x6e);
        payload.extend(numbers(&[1., -1., -0.001, 40., -508., 508.]));
        assert_eq!(plane(&payload).2, Some([-0.001, 40., -508., 508.]));

        let mut payload = numbers(&[1., 2., 3.]);
        payload.push(0x2e);
        payload.extend(numbers(&[1., -1., 1.05, 1.05, -0.001, 40., -508., 508.]));
        let (_, chart, limits) = plane(&payload);
        assert_eq!(chart, ([1.05; 2], [0.; 2]));
        assert_eq!(limits, Some([-0.001, 40., -508., 508.]));
    }

    #[test]
    fn cylinder_chart_follows_its_terminal() {
        let head = |tail: &[u8]| {
            let mut payload = numbers(&[0., 0., 0.]);
            payload.push(0x2e);
            payload.extend(numbers(&[1., 1., 2.5, 0., 5., -1., 1.]));
            payload.extend(tail);
            payload
        };
        let read = |tail: &[u8]| match cylinder_record(&head(tail)).expect("the cylinder reads") {
            (SurfaceGeometry::Cylinder { frame, radius }, chart, limits) => {
                assert_eq!(frame.z_axis, [0., 0., 1.]);
                assert_eq!(radius, 2.5);
                assert_eq!(limits, Some([0., 5., -1., 1.]));
                chart.0
            }
            other => panic!("not a cylinder: {other:?}"),
        };
        assert_eq!(read(&[7]), [1. / 2.5, 1.]);
        let mut tail = vec![3];
        tail.extend(numbers(&[-5.]));
        assert_eq!(read(&tail), [1. / 2.5, 1.]);
        let mut tail = vec![6];
        tail.extend(numbers(&[2.]));
        assert_eq!(read(&tail), [2. / 2.5, 1.]);
        let mut tail = vec![4];
        tail.extend(numbers(&[1.25, 0.91]));
        assert_eq!(read(&tail), [1.25 / 2.5, 0.91]);
        let mut tail = vec![0];
        tail.extend(numbers(&[1.25, 0.91, 3.]));
        assert_eq!(read(&tail), [1.25 / 2.5, 0.91]);
        assert!(cylinder_record(&head(&[5])).is_none());
    }

    #[test]
    fn cone_may_start_at_its_apex() {
        let shift = 1. / FRAC_PI_4.cos();
        // The angular window is one turn centred on the interval.
        let record = |lower: f64| {
            numbers(&[
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                1.,
                FRAC_PI_4,
                1.,
                0.,
                1.,
                lower,
                3.,
                2.,
                1.,
                0.,
                0.5 - TAU / 2.,
                0.5 + TAU / 2.,
            ])
        };
        // One unit in the last place beyond the apex is the apex.
        let (geometry, chart, limits) =
            cone_record(&record(-shift * (1. + f64::EPSILON))).expect("the cone reads");
        let SurfaceGeometry::Cone { frame, half_angle } = geometry else {
            panic!("not a cone");
        };
        assert!((frame.origin[2] + 1.).abs() < 1e-15);
        assert!((half_angle - FRAC_PI_4).abs() < 1e-15);
        assert_eq!(chart.0, [0.5, 1.]);
        assert!((chart.1[1] - SQRT_2).abs() < 1e-15);
        // Angular bounds are returned in the units of the programs.
        assert_eq!(limits.map(|l| [l[0], l[1]]), Some([0., 2.]));
        assert!(cone_record(&record(-2.)).is_none());
    }

    #[test]
    fn left_handed_cone_reverses_its_azimuth() {
        let record = numbers(&[
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            -1.,
            FRAC_PI_4,
            0.,
            -0.5,
            TAU - 0.5,
            0.,
            4.,
            2.,
            1.,
            0.,
            -0.5,
            TAU - 0.5,
        ]);
        let (geometry, chart, _) = cone_record(&record).expect("the cone reads");
        let SurfaceGeometry::Cone { frame, .. } = geometry else {
            panic!("not a cone");
        };
        assert_eq!(frame.y_axis, [0., -1., 0.]);
        assert_eq!(frame.z_axis, [0., 0., -1.]);
        assert_eq!(chart, ([-0.5, 1.], [0., 0.]));
    }

    #[test]
    fn spindle_torus_keeps_a_narrow_minor_window() {
        let window = (-1f64 / 3.).acos();
        let record = |v_window: [f64; 2]| {
            numbers(&[
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                1.,
                1.,
                3.,
                0.5,
                1.5,
                0.,
                TAU,
                0.1,
                1.5,
                v_window[0],
                v_window[1],
                1.,
                3.,
                0.,
            ])
        };
        let (geometry, chart, limits) =
            torus_record(&record([-window, window])).expect("the torus reads");
        assert!(matches!(
            geometry,
            SurfaceGeometry::Torus { major_radius, minor_radius, .. } if major_radius == 1. && minor_radius == 3.
        ));
        assert_eq!(chart.0, [1., 1. / 3.]);
        let limits = limits.expect("limits");
        assert_eq!([limits[0], limits[1]], [0.5, 1.5]);
        assert!((limits[2] - 0.3).abs() < 1e-15 && (limits[3] - 4.5).abs() < 1e-15);
        // The interval must lie inside its window.
        assert!(torus_record(&record([0.2, window])).is_none());
    }

    #[test]
    fn fixed_width_rolling_ball_reads_both_knot_markers() {
        // A quarter arc of radius 2 about the line through (0, 0, t).
        let row = |t: f64| [2., 0., t, 0., 2., t, 0., 0., t, std::f64::consts::FRAC_PI_2];
        let slope = [0., 0., 1., 0., 0., 1., 0., 0., 1., 0.];
        let record = |marker: &[u8]| {
            let mut payload = Vec::new();
            for word in [2u32, 5, 2] {
                payload.extend(word.to_le_bytes());
            }
            payload.extend(marker);
            payload.extend(numbers(&[0., 3.]));
            payload.push(1);
            for rows in [[row(0.), row(3.)], [slope, slope], [[0.; 10], [0.; 10]]] {
                for values in rows {
                    payload.extend(numbers(&values));
                }
            }
            payload.extend(numbers(&[0., 3., 0., 2., 2.]));
            payload.extend(1u32.to_le_bytes());
            payload.extend(numbers(&[0., 2.]));
            payload.extend([1, 0, 0]);
            payload
        };
        for marker in [&[4u8][..], &[0, 0xff, 0xff, 0xff, 0xff][..]] {
            let (surface, limits) = fixed_rolling(&record(marker)).expect("the surface reads");
            assert_eq!(surface.knots, [0., 3.]);
            assert_eq!(limits, [0., 3., 0., 2.]);
            let middle = surface.evaluate([1.5, 0.5]).expect("a point");
            let expected = [2f64.sqrt(), 2f64.sqrt(), 1.5];
            assert!((0..3).all(|i| (middle[i] - expected[i]).abs() < 1e-12));
        }
        assert!(fixed_rolling(&record(&[5])).is_none());
        let mut truncated = record(&[4]);
        truncated.pop();
        assert!(fixed_rolling(&truncated).is_none());
    }

    #[test]
    fn omitted_line_coordinate_is_the_lower_bound_of_its_support_or_zero() {
        let one = |locus| Some((locus, None));
        let bounds = Some([2., 9., -1.27, 1.27]);
        // Everything omitted: the lower bound of the rectangle of the support.
        assert_eq!(line(&[0x05, 0x1d], bounds), one(([2., 0.], [0., 1.])));
        // With zero strictly inside the rectangle, zero is the other reading.
        assert_eq!(
            line(&[0x05, 0x1e], bounds),
            Some((([0., -1.27], [1., 0.]), Some(([0., 0.], [1., 0.]))))
        );
        let from_zero = Some([-9., -2., 0., 3.]);
        assert_eq!(line(&[0x05, 0x1d], from_zero), one(([-9., 0.], [0., 1.])));
        assert_eq!(line(&[0x05, 0x1e], from_zero), one(([0., 0.], [1., 0.])));
        // Without a parameter rectangle the locus is not known.
        assert_eq!(line(&[0x05, 0x1d], None), None);
        // A stored coordinate does not need the rectangle; its interval is not read as the coordinate.
        let mut payload = vec![0x05, 0x0e];
        payload.extend(numbers(&[1.27]));
        assert_eq!(line(&payload, None), one(([0., 1.27], [1., 0.])));
        let mut payload = vec![0x05, 0x11];
        payload.extend(numbers(&[-49., 49.]));
        assert_eq!(line(&payload, bounds), one(([2., 0.], [0., 1.])));
        // Trailing bytes are not a line.
        let mut payload = vec![0x05, 0x1d];
        payload.extend(numbers(&[0.]));
        assert_eq!(line(&payload, bounds), None);
        // The fixed-width layout: a 16-bit control, the coordinate and its
        // interval, which may run either way.
        let mut payload = vec![0x05, 0x02, 0x00];
        payload.extend(numbers(&[7.5, 4., -1.]));
        assert_eq!(line(&payload, None), one(([0., 7.5], [1., 0.])));
        let mut payload = vec![0x05, 0x00, 0x00];
        payload.extend(numbers(&[1., 2., 0.6, 0.8, 0., 5.]));
        assert_eq!(line(&payload, None), one(([1., 2.], [0.6, 0.8])));
    }
}
