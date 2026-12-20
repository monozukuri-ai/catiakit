//! Two half turns about a planar quintic profile. The chart angle is replaced
//! by two rational quarter circles per patch. The profile abscissa is retained.
//! Native length coordinates remain available on the independent source uses.
use super::*;

const FACE: &str = "derived_native_revolution_quintic_patch";
const MERIDIAN: &str = "derived_native_revolution_meridian";
pub(super) const ARC: &str = "derived_native_revolution_circle";

fn close(x: f64, y: f64) -> bool {
    x.is_finite()
        && y.is_finite()
        && (x - y).abs() <= 64. * f64::EPSILON * x.abs().max(y.abs()).max(1.)
}

struct HalfTurn {
    shape: NurbsSurface,
    circle: CurveGeometry,
}

fn half_turn(r: &NativeRevolution, jet: &UvJet, second: bool) -> Option<HalfTurn> {
    if !jet.is_valid()
        || jet.parameter_range != r.profile_range
        || jet.parameter_range != [jet.knots[0], *jet.knots.last()?]
        || !r.frame.is_valid()
        || !r.profile_plane.frame.is_valid()
        || !r.angular_scale.is_finite()
        || r.angular_scale <= 0.
        || !close(
            (r.angular_range[1] - r.angular_range[0]) / r.angular_scale,
            std::f64::consts::TAU,
        )
        || !close(
            (r.angular_midpoint - r.angular_range[0]) / r.angular_scale,
            std::f64::consts::PI,
        )
    {
        return None;
    }
    let plane = &r.profile_plane.frame;
    let axis = r.frame.z_axis;
    let offset = sub(plane.origin, r.frame.origin);
    if distance(offset, scale(axis, dot(axis, offset))) > 1e-12
        || distance(plane.y_axis, axis) > 1e-12
        || distance(plane.x_axis, scale(r.frame.x_axis, -1.)) > 1e-12
    {
        return None;
    }
    let mut profile = Vec::new();
    let mut knots = Vec::new();
    for i in 0..jet.knots.len() - 1 {
        let row = jet.controls(i);
        if i == 0 {
            profile.push(row[0]);
        }
        profile.extend_from_slice(&row[1..]);
        knots.extend(std::iter::repeat_n(
            jet.knots[i],
            if i == 0 { 6 } else { 5 },
        ));
    }
    knots.extend(std::iter::repeat_n(r.profile_range[1], 6));
    // A single pole and a strictly monotone axial coordinate make the two
    // meridians distinct and the interior profile one-to-one.
    if profile.len() > 65536 / 5
        || profile[0][0] != 0.
        || profile[1..].iter().any(|p| p[0] >= 0.)
        || ![-1., 1.]
            .into_iter()
            .any(|sign| profile.windows(2).all(|p| sign * (p[1][1] - p[0][1]) > 0.))
    {
        return None;
    }
    let (s, c) = (r.angular_range[0] / r.angular_scale).sin_cos();
    let x = scale(
        add(scale(r.frame.x_axis, c), scale(r.frame.y_axis, s)),
        if second { -1. } else { 1. },
    );
    let y = cross(axis, x);
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let mut shape = NurbsSurface {
        degrees: [2, 5],
        knots: [vec![0., 0., 0., 1., 1., 2., 2., 2.], knots],
        control_counts: [5, profile.len()],
        control_points: Vec::with_capacity(5 * profile.len()),
        weights: Vec::with_capacity(5 * profile.len()),
    };
    for (d, w) in [
        (x, 1.),
        (add(x, y), h),
        (y, 1.),
        (sub(y, x), h),
        (scale(x, -1.), 1.),
    ] {
        for &[u, v] in &profile {
            let center = add(plane.origin, scale(axis, v));
            shape.control_points.push(add(center, scale(d, -u)));
            shape.weights.push(w);
        }
    }
    let &[u, v] = profile.last()?;
    let frame = Frame3 {
        origin: add(plane.origin, scale(axis, v)),
        x_axis: r.frame.x_axis,
        y_axis: r.frame.y_axis,
        z_axis: axis,
    };
    let circle = CurveGeometry::Circle { frame, radius: -u };
    shape.is_valid().then_some(HalfTurn { shape, circle })
}

struct Patch {
    surface: SurfaceGeometry,
    evidence: Vec<StreamSpan>,
}
struct Section {
    curve: CurveGeometry,
    interval: [f64; 2],
    evidence: Vec<StreamSpan>,
}
#[derive(Default)]
struct Plan {
    faces: BTreeMap<u32, Patch>,
    edges: BTreeMap<u32, Section>,
}

