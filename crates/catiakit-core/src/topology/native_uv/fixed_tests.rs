//! Small independent records. No source CAD files or identifier tables.
use super::*;

fn numbers(bytes: &mut Vec<u8>, values: &[f64]) {
    bytes.extend(values.iter().flat_map(|x| x.to_le_bytes()));
}

fn span(length: usize) -> StreamSpan {
    StreamSpan {
        stream_id: 0,
        logical_offset: 0,
        length: length as u64,
        file_ranges: vec![],
    }
}

fn record(bytes: &mut Vec<u8>, class: u8, data: &[u8]) -> Frame {
    let start = bytes.len();
    bytes.extend([178, 3, class, u8::try_from(data.len()).unwrap(), 5]);
    bytes.extend(data);
    frame(bytes, start).unwrap()
}

/// Edge 10 owns points 11 and 12. The points name map 13 and the UV
/// programs 14 and 15. Store both coordinates in reverse reference order.
fn bound_trim(
    control: u8,
    start: f64,
    both: bool,
    sampled: bool,
    uv_forward: bool,
) -> Option<Selection> {
    let mut data = vec![];
    let mut frames = BTreeMap::new();
    frames.insert(10, record(&mut data, 0x5e, &[5, 9, 3, 7, control]));
    for (n, t) in [start, 2.].into_iter().enumerate() {
        let r = if n == 0 { 7 } else { 3 };
        let mut point = if both {
            vec![0x83, r, r + 8, r + 4]
        } else {
            vec![0x82, r, r + 4]
        };
        for v in [Some(t), both.then_some(10. + t / 2.), Some(t)]
            .into_iter()
            .flatten()
        {
            numbers(&mut point, &[v]);
            point.extend(1u32.to_le_bytes());
        }
        frames.insert(11 + n as u32, record(&mut data, 6, &point));
    }
    let mut bytes = vec![0x82, 3, 7, 10, if sampled { 5 } else { 3 }, 0];
    numbers(&mut bytes, &[0., 2., 0.01, 10., 11.]);
    if sampled {
        bytes.push(0x83);
        numbers(&mut bytes, &[0., 1., 2., 10., 10.5, 11.]);
    } else {
        numbers(&mut bytes, &[2., -20.]);
    }
    numbers(&mut bytes, &[0., 2., 0.02]);
    let f = record(&mut data, 0x25, &bytes);
    let map = NativeParameterMap {
        id: "m".into(),
        run: 0,
        class: f.class,
        frame_flag: f.flag,
        frame_width: f.width,
        header_token: f.token_bytes.clone(),
        fields: parameter_maps::parse(&bytes, 0x25).unwrap(),
        source: span(f.end - f.start),
        raw_frame_hex: allocations::hex(&data[f.start..f.end]),
    };
    let maps = BTreeMap::from([(f.start as u64, &map)]);
    frames.insert(13, f);
    for (i, range) in [(14, [0., 2.]), (15, [10., 11.])] {
        let mut line_bytes = vec![5, 1, 0];
        numbers(&mut line_bytes, &[0., range[0], range[1]]);
        assert!(line(&line_bytes).is_some());
        frames.insert(i, record(&mut data, 0x18, &line_bytes));
    }
    let factory = Factory {
        bytes: &data,
        frames: &frames,
        source: &span(data.len()),
        jets: &BTreeMap::new(),
        maps: &maps,
    };
    let orientation = NativeUvUseOrientation {
        control: 0x41,
        flags: 5,
        face_control: 1,
        edge_forward: true,
        uv_forward,
        start_vertex_tag: 9,
        end_vertex_tag: 8,
    };
    assert_eq!(factory.edge(10), Some([13, 9, 8]));
    assert!(factory.select(10, 13, 16, &orientation).is_none());
    factory.select(10, 13, 15, &orientation)
}

