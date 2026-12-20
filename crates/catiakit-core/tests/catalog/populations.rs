//! Reframe the synthetic box with a compact coordinate predictor, two
//! edge tables, and independent row payloads. No native files are needed.
use super::*;
use catiakit_core::{
    decode_geometry, geometry::SurfaceGeometry, metadata::StreamSpan, validate_topology,
};

const BOX: &[u8] = include_bytes!("../../../../tests/fixtures/topology/box.cfv2");
const SHEET: &[u8] = include_bytes!("../../../../tests/fixtures/topology/open-sheet.cfv2");
const STANDARD: [u8; 8] = [0x10, 0x24, 4, 255, 255, 0, 0, 0];
const ALTERNATE: [u8; 8] = [0x10, 0x14, 4, 255, 255, 0, 0, 0];

fn payload(bytes: &[u8], id: u32) -> Vec<u8> {
    reconstruct_stream(
        bytes,
        parsed(bytes).stream(id).unwrap(),
        &ParseLimits::default(),
    )
    .unwrap()
}
fn section<'a>(bytes: &'a [u8], span: &StreamSpan) -> &'a [u8] {
    &bytes[span.logical_offset as usize..(span.logical_offset + span.length) as usize]
}

fn scene(main: &[u8], surf: &[u8]) -> Fixture {
    build(&[
        storage(0, "root"),
        storage(2, "SceneGraph"),
        stream(3, "MainDataStream", &[main]),
        stream(3, "SurfacicReps", &[surf]),
    ])
}

fn document(main: &[u8], surf: &[u8]) -> Vec<u8> {
    let inner = scene(main, surf);
    wrap(&inner.data, inner.payloads[2] + 1).data
}

fn compact_box(first: u8, delimiter: [u8; 8], kinds: &[u8]) -> Vec<u8> {
    let geometry = decode_geometry(BOX, &ParseOptions::default())
        .value
        .unwrap()
        .geometry;
    let pop = &geometry.populations[0];
    let source = payload(BOX, pop.main_stream_id);
    let xyz: Vec<_> = geometry
        .points
        .iter()
        .map(|p| {
            let [x, y, z] = p.position;
            [(x + 10.) as f32, (y + 10.) as f32, z as f32]
        })
        .collect();
    assert_eq!(xyz[0], [0.; 3]);
    let skip = [0, 3, 2, 1][first as usize];
    let mut out = vec![255, 255, 2, 0, 1, 8, 0, 0, 0, 0, 0, first, 0, 24 - skip];
    for x in xyz.iter().flatten().skip(skip as usize) {
        out.extend(x.to_le_bytes());
    }
    for trim in section(&source, &pop.trim_chain).chunks_exact(32) {
        out.extend(&trim[..20]);
        out.extend(trim[20..].chunks_exact(2).map(|pair| pair[1]));
    }
    for i in 0..6 {
        out.extend([0x30, 4, 4, 255, 255, 10, i, 30]);
    }
    let edges: Vec<_> = pop
        .edge_tables
        .iter()
        .flat_map(|table| {
            let bytes = section(&source, table);
            bytes[3..bytes.len() - 8].chunks_exact(6)
        })
        .collect();
    assert_eq!(edges.len(), 12);
    for (&kind, rows) in kinds.iter().zip(edges.chunks(12 / kinds.len())) {
        out.extend([1, kind, rows.len() as u8]);
        for row in rows {
            out.extend([2, 2, row[3], row[5]]);
        }
        out.extend(delimiter);
    }
    out.extend([1, 6, 8]);
    for p in xyz {
        out.extend([5, 8, 1]);
        out.extend(p.into_iter().flat_map(f32::to_le_bytes));
    }
    out.extend(delimiter);
    out
}

#[test]
fn compact_predictor_and_mixed_face_words_reconstruct_a_translated_box() {
    let surf = payload(BOX, 2);
    for first in 0..=3 {
        for delimiter in [STANDARD, ALTERNATE] {
            for kinds in [&[1][..], &[1, 2][..]] {
                let main = compact_box(first, delimiter, kinds);
                let bytes = document(&main, &surf);
                let outcome = decode_brep(&bytes, &ParseOptions::default());
                assert_eq!(
                    outcome.report.features.topology,
                    FeatureStatus::Complete,
                    "{:?}",
                    outcome.report
                );
                let doc = outcome.value.unwrap();
                let g = &doc.geometry;
                let pop = &g.populations[0];
                assert_eq!(pop.handle_width, 1);
                assert_eq!(pop.edge_tables.len(), kinds.len());
                assert_eq!(g.points[0].position, [0.; 3]);
                for (i, face) in g.surface_uses.iter().enumerate() {
                    assert_eq!(face.raw_face_payload_hex, format!("ff0a{i:02x}1e"));
                }
                let t = doc.topology.unwrap();
                assert_eq!((t.faces.len(), t.edges.len(), t.vertices.len()), (6, 12, 8));
                assert!(t.bodies[0].export_eligible);
                validate_topology(g, &t, &ParseLimits::default()).unwrap();
            }
        }
    }
}

