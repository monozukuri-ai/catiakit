use catiakit_core::{
    ParseOptions, TransferDocument, TransferOptions, TransferPreference, decode_transfer,
    geometry::{CurveGeometry, SurfaceGeometry},
    transfer::{TRANSFER_SCHEMA, TransferBody, TransferRoute},
};
use std::collections::BTreeMap;

fn transfer(name: &str, options: &TransferOptions) -> TransferDocument {
    let path = format!(
        "{}/../../tests/fixtures/topology/{name}.cfv2",
        env!("CARGO_MANIFEST_DIR")
    );
    let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    decode_transfer(&data, &ParseOptions::default(), options)
        .value
        .expect("a transfer document")
}

fn only_body(document: &TransferDocument) -> &TransferBody {
    assert_eq!(document.schema, TRANSFER_SCHEMA);
    assert!(document.skipped.is_empty());
    assert_eq!(document.bodies.len(), 1);
    &document.bodies[0]
}

/// Every edge is used once in each direction, and every reference resolves.
fn assert_closed(body: &TransferBody) {
    let surfaces: Vec<&str> = body.surfaces.iter().map(|s| s.id.as_str()).collect();
    let vertices: Vec<&str> = body.vertices.iter().map(|v| v.id.as_str()).collect();
    let mut uses = BTreeMap::<&str, [u32; 2]>::new();
    for face in &body.faces {
        assert!(surfaces.contains(&face.surface.as_str()));
        assert!(!face.loops.is_empty());
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            uses.entry(coedge.edge.as_str()).or_default()[usize::from(coedge.forward)] += 1;
        }
    }
    for edge in &body.edges {
        assert!(edge.vertices.iter().all(|v| vertices.contains(&v.as_str())));
        if !edge.degenerate {
            assert_eq!(uses.get(edge.id.as_str()), Some(&[1, 1]), "{}", edge.id);
        }
    }
}

#[test]
fn box_restates_its_derived_body() {
    let document = transfer("box", &TransferOptions::default());
    let body = only_body(&document);
    assert_eq!(body.route, TransferRoute::Derivation);
    // The reason the native-reference route was not taken stays with the body.
    assert_eq!(
        body.native_references,
        "the document has no native record run"
    );
    assert_eq!(
        (body.faces.len(), body.edges.len(), body.vertices.len()),
        (6, 12, 8)
    );
    assert_closed(body);
    assert!(
        body.surfaces
            .iter()
            .all(|s| matches!(s.geometry, SurfaceGeometry::Plane { .. })
                && s.offset.is_none()
                && s.grid.is_none())
    );
    for edge in &body.edges {
        assert!(matches!(edge.curve, Some(CurveGeometry::Line { .. })));
        let [a, z] = edge.parameter_range.expect("an interval");
        assert!(((z - a).abs() - edge_length(body, edge)).abs() < 1e-12);
        assert!(edge.points.is_empty() && edge.witness.is_empty());
    }
    for coedge in body
        .faces
        .iter()
        .flat_map(|f| &f.loops)
        .flat_map(|l| &l.coedges)
    {
        // Samples of a parametric line, uniform over the stated edge interval.
        assert_eq!(coedge.uv.len(), 9);
        let edge = body.edges.iter().find(|e| e.id == coedge.edge).unwrap();
        let [a, z] = edge.parameter_range.unwrap();
        assert_eq!(
            coedge.parameter_range,
            Some(if coedge.forward { [a, z] } else { [z, a] })
        );
        assert!(coedge.program.is_none());
    }
    // Display triangles of the same file accompany the body.
    let display = body.display.as_ref().expect("display");
    assert_eq!(display.triangles, 12);
    assert!((display.area - 1200.).abs() < 1e-9);
    assert!((display.volume - 2000.).abs() < 1e-9);
    for face in &body.faces {
        let display = face.display.as_ref().expect("face display");
        assert_eq!(display.triangles, 2);
        assert!(display.interior.is_some());
        assert!(!display.points.is_empty());
    }
}

