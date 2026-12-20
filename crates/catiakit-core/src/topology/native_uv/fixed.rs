//! Vertex-first edge records with fixed-width curve-point coordinates.
//! The map is a child of both endpoint records, not the first edge reference.
use super::*;

#[cfg(test)]
#[path = "fixed_tests.rs"]
mod tests;

fn reference(c: &mut Cursor<'_>, owner: u32) -> Option<u32> {
    use NativeAllocationEncoding::*;
    let r = parameter_maps::reference(c)?;
    match r.encoding {
        OwnedChild | ExplicitU8 | ExplicitU16 => owner.checked_add(r.value)?.checked_add(1),
        BackwardDistance | WidthCoded => owner.checked_sub(r.value),
        Selector2 => None,
    }
    .filter(|v| *v != 0)
}

pub(super) struct Factory<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) frames: &'a BTreeMap<u32, Frame>,
    pub(super) source: &'a StreamSpan,
    pub(super) jets: &'a BTreeMap<u64, &'a NativePcurve>,
    pub(super) maps: &'a BTreeMap<u64, &'a NativeParameterMap>,
}

pub(super) struct Selection {
    pub(super) map: String,
    pub(super) operand: u8,
    pub(super) trim: NativeFixedTrim,
    pub(super) range: [f64; 2],
}
/// Endpoint evidence in the vertex-first layout. The two rows are in
/// native edge order. Each column of `stored_parameters` belongs to the
/// corresponding map operand. An absent coordinate stays absent even when a
/// map or a checked common endpoint gauge supplies the evaluation interval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeFixedTrim {
    pub vertex_tags: [u32; 2],
    pub point_tags: [u32; 2],
    /// Stored vertex-first edge terminal byte. Only 0x21 and 0x22 claim
    /// a direction in the first operand's coordinate system.
    pub control: u8,
    pub map_parameters: [f64; 2],
    pub stored_parameters: [[Option<f64>; 2]; 2],
    pub parameters: [f64; 2],
}

impl NativeFixedTrim {
    pub(super) fn same_endpoints(&self, other: &Self) -> bool {
        self.vertex_tags == other.vertex_tags
            && self.point_tags == other.point_tags
            && self.control == other.control
            && self.map_parameters == other.map_parameters
            && self.stored_parameters == other.stored_parameters
    }

    fn valid_interval(&self) -> bool {
        let [a, z] = self.parameters;
        let [lo, hi] = self.map_parameters;
        a != z
            && (z - a).is_finite()
            && lo != hi
            && (hi - lo).is_finite()
            && match self.control {
                0x21 => lo < hi,
                0x22 => lo > hi,
                1 => true,
                _ => false,
            }
    }
}

pub(super) fn edge_payload(bytes: &[u8], tag: u32) -> Option<([u32; 4], u8)> {
    let mut c = Cursor::new(bytes);
    let refs = [
        reference(&mut c, tag)?,
        reference(&mut c, tag)?,
        reference(&mut c, tag)?,
        reference(&mut c, tag)?,
    ];
    let control = c.byte()?;
    (matches!(control, 1 | 0x21 | 0x22) && c.done() && refs[2] != refs[3])
        .then_some((refs, control))
}

fn close(a: f64, z: f64) -> bool {
    a.is_finite()
        && z.is_finite()
        && (a - z).abs() <= 64. * f64::EPSILON * a.abs().max(z.abs()).max(1.)
}

#[derive(Clone, Copy)]
struct Coordinate {
    literal: f64,
    span: u32,
}

impl Coordinate {
    fn read(c: &mut Cursor<'_>) -> Option<Self> {
        let literal = c.number()?;
        let span = c.u32()?;
        (span > 0).then_some(Self { literal, span })
    }
    fn parameter(self, jet: Option<&UvJet>) -> Option<f64> {
        let Some(jet) = jet else {
            return (self.span == 1).then_some(self.literal);
        };
        let j = self.span.checked_sub(1)? as usize;
        let first = *jet.knots.get(j)?;
        let last = *jet.knots.get(j + 1)?;
        let value = first + self.literal;
        (value.is_finite() && value >= first && value <= last).then_some(value)
    }
}

