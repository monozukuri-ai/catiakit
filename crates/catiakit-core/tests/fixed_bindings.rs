//! Source replay on synthetic trimmed tensors and a capped cylinder.
use catiakit_core::{
    FeatureStatus, GeometryDocument, ParseLimits, ParseOptions, decode_brep,
    geometry::{CurveGeometry, SurfaceGeometry},
    topology::{
        BodyKind, NativeBoundSupport, NativeParameterQuery, PcurveGeometry,
        validate_analytic_partial, validate_boundaries, validate_native_boundary_uv,
        validate_native_uv,
    },
    validate_topology,
};

const PAIR: &[u8] = include_bytes!("../../../tests/fixtures/topology/fixed-pair.cfv2");
const SIDE: &[u8] = include_bytes!("../../../tests/fixtures/topology/fixed-side.cfv2");
const CLOSED: &[u8] = include_bytes!("../../../tests/fixtures/topology/fixed-closed.cfv2");

fn replay(data: &[u8], status: FeatureStatus, count: usize) -> GeometryDocument {
    let out = decode_brep(data, &ParseOptions::default());
    assert_eq!(out.report.features.topology, status);
    let bytes = serde_json::to_vec(&out.value.unwrap()).unwrap();
    let d: GeometryDocument = serde_json::from_slice(&bytes).unwrap();
    let t = d.topology.as_ref().unwrap();
    let limits = &ParseLimits::default();
    validate_topology(&d.geometry, t, limits).unwrap();
    let native = t.native_uv.as_ref().unwrap();
    validate_native_uv(native, limits).unwrap();
    assert_eq!(t.boundaries.len(), 1);
    let boundary = &t.boundaries[0];
    validate_boundaries(&d.geometry, boundary, limits).unwrap();
    for p in &t.analytic_partials {
        validate_analytic_partial(&d.geometry, boundary, p, limits).unwrap();
    }
    assert_eq!(t.native_boundary_uv.len(), 1);
    let binding = &t.native_boundary_uv[0];
    assert_eq!(binding.revision, 4);
    let summary =
        validate_native_boundary_uv(&d.geometry, boundary, binding, native, limits).unwrap();
    assert_eq!(summary.uses, count);
    assert_eq!(summary.oriented_uses, count);
    assert_eq!(summary.endpoint_trimmed_uses, count);
    assert_eq!(summary.unresolved_lifts, 0);
    assert!(!t.bodies[0].solid_validated);
    d
}

#[test]
fn two_trimmed_patches_bind_their_common_side_even_without_jet_records() {
    for (data, faces, edges, jets) in [(PAIR, 3, 10, 2), (SIDE, 2, 7, 0)] {
        let d = replay(data, FeatureStatus::Complete, 4 * faces);
        let t = d.topology.as_ref().unwrap();
        assert_eq!(t.bodies[0].kind, BodyKind::OpenShell);
        assert_eq!((t.faces.len(), t.edges.len()), (faces, edges));
        let n = t.native_uv.as_ref().unwrap();
        assert_eq!(n.nurbs_carriers.len(), 2);
        assert!(n.nurbs_carriers.iter().all(|s| s.fixed_width));
        assert_eq!(n.pcurves.len(), jets);
        let side = &d.geometry.curves[1].geometry;
        assert!(matches!(side, CurveGeometry::Nurbs { .. }));
        for i in 0..=16 {
            let v = f64::from(i) / 16.;
            let [x, y, z] = side.evaluate(v).unwrap();
            assert!((x - 4.).abs() < 1e-12);
            assert!((y - 3. * v * (1. - v)).abs() < 1e-12);
            assert!((z - 4. * v).abs() < 1e-12);
        }
        let b = &t.native_boundary_uv[0];
        let traversal = b.edge_map_traversal(101).unwrap();
        assert_eq!(traversal.vertex_tags, [91, 92]);
        assert!(traversal.map_forward);
        assert_eq!(traversal.map_target_parameters, [0., 1.]);
        let pair = b.paired_edge(101, n).unwrap();
        for (vertex, v) in [(91, 0.), (92, 1.)] {
            let images = pair.endpoint_images(vertex).unwrap();
            assert_eq!(images.uv_point_parameters, [v; 2]);
            assert_eq!(images.points, [[4., 0., 4. * v]; 2]);
        }
        assert!(pair.endpoint_images(90).is_err());
        let single = b.uses.iter().find(|u| u.edge_tag == 100).unwrap();
        assert!(single.parameter_map.is_empty());
        assert!(b.paired_edge(100, n).is_err());
        assert!(b.edge_map_traversal(100).is_err());
        assert!(single.map_target_parameter_on_edge(0.5).is_err());
    }
}

