//! An allocation-linked support definition is independent of trim admission.
//! An edge on two tensor sides also needs source trims, matching control
//! rows and an ordered membership witness for every indexed path.
use super::*;

const GAUGE: &str = "source_native_allocation_nurbs_support";
const SIDE: &str = "derived_native_shared_nurbs_boundary";

pub(super) fn uses_source_jet(surface: &SurfaceRecord, curve: &CurveRecord) -> bool {
    surface.parameterization == GAUGE && matches!(curve.geometry, CurveGeometry::SurfaceJet { .. })
}

/// Inverting a point close to a tensor corner can select the adjacent side.
/// Use the stored second jet only when the entire edge is in the same gauge
/// as the independently recovered 3D curve. A sampled map cannot qualify here.
pub(super) fn source_jet(
    s: &SurfaceRecord,
    c: &CurveRecord,
    interval: [f64; 2],
    source: Option<(&NativeBoundaryUv, &NativeUvModel)>,
    b: &mut Budget<'_>,
) -> Result<PcurveGeometry> {
    let invalid = || {
        fail(
            Code::TopologyPcurveInvalid,
            "native paired jet or parameter gauge",
        )
    };
    let (binding, native) = source.ok_or_else(invalid)?;
    let CurveGeometry::SurfaceJet {
        surface,
        jet,
        uv_scale,
        uv_offset,
    } = &c.geometry
    else {
        return Err(invalid());
    };
    let SurfaceGeometry::Nurbs { surface: tensor } = &s.geometry else {
        return Err(invalid());
    };
    b.work(
        (binding.uses.len()
            + native.parameter_maps.len()
            + native.pcurves.len() * 2
            + native.carriers.len()
            + native.nurbs_carriers.len()) as u64,
    )?;
    let pair = binding
        .paired_edge(c.native_allocation_tag, native)
        .map_err(|_| invalid())?;
    let a = pair.coordinate_reference();
    let z = pair.second_representation();
    let map = pair.parameter_map();
    let NativeParameterRelation::Affine {
        source_range,
        scale: 1.,
        offset: 0.,
    } = map.fields.relation
    else {
        return Err(invalid());
    };
    let range = map.fields.target_range;
    if binding.revision != 4
        || binding.population_id != c.population_id
        || s.population_id != c.population_id
        || s.parameterization != GAUGE
        || z.face_ordinal != s.record_ordinal
        || z.face_tag != s.native_carrier_tag
        || map.class != 0x23
        || map.fields.selector != 3
        || map.fields.selector_lead != 10
        || source_range != range
        || c.parameter_interval != Some(range)
        || (interval != range && interval != [range[1], range[0]])
        || [a, z].iter().any(|u| {
            u.edge_ordinal != c.record_ordinal
                || u.program_range != range
                || u.fixed_trim.as_ref().map(|t| t.parameters) != Some(range)
        })
    {
        return Err(invalid());
    }
    let (
        NativeBoundSupport::Analytic { carrier: analytic },
        NativeBoundSupport::Nurbs { carrier: nurbs },
    ) = (&a.support, &z.support)
    else {
        return Err(invalid());
    };
    let chart = a.support_chart.as_ref().ok_or_else(invalid)?;
    let saved = |u: &NativeBoundUvUse| {
        let NativeBoundUvGeometry::Jet { pcurve } = &u.geometry else {
            return None;
        };
        native
            .pcurves
            .iter()
            .find(|p| p.run == binding.run && p.id == *pcurve && p.array_control == 0)
    };
    let first = saved(a).ok_or_else(invalid)?;
    let second = saved(z).ok_or_else(invalid)?;
    let other = &second.jet;
    b.add(other.knots.len().saturating_mul(7))?;
    b.work((charts::carrier_records(&s.geometry, &c.geometry) as u64).saturating_mul(4))?;
    if *jet != first.jet
        || jet.knots != other.knots
        || !other.is_valid()
        || *uv_scale != chart.scale
        || *uv_offset != chart.offset
        || z.support_chart.is_some()
        || !native
            .carriers
            .iter()
            .any(|p| p.run == binding.run && p.id == *analytic && p.geometry == **surface)
        || !native
            .nurbs_carriers
            .iter()
            .any(|p| p.run == binding.run && p.id == *nurbs && p.geometry == *tensor)
    {
        return Err(invalid());
    }
    // Pointwise consistency check within every active span. This is not a
    // certificate on the intervening locus or a reconstruction of a fit rule.
    let cost = charts::curve_cost(&c.geometry).saturating_add(charts::inverse_cost(&s.geometry));
    for span in other.knots.windows(2) {
        let limits = [span[0].max(range[0]), span[1].min(range[1])];
        if limits[0] >= limits[1] {
            continue;
        }
        b.work(cost.saturating_mul(9))?;
        for i in 0..=8 {
            let t = interval_parameter(limits, i as f64 / 8.);
            let p = c.geometry.evaluate(t).map_err(|_| invalid())?;
            let q = other
                .evaluate_validated(t)
                .and_then(|uv| tensor.evaluate(uv))
                .map_err(|_| invalid())?;
            if distance(p, q) > 1e-3 {
                return Err(invalid());
            }
        }
    }
    Ok(PcurveGeometry::NativeJet {
        pcurve: second.id.clone(),
        parameter_map: map.id.clone(),
        jet: Box::new(other.clone()),
        parameter_range: interval,
    })
}