struct Point {
    tag: u32,
    map: u32,
    references: Vec<(u32, Coordinate)>,
    coordinate: Coordinate,
}

impl<'a> Factory<'a> {
    fn payload(&self, tag: u32, class: u8) -> Option<Cursor<'a>> {
        let f = self.frames.get(&tag)?;
        (f.class == class && f.flag == 3).then(|| Cursor::new(&self.bytes[f.payload..f.end]))
    }

    fn point(&self, tag: u32) -> Option<Point> {
        let mut c = self.payload(tag, 6)?;
        let count = c.byte()?;
        if !matches!(count, 0x82 | 0x83) {
            return None;
        }
        let map = reference(&mut c, tag)?;
        let refs = (1..count - 128)
            .map(|_| reference(&mut c, tag))
            .collect::<Option<Vec<_>>>()?;
        let coordinate = Coordinate::read(&mut c)?;
        let references = refs
            .into_iter()
            .map(|id| Some((id, Coordinate::read(&mut c)?)))
            .collect::<Option<Vec<_>>>()?;
        c.done().then_some(Point {
            tag,
            map,
            references,
            coordinate,
        })
    }

    fn endpoints(&self, tag: u32) -> Option<([u32; 2], [Point; 2], u8)> {
        let ([a, z, p, q], control) = edge_payload(self.payload(tag, 0x5e)?.bytes, tag)?;
        let points = [self.point(p)?, self.point(q)?];
        let map = points[0].map;
        let f = self.frames.get(&map)?;
        (map == points[1].map && f.flag == 3 && matches!(f.class, 0x23..=0x25)).then_some((
            [a, z],
            points,
            control,
        ))
    }

    pub(super) fn edge(&self, tag: u32) -> Option<[u32; 3]> {
        let ([a, z], points, _) = self.endpoints(tag)?;
        Some([points[0].map, a, z])
    }

    pub(super) fn surface(&self, tag: u32) -> Option<&'a Frame> {
        let f = self.frames.get(&tag)?;
        if f.flag != 3 {
            return None;
        }
        if f.class != 0x2e {
            return Some(f);
        }
        let mut c = self.payload(tag, 0x2e)?;
        let target = reference(&mut c, tag)?;
        let tensor = self.frames.get(&target)?;
        (c.done() && tensor.class == 0x34 && tensor.flag == 3 && tensor.family == b'A')
            .then_some(tensor)
    }

    fn wrapper(&self, tag: u32) -> Option<(u32, [f64; 2])> {
        let mut c = self.payload(tag, 0x24)?;
        if c.byte()? != 0x81 {
            return None;
        }
        let child = reference(&mut c, tag)?;
        if c.byte()? != 0x0f {
            return None;
        }
        let range = [c.number()?, c.number()?];
        (c.done() && range[0] < range[1] && (range[1] - range[0]).is_finite())
            .then_some((child, range))
    }

    /// Only unwrap a single program whose full interval is repeated. In
    /// particular do not follow an arbitrary chain of historical objects.
    fn program(&self, tag: u32) -> Option<u32> {
        let f = self.frames.get(&tag)?;
        if matches!(f.class, 0x18..=0x19 | 0x20) && f.flag == 3 {
            return Some(tag);
        }
        let (line, range) = self.wrapper(tag)?;
        let geometry = self::line(self.payload(line, 0x18)?.bytes)?.geometry;
        geometry
            .range()
            .into_iter()
            .zip(range)
            .all(|(a, z)| close(a, z))
            .then_some(line)
    }

    fn single(&self, edge: u32, program: u32) -> Option<NativeFixedTrim> {
        let (vertex_tags, points, control) = self.endpoints(edge)?;
        let wrapper = points[0].map;
        let (child, [lo, hi]) = self.wrapper(wrapper)?;
        if child != program || self.program(wrapper)? != program {
            return None;
        }
        let mut trim = NativeFixedTrim {
            vertex_tags,
            control,
            point_tags: [points[0].tag, points[1].tag],
            map_parameters: [0.; 2],
            stored_parameters: [[None; 2]; 2],
            parameters: [0.; 2],
        };
        for (i, p) in points.into_iter().enumerate() {
            let [(tag, coordinate)] = p.references.as_slice() else {
                return None;
            };
            let t = p.coordinate.parameter(None)?;
            let value = coordinate.parameter(None)?;
            if *tag != program || !close(t, value) || t < lo || t > hi {
                return None;
            }
            trim.map_parameters[i] = t;
            trim.parameters[i] = value;
            trim.stored_parameters[i][0] = Some(value);
        }
        trim.valid_interval().then_some(trim)
    }

    fn operands(&self, tag: u32) -> Option<[u32; 2]> {
        let f = self.frames.get(&tag)?;
        let mut c = self.payload(tag, f.class)?;
        if c.byte()? != 0x82 {
            return None;
        }
        Some([
            self.program(reference(&mut c, tag)?)?,
            self.program(reference(&mut c, tag)?)?,
        ])
    }

    pub(super) fn select(
        &self,
        edge: u32,
        representation: u32,
        uv: u32,
        orientation: &NativeUvUseOrientation,
    ) -> Option<Selection> {
        let f = self.frames.get(&representation)?;
        let (map, operand, trim) = if self.bytes.get(f.payload) == Some(&0x81) {
            (String::new(), 0, self.single(edge, uv)?)
        } else {
            let map = self
                .maps
                .get(&self.source.logical_offset.checked_add(f.start as u64)?)?;
            if !allocations::matches_hex(&self.bytes[f.start..f.end], &map.raw_frame_hex) {
                return None;
            }
            let programs = self.operands(representation)?;
            if programs[0] == programs[1] {
                return None;
            }
            let operand = programs.iter().position(|&p| p == uv)? as u8;
            let mut jets = [None; 2];
            for (i, tag) in programs.iter().enumerate() {
                let program = self.frames.get(tag)?;
                if program.class == 0x20 {
                    let offset = self
                        .source
                        .logical_offset
                        .checked_add(program.start as u64)?;
                    let jet = self.jets.get(&offset)?;
                    if jet.array_control != 0 {
                        return None;
                    }
                    jets[i] = Some(&jet.jet);
                }
            }
            let trim = self.trim(edge, &map.fields, operand, jets)?;
            (map.id.clone(), operand, trim)
        };
        let [a, z] = trim.parameters;
        ((a < z) == (orientation.uv_forward == orientation.edge_forward)).then_some(Selection {
            map,
            operand,
            trim,
            range: [a.min(z), a.max(z)],
        })
    }

    // A saved pair or a corroborated pair of domain ends can select
    // endpoints. Neither supplies an interpolant or changes the saved sites.
    fn trim(
        &self,
        edge: u32,
        map: &NativeParameterMapFields,
        operand: u8,
        jets: [Option<&UvJet>; 2],
    ) -> Option<NativeFixedTrim> {
        let (vertices, points, control) = self.endpoints(edge)?;
        let tag = points[0].map;
        let mut c = self.payload(tag, self.frames.get(&tag)?.class)?;
        if c.byte()? != 0x82 {
            return None;
        }
        let operands = [reference(&mut c, tag)?, reference(&mut c, tag)?];
        if operands[0] == operands[1] || map.selector_lead != 10 {
            return None;
        }
        let mut trim = NativeFixedTrim {
            vertex_tags: vertices,
            control,
            point_tags: [points[0].tag, points[1].tag],
            parameters: [0.; 2],
            map_parameters: [0.; 2],
            stored_parameters: [[None; 2]; 2],
        };
        for (i, point) in points.into_iter().enumerate() {
            let t = point.coordinate.parameter(jets[0])?;
            if t < map.target_range[0] || t > map.target_range[1] {
                return None;
            }
            trim.map_parameters[i] = t;
            let other = match &map.relation {
                NativeParameterRelation::Unspecified if map.selector == 1 => t,
                NativeParameterRelation::Affine {
                    scale,
                    offset,
                    source_range,
                } if map.selector == 3 => {
                    let v = (t - offset) / scale;
                    if !(v >= source_range[0] || close(v, source_range[0]))
                        || !(v <= source_range[1] || close(v, source_range[1]))
                    {
                        return None;
                    }
                    v
                }
                NativeParameterRelation::Sampled {
                    target_parameters,
                    source_parameters,
                    source_range,
                } if map.selector == 5 => {
                    if let Some(pos) = target_parameters.iter().position(|v| *v == t) {
                        *source_parameters.get(pos)?
                    } else {
                        let end = map.target_range.iter().position(|v| *v == t)?;
                        let pos = if end == 0 {
                            0
                        } else {
                            target_parameters.len().checked_sub(1)?
                        };
                        if !close(*target_parameters.get(pos)?, t)
                            || !close(*source_parameters.get(pos)?, source_range[end])
                        {
                            return None;
                        }
                        source_range[end]
                    }
                }
                _ => return None,
            };
            let predicted = [t, other];
            for (id, coordinate) in point.references {
                let k = operands.iter().position(|v| *v == id)?;
                let v = coordinate.parameter(jets[k])?;
                if !close(v, predicted[k]) || trim.stored_parameters[i][k].replace(v).is_some() {
                    return None;
                }
            }
            let j = usize::from(operand);
            trim.parameters[i] = trim.stored_parameters[i].get(j)?.unwrap_or(predicted[j]);
        }
        trim.valid_interval().then_some(trim)
    }
}