fn plan(
    uses: &[&NativeBoundUvUse],
    native: &NativeUvModel,
    contacts: &BTreeMap<u32, Vec<&NativeBoundUvUse>>,
    profile: &NativePcurve,
) -> Option<Plan> {
    if uses.len() != 8 {
        return None;
    }
    let NativeBoundSupport::Revolution { surface: r } = &uses[0].support else {
        return None;
    };
    if uses
        .iter()
        .any(|u| u.support != uses[0].support || u.fixed_trim.is_none())
    {
        return None;
    }
    let mut faces = BTreeMap::<u32, Vec<_>>::new();
    for &u in uses {
        faces.entry(u.face_ordinal).or_default().push(u)
    }
    if faces.len() != 2 {
        return None;
    }
    let mut result = Plan::default();
    let mut halves = [false; 2];
    let mut shared = BTreeSet::new();
    for (face, mut group) in faces {
        if group.len() != 4 || group.iter().any(|u| u.loop_tag != group[0].loop_tag) {
            return None;
        }
        group.sort_by_key(|u| u.loop_slot);
        let mut meridians = Vec::new();
        let mut arcs = Vec::new();
        for u in &group {
            let NativeBoundUvGeometry::Line { fields } = &u.geometry else {
                return None;
            };
            let trim = u.fixed_trim.as_ref()?;
            match fields.geometry {
                NativeParameterLineGeometry::ConstantV { v, .. }
                    if trim.parameters == r.profile_range =>
                {
                    meridians.push((v, *u))
                }
                NativeParameterLineGeometry::ConstantU { u: t, .. }
                    if t == r.profile_range[1] && trim.parameters[0] < trim.parameters[1] =>
                {
                    arcs.push(*u)
                }
                _ => return None,
            }
        }
        if meridians.len() != 2 || arcs.len() != 2 {
            return None;
        }
        meridians.sort_by(|a, z| a.0.total_cmp(&z.0));
        arcs.sort_by(|a, z| a.parameter_range[0].total_cmp(&z.parameter_range[0]));
        let second = close(meridians[0].0, r.angular_midpoint);
        if std::mem::replace(&mut halves[usize::from(second)], true) {
            return None;
        }
        let [l, h] = if second {
            [r.angular_midpoint, r.angular_range[1]]
        } else {
            [r.angular_range[0], r.angular_midpoint]
        };
        if !close(meridians[0].0, l)
            || !close(meridians[1].0, h)
            || !close(arcs[0].parameter_range[0], l)
            || !close(arcs[1].parameter_range[1], h)
            || !close(arcs[0].parameter_range[1], arcs[1].parameter_range[0])
        {
            return None;
        }
        let half = half_turn(r, &profile.jet, second)?;
        for (i, (_, u)) in meridians.into_iter().enumerate() {
            let [a, z] = contacts.get(&u.edge_ordinal)?.as_slice() else {
                return None;
            };
            if a.face_ordinal == z.face_ordinal || a.support_tag != z.support_tag {
                return None;
            }
            let curve = CurveGeometry::Nurbs {
                curve: half.shape.isocurve(0, 2. * i as f64).ok()?,
            };
            if let Some(other) = result.edges.get_mut(&u.edge_ordinal) {
                if other.curve != curve
                    || other.interval != r.profile_range
                    || !shared.insert(u.edge_ordinal)
                {
                    return None;
                }
                other.evidence.push(u.uv_source.clone());
            } else {
                result.edges.insert(
                    u.edge_ordinal,
                    Section {
                        curve,
                        interval: r.profile_range,
                        evidence: vec![
                            profile.source.clone(),
                            r.source.clone(),
                            u.uv_source.clone(),
                        ],
                    },
                );
            }
        }
        for u in arcs {
            let [a, z] = contacts.get(&u.edge_ordinal)?.as_slice() else {
                return None;
            };
            let other = if a.face_ordinal == face { *z } else { *a };
            let NativeBoundSupport::Analytic { carrier } = &other.support else {
                return None;
            };
            let carrier = native.carriers.iter().find(|c| c.id == *carrier)?;
            let SurfaceGeometry::Cylinder { frame, radius } = &carrier.geometry else {
                return None;
            };
            let CurveGeometry::Circle {
                frame: circle,
                radius: rim,
            } = &half.circle
            else {
                return None;
            };
            let d = sub(circle.origin, frame.origin);
            if !close(*radius, *rim)
                || !close(dot(frame.z_axis, circle.z_axis).abs(), 1.)
                || distance(d, scale(frame.z_axis, dot(d, frame.z_axis))) > 1e-9
                || u.map_operand != 0
                || other.map_operand != 1
                || u.parameter_map != other.parameter_map
                || !native.parameter_maps.iter().any(|m| {
                    m.id == u.parameter_map
                        && matches!(m.fields.relation, NativeParameterRelation::Affine { .. })
                })
                || !matches!(&other.geometry,NativeBoundUvGeometry::Line {fields} if matches!(fields.geometry,NativeParameterLineGeometry::ConstantV {..}))
            {
                return None;
            }
            let other_range = other.fixed_trim.as_ref()?.parameters;
            // Both analytic traces have constant angular speed. Check the
            // source intervals as well as the 3D images to exclude extra turns.
            let interval = u.parameter_range.map(|v| v / r.angular_scale);
            if !close(
                interval[1] - interval[0],
                (other_range[1] - other_range[0]).abs() / radius,
            ) {
                return None;
            }
            for j in 0..=4 {
                let q = j as f64 / 4.;
                let point = half.circle.evaluate(interval_parameter(interval, q)).ok()?;
                if distance(
                    point,
                    u.lift(interval_parameter(u.parameter_range, q), native)
                        .ok()?,
                ) > 1e-8
                    || distance(
                        point,
                        other
                            .lift(interval_parameter(other_range, q), native)
                            .ok()?,
                    ) > 1e-8
                {
                    return None;
                }
            }
            if result
                .edges
                .insert(
                    u.edge_ordinal,
                    Section {
                        curve: half.circle.clone(),
                        interval,
                        evidence: vec![
                            r.source.clone(),
                            u.uv_source.clone(),
                            other.uv_source.clone(),
                            carrier.source.clone(),
                        ],
                    },
                )
                .is_some()
            {
                return None;
            }
        }
        result.faces.insert(
            face,
            Patch {
                surface: SurfaceGeometry::Nurbs {
                    surface: half.shape,
                },
                evidence: vec![
                    group[0].face_source.clone(),
                    group[0].loop_source.clone(),
                    r.source.clone(),
                    profile.source.clone(),
                    r.profile_plane.source.clone(),
                ],
            },
        );
    }
    (shared.len() == 2 && result.edges.len() == 6).then_some(result)
}