fn support<'a>(
    surface: &SurfaceRecord,
    boundary: &BoundaryPopulation,
    binding: &NativeBoundaryUv,
    native: &'a NativeUvModel,
    b: &mut Budget<'_>,
) -> Result<Option<(&'a NativeNurbsCarrier, StreamSpan)>> {
    b.work((binding.uses.len() + boundary.loops.len()) as u64)?;
    let uses: Vec<_> = binding
        .uses
        .iter()
        .filter(|u| u.face_ordinal == surface.record_ordinal)
        .collect();
    b.add(uses.len())?;
    let Some(&first) = uses.first() else {
        return Ok(None);
    };
    let NativeBoundSupport::Nurbs { carrier } = &first.support else {
        return Ok(None);
    };
    if uses.iter().any(|u| {
        u.face_tag != surface.native_carrier_tag
            || u.support_tag != first.support_tag
            || u.support != first.support
            || u.face_source != first.face_source
    }) {
        return Ok(None);
    }
    let mut expected = BTreeMap::<u32, usize>::new();
    for wire in boundary
        .loops
        .iter()
        .filter(|w| w.face_ordinal == surface.record_ordinal)
    {
        b.work(wire.occurrences.len() as u64)?;
        for o in &wire.occurrences {
            *expected.entry(o.edge_ordinal).or_default() += 1;
        }
    }
    b.add(expected.len())?;
    for u in uses {
        let Some(n) = expected.get_mut(&u.edge_ordinal) else {
            return Ok(None);
        };
        if *n == 0 {
            return Ok(None);
        }
        *n -= 1;
    }
    if expected.values().any(|&n| n != 0) {
        return Ok(None);
    }
    b.work(native.nurbs_carriers.len() as u64)?;
    let mut carriers = native
        .nurbs_carriers
        .iter()
        .filter(|n| &n.id == carrier && n.run == binding.run);
    let Some(n) = carriers.next() else {
        return Ok(None);
    };
    if carriers.next().is_some() {
        return Ok(None);
    }
    Ok(Some((n, first.face_source.clone())))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn refine(
    data: &[u8],
    geometry: &GeometryModel,
    surfaces: &mut [SurfaceRecord],
    boundary: &BoundaryPopulation,
    native: Option<&NativeUvModel>,
    b: &mut Budget<'_>,
) -> Result<()> {
    let Some(native) = native else { return Ok(()) };
    if !surfaces
        .iter()
        .any(|s| matches!(s.geometry, SurfaceGeometry::Unknown { .. }))
    {
        return Ok(());
    }
    let Some(binding) =
        native_uv::allocations::recover_boundary(data, geometry, boundary, native, b)?
    else {
        return Ok(());
    };
    refine_supports(surfaces, boundary, &binding, native, b)
}

fn refine_supports(
    surfaces: &mut [SurfaceRecord],
    boundary: &BoundaryPopulation,
    binding: &NativeBoundaryUv,
    native: &NativeUvModel,
    b: &mut Budget<'_>,
) -> Result<()> {
    for s in surfaces.iter_mut().filter(|s| {
        matches!(
            s.geometry,
            SurfaceGeometry::Unknown {
                reason: Code::GeometryCarrierUnsupported
            }
        )
    }) {
        let Some((n, face_source)) = support(s, boundary, binding, native, b)? else {
            continue;
        };
        b.add(
            n.geometry.control_points.len() * 2
                + n.geometry.knots.iter().map(Vec::len).sum::<usize>()
                + 3,
        )?;
        s.geometry = SurfaceGeometry::Nurbs {
            surface: n.geometry.clone(),
        };
        s.domains = s.geometry.domains();
        s.parameterization = GAUGE.into();
        s.evidence.extend([
            n.source.clone(),
            face_source,
            binding.factory_source.clone(),
        ]);
    }
    Ok(())
}

struct Side {
    curve: NurbsCurve,
    interval: [f64; 2],
    evidence: Vec<StreamSpan>,
}

fn shared_side(
    record: &CurveRecord,
    surfaces: &[SurfaceRecord],
    binding: &NativeBoundaryUv,
    b: &mut Budget<'_>,
) -> Result<Option<Side>> {
    if binding.revision != 4 || record.raw_parameters_hex != "000000" {
        return Ok(None);
    }
    b.work((binding.uses.len() + 2 * surfaces.len()) as u64)?;
    let mut uses = binding
        .uses
        .iter()
        .filter(|u| u.edge_ordinal == record.record_ordinal);
    let (Some(a), Some(z), None) = (uses.next(), uses.next(), uses.next()) else {
        return Ok(None);
    };
    if a.face_ordinal == z.face_ordinal
        || a.map_operand == z.map_operand
        || a.parameter_map != z.parameter_map
        || a.edge_tag != record.native_allocation_tag
    {
        return Ok(None);
    }
    let mut side: Option<Side> = None;
    for u in [a, z] {
        let (Some(trim), NativeBoundSupport::Nurbs { .. }, NativeBoundUvGeometry::Line { fields }) =
            (&u.fixed_trim, &u.support, &u.geometry)
        else {
            return Ok(None);
        };
        let (axis, fixed) = match fields.geometry {
            NativeParameterLineGeometry::ConstantU { u, .. } => (0, u),
            NativeParameterLineGeometry::ConstantV { v, .. } => (1, v),
            _ => return Ok(None),
        };
        let Some(s) = surfaces.iter().find(|s| {
            s.population_id == binding.population_id
                && s.record_ordinal == u.face_ordinal
                && s.native_carrier_tag == u.face_tag
                && s.parameterization == GAUGE
        }) else {
            return Ok(None);
        };
        let SurfaceGeometry::Nurbs { surface } = &s.geometry else {
            return Ok(None);
        };
        b.work(surface.control_points.len() as u64 * 16 + 1024)?;
        let Some(rows) = surface.boundary_curves() else {
            return Ok(None);
        };
        b.add(
            rows.iter()
                .map(|(_, _, c)| c.control_points.len() * 2 + c.knots.len() + 1)
                .sum(),
        )?;
        let Some((_, _, curve)) = rows.into_iter().find(|(i, t, _)| *i == axis && *t == fixed)
        else {
            return Ok(None);
        };
        b.add(3)?;
        let Some([lo, hi]) = curve.range() else {
            return Ok(None);
        };
        let interval = trim.parameters;
        if interval.iter().any(|t| *t < lo || *t > hi) {
            return Ok(None);
        }
        let evidence = [
            u.face_source.clone(),
            u.uv_source.clone(),
            u.edge_source.clone(),
        ];
        if let Some(first) = &mut side {
            if first.interval != interval || !charts::same_row(&first.curve, &curve) {
                return Ok(None);
            }
            first.evidence.extend(evidence);
        } else {
            side = Some(Side {
                curve,
                interval,
                evidence: evidence.into(),
            });
        }
    }
    Ok(side)
}

pub(super) fn path_matches(
    curve: &NurbsCurve,
    interval: [f64; 2],
    path: &[u32],
    table: &IndexTable,
    forward: bool,
    b: &mut Budget<'_>,
) -> Result<bool> {
    if path.len() < 2 {
        return Ok(false);
    }
    let [a, z] = if forward {
        interval
    } else {
        [interval[1], interval[0]]
    };
    let mut previous = 0.;
    for (i, h) in path.iter().enumerate() {
        let p = table.coords[*h as usize];
        b.work(curve.inversion_work())?;
        if i == 0 || i + 1 == path.len() {
            let endpoint = if i == 0 { a } else { z };
            if !curve
                .evaluate(endpoint)
                .is_ok_and(|q| distance(p, q) <= 1e-3)
            {
                return Ok(false);
            }
        } else {
            let Some(t) = curve.parameter_at_point(p, 1e-3) else {
                return Ok(false);
            };
            let q = (t - a) / (z - a);
            if !(0. ..=1.).contains(&q) || q < previous {
                return Ok(false);
            }
            previous = q;
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recover_fixed(
    data: &[u8],
    geometry: &GeometryModel,
    surfaces: &mut [SurfaceRecord],
    curves: &mut [CurveRecord],
    boundary: &BoundaryPopulation,
    wires: &[Wire],
    table: &IndexTable,
    native: &NativeUvModel,
    b: &mut Budget<'_>,
) -> Result<Option<NativeBoundaryUv>> {
    if !native.has_fixed_records(None) {
        return Ok(None);
    }
    let Some(binding) =
        native_uv::allocations::recover_boundary(data, geometry, boundary, native, b)?
            .filter(|v| v.revision == 4)
    else {
        return Ok(None);
    };
    refine_supports(surfaces, boundary, &binding, native, b)?;
    for (index, record) in curves.iter_mut().enumerate() {
        if !matches!(record.geometry, CurveGeometry::Unknown { .. }) {
            continue;
        }
        let Some(side) = shared_side(record, surfaces, &binding, b)? else {
            continue;
        };
        b.work(wires.iter().map(|w| w.occurrences.len() as u64).sum())?;
        let mut checked = 0;
        for o in wires
            .iter()
            .flat_map(|w| &w.occurrences)
            .filter(|o| o.edge == index)
        {
            if !path_matches(&side.curve, side.interval, &o.path, table, o.forward, b)? {
                checked = 0;
                break;
            }
            checked += 1;
        }
        if checked != 2 {
            continue;
        }
        record.geometry = CurveGeometry::Nurbs { curve: side.curve };
        record.domain = record.geometry.domain();
        record.parameter_interval = Some(side.interval);
        record.parameterization = SIDE.into();
        record.evidence.extend(side.evidence);
    }
    native_revolution::recover(
        surfaces, curves, boundary, &binding, native, wires, table, b,
    )?;
    Ok(Some(binding))
}

pub(super) fn validate(g: &GeometryModel, t: &TopologyModel, b: &mut Budget<'_>) -> Result<()> {
    let populations = std::iter::once((&g.surfaces, &g.curves))
        .chain(t.analytic_partials.iter().map(|p| (&p.surfaces, &p.curves)));
    for (surfaces, curves) in populations {
        let ids: BTreeSet<_> = surfaces
            .iter()
            .filter(|s| {
                s.parameterization == GAUGE || native_revolution::claimed(&s.parameterization)
            })
            .map(|s| s.population_id)
            .chain(
                curves
                    .iter()
                    .filter(|c| {
                        c.parameterization == SIDE
                            || native_revolution::claimed(&c.parameterization)
                    })
                    .map(|c| c.population_id),
            )
            .collect();
        for id in ids {
            let invalid = || {
                fail(
                    Code::TopologyValidationInvalid,
                    "allocation-linked geometry",
                )
            };
            b.work(
                (surfaces.len() + curves.len() + t.boundaries.len() + t.native_boundary_uv.len())
                    as u64
                    * 4,
            )?;
            let native = t.native_uv.as_ref().ok_or_else(invalid)?;
            let binding = t
                .native_boundary_uv
                .iter()
                .find(|a| a.population_id == id)
                .ok_or_else(invalid)?;
            let boundary = t
                .boundaries
                .iter()
                .find(|a| a.population_id == id)
                .ok_or_else(invalid)?;
            native_revolution::validate(surfaces, curves, boundary, binding, native, b)?;
            for c in curves
                .iter()
                .filter(|c| c.population_id == id && c.parameterization == SIDE)
            {
                let side = shared_side(c, surfaces, binding, b)?.ok_or_else(invalid)?;
                if !matches!(&c.geometry,CurveGeometry::Nurbs {curve} if *curve==side.curve)
                    || c.domain != c.geometry.domain()
                    || c.parameter_interval != Some(side.interval)
                    || !side.evidence.iter().all(|e| c.evidence.contains(e))
                {
                    return Err(invalid());
                }
            }
            for s in surfaces
                .iter()
                .filter(|s| s.population_id == id && s.parameterization == GAUGE)
            {
                let (n, face_source) =
                    support(s, boundary, binding, native, b)?.ok_or_else(invalid)?;
                b.work(n.geometry.control_points.len() as u64 * 4)?;
                if !matches!(&s.geometry,SurfaceGeometry::Nurbs {surface} if *surface==n.geometry)
                    || s.domains != s.geometry.domains()
                    || ![&n.source, &face_source, &binding.factory_source]
                        .iter()
                        .all(|p| s.evidence.contains(p))
                {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}