#[test]
fn compact_tables_require_order_matching_markers_and_valid_face_framing() {
    let surf = payload(BOX, 2);
    let reject = |main: &[u8]| {
        let out = decode_brep(&document(main, &surf), &ParseOptions::default());
        assert_ne!(out.report.features.topology, FeatureStatus::Complete);
        assert!(out.value.unwrap().geometry.populations.is_empty());
    };
    for kinds in [&[2][..], &[2, 1], &[1, 1], &[1, 2, 2]] {
        reject(&compact_box(0, STANDARD, kinds));
    }
    let main = compact_box(0, ALTERNATE, &[1, 2]);
    for (i, marker) in main.windows(8).enumerate() {
        if marker == ALTERNATE {
            let mut damaged = main.clone();
            damaged[i..i + 8].copy_from_slice(&STANDARD);
            reject(&damaged);
        }
    }
    reject(&main[..main.len() - 8]);
    let at = main
        .windows(4)
        .position(|p| p == [0x30, 4, 4, 255])
        .unwrap();
    let mut damaged = main;
    damaged[at + 4] = 3;
    reject(&damaged);
}

#[test]
fn unequal_populations_are_kept_as_separate_evidence_and_block_export() {
    let surf = payload(BOX, 2);
    let mut main = payload(BOX, 1);
    // A marker with no matching edge and vertex tables is not a population.
    main.extend([0x30, 4, 4, 0xff, 1, 2, 3, 4, 0]);
    let ok = scene(&main, &surf);
    assert_eq!(
        decode_brep(&document(&main, &surf), &ParseOptions::default())
            .report
            .features
            .topology,
        FeatureStatus::Complete
    );
    main.extend(payload(SHEET, 1));
    let rejected = scene(&main, &surf);
    let outcome = decode_brep(&document(&main, &surf), &ParseOptions::default());
    let doc = outcome.value.unwrap();
    let spans: Vec<_> = doc
        .geometry
        .unresolved
        .iter()
        .filter(|e| e.code == Code::GeometryPopulationAmbiguous)
        .map(|e| e.source.as_ref().unwrap())
        .collect();
    assert_eq!(spans.len(), 2);
    assert!(spans[0].logical_offset + spans[0].length < spans[1].logical_offset);
    assert!(spans[0].length > spans[1].length);
    assert!(doc.geometry.populations.is_empty());
    assert!(doc.topology.unwrap().bodies.is_empty());

    let outer = build(&[
        storage(0, "root"),
        stream(2, "one", &[&ok.data]),
        stream(2, "two", &[&rejected.data]),
    ]);
    let result = decode_brep(&outer.data, &ParseOptions::default());
    assert_eq!(result.report.features.topology, FeatureStatus::Partial);
    let t = result.value.unwrap().topology.unwrap();
    assert_eq!(t.bodies.len(), 1);
    assert!(!t.bodies[0].export_eligible);
}

fn single_surface(record: &[u8]) -> Vec<u8> {
    let geometry = decode_geometry(SHEET, &ParseOptions::default())
        .value
        .unwrap()
        .geometry;
    let pop = &geometry.populations[0];
    let old = payload(SHEET, 2);
    let mut surf = vec![
        255, 0, 0, 0, 0, 0xdb, 0x0f, 0x49, 0x3f, 0xa5, 0xd4, 0x68, 0x53, 0,
    ];
    surf.extend(record);
    surf.extend(section(&old, &pop.support_table));
    for tag in 1..=4 {
        surf.extend([0x54, tag, 0, 0, 0, 0, 0]);
    }
    let length = surf.len() as u32;
    surf[1..5].copy_from_slice(&length.to_le_bytes());
    surf
}

#[test]
fn competing_cylinder_suffix_needs_the_complete_sized_envelope_and_ordered_vertex_tags() {
    let main = payload(SHEET, 1);
    let mut record = vec![200, 0, 0, 0, 26, 0, 0x33, 0x33];
    for x in [0f32, 0., 0., 0., 0., 2.] {
        record.extend(x.to_be_bytes());
    }
    record.extend([0; 40]);
    record.push(1);
    // The first 26 bytes can be dropped and the remaining 47 bytes still
    // decode locally as a zero-length surface with the same bounds and end.
    let surf = single_surface(&record);
    let run = |s: &[u8]| {
        decode_geometry(&document(&main, s), &ParseOptions::default())
            .value
            .unwrap()
            .geometry
    };
    let g = run(&surf);
    assert_eq!(g.populations[0].surface_roster.logical_offset, 14);
    assert!(matches!(
        g.surfaces[0].geometry,
        SurfaceGeometry::Cylinder { radius: 2., .. }
    ));
    for pos in [0, 1, 5, 13, surf.len() - 7, surf.len() - 1] {
        let mut damaged = surf.clone();
        damaged[pos] ^= 1;
        let g = run(&damaged);
        assert!(g.populations.is_empty());
        assert_eq!(g.unresolved[0].code, Code::GeometryPopulationAmbiguous);
    }
    let mut duplicate = surf.clone();
    duplicate[surf.len() - 6] = 3;
    assert!(run(&duplicate).populations.is_empty());
}

#[test]
fn zero_parameter_surface_may_have_a_bound_starting_with_the_analytic_marker() {
    let mut record = vec![200, 0, 0, 0, 0, 0, 0x33, 0xa0];
    record.resize(46, 0);
    record.push(1);
    let main = payload(SHEET, 1);
    let build = |row: &[u8]| {
        decode_geometry(
            &document(&main, &single_surface(row)),
            &ParseOptions::default(),
        )
        .value
        .unwrap()
        .geometry
    };
    let g = build(&record);
    assert_eq!(g.populations[0].surface_roster.length, 47);
    assert!(matches!(
        g.surfaces[0].geometry,
        SurfaceGeometry::Unknown {
            reason: Code::GeometryCarrierUnsupported
        }
    ));
    record[4] = 2;
    assert!(build(&record).populations.is_empty());
    record[4] = 0;
    record[46] = 0;
    assert!(build(&record).populations.is_empty());
}