pub(super) fn line(bytes: &[u8]) -> Option<NativeParameterLineFields> {
    let mut c = Cursor::new(bytes);
    let allocation_operand = parameter_maps::reference(&mut c)?;
    let control = u8::try_from(c.u16()?).ok()?;
    let geometry = match control {
        0 => {
            let origin = [c.number()?, c.number()?];
            let direction = [c.number()?, c.number()?];
            if (direction[0].hypot(direction[1]) - 1.).abs() > 1e-12 {
                return None;
            }
            NativeParameterLineGeometry::Directed {
                origin,
                direction,
                range: [c.number()?, c.number()?],
            }
        }
        1 => NativeParameterLineGeometry::ConstantU {
            u: c.number()?,
            range: [c.number()?, c.number()?],
        },
        2 => NativeParameterLineGeometry::ConstantV {
            v: c.number()?,
            range: [c.number()?, c.number()?],
        },
        _ => return None,
    };
    let [a, z] = geometry.range();
    (c.done()
        && a < z
        && (z - a).is_finite()
        && [a, z].into_iter().all(|t| geometry.images_at(t).len() == 1))
    .then_some(NativeParameterLineFields {
        allocation_operand,
        control,
        geometry,
    })
}

pub(super) fn plane(bytes: &[u8]) -> Option<(u32, Frame3)> {
    let mut c = Cursor::new(bytes);
    let origin = c.vector()?;
    let mask = c.byte()?;
    if mask & 0x40 == 0 {
        return None;
    }
    let mut basis = [[0.; 3]; 2];
    for (i, value) in basis.iter_mut().flatten().enumerate() {
        if mask & (1 << i) == 0 {
            *value = c.number()?;
        }
    }
    if mask & 0x80 == 0 && (c.number()? >= c.number()? || c.number()? >= c.number()?) {
        return None;
    }
    let [x_axis, y_axis] = basis;
    let frame = Frame3 {
        origin,
        x_axis,
        y_axis,
        z_axis: cross(x_axis, y_axis),
    };
    (frame.is_valid() && c.done()).then_some((u32::from(mask), frame))
}

