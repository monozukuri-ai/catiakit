//! Synthetic counted directories. All native ids are local to a directory.
mod objects;
mod populations;

use catiakit_core::{
    DiagnosticCode as Code, FeatureStatus, ParseLimits, ParseOptions, ParseStatus,
    container::{ContainerInfo, EntryKind, NameForm, reconstruct_stream},
    decode_brep, inspect,
};

struct Node<'a> {
    parent: u32,
    name: &'a str,
    // None is a storage. Some(&[]) is an empty declaration.
    segments: Option<&'a [&'a [u8]]>,
}

fn storage(parent: u32, name: &str) -> Node<'_> {
    Node {
        parent,
        name,
        segments: None,
    }
}
fn stream<'a>(parent: u32, name: &'a str, pieces: &'a [&'a [u8]]) -> Node<'a> {
    Node {
        parent,
        name,
        segments: Some(pieces),
    }
}
fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_be_bytes());
}
fn child_list(id: u32, nodes: &[Node<'_>]) -> Vec<u8> {
    let mut list = vec![0; 12];
    put(&mut list, 4, id);
    let mut count = 0;
    for (i, node) in nodes.iter().enumerate().filter(|(_, n)| n.parent == id) {
        let len = 2 * (node.name.encode_utf16().count() as u32 + 1);
        list.extend((14 + len).to_be_bytes());
        list.extend((i as u32 + 2).to_be_bytes());
        list.extend((1 + u16::from(node.segments.is_some())).to_be_bytes());
        list.extend(len.to_be_bytes());
        list.extend(
            node.name
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_be_bytes),
        );
        count += 1;
    }
    let bytes = list.len() as u32;
    put(&mut list, 0, bytes);
    put(&mut list, 8, count);
    list
}
struct Fixture {
    data: Vec<u8>,
    dir: usize,
    rows: Vec<usize>,
    descriptors: Vec<usize>,
    payloads: Vec<usize>,
}

fn build(nodes: &[Node<'_>]) -> Fixture {
    let mut data = vec![0; 64];
    data[..8].copy_from_slice(b"V5_CFV2\0");
    let mut dir = vec![0; 158];
    dir[..16].copy_from_slice(b"CATIA_V5 CB0001\0");
    dir[16..23].copy_from_slice(&[0x4e, 3, 0xe8, 0, 0x40, 0, 0x0c]);
    dir[23..25].copy_from_slice(&(nodes.len() as u16).to_be_bytes());
    dir[25..27].copy_from_slice(&(nodes.len() as u16 + 1).to_be_bytes());
    put(&mut dir, 64, 86);
    let mut rows = Vec::new();
    let mut descriptors = Vec::new();
    let mut payloads = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let id = i as u32 + 2;
        let list = child_list(id, nodes);
        let storage_payload = [list.as_slice()];
        let pieces = node.segments.unwrap_or(&storage_payload);
        let kind = 1 + u32::from(node.segments.is_some());
        let len = pieces.iter().map(|v| v.len() as u32).sum();
        let h = dir.len();
        rows.push(h);
        dir.resize(h + 79, 0);
        put(&mut dir, h, node.parent);
        put(&mut dir, h + 4, kind);
        put(&mut dir, h + 8, len);
        dir.extend((2 * (node.name.encode_utf16().count() as u16 + 1)).to_le_bytes());
        dir.extend(
            node.name
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes),
        );
        dir.push(0);
        let ds = dir.len();
        descriptors.push(ds);
        dir.resize(ds + 84, 0);
        dir[ds..ds + 2].copy_from_slice(&(86 + 20 * pieces.len() as u16).to_be_bytes());
        put(&mut dir, ds + 2, id);
        dir[ds + 6..ds + 8].copy_from_slice(&(kind as u16).to_be_bytes());
        put(&mut dir, ds + 8, kind);
        put(&mut dir, ds + 12, len);
        put(&mut dir, ds + 80, pieces.len() as u32);
        payloads.push(data.len());
        let mut logical = 0;
        for (j, piece) in pieces.iter().enumerate() {
            let size = piece.len() as u32;
            for x in [data.len() as u32, size, size, logical, j as u32 + 1] {
                dir.extend(x.to_be_bytes());
            }
            data.extend_from_slice(piece);
            data.extend([0xa5; 7]);
            logical += size;
        }
    }
    dir.extend((dir.len() as u32 + 12).to_be_bytes());
    dir.extend(b"CB__END\0");
    let start = data.len();
    put(&mut data, 8, start as u32);
    put(&mut data, 12, dir.len() as u32);
    data.extend(dir);
    for offset in rows.iter_mut().chain(&mut descriptors) {
        *offset += start;
    }
    Fixture {
        data,
        dir: start,
        rows,
        descriptors,
        payloads,
    }
}