#[test]
fn vertex_first_trim_distinguishes_stored_coordinates_from_map_values() {
    for both in [true, false] {
        let selected = bound_trim(0x21, 0.5, both, false, true).unwrap();
        assert_eq!(selected.operand, 1);
        assert_eq!(selected.range, [10.25, 11.]);
        let trim = selected.trim;
        assert_eq!(trim.map_parameters, [0.5, 2.]);
        assert_eq!(
            trim.stored_parameters[0],
            [Some(0.5), both.then_some(10.25)]
        );
        assert_eq!(trim.vertex_tags, [9, 8]);
        assert_eq!(trim.point_tags, [11, 12]);
    }
    assert!(bound_trim(0x22, 0., true, false, true).is_none());
    assert!(bound_trim(0x21, 0., true, false, false).is_none());
    assert!(bound_trim(0x21, -1., true, false, true).is_none());
    assert!(bound_trim(0x21, 2., true, false, true).is_none());
    for bad in [[5, 9, 3, 3, 0x21], [5, 9, 3, 7, 0x23], [5, 9, 3, 41, 0x21]] {
        assert!(edge_payload(&bad, 10).is_none());
    }
}

#[test]
fn sampled_map_provides_sites_without_filling_the_intervals() {
    assert_eq!(
        bound_trim(0x21, 1., false, true, true).unwrap().range,
        [10.5, 11.]
    );
    assert!(bound_trim(0x21, 0.5, false, true, true).is_none());
    assert!(bound_trim(0x21, 0.5, true, true, true).is_none());
}

#[test]
fn span_coordinates_never_borrow_a_different_span() {
    let (_, _, _, j) = jet(&jet_record()).unwrap();
    let c = Coordinate {
        span: 1,
        literal: 0.25,
    };
    assert_eq!(c.parameter(Some(&j)), Some(2.25));
    assert_eq!(c.parameter(None), Some(0.25));
    assert_eq!(Coordinate { span: 2, ..c }.parameter(Some(&j)), None);
    assert_eq!(
        Coordinate {
            literal: -0.25,
            ..c
        }
        .parameter(Some(&j)),
        None
    );
    assert!(Coordinate::read(&mut Cursor::new(&[0; 12])).is_none());
}

fn jet_record() -> Vec<u8> {
    let mut data = vec![5, 5, 0, 0, 0, 2, 0, 0, 0, 4];
    numbers(&mut data, &[2., 4.]);
    data.extend([1, 2, 0, 0, 0]);
    numbers(&mut data, &[1., 3., 3., -1., 1., 1., -2., -2.]);
    data.extend([1, 0]);
    numbers(&mut data, &[0., 0., 0., 0., 2., 4.]);
    data.extend([0xfe, 0xff]);
    data
}

#[test]
fn fixed_jet_retains_lanes_and_reverses_the_coedge() {
    let (support, extra, control, jet) = jet(&jet_record()).unwrap();
    assert_eq!((support, extra, control), (1, 0, 0));
    assert_eq!(jet.evaluate(3.).unwrap(), [2., 1.]);
    let pc = PcurveGeometry::NativeJet {
        pcurve: "j".into(),
        parameter_map: "m".into(),
        jet: Box::new(jet),
        parameter_range: [4., 2.],
    };
    assert_eq!(pc.evaluate(0.).unwrap(), [3., -1.]);
    assert_eq!(pc.evaluate(1.).unwrap(), [1., 3.]);
    assert!(pc.evaluate(f64::NAN).is_err());
    let bytes = serde_json::to_vec(&pc).unwrap();
    assert_eq!(
        serde_json::from_slice::<PcurveGeometry>(&bytes).unwrap(),
        pc
    );
}

#[test]
fn fixed_jet_requires_finite_data_exact_framing_and_both_counts() {
    let data = jet_record();
    for end in 0..data.len() {
        assert!(jet(&data[..end]).is_none());
    }
    for i in [0, 1, 4, 5, 8, 9, 26, 27, 29, 95, 96, data.len() - 1] {
        let mut bad = data.clone();
        bad[i] = if i == 0 { 1 } else { bad[i] ^ 1 };
        assert!(jet(&bad).is_none(), "offset {i}");
    }
    for (i, v) in [(10, 4.), (31, f64::NAN), (97, f64::INFINITY), (129, 0.)] {
        let mut bad = data.clone();
        bad[i..i + 8].copy_from_slice(&v.to_le_bytes());
        assert!(jet(&bad).is_none());
    }
    assert!(jet(&[data.as_slice(), &[0]].concat()).is_none());
}