/// A full-turn native surface whose meridian is a referenced planar jet.
/// The first parameter is the profile parameter. The second is stored in
/// length units and is divided by the angular scale before rotation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeRevolution {
    pub frame: Frame3,
    pub profile: String,
    pub profile_plane: NativePlaneSupport,
    pub profile_range: [f64; 2],
    pub angular_range: [f64; 2],
    pub angular_scale: f64,
    pub angular_midpoint: f64,
    pub source: StreamSpan,
}

impl NativeRevolution {
    pub(super) fn lift(
        &self,
        [t, w]: [f64; 2],
        native: &NativeUvModel,
    ) -> std::result::Result<Vec3, EvaluationError> {
        if !t.is_finite()
            || !w.is_finite()
            || !self.frame.is_valid()
            || !self.angular_scale.is_finite()
            || self.angular_scale <= 0.
        {
            return Err(EvaluationError::InvalidGeometry);
        }
        if t < self.profile_range[0]
            || t > self.profile_range[1]
            || w < self.angular_range[0]
            || w > self.angular_range[1]
        {
            return Err(EvaluationError::OutsideDomain);
        }
        let p = native
            .pcurves
            .iter()
            .find(|p| p.id == self.profile)
            .ok_or(EvaluationError::UnresolvedGeometry)?;
        let uv = p.jet.evaluate(t)?;
        let plane = &self.profile_plane.frame;
        if !plane.is_valid() {
            return Err(EvaluationError::InvalidGeometry);
        }
        let point = add(
            plane.origin,
            add(scale(plane.x_axis, uv[0]), scale(plane.y_axis, uv[1])),
        );
        let direction = self.frame.z_axis;
        let offset = sub(point, self.frame.origin);
        let axial = scale(direction, dot(offset, direction));
        let radial = sub(offset, axial);
        let (s, c) = (w / self.angular_scale).sin_cos();
        let result = add(
            add(self.frame.origin, axial),
            add(scale(radial, c), scale(cross(direction, radial), s)),
        );
        finite(result)
            .then_some(result)
            .ok_or(EvaluationError::InvalidGeometry)
    }
}