fn parsed(data: &[u8]) -> ContainerInfo {
    let result = inspect(data, &ParseOptions::default());
    assert_ne!(
        result.report.status,
        ParseStatus::Rejected,
        "{:?}",
        result.report
    );
    result.value.unwrap().container.unwrap()
}

fn rejected(data: &[u8], limits: ParseLimits, code: Code) {
    let result = inspect(data, &ParseOptions { limits });
    assert_eq!(
        result.report.status,
        ParseStatus::Rejected,
        "{:?}",
        result.report
    );
    assert_eq!(result.report.diagnostics.last().unwrap().code, code);
}

#[test]
fn counted_names_keep_real_leading_characters_and_utf16_source() {
    let long = format!("@{}", "x".repeat(30));
    let extended = "面".repeat(130);
    let f = build(&[
        storage(0, ".root"),
        storage(2, "A"),
        storage(2, "B"),
        stream(3, &long, &[b"one"]),
        stream(4, &long, &[b"two"]),
        stream(3, "\u{3}6図面🔧", &[b"abc"]),
        stream(3, "\u{5}B", &[]),
        stream(4, &extended, &[b"x"]),
    ]);
    let c = parsed(&f.data);
    let a = c.child(0, 3, EntryKind::Stream, &long).unwrap();
    let b = c.child(0, 4, EntryKind::Stream, &long).unwrap();
    assert_ne!(a.id, b.id);
    assert_eq!(a.name.as_deref(), Some(long.as_str()));
    assert_eq!(a.name_form, NameForm::CountedUtf16Le);
    assert_eq!(a.entry.as_ref().unwrap().id, 5);
    assert_eq!(b.entry.as_ref().unwrap().parent_id, 4);
    assert_eq!(c.streams[6].name.as_deref(), Some(extended.as_str()));
    let item = c.child(0, 3, EntryKind::Stream, "\u{3}6図面🔧").unwrap();
    assert_eq!(item.name.as_deref(), Some("6図面🔧"));
    let entry = item.entry.as_ref().unwrap();
    let r = entry.name_range;
    assert_eq!(
        &f.data[r.offset as usize..r.end().unwrap() as usize],
        entry
            .raw_name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    );
    let empty = &c.directories[0].unadmitted_descriptors[0];
    assert_eq!(empty.name, "B");
    assert_eq!(empty.entry.as_ref().unwrap().raw_name, "\u{5}B");
    assert_eq!(empty.entry.as_ref().unwrap().id, 8);
    assert!(c.child(0, 3, EntryKind::Stream, "\u{5}B").is_none());
}

#[test]
fn a_counted_directory_cannot_be_rescanned_as_unframed_descriptors() {
    let f = build(&[storage(0, ".root"), stream(2, "Name", &[b"x"])]);
    let h = f.rows[1];
    let d = f.descriptors[1];
    for at in [
        f.dir + 16,
        f.dir + 20,
        f.dir + 22,
        f.dir + 24,
        f.dir + 26,
        f.dir + 67,
        h + 7,
        h + 11,
        h + 79,
        h + 80,
        d - 3,
        d - 1,
        d + 1,
        d + 5,
        d + 7,
        d + 11,
        d + 15,
        d + 83,
        f.data.len() - 9,
    ] {
        let mut damaged = f.data.clone();
        damaged[at] ^= 1;
        rejected(&damaged, ParseLimits::default(), Code::DescriptorInvalid);
    }
    for unit in [0u16, 0xd800, 0xdc00, 3, 5] {
        let mut damaged = f.data.clone();
        damaged[h + 83..h + 85].copy_from_slice(&unit.to_le_bytes());
        rejected(&damaged, ParseLimits::default(), Code::DescriptorInvalid);
    }
}

#[test]
fn child_lists_require_the_same_owner_identity_kind_name_and_terminator() {
    let f = build(&[
        storage(0, ".root"),
        stream(2, "one", &[b"abc"]),
        stream(2, "two", &[]),
    ]);
    let root = f.payloads[0];
    for at in [
        root + 3,
        root + 7,
        root + 11,
        root + 15,
        root + 19,
        root + 21,
        root + 25,
        root + 27,
        root + 33,
        f.rows[0] + 3,
        f.rows[1] + 3,
    ] {
        let mut damaged = f.data.clone();
        damaged[at] ^= 1;
        rejected(
            &damaged,
            ParseLimits::default(),
            Code::DirectoryHierarchyInvalid,
        );
    }
    let mut duplicate = f.data.clone();
    put(&mut duplicate, root + 12 + 22 + 4, 3);
    rejected(
        &duplicate,
        ParseLimits::default(),
        Code::DirectoryHierarchyInvalid,
    );
    for other in [
        build(&[storage(0, "root"), storage(4, "left"), storage(3, "right")]),
        build(&[storage(0, "root"), stream(99, "orphan", &[b"?"])]),
        build(&[storage(0, "root"), storage(3, "self")]),
    ] {
        rejected(
            &other.data,
            ParseLimits::default(),
            Code::DirectoryHierarchyInvalid,
        );
    }
}