#[test]
fn paired_jets_follow_opposite_loops_and_preserve_absent_endpoint_coordinates() {
    let d = replay(PAIR, FeatureStatus::Complete, 12);
    let t = d.topology.as_ref().unwrap();
    let n = t.native_uv.as_ref().unwrap();
    let b = &t.native_boundary_uv[0];
    let pair = b.paired_edge(103, n).unwrap();
    let first = pair.coordinate_reference();
    let second = pair.second_representation();
    assert_ne!(
        first.orientation.as_ref().unwrap().edge_forward,
        second.orientation.as_ref().unwrap().edge_forward
    );
    let trim = second.fixed_trim.as_ref().unwrap();
    assert_eq!(trim.stored_parameters, [[Some(0.), None], [Some(1.), None]]);
    assert!(pair.endpoint_images(90).is_err());
    assert_eq!(
        pair.query_at_source(0.25).unwrap(),
        NativeParameterQuery::Exact {
            source_parameter: 0.25,
            target_parameter: 0.25,
            stored_sample: false,
        }
    );
    assert!(pair.gap_at_source(0.25).unwrap().distance < 1e-12);
    assert!(pair.gap_at_target(1.1).is_err());
    let native = &d.geometry.curves[3].geometry;
    assert!(matches!(native, CurveGeometry::SurfaceJet { .. }));
    assert_eq!(native.evaluate(0.25).unwrap(), [3., 0., 1.]);
    let pc = t
        .pcurves
        .iter()
        .find(|c| matches!(c.geometry, PcurveGeometry::NativeJet { .. }))
        .unwrap();
    assert_eq!(pc.geometry.evaluate(0.25).unwrap(), [0.5, 0.75]);
}

#[test]
fn revolved_caps_close_at_the_poles_without_adding_physical_edges() {
    let d = replay(CLOSED, FeatureStatus::Complete, 32);
    let t = d.topology.as_ref().unwrap();
    assert_eq!(t.bodies[0].kind, BodyKind::ClosedShell);
    assert!(t.bodies[0].export_eligible);
    assert_eq!(
        (t.faces.len(), t.edges.len(), t.vertices.len()),
        (8, 16, 10)
    );
    assert_eq!(t.loops.len(), 8);
    assert_eq!(t.coedges.len(), 32);
    for (i, l) in t.loops.iter().enumerate() {
        assert_eq!(l.singular_transitions.len(), usize::from(i < 4));
    }
    for (i, s) in d.geometry.surfaces[..4].iter().enumerate() {
        let SurfaceGeometry::Nurbs { surface } = &s.geometry else {
            panic!("missing cap surface");
        };
        assert_eq!(surface.degrees, [2, 5]);
        let (pole, slope) = if i < 2 { (-2., 2.) } else { (7., -2.) };
        for u in [0., 0.375, 1., 1.75, 2.] {
            for v in [0., 0.125, 0.5, 0.875, 1.] {
                let [x, y, z] = surface.evaluate([u, v]).unwrap();
                assert!((x.hypot(y) - v * (2. + v)).abs() < 1e-12);
                assert!((z - (pole + slope * v)).abs() < 1e-12);
                if v > 0. && u > 0. && u < 2. {
                    assert_eq!(y > 0., i % 2 == 0);
                }
            }
        }
    }
    let binding = &t.native_boundary_uv[0];
    let native = t.native_uv.as_ref().unwrap();
    let arc = binding.paired_edge(102, native).unwrap();
    assert_eq!(arc.parameter_map().class, 0x25);
    assert!(arc.gap_at_target(1.).unwrap().distance < 1e-12);
    let mut altered = t.clone();
    altered.loops[0].singular_transitions.clear();
    assert!(validate_topology(&d.geometry, &altered, &ParseLimits::default()).is_err());
    let mut altered = t.clone();
    let NativeBoundSupport::Revolution { surface } =
        &mut altered.native_boundary_uv[0].uses[0].support
    else {
        panic!("missing revolution")
    };
    surface.angular_midpoint += 1e-10;
    assert!(validate_topology(&d.geometry, &altered, &ParseLimits::default()).is_err());
}