fn plans(
    binding: &NativeBoundaryUv,
    boundary: &BoundaryPopulation,
    native: &NativeUvModel,
    b: &mut Budget<'_>,
) -> Result<Vec<Plan>> {
    if binding.revision != 4 {
        return Ok(vec![]);
    }
    b.work((binding.uses.len() + boundary.loops.len()) as u64 * 4)?;
    b.add(binding.uses.len() * 2 + boundary.loops.len())?;
    let mut supports = BTreeMap::<u32, Vec<_>>::new();
    let mut contacts = BTreeMap::<u32, Vec<_>>::new();
    for u in &binding.uses {
        contacts.entry(u.edge_ordinal).or_default().push(u);
        if matches!(u.support, NativeBoundSupport::Revolution { .. }) {
            supports.entry(u.support_tag).or_default().push(u)
        }
    }
    let mut result = Vec::new();
    let mut incidence = BTreeMap::<u32, usize>::new();
    for w in &boundary.loops {
        *incidence.entry(w.face_ordinal).or_default() += w.occurrences.len()
    }
    let cost = native_uv::allocations::lift_cost(native);
    for uses in supports.values() {
        if uses.len() != 8
            || uses.iter().any(|u| {
                incidence.get(&u.face_ordinal) != Some(&4)
                    || contacts.get(&u.edge_ordinal).is_none_or(|g| g.len() != 2)
            })
        {
            continue;
        }
        let NativeBoundSupport::Revolution { surface } = &uses[0].support else {
            continue;
        };
        b.work(cost.saturating_mul(80) + 4 * native.parameter_maps.len() as u64)?;
        let Some(profile) = native
            .pcurves
            .iter()
            .find(|p| p.id == surface.profile && p.run == binding.run)
        else {
            continue;
        };
        b.add(192 * profile.jet.knots.len() + 128)?;
        if let Some(value) = plan(uses, native, &contacts, profile) {
            result.push(value)
        }
    }
    Ok(result)
}