#[test]
fn name_count_extent_and_work_limits_cover_counted_entries_and_child_lists() {
    let f = build(&[
        storage(0, "r"),
        stream(2, "ABCD", &[b"x"]),
        stream(2, "Z", &[]),
    ]);
    let limits = ParseLimits::default();
    rejected(
        &f.data,
        ParseLimits {
            max_name_bytes: 7,
            ..limits
        },
        Code::NameLimitExceeded,
    );
    rejected(
        &f.data,
        ParseLimits {
            max_streams: 2,
            ..limits
        },
        Code::StreamCountExceeded,
    );
    rejected(
        &f.data,
        ParseLimits {
            max_scan_steps: 12,
            ..limits
        },
        Code::ScanLimitExceeded,
    );
    rejected(
        &f.data,
        ParseLimits {
            max_extents: 1,
            ..limits
        },
        Code::ExtentCountExceeded,
    );
}

fn wrap(inner: &[u8], cut: usize) -> Fixture {
    build(&[
        storage(0, "outer"),
        stream(2, "body", &[&inner[..cut], &inner[cut..]]),
    ])
}

#[test]
fn nested_streams_are_mapped_across_noncontiguous_owner_extents() {
    let inner = build(&[storage(0, "inner"), stream(2, "split", &[b"one-two"])]);
    let outer = wrap(&inner.data, inner.payloads[1] + 3);
    rejected(
        &outer.data,
        ParseLimits {
            max_streams: 3,
            ..ParseLimits::default()
        },
        Code::StreamCountExceeded,
    );
    let c = parsed(&outer.data);
    assert_eq!(c.directories.len(), 2);
    assert_eq!(c.directories[1].owner_stream_ids, [1]);
    let split = c.child(1, 2, EntryKind::Stream, "split").unwrap();
    assert_eq!(split.extents.len(), 2);
    assert_eq!(split.extents[1].logical_offset, 3);
    assert_eq!(
        split.extents[1].file_range.offset,
        split.extents[0].file_range.offset + 10
    );
    assert_eq!(
        reconstruct_stream(&outer.data, split, &ParseLimits::default()).unwrap(),
        b"one-two"
    );
    rejected(
        &outer.data,
        ParseLimits {
            max_extents: 5,
            ..ParseLimits::default()
        },
        Code::ExtentCountExceeded,
    );

    // The directory itself must still fit in one owner extent.
    let unsupported = wrap(&inner.data, inner.dir + 10);
    let result = inspect(&unsupported.data, &ParseOptions::default());
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|d| d.code == Code::NestedStorageUnsupported)
    );
    assert_eq!(
        result.value.unwrap().container.unwrap().directories.len(),
        1
    );

    let mut out_of_bounds = inner.data.clone();
    put(
        &mut out_of_bounds,
        inner.descriptors[1] + 84,
        inner.dir as u32 - 1,
    );
    rejected(
        &wrap(&out_of_bounds, inner.payloads[1] + 3).data,
        ParseLimits::default(),
        Code::ExtentRangeInvalid,
    );
}

#[test]
fn scene_selection_requires_unique_siblings_instead_of_the_largest_payload() {
    let original = include_bytes!("../../../../tests/fixtures/topology/box.cfv2");
    let c = parsed(original);
    let payload =
        |id| reconstruct_stream(original, c.stream(id).unwrap(), &ParseLimits::default()).unwrap();
    let main = payload(1);
    let surf = payload(2);
    let decoy = vec![0u8; main.len() + 100];
    let main_segments = [main.as_slice()];
    let surf_segments = [surf.as_slice()];
    let other_segments = [decoy.as_slice()];
    for (parent, additional, complete) in [(3, 4, true), (4, 4, false), (3, 3, false)] {
        let inner = build(&[
            storage(0, "inner"),
            storage(2, "SceneGraph"),
            storage(2, "Header"),
            stream(3, "MainDataStream", &main_segments),
            stream(parent, "SurfacicReps", &surf_segments),
            stream(additional, "MainDataStream", &other_segments),
        ]);
        let outer = wrap(&inner.data, inner.payloads[3] + 100);
        let outcome = decode_brep(&outer.data, &ParseOptions::default());
        assert_eq!(
            outcome.report.features.topology == FeatureStatus::Complete,
            complete
        );
        let doc = outcome.value.unwrap();
        if complete {
            let g = &doc.geometry.populations[0];
            assert_eq!(g.face_count, 6);
        } else {
            assert_eq!(
                doc.geometry.unresolved[0].code,
                Code::GeometryPopulationAmbiguous
            );
            assert!(doc.geometry.populations.is_empty());
        }
    }
}