fn edge_length(body: &TransferBody, edge: &catiakit_core::transfer::TransferEdge) -> f64 {
    let at = |id: &str| body.vertices.iter().find(|v| v.id == id).unwrap().position;
    let (a, b) = (at(&edge.vertices[0]), at(&edge.vertices[1]));
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

#[test]
fn cylinder_keeps_its_seam_as_two_uses_of_one_edge() {
    let document = transfer("cylinder", &TransferOptions::default());
    let body = only_body(&document);
    assert_eq!(
        (body.faces.len(), body.edges.len(), body.vertices.len()),
        (3, 3, 2)
    );
    assert_closed(body);
    let side = body
        .faces
        .iter()
        .find(|f| {
            body.surfaces.iter().any(|s| {
                s.id == f.surface && matches!(s.geometry, SurfaceGeometry::Cylinder { .. })
            })
        })
        .expect("the cylindrical face");
    let mut uses = BTreeMap::<&str, usize>::new();
    for coedge in side.loops.iter().flat_map(|l| &l.coedges) {
        *uses.entry(coedge.edge.as_str()).or_default() += 1;
    }
    // Two circles once each, the seam twice.
    let mut counts: Vec<usize> = uses.into_values().collect();
    counts.sort_unstable();
    assert_eq!(counts, [1, 1, 2]);
}

#[test]
fn inner_loops_and_degenerate_uses_are_kept() {
    let document = transfer("through-hole", &TransferOptions::default());
    let body = only_body(&document);
    assert_eq!(
        (body.faces.len(), body.edges.len(), body.vertices.len()),
        (7, 15, 10)
    );
    assert_closed(body);
    assert_eq!(body.faces.iter().filter(|f| f.loops.len() == 2).count(), 2);

    // An open disk on a cone with a zero-length use at its apex.
    let document = transfer("cone-pole", &TransferOptions::default());
    let body = only_body(&document);
    assert_eq!(body.faces.len(), 1);
    let degenerate: Vec<_> = body.edges.iter().filter(|e| e.degenerate).collect();
    assert_eq!(degenerate.len(), 1);
    assert!(degenerate[0].curve.is_none());
}

#[test]
fn route_preference_withholds_the_other_route() {
    let only_references = TransferOptions {
        route: TransferPreference::NativeReferences,
        ..TransferOptions::default()
    };
    let document = transfer("box", &only_references);
    assert!(document.bodies.is_empty());
    assert_eq!(document.skipped.len(), 1);
    assert_eq!(
        document.skipped[0].native_references,
        "the document has no native record run"
    );
    assert_eq!(
        document.skipped[0].derivation,
        "the native-reference route was requested"
    );

    let only_derivation = TransferOptions {
        route: TransferPreference::Derivation,
        ..TransferOptions::default()
    };
    let document = transfer("fixed-closed", &only_derivation);
    let body = only_body(&document);
    assert_eq!(body.route, TransferRoute::Derivation);
    assert_eq!(body.native_references, "the derivation route was requested");
    assert_closed(body);
}

#[test]
fn sampling_options_set_the_sample_counts() {
    let options = TransferOptions {
        samples_per_line: 3,
        samples_per_curve: 5,
        display_points_per_face: 4,
        ..TransferOptions::default()
    };
    let document = transfer("cylinder", &options);
    let body = only_body(&document);
    let mut counts: Vec<usize> = body
        .faces
        .iter()
        .flat_map(|f| &f.loops)
        .flat_map(|l| &l.coedges)
        .map(|c| c.uv.len())
        .collect();
    counts.sort_unstable();
    counts.dedup();
    assert_eq!(counts, [3, 5]);
    assert!(
        body.faces
            .iter()
            .all(|f| f.display.as_ref().is_some_and(|d| d.points.len() <= 4))
    );
}

#[test]
fn document_round_trips_through_json() {
    let document = transfer("through-hole", &TransferOptions::default());
    let text = serde_json::to_string(&document).unwrap();
    let again: TransferDocument = serde_json::from_str(&text).unwrap();
    assert_eq!(again, document);
    // Optional members that carry nothing are left out.
    assert!(!text.contains("\"offset\""));
    assert!(!text.contains("\"program\""));
    assert!(!text.contains("\"witness\""));
}

/// Equal up to the last digits of a number, which follow the math library
/// of the platform.
fn close(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::{Array, Number, Object};
    match (a, b) {
        (Number(x), Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.),
            _ => x == y,
        },
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| close(x, y)),
        (Object(x), Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w)))
        }
        _ => a == b,
    }
}

/// The Python tests build stored transfer documents of these fixtures.
/// Write them again with `python3 tools/corpus/create_transfer_documents.py`.
#[test]
fn transfer_documents_for_the_python_tests_are_current() {
    let directory = format!(
        "{}/../../python/tests/documents",
        env!("CARGO_MANIFEST_DIR")
    );
    // The stored documents carry a small sample grid.
    let options = TransferOptions {
        grid: [3, 3],
        ..TransferOptions::default()
    };
    let mut checked = 0;
    for entry in std::fs::read_dir(&directory).unwrap_or_else(|e| panic!("{directory}: {e}")) {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let stored: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let current = serde_json::to_value(transfer(name, &options)).unwrap();
        assert!(
            close(&stored, &current),
            "python/tests/documents/{name}.json is out of date"
        );
        checked += 1;
    }
    assert!(checked > 0, "no stored transfer document");
}

#[test]
fn stored_documents_are_compared_by_value() {
    let value = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert!(close(
        &value(r#"{"a": [1.0, 0.30000000000000004], "b": "x"}"#),
        &value(r#"{"b": "x", "a": [1, 0.3]}"#)
    ));
    assert!(!close(&value("[1.0, 0.3]"), &value("[1.0, 0.300001]")));
    assert!(!close(&value("[1.0]"), &value("[1.0, 1.0]")));
    assert!(!close(&value(r#"{"a": 1}"#), &value(r#"{"b": 1}"#)));
    assert!(!close(&value(r#"{"a": "x"}"#), &value(r#"{"a": "y"}"#)));
}