impl Factory<'_> {
    pub(super) fn revolution(&self, tag: u32) -> Option<NativeRevolution> {
        let source = self.source;
        let mut c = self.payload(tag, 0x2d)?;
        let wrapper = reference(&mut c, tag)?;
        let (program, profile_range) = self.wrapper(wrapper)?;
        let mut profile = self.payload(program, 0x20)?;
        let plane_tag = reference(&mut profile, program)?;
        let f = self.frames.get(&program)?;
        let p = self
            .jets
            .get(&source.logical_offset.checked_add(f.start as u64)?)?;
        if p.array_control != 0
            || p.jet.parameter_range != profile_range
            || !allocations::matches_hex(&self.bytes[f.start..f.end], &p.raw_frame_hex)
        {
            return None;
        }
        let pf = self.frames.get(&plane_tag)?;
        let (control, frame) = plane(self.payload(plane_tag, 0x27)?.bytes)?;
        let profile_plane = NativePlaneSupport {
            frame,
            control,
            source: allocations::child(source, pf.start, pf.end)?,
            raw_frame_hex: allocations::hex(&self.bytes[pf.start..pf.end]),
        };
        let frame = Frame3 {
            origin: c.vector()?,
            x_axis: c.vector()?,
            y_axis: c.vector()?,
            z_axis: c.vector()?,
        };
        let angular_range = [c.number()?, c.number()?];
        let offsets = [c.number()?, c.number()?];
        let spans = [c.u32()?, c.u32()?];
        let angular_scale = c.number()?;
        if !frame.is_valid()
            || angular_scale <= 0.
            || c.number()? != 1.
            || c.number()? != 1.
            || c.number()? != 0.
            || c.u32()? != 0
        {
            return None;
        }
        let angular_midpoint = c.number()?;
        let [lo, hi] = angular_range;
        if !c.done()
            || !close((hi - lo) / angular_scale, std::f64::consts::TAU)
            || !close(lo + (hi - lo) * 0.5, angular_midpoint)
        {
            return None;
        }
        for i in 0..2 {
            if spans[i] == 0 {
                return None;
            }
            let t = Coordinate {
                literal: offsets[i],
                span: spans[i],
            }
            .parameter(Some(&p.jet))?;
            if !close(t, profile_range[i]) {
                return None;
            }
        }
        let sf = self.frames.get(&tag)?;
        Some(NativeRevolution {
            frame,
            profile: p.id.clone(),
            profile_plane,
            profile_range,
            angular_range,
            angular_scale,
            angular_midpoint,
            source: allocations::child(source, sf.start, sf.end)?,
        })
    }
}