fn patch() -> Vec<u8> {
    let mut data = Vec::new();
    for knots in [&[2., 4., 5.][..], &[-1., 2.]] {
        data.extend(1u32.to_le_bytes());
        data.extend((knots.len() as u32).to_le_bytes());
        data.push(4);
        numbers(&mut data, knots);
        data.push(1);
    }
    data.extend([0, 0]);
    for u in [2., 4., 5.] {
        for v in [-1., 2.] {
            numbers(&mut data, &[u, v, 2. * u + v]);
        }
    }
    data.extend([1, 0, 2, 0, 1, 0, 1, 0]);
    numbers(&mut data, &[0., 1., 0., 3., 1., 0., 1., 0.]);
    data.extend([0; 76]);
    data.extend([0xfe, 0xff, 0xfe, 0xff]);
    data
}

#[test]
fn tensor_order_and_span_relative_limits_are_distinct() {
    let data = patch();
    let value = nurbs(&data).unwrap();
    assert!(value.fixed_width);
    let s = value.geometry;
    assert_eq!(s.control_counts, [3, 2]);
    assert_eq!(value.current_limits, [0., 1., 0., 3.]);
    assert_eq!(value.limit_span_indices, [1, 2, 1, 1]);
    assert_eq!(value.knot_limits, Some([2., 5., -1., 2.]));
    let p = s.evaluate([4.5, 0.5]).unwrap();
    assert!(distance(p, [4.5, 0.5, 9.5]) < 1e-12);
    let (axis, fixed, curve) = &s.boundary_curves().unwrap()[3];
    assert_eq!((*axis, *fixed), (1, 2.));
    assert_eq!(curve.evaluate(5.).unwrap(), [5., 2., 12.]);
}

#[test]
fn tensor_rejects_mixed_widths_excessive_counts_and_unverified_tails() {
    let data = patch();
    let t = data.len() - 152;
    for end in 0..data.len() {
        assert!(nurbs(&data[..end]).is_none());
    }
    for i in [
        0,
        3,
        7,
        8,
        33,
        34,
        42,
        59,
        60,
        t,
        t + 2,
        t + 6,
        t + 72,
        t + 147,
        t + 151,
    ] {
        let mut bad = data.clone();
        bad[i] ^= 1;
        assert!(nurbs(&bad).is_none(), "offset {i}");
    }
    for (i, v) in [(9, 5.), (62, f64::NAN), (t + 16, 0.5), (t + 40, 2.)] {
        let mut bad = data.clone();
        bad[i..i + 8].copy_from_slice(&v.to_le_bytes());
        assert!(nurbs(&bad).is_none());
    }
    assert!(nurbs(&[data.as_slice(), &[0]].concat()).is_none());
}

#[test]
fn affine_pair_only_identifies_equal_parameters_for_the_identity() {
    let mut data = vec![0x82, 5, 9, 10, 3, 0];
    numbers(&mut data, &[2., 4., 0.01, 2., 4., 1., 0., 2., 4., 0.01]);
    assert_eq!(packet(&data).unwrap().0, [2., 4.]);
    assert_eq!(
        parameter_maps::parse(&data, 0x23).unwrap().image_at(3.),
        Some(3.)
    );
    data[54..62].copy_from_slice(&2f64.to_le_bytes());
    assert!(packet(&data).is_none());
    assert!(parameter_maps::parse(&data, 0x23).is_none());
    data[54..62].copy_from_slice(&0f64.to_le_bytes());
    assert!(parameter_maps::parse(&data, 0x25).is_some());
    data[3] = 11;
    assert!(parameter_maps::parse(&data, 0x23).is_none());
    assert!(parameter_maps::parse(&data, 0x25).is_none());
}