fn qualifies(
    plan: &Plan,
    surfaces: &[SurfaceRecord],
    curves: &[CurveRecord],
    wires: &[Wire],
    table: &IndexTable,
    b: &mut Budget<'_>,
) -> Result<bool> {
    for &face in plan.faces.keys() {
        let Some(s) = surfaces.get(face as usize) else {
            return Ok(false);
        };
        if s.record_ordinal != face
            || !matches!(
                s.geometry,
                SurfaceGeometry::Unknown {
                    reason: Code::GeometryCarrierUnsupported
                }
            )
        {
            return Ok(false);
        }
    }
    for (&edge, section) in &plan.edges {
        let Some(c) = curves.get(edge as usize) else {
            return Ok(false);
        };
        if c.record_ordinal != edge
            || c.raw_parameters_hex != "000000"
            || !matches!(c.geometry, CurveGeometry::Unknown { .. })
        {
            return Ok(false);
        }
        let mut count = 0;
        for o in wires
            .iter()
            .flat_map(|w| &w.occurrences)
            .filter(|o| o.edge == edge as usize)
        {
            count += 1;
            match &section.curve {
                CurveGeometry::Nurbs { curve } => {
                    if !native_support_binding::path_matches(
                        curve,
                        section.interval,
                        &o.path,
                        table,
                        o.forward,
                        b,
                    )? {
                        return Ok(false);
                    }
                }
                CurveGeometry::Circle { .. } => {
                    let [a, z] = if o.forward {
                        section.interval
                    } else {
                        [section.interval[1], section.interval[0]]
                    };
                    let (start, sweep) = match circle_path(&section.curve, &o.path, table, b) {
                        Ok(pair) => pair,
                        Err(e) if e.code.is_resource_limit() => return Err(e),
                        _ => return Ok(false),
                    };
                    if delta_angle(a - start).abs() > 1e-6 || (z - a - sweep).abs() > 1e-6 {
                        return Ok(false);
                    }
                }
                _ => return Ok(false),
            }
        }
        if count != 2 {
            return Ok(false);
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recover(
    surfaces: &mut [SurfaceRecord],
    curves: &mut [CurveRecord],
    boundary: &BoundaryPopulation,
    binding: &NativeBoundaryUv,
    native: &NativeUvModel,
    wires: &[Wire],
    table: &IndexTable,
    b: &mut Budget<'_>,
) -> Result<()> {
    for plan in plans(binding, boundary, native, b)? {
        b.work(wires.iter().map(|w| 6 * w.occurrences.len() as u64).sum())?;
        if !qualifies(&plan, surfaces, curves, wires, table, b)? {
            continue;
        }
        for (face, patch) in plan.faces {
            let record = &mut surfaces[face as usize];
            record.geometry = patch.surface;
            record.domains = record.geometry.domains();
            record.parameterization = FACE.into();
            record.evidence.extend(patch.evidence);
        }
        for (edge, section) in plan.edges {
            let record = &mut curves[edge as usize];
            record.geometry = section.curve;
            record.domain = record.geometry.domain();
            record.parameter_interval = Some(section.interval);
            record.parameterization = if matches!(record.geometry, CurveGeometry::Nurbs { .. }) {
                MERIDIAN
            } else {
                ARC
            }
            .into();
            record.evidence.extend(section.evidence);
        }
    }
    Ok(())
}

pub(super) fn claimed(parameterization: &str) -> bool {
    matches!(parameterization, FACE | MERIDIAN | ARC)
}

/// Replay the source construction, including both sides of the seam, even
/// when the serialized model only contains partial analytic evidence.
pub(super) fn validate(
    surfaces: &[SurfaceRecord],
    curves: &[CurveRecord],
    boundary: &BoundaryPopulation,
    binding: &NativeBoundaryUv,
    native: &NativeUvModel,
    b: &mut Budget<'_>,
) -> Result<()> {
    let invalid = || {
        fail(
            Code::TopologyValidationInvalid,
            "native revolution source or interval",
        )
    };
    let pid = binding.population_id;
    let faces: BTreeMap<_, _> = surfaces
        .iter()
        .filter(|s| s.population_id == pid && s.parameterization == FACE)
        .map(|s| (s.record_ordinal, s))
        .collect();
    let edges: BTreeMap<_, _> = curves
        .iter()
        .filter(|c| c.population_id == pid && matches!(c.parameterization.as_str(), MERIDIAN | ARC))
        .map(|c| (c.record_ordinal, c))
        .collect();
    if faces.is_empty() && edges.is_empty() {
        return Ok(());
    }
    let mut checked = (0, 0);
    for plan in plans(binding, boundary, native, b)? {
        if !plan.faces.keys().any(|k| faces.contains_key(k))
            && !plan.edges.keys().any(|k| edges.contains_key(k))
        {
            continue;
        }
        for (index, patch) in plan.faces {
            let s = faces.get(&index).ok_or_else(invalid)?;
            if s.geometry != patch.surface
                || s.domains != s.geometry.domains()
                || !patch.evidence.iter().all(|e| s.evidence.contains(e))
            {
                return Err(invalid());
            }
            checked.0 += 1;
        }
        for (index, section) in plan.edges {
            let c = edges.get(&index).ok_or_else(invalid)?;
            let gauge = if matches!(section.curve, CurveGeometry::Nurbs { .. }) {
                MERIDIAN
            } else {
                ARC
            };
            if c.geometry != section.curve
                || c.raw_parameters_hex != "000000"
                || c.parameterization != gauge
                || c.domain != c.geometry.domain()
                || c.parameter_interval != Some(section.interval)
                || !section.evidence.iter().all(|e| c.evidence.contains(e))
            {
                return Err(invalid());
            }
            checked.1 += 1;
        }
    }
    if checked != (faces.len(), edges.len()) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn example() -> (NativeRevolution, UvJet) {
        let source = StreamSpan {
            stream_id: 0,
            logical_offset: 0,
            length: 1,
            file_ranges: vec![],
        };
        let r = NativeRevolution {
            frame: Frame3::identity(),
            profile: "j".into(),
            profile_plane: NativePlaneSupport {
                control: 0,
                frame: Frame3 {
                    origin: [0., 0., 1.],
                    x_axis: [-1., 0., 0.],
                    y_axis: [0., 0., 1.],
                    z_axis: [0., 1., 0.],
                },
                source: source.clone(),
                raw_frame_hex: "00".into(),
            },
            profile_range: [1., 3.],
            angular_range: [0., 4. * PI],
            angular_scale: 2.,
            angular_midpoint: 2. * PI,
            source,
        };
        let jet = UvJet {
            knots: vec![1., 2., 3.],
            positions: vec![[0., 0.], [-1., 2.], [-2., 4.]],
            first: vec![[-1., 2.]; 3],
            second: vec![[0., 0.]; 3],
            parameter_range: [1., 3.],
        };
        (r, jet)
    }
    #[test]
    fn half_turns_share_meridians_and_a_single_pole() {
        let (r, jet) = example();
        let a = half_turn(&r, &jet, false).unwrap();
        let z = half_turn(&r, &jet, true).unwrap();
        assert_eq!(a.shape.control_counts, [5, 11]);
        for (u, v) in [(0., 2.), (2., 0.)] {
            assert_eq!(
                a.shape.isocurve(0, u).unwrap(),
                z.shape.isocurve(0, v).unwrap()
            );
        }
        for uv in [[0., 1.], [0.3, 1.], [1.7, 1.], [2., 1.]] {
            assert!(distance(a.shape.evaluate(uv).unwrap(), [0., 0., 1.]) < 1e-12);
        }
        for i in 0..=32 {
            let u = i as f64 / 16.;
            let [x, y, h] = a.shape.evaluate([u, 2.5]).unwrap();
            assert!((x.hypot(y) - 1.5).abs() < 1e-12 && y >= 0. && (h - 4.).abs() < 1e-12);
            assert!(distance(z.shape.evaluate([u, 2.5]).unwrap(), [-x, -y, h]) < 1e-12);
        }
        assert!(
            distance(
                a.circle.evaluate(PI / 2.).unwrap(),
                a.shape.evaluate([1., 3.]).unwrap()
            ) < 1e-12
        );
    }

    #[test]
    fn no_extra_pole_fold_or_incomplete_turn() {
        let (r, jet) = example();
        let mut other = jet.clone();
        other.positions[1][0] = 0.;
        assert!(half_turn(&r, &other, false).is_none());
        other = jet.clone();
        other.first[1][1] = -0.1;
        assert!(half_turn(&r, &other, false).is_none());
        let mut bad = r.clone();
        bad.angular_midpoint += 0.05;
        assert!(half_turn(&bad, &jet, false).is_none());
        bad = r.clone();
        bad.angular_scale = 4.;
        assert!(half_turn(&bad, &jet, false).is_none());
        bad = r;
        bad.profile_plane.frame.origin[0] = 0.1;
        assert!(half_turn(&bad, &jet, false).is_none());
    }
}