#[test]
fn invalid_half_turn_retains_only_the_independent_cap() {
    let d = replay(
        include_bytes!("../../../tests/fixtures/topology/fixed-broken-turn.cfv2"),
        FeatureStatus::Partial,
        24,
    );
    let t = d.topology.unwrap();
    assert!(t.faces.is_empty() && !t.bodies[0].export_eligible);
    let p = &t.analytic_partials[0];
    assert_eq!((p.pcurves.len(), p.unresolved.len()), (20, 12));
    assert!(
        p.surfaces[..2]
            .iter()
            .all(|s| matches!(s.geometry, SurfaceGeometry::Unknown { .. }))
    );
    assert!(
        p.surfaces[2..4]
            .iter()
            .all(|s| matches!(s.geometry, SurfaceGeometry::Nurbs { .. }))
    );
}

#[test]
fn damaged_sources_retain_only_partial_evidence() {
    for (data, count) in [
        (
            include_bytes!("../../../tests/fixtures/topology/fixed-row-gap.cfv2"),
            12,
        ),
        (
            include_bytes!("../../../tests/fixtures/topology/fixed-jet-bow.cfv2"),
            12,
        ),
        (
            include_bytes!("../../../tests/fixtures/topology/fixed-loop-conflict.cfv2"),
            8,
        ),
    ] {
        let d = replay(data, FeatureStatus::Partial, count);
        let t = d.topology.unwrap();
        assert!(t.faces.is_empty() && !t.bodies[0].export_eligible);
        assert!(!t.unresolved.is_empty());
        assert!(!t.analytic_partials.is_empty());
    }
}

#[test]
fn replay_checks_native_provenance_even_for_sub_tolerance_edits() {
    let d = replay(PAIR, FeatureStatus::Complete, 12);
    let rejects = |change: fn(&mut GeometryDocument)| {
        let mut edited = d.clone();
        change(&mut edited);
        let t = edited.topology.as_ref().unwrap();
        assert!(validate_topology(&edited.geometry, t, &ParseLimits::default()).is_err());
    };
    rejects(|d| d.topology.as_mut().unwrap().native_boundary_uv.clear());
    rejects(|d| d.geometry.curves[1].evidence.clear());
    rejects(|d| {
        let b = &mut d.topology.as_mut().unwrap().native_boundary_uv[0];
        b.uses[1].fixed_trim.as_mut().unwrap().control = 0x22;
    });
    rejects(|d| {
        let b = &mut d.topology.as_mut().unwrap().native_boundary_uv[0];
        b.uses[3].fixed_trim.as_mut().unwrap().stored_parameters[0][1] = Some(0.);
    });
    rejects(|d| {
        let n = d.topology.as_mut().unwrap().native_uv.as_mut().unwrap();
        n.nurbs_carriers[0].fixed_width = false;
    });
    rejects(|d| {
        let n = d.topology.as_mut().unwrap().native_uv.as_mut().unwrap();
        n.nurbs_carriers[0].knot_limits = None;
    });
    rejects(|d| {
        for c in &mut d.topology.as_mut().unwrap().pcurves {
            if let PcurveGeometry::NativeJet { jet, .. } = &mut c.geometry {
                jet.second[0][0] += 1e-9;
            }
        }
    });
    rejects(|d| {
        for c in &mut d.topology.as_mut().unwrap().pcurves {
            if let PcurveGeometry::NativeJet { parameter_map, .. } = &mut c.geometry {
                parameter_map.clear();
            }
        }
    });
}
