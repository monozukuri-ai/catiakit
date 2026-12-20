//! Counted CFV2 + OSMX fixtures, built independently from the reader.
//! Native models are not required for these tests.
use super::*;
use catiakit_core::{
    DocumentInfo, MetadataInfo, MetadataState, ParseOutcome,
    metadata::{PositionComponents, StreamSpan},
};
const PROPERTY: &str = "\u{3}CATStorageProperty";
const OWNER: &str = "11111111_11111111_11111111_11111111";
const CONTENT: &str = "Cont_11111111_11111111_11111111_11111111";
const PRODUCT: &str = "ASMPRODUCT";
const PART: &str = "部品 |\u{2} X";

fn declaration(kind: u8, name: &str) -> Vec<u8> {
    let mut d = vec![0; 126];
    d[0] = b'M';
    d.extend(b"\x34\x12CATStorageProperty\x80\x01\0\0\0\0\x22\x0c\0\0\0\x34\x01");
    d.extend([kind, 0]);
    d.extend(b"\x34\x10CATUnicodeString");
    for _ in 0..2 {
        d.extend([0xa0, 2, 0, 0, 0, 0, 0x34, name.len() as u8]);
        d.extend(name.as_bytes());
        d.push(0x9f);
    }
    d.extend([0x3b, 16]);
    d.extend([0x11; 16]);
    d.extend(b"\x9f\x36\x08FINJPL  ");
    d
}
fn document(kind: &str, app: &str, content: &[u8]) -> Vec<u8> {
    build(&[
        storage(0, "root"),
        storage(2, "CATIA1"),
        stream(3, PROPERTY, &[&declaration(2, kind)]),
        storage(3, OWNER),
        stream(5, PROPERTY, &[&declaration(3, app)]),
        stream(5, CONTENT, &[content]),
    ])
    .data
}
fn part(content: &[u8]) -> Vec<u8> {
    document("CATPart", "CATProdCont", content)
}

fn atom(n: u32) -> Vec<u8> {
    if n < 80 {
        vec![0x81 + n as u8]
    } else if n < 5120 {
        vec![0xd1 + (n / 256) as u8, n as u8]
    } else {
        [&[0x80][..], &n.to_le_bytes()].concat()
    }
}
fn frame(tag: u8, payload: &[u8]) -> Vec<u8> {
    [
        &[0x7c, tag][..],
        &(payload.len() as u32 + 6).to_le_bytes(),
        payload,
    ]
    .concat()
}

#[derive(Default)]
struct Table {
    strings: Vec<String>,
    entities: Vec<u8>,
    graph: Vec<u8>,
    largest: u32,
}
struct Row {
    id: u32,
    class: &'static str,
    name: &'static str,
    owner: Option<u32>,
    external: Option<u8>,
    key: u32,
    nested_target: Option<u32>,
    values: Vec<u8>,
    links: Vec<u8>,
    suffix: Vec<u8>,
}
impl Row {
    fn new(id: u32, class: &'static str, owner: Option<u32>) -> Self {
        Self {
            id,
            class,
            name: class,
            owner,
            external: None,
            key: 1,
            nested_target: None,
            values: Vec::new(),
            links: Vec::new(),
            suffix: vec![0x81, 0x49],
        }
    }
    fn attr(&mut self, t: &mut Table, key: &str, tag: u16, payload: &[u8]) {
        self.values.extend(t.sel(key));
        self.values.extend([0x82, 0xe8]);
        self.values.extend(tag.to_be_bytes());
        self.values.push(0x37);
        self.values.extend(payload);
        self.values.push(0xfe);
    }
    fn text(&mut self, t: &mut Table, key: &str, value: &str) {
        let ordinal = t.sel(value);
        self.attr(
            t,
            key,
            if key == "_PartNumber" { 0xc112 } else { 0xc012 },
            &ordinal,
        );
    }
    fn one(&mut self, t: &mut Table, key: &str, id: u32) {
        let tag = match key {
            "_RefProduct" => 0xc117,
            "DrwDressUp" | "Sketch" => 0xc41a,
            "Text1" | "Text2" => 0xc81a,
            _ => 0xc01a,
        };
        self.attr(t, key, tag, &[0xfe]);
        self.links.extend(t.sel(key));
        self.links.extend(atom(id));
    }
    fn list(&mut self, t: &mut Table, key: &str, ids: &[u32]) {
        let tag = match key {
            "_Component" | "DrwTextList" | "DrwCalloutList" | "Operator" => 0xf41a,
            "CellList" => 0xe41a,
            _ => 0xe01a,
        };
        self.attr(t, key, tag, &[0xfe]);
        self.links.extend(t.sel(key));
        self.links.extend(atom(ids.len() as u32));
        if !ids.is_empty() {
            self.links.push(0x81)
        }
        for &id in ids {
            self.links.extend(atom(id));
            self.links.push(0x81);
        }
    }
}
impl Table {
    fn new() -> Self {
        let mut t = Self::default();
        let mut row = Row::new(1, "CATCatalogManager", None);
        row.name = "catalogManager";
        t.add(row);
        t
    }
    fn sel(&mut self, text: &str) -> Vec<u8> {
        let index = self
            .strings
            .iter()
            .position(|x| x == text)
            .unwrap_or_else(|| {
                self.strings.push(text.into());
                self.strings.len() - 1
            });
        if index < 202 {
            vec![0x34 + index as u8]
        } else {
            [&[0x32][..], &(index as u32 + 1).to_le_bytes()].concat()
        }
    }
    fn add(&mut self, mut row: Row) {
        let mut d = vec![u8::from(row.id == 1), 4];
        d.extend(self.sel(row.class));
        d.extend(self.sel(row.name));
        d.push(0xea);
        d.extend(row.id.to_le_bytes());
        d.extend([0x80, 0xea, 0xfe, 0x32, 0, 0, 0x81, 0x81, 0x81, 3, 0x82]);
        row.values.push(0xfe);
        let mut entity = vec![if row.class == "String" { 2 } else { 0 }];
        entity.extend(frame(6, &d));
        entity.extend(frame(7, &row.values));
        entity.extend(row.suffix);
        self.entities.extend(frame(5, &entity));
        let mut g = if row.id == 1 {
            vec![1, 0x34]
        } else {
            let mut g = vec![if row.nested_target.is_some() {
                0x1c
            } else if row.owner.is_some() {
                0x14
            } else {
                4
            }];
            if let Some(byte) = row.external {
                g.extend([0, 0xe5, 46, 0, 0, 0, 0x11, 3]);
                g.extend([byte; 16]);
                g.extend([7, 0, 0, 0, 5, 0, 9]);
                let target =
                    row.nested_target
                        .unwrap_or(if row.class == "PRDBAGREP" { 3 } else { 2 });
                g.extend(target.to_le_bytes());
                g.extend([0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0]);
            } else {
                g.push(1)
            }
            g.extend(atom(row.key));
            if row.nested_target.is_some() {
                g.extend(atom(1));
            }
            if let Some(owner) = row.owner {
                g.extend(atom(owner));
            }
            g
        };
        row.links.push(0xfe);
        g.extend(frame(10, &row.links));
        self.graph.extend(frame(9, &g));
        self.largest = self.largest.max(row.id);
    }
    fn finish(mut self) -> Vec<u8> {
        let mut b = b"OSMX\xa7\x82\0\x03\0\0\0abc\x04V5R\xe7\x04LS=0".to_vec();
        let offset = b.len();
        b.extend([0; 4]);
        b.extend(frame(12, &[0x81]));
        b.extend(atom(self.largest));
        self.entities.push(0xde);
        b.extend(frame(4, &self.entities));
        b.extend(frame(8, &self.graph));
        b.extend(frame(11, &[0x81]));
        b.push(0xfe);
        let at = b.len() as u32;
        b[offset..offset + 4].copy_from_slice(&at.to_le_bytes());
        let mut names = atom(self.strings.len() as u32);
        for value in self.strings {
            if value.len() >= 255 {
                names.push(0);
                names.extend((value.len() as u32).to_le_bytes())
            } else {
                names.push(value.len() as u8 + 1)
            }
            names.extend(value.as_bytes());
        }
        b.extend(frame(2, &names));
        b
    }
}

fn root(t: &mut Table) -> Row {
    let mut row = Row::new(2, PRODUCT, None);
    row.name = PART;
    row.text(t, "_PartNumber", PART);
    row.one(t, "_RefProduct", 2);
    row
}

fn decode(data: &[u8]) -> MetadataInfo {
    let result = inspect(data, &ParseOptions::default());
    assert_ne!(
        result.report.status,
        ParseStatus::Rejected,
        "{:?}",
        result.report.diagnostics
    );
    let encoded = serde_json::to_vec(&result).unwrap();
    let back: ParseOutcome<DocumentInfo> = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(result, back);
    let m = result.value.unwrap().metadata.unwrap();
    assert!(
        m.product.is_some() || m.drawing.is_some(),
        "{:?}",
        result.report.diagnostics
    );
    m
}
fn unassigned(data: &[u8], code: Code) {
    let result = inspect(data, &ParseOptions::default());
    assert_eq!(result.report.status, ParseStatus::Partial);
    let m = result.value.unwrap().metadata.unwrap();
    assert!(m.product.is_none() && m.drawing.is_none());
    assert!(m.storage.document.is_some());
    assert!(
        result.report.diagnostics.iter().any(|d| d.code == code),
        "{:?}",
        result.report.diagnostics
    );
}
fn raw(data: &[u8], source: &StreamSpan) -> Vec<u8> {
    source
        .file_ranges
        .iter()
        .flat_map(|r| &data[r.offset as usize..r.end().unwrap() as usize])
        .copied()
        .collect()
}

#[test]
fn owned_product_preserves_references_empty_values_and_fragmented_utf8() {
    let mut t = Table::new();
    for i in 2..202 {
        t.sel(&format!("key{i}"));
    }
    let mut row = root(&mut t);
    row.text(&mut t, "_Revision", "");
    row.text(&mut t, "_Nomenclature", &"長".repeat(100));
    t.add(row);
    let b = t.finish();
    let i = b
        .windows(PART.len())
        .position(|x| x == PART.as_bytes())
        .unwrap()
        + 1;
    let data = build(&[
        storage(0, "root"),
        storage(2, "CATIA1"),
        stream(3, PROPERTY, &[&declaration(2, "CATPart")]),
        storage(3, OWNER),
        stream(5, PROPERTY, &[&declaration(3, "CATProdCont")]),
        stream(5, CONTENT, &[&b[..i], &b[i..]]),
        stream(2, CONTENT, &[&b]),
    ])
    .data;
    let product = decode(&data).product.unwrap();
    assert_eq!(product.part_number.ordinal, 203);
    assert_eq!(
        raw(&data, &product.part_number.source),
        [0x32, 203, 0, 0, 0]
    );
    assert_eq!(product.part_number.value, PART);
    assert_eq!(product.definition_name.value, PART);
    assert_ne!(product.part_number.source, product.definition_name.source);
    assert_eq!(product.part_number.dictionary_source.file_ranges.len(), 2);
    assert_eq!(
        raw(&data, &product.part_number.dictionary_source),
        PART.as_bytes()
    );
    assert_eq!(product.revision.unwrap().value, "");
    assert_eq!(product.nomenclature.unwrap().value, "長".repeat(100));
    assert!(product.description_ref.is_none());
    assert_ne!(
        product.source.entity.logical_offset,
        product.source.graph.logical_offset
    );
}

#[test]
fn conflicting_duplicate_and_embedded_attributes_do_not_supply_a_part_number() {
    let mut t = Table::new();
    let mut row = root(&mut t);
    row.name = "different";
    t.add(row);
    unassigned(&part(&t.finish()), Code::ObjectReferenceInvalid);
    let mut t = Table::new();
    let mut row = root(&mut t);
    row.text(&mut t, "_PartNumber", PART);
    t.add(row);
    unassigned(&part(&t.finish()), Code::ObjectValueInvalid);
    let mut t = Table::new();
    let mut row = Row::new(2, PRODUCT, None);
    row.name = PART;
    row.one(&mut t, "_RefProduct", 2);
    let false_key = t.sel("_PartNumber")[0];
    let false_val = t.sel(PART)[0];
    row.attr(
        &mut t,
        "Number",
        0xc007,
        &[
            0xe6, false_key, 0x81, 0xe8, 0xc1, 0x12, 0x37, false_val, 0xfe,
        ],
    );
    t.add(row);
    unassigned(&part(&t.finish()), Code::ObjectReferenceInvalid);
}

#[test]
fn ambiguous_or_wrong_storage_cannot_supply_fields() {
    let mut t = Table::new();
    let row = root(&mut t);
    t.add(row);
    let b = t.finish();
    for owner in [OWNER, "not-the-declared-id"] {
        let data = build(&[
            storage(0, "root"),
            storage(2, "CATIA1"),
            stream(3, PROPERTY, &[&declaration(2, "CATPart")]),
            storage(3, owner),
            stream(5, PROPERTY, &[&declaration(3, "CATProdCont")]),
            stream(5, CONTENT, &[&b]),
            stream(5, CONTENT, &[]),
        ])
        .data;
        unassigned(&data, Code::ObjectOwnerInvalid);
    }
    let other = document("CATPart", "CATDrwCont", &b);
    let out = inspect(&other, &ParseOptions::default()).value.unwrap();
    assert_eq!(out.kind, catiakit_core::DocumentKind::Part);
    let m = out.metadata.unwrap();
    assert!(m.product.is_none() && m.drawing.is_none());
}

fn sample_part() -> Vec<u8> {
    let mut t = Table::new();
    let row = root(&mut t);
    t.add(row);
    t.finish()
}

#[test]
fn object_frames_cannot_consume_padding_siblings_or_incomplete_tables() {
    let b = sample_part();
    for end in 1..b.len() {
        let result = inspect(&part(&b[..end]), &ParseOptions::default());
        assert_eq!(result.report.status, ParseStatus::Partial, "cut at {end}");
        let m = result.value.unwrap().metadata.unwrap();
        assert!(m.product.is_none() && m.storage.document.is_some());
        let opaque = m.scopes.last().unwrap();
        assert_eq!(opaque.grammar, "product_objects");
        assert_eq!(opaque.opaque_ranges[0].length, end as u64);
    }
    for tag in [2, 4, 5, 6, 7, 8, 9, 10, 11, 12] {
        let i = b.windows(2).position(|p| p == [0x7c, tag]).unwrap();
        for len in [5, u32::MAX] {
            let mut broken = b.clone();
            broken[i + 2..i + 6].copy_from_slice(&len.to_le_bytes());
            unassigned(&part(&broken), Code::ObjectFrameInvalid);
        }
    }
    let mut invalid = b.clone();
    *invalid.last_mut().unwrap() = 0xff;
    unassigned(&part(&invalid), Code::ObjectFrameInvalid);
    let mut bad_version = b;
    bad_version[4] = 0xff;
    unassigned(&part(&bad_version), Code::MetadataScopeUnsupported);
}

#[test]
fn duplicate_or_orphan_entities_and_out_of_range_selectors_invalidate_the_projection() {
    for id in [2, 3] {
        let mut t = Table::new();
        let row = root(&mut t);
        t.add(row);
        t.add(Row::new(id, PRODUCT, Some(2)));
        unassigned(&part(&t.finish()), Code::ObjectReferenceInvalid);
    }
    for ordinal in [
        &[0xfd][..],
        &[0x32, 0, 0, 0, 0],
        &[0x32, 0xff, 0xff, 0xff, 0xff],
    ] {
        let mut t = Table::new();
        let mut row = root(&mut t);
        row.attr(&mut t, "_Revision", 0xc012, ordinal);
        t.add(row);
        unassigned(&part(&t.finish()), Code::ObjectReferenceInvalid);
    }
}

#[test]
fn object_parsing_charges_metadata_limits_and_shared_dictionary_references() {
    let mut t = Table::new();
    let mut row = root(&mut t);
    for key in ["_Nomenclature", "_Revision", "_DescriptionRef"] {
        row.text(&mut t, key, &"x".repeat(2048));
    }
    t.add(row);
    let b = t.finish();
    let data = part(&b);
    let m = decode(&data);
    assert_eq!(m.product.unwrap().revision.unwrap().value.len(), 2048);
    let limits = ParseLimits::default();
    rejected(
        &data,
        ParseLimits {
            max_metadata_records: 7,
            ..limits
        },
        Code::MetadataRecordLimitExceeded,
    );
    rejected(
        &data,
        ParseLimits {
            max_metadata_steps: 200,
            ..limits
        },
        Code::MetadataStepLimitExceeded,
    );
    rejected(
        &data,
        ParseLimits {
            max_property_bytes: 2047,
            ..limits
        },
        Code::PropertyLimitExceeded,
    );
    // Fits both declarations and the source stream, but expanding three
    // aliases to the same 2 KiB string would exceed the retained byte cap.
    assert!(b.len() + 2 * declaration(3, "CATProdCont").len() < 4096);
    rejected(
        &data,
        ParseLimits {
            max_metadata_bytes: 4096,
            ..limits
        },
        Code::MetadataLimitExceeded,
    );
}

/// One Data row with five independently sized fields. Embedded OSMX
/// offsets are relative to that field, not the Data block.
fn product_data(osmx: &[u8], doc_id: u8) -> Vec<u8> {
    let mut data = vec![0; 16];
    data[0] = 1;
    data[8..16].copy_from_slice(&[1, 0, 5, 0, 1, 0, 0, 0]);
    let mut owner = 1u64.to_le_bytes().to_vec();
    owner.extend(b"V5USERID");
    owner.extend(
        [2u32, 1, 11, 0, 1, 0, 1, 0, 3, 2]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    owner.extend(b"CATProdCont\0\0\0\0\0");
    for (i, (ty, field)) in [
        (0x006cu16, &1u64.to_le_bytes()[..]),
        (0x2081, b"CATProdCont\0CATFeatCont\0"),
        (0x00f7, &[doc_id; 16]),
        (0x20c0, owner.as_slice()),
        (0x3ffc, osmx),
    ]
    .iter()
    .enumerate()
    {
        data.extend((i as u16 + 1).to_le_bytes());
        data.extend(ty.to_le_bytes());
        data.extend((field.len().div_ceil(8) as u32 + 1).to_le_bytes());
        data.extend_from_slice(field);
        data.resize(data.len().next_multiple_of(8), 0);
    }
    let len = (data.len() / 8) as u32;
    data[4..8].copy_from_slice(&len.to_le_bytes());
    data
}

fn product_document(osmx: &[u8], doc_id: u8) -> Vec<u8> {
    let data = product_data(osmx, doc_id);
    build(&[
        storage(0, "root"),
        storage(2, "CATIA1"),
        stream(3, PROPERTY, &[&declaration(2, "CATProduct")]),
        stream(3, "Data", &[&data]),
    ])
    .data
}

fn assembly(bag_parent: u32, bag_uid: u8, last: f64) -> Vec<u8> {
    let mut t = Table::new();
    let mut row = root(&mut t);
    row.list(&mut t, "_Component", &[8, 3]);
    t.add(row);
    let mut instance = Row::new(3, PRODUCT, Some(2));
    instance.external = Some(0x44);
    instance.name = "shared";
    instance.text(&mut t, "_InstanceName", "A");
    instance.list(&mut t, "_BagRepsList", &[6000]);
    t.add(instance);
    let mut other = Row::new(8, PRODUCT, Some(2));
    other.external = Some(0x44);
    other.key = 109;
    other.name = "shared";
    other.text(&mut t, "_InstanceName", "B");
    t.add(other);
    let mut bag = Row::new(6000, "PRDBAGREP", Some(bag_parent));
    bag.external = Some(bag_uid);
    let mut axis = vec![0x8d, 0x81, 0xe8, 0xe7, 0xe8];
    for f in [-1., 0., -0., 0., 0., 1., 2.5, 3.75, last] {
        axis.push(0xe6);
        axis.extend(f.to_le_bytes());
    }
    bag.attr(&mut t, "_Position", 0xf407, &axis);
    t.add(bag);
    t.finish()
}

#[test]
fn component_order_and_explicit_bag_links_survive_reused_definitions() {
    let original = assembly(3, 0x44, 5.);
    let data = product_document(&original, 0x11);
    let p = decode(&data).product.unwrap();
    assert_eq!(p.instances.len(), 2);
    let b = &p.instances[0];
    let a = &p.instances[1];
    assert_eq!(b.instance_name.value, "B");
    assert_eq!(a.instance_name.value, "A");
    assert_eq!(a.definition_name.value, b.definition_name.value);
    assert_eq!(a.reference_id_hex, b.reference_id_hex);
    assert_eq!(a.reference_entity_id, 2);
    assert_eq!((a.reference_key, b.reference_key), (1, 109));
    assert!(a.link_ordinal.is_none() && b.link_ordinal.is_none());
    assert!(b.position_candidates.is_empty());
    let pos = &a.position_candidates[0];
    assert_eq!(pos.source.owner_id, Some(3));
    assert_eq!(pos.source.entity_id, 6000);
    assert_eq!(pos.reference_entity_id, 3);
    let values = pos.components.values();
    assert_eq!(values, [0., 1., 0., -1., 0., 0., 0., 0., 1., 2.5, 3.75, 5.]);
    assert!(values[5].is_sign_negative());
    assert_eq!(raw(&data, &pos.source.entity)[..2], [0x7c, 5]);
    assert_eq!(
        raw(&data, &pos.attribute)[2..8],
        [0xe8, 0xf4, 7, 0x37, 0x8d, 0x81]
    );
    assert!(PositionComponents::try_from([f64::INFINITY; 12]).is_err());
}

#[test]
fn subassembly_references_keep_local_and_external_entity_ids_distinct() {
    for (uid, key, target) in [(5, 1, 18), (5, 2, 18), (6, 1, 18), (5, 1, 0)] {
        let mut t = Table::new();
        let mut row = root(&mut t);
        row.list(&mut t, "_Component", &[4]);
        t.add(row);
        let mut instance = Row::new(4, PRODUCT, Some(2));
        instance.external = Some(5);
        instance.text(&mut t, "_InstanceName", "subassembly");
        instance.list(&mut t, "_Component", &[7]);
        t.add(instance);
        let mut sub = Row::new(7, PRODUCT, Some(4));
        sub.external = Some(uid);
        sub.key = key;
        sub.nested_target = Some(target);
        t.add(sub);
        let data = product_document(&t.finish(), 0x11);
        if (uid, key, target) != (5, 1, 18) {
            unassigned(&data, Code::ObjectReferenceInvalid);
            continue;
        }
        let product = decode(&data).product.unwrap();
        assert_eq!(product.instances.len(), 1);
        let component = &product.instances[0].other_components[0];
        assert_eq!(component.source.entity_id, 7);
        assert_eq!(component.source.owner_id, Some(4));
        assert_eq!(component.reference_entity_id, 18);
    }
}

#[test]
fn wrong_document_wrong_bag_or_nonfinite_position_do_not_leak_partial_product() {
    unassigned(
        &product_document(&assembly(3, 0x44, 1.), 0x33),
        Code::ObjectOwnerInvalid,
    );
    for bad in [assembly(8, 0x44, 1.), assembly(3, 0x43, 1.)] {
        unassigned(&product_document(&bad, 0x11), Code::ObjectReferenceInvalid);
    }
    unassigned(
        &product_document(&assembly(3, 0x44, f64::NAN), 0x11),
        Code::ObjectValueInvalid,
    );
}

#[test]
fn similar_link_shapes_and_mismatched_application_owners_are_not_interchangeable() {
    let mut data = product_document(&assembly(3, 0x44, 1.), 0x11);
    let i = data.windows(8).position(|w| w == b"V5USERID").unwrap();
    for at in [i, i + 16] {
        data[at] ^= 1;
        unassigned(&data, Code::ObjectOwnerInvalid);
        data[at] ^= 1;
    }
    // Keep the value width, null payload and the link sequence unchanged.
    for (tag, other) in [(0xc117u16, 0xc017u16), (0xf41a, 0xe01a)] {
        let mut copy = data.clone();
        let mut seq = vec![0xe8];
        seq.extend(tag.to_be_bytes());
        seq.extend([0x37, 0xfe, 0xfe]);
        let i = copy.windows(seq.len()).position(|w| w == seq).unwrap();
        copy[i + 1..i + 3].copy_from_slice(&other.to_be_bytes());
        unassigned(&copy, Code::ObjectValueInvalid);
    }
}

fn link_table(keys: &[u32], last_id: u8) -> Vec<u8> {
    let mut b = vec![0; 126];
    b[0] = b'M';
    b.extend(b"\x34\x13CATDocumentProperty\x80\x01\0\0\0\0\x22\0\0\0\0\x22\x02\0\0\0");
    for (kind, id) in [("GenericLocate", 0x11), ("CATIA", 0x44), ("CATIA", last_id)] {
        let mut locator = vec![17, 3];
        locator.extend([id; 16]);
        locator.extend([0, 0, 0, 0, kind.len() as u8]);
        locator.extend(kind.as_bytes());
        locator.extend(22u32.to_le_bytes());
        locator.extend(b"\x05DocId\x0e\0\x01\x04File\x07CATPart");
        b.extend(b"\xe0\x02\0\0\0\0\x22\0\0\0\0\xe0\x03\0\0\0\0\x22");
        b.extend((locator.len() as u32).to_le_bytes());
        b.extend([0x3b, locator.len() as u8]);
        b.extend(locator);
        b.push(0x9f);
        for _ in 0..3 {
            b.extend([0x22, 0, 0, 0, 0]);
        }
        b.extend([0x21, 0, 0, 0x21, 0, 0, 0x9f]);
    }
    for key in keys {
        b.push(0x24);
        b.extend(key.to_le_bytes());
    }
    b.extend(b"\x9f\x36\x08FINJPL  ");
    b
}

#[test]
fn link_mapping_requires_the_owner_key_and_identifier_even_with_a_shared_id() {
    let data = product_data(&assembly(3, 0x44, 1.), 0x11);
    for (parent, keys, last_id, expected) in [
        (3, &[1, 109][..], 0x44, [Some(2), Some(1)]),
        (3, &[1, 109], 0x45, [None, Some(1)]),
        (3, &[1, 107], 0x44, [None, Some(1)]),
        (3, &[1, 1], 0x44, [None, None]),
        (3, &[1], 0x44, [None, None]),
        (2, &[1, 109], 0x44, [None, None]),
    ] {
        let doc = build(&[
            storage(0, "root"),
            storage(2, "CATIA1"),
            stream(3, PROPERTY, &[&declaration(2, "CATProduct")]),
            stream(3, "Data", &[&data]),
            stream(
                parent,
                "\u{3}CATDocumentProperty",
                &[&link_table(keys, last_id)],
            ),
        ])
        .data;
        let m = decode(&doc);
        assert_eq!(m.links.state, MetadataState::Present);
        let instances = &m.product.unwrap().instances;
        assert_eq!(
            [instances[0].link_ordinal, instances[1].link_ordinal],
            expected
        );
        let outcome = inspect(&doc, &ParseOptions::default());
        let missing = outcome
            .report
            .diagnostics
            .iter()
            .any(|d| d.code == Code::ProductLinkUnresolved);
        assert_eq!(missing, expected.contains(&None));
        assert_eq!(
            m.scopes.last().unwrap().state == MetadataState::Incomplete,
            missing
        );
    }
}

#[test]
fn external_record_length_and_bag_key_are_checked_before_admitting_the_position() {
    let mut osmx = assembly(3, 0x44, 1.);
    let start = osmx
        .windows(7)
        .rposition(|w| w == [0x14, 0, 0xe5, 46, 0, 0, 0])
        .unwrap();
    osmx[start + 7 + 46] = 0x83;
    unassigned(&product_document(&osmx, 0x11), Code::ObjectReferenceInvalid);
    osmx[start + 3] -= 1;
    unassigned(&product_document(&osmx, 0x11), Code::ObjectFrameInvalid);
}

fn drawing(rtf: &str, wrong_parent: bool) -> Vec<u8> {
    let mut t = Table::new();
    let mut doc = Row::new(2, "DrwDrawing", None);
    doc.name = "Drawing";
    doc.list(&mut t, "SheetList", &[3]);
    t.add(doc);
    let mut sheet = Row::new(3, "Sheet", Some(2));
    sheet.list(&mut t, "ViewList", &[7, 4]);
    sheet.text(&mut t, "Alias", "図面");
    t.add(sheet);
    for (id, name) in [(4, "A"), (7, "B")] {
        let mut view = Row::new(id, "View", Some(3));
        view.one(&mut t, "Name", id + 1);
        view.one(&mut t, "DrwDressUp", id + 2);
        t.add(view);
        let mut label = Row::new(id + 1, "String", Some(id));
        label.name = "Name";
        label.suffix = vec![0x84, 0x93, 0x82];
        label.suffix.extend(t.sel("String"));
        label.suffix.extend(t.sel(name));
        label.suffix.extend([0x81, 0x49]);
        t.add(label);
        let mut dress = Row::new(id + 2, "DrwDressUp", Some(id));
        dress.list(
            &mut t,
            "DrwTextList",
            if id == 4 { &[10, 12] } else { &[11] },
        );
        t.add(dress);
    }
    for (id, parent) in [(10, 6), (11, if wrong_parent { 6 } else { 9 })] {
        let mut row = Row::new(id, "DrwText", Some(parent));
        row.text(&mut t, "RTFString", rtf);
        row.text(&mut t, "DrwAliasName", "duplicate");
        t.add(row)
    }
    let mut table = Row::new(12, "DrwTable", Some(6));
    table.list(&mut t, "CellList", &[13]);
    t.add(table);
    let mut cell = Row::new(13, "DrwText", Some(12));
    cell.attr(&mut t, "DrwAliasName", 0xc012, &[0xfe]);
    cell.text(
        &mut t,
        "RTFString",
        r"{{\fonttbl}{\colortbl}{\ql\fs12\f1\cf1\expnd0 }}",
    );
    t.add(cell);
    // A null selector must not be decoded as the entry at ordinal 203.
    while t.strings.len() < 202 {
        t.sel(&format!("unused-{}", t.strings.len()));
    }
    t.sel("false alias");
    document("CATDrawing", "CATDrwCont", &t.finish())
}

#[test]
fn repeated_text_stays_in_source_order_and_is_bound_to_each_view() {
    let rtf = r"{{\fonttbl{\f1 A;}}{\colortbl}{\field{\*\dsindex2}{\fldrslt {\qr\fs2\f1\cf1\expnd0   1:2}}}{\ql\fs12\f1\cf1\b\expnd0 \par}{\qc\fs12\f1\cf1\expnd0 日本語\{x\}\\}}";
    let drawing = decode(&drawing(rtf, false)).drawing.unwrap();
    assert_eq!(drawing.sheets[0].alias.as_ref().unwrap().value, "図面");
    assert_eq!(drawing.views[0].name.as_ref().unwrap().value, "B");
    assert_eq!(drawing.views[1].name.as_ref().unwrap().value, "A");
    let texts = &drawing.texts;
    assert_eq!(texts.len(), 3);
    assert_eq!(texts[0].view_id, 4);
    assert_eq!(texts[1].view_id, 7);
    assert_eq!(texts[0].text.as_deref(), Some("  1:2\n日本語{x}\\"));
    assert_eq!(
        texts[0].rtf.dictionary_source,
        texts[1].rtf.dictionary_source
    );
    assert_ne!(texts[0].rtf.source, texts[1].rtf.source);
    assert_eq!(texts[0].alias.as_ref().unwrap().value, "duplicate");
    assert_eq!(texts[1].alias.as_ref().unwrap().value, "duplicate");
    assert_eq!(texts[2].table_id, Some(12));
    assert_eq!(texts[2].view_id, 4);
    assert_eq!(texts[2].text.as_deref(), Some(""));
    assert!(texts[2].alias.is_none());
}

#[test]
fn sketch_views_and_callout_text_keep_their_own_parents() {
    let mut t = Table::new();
    let mut doc = Row::new(2, "DrwDrawing", None);
    doc.list(&mut t, "SheetList", &[3]);
    t.add(doc);
    let mut sheet = Row::new(3, "Sheet", Some(2));
    sheet.list(&mut t, "ViewList", &[4]);
    t.add(sheet);
    let mut view = Row::new(4, "View", Some(3));
    view.one(&mut t, "DrwDressUp", 5);
    view.list(&mut t, "Operator", &[6]);
    view.list(&mut t, "DrwCalloutList", &[7]);
    t.add(view);
    t.add(Row::new(5, "DrwDressUp", Some(4)));
    let mut operator = Row::new(6, "Section", Some(4));
    operator.one(&mut t, "Sketch", 8);
    t.add(operator);
    let mut callout = Row::new(7, "DrwSectionCallout", Some(4));
    callout.one(&mut t, "Text2", 11);
    t.add(callout);
    let mut sketch = Row::new(8, "View", Some(6));
    sketch.one(&mut t, "DrwDressUp", 9);
    t.add(sketch);
    let mut dress = Row::new(9, "DrwDressUp", Some(8));
    dress.list(&mut t, "DrwTextList", &[10]);
    t.add(dress);
    for (id, owner) in [(10, 9), (11, 7)] {
        let mut text = Row::new(id, "DrwText", Some(owner));
        text.text(
            &mut t,
            "RTFString",
            r"{{\fonttbl}{\colortbl}{\ql\fs10\f1\cf1\expnd0 A}}",
        );
        t.add(text);
    }
    let data = document("CATDrawing", "CATDrwCont", &t.finish());
    let dr = decode(&data).drawing.unwrap();
    assert_eq!(dr.views.len(), 2);
    assert_eq!(dr.views[1].operator.as_ref().unwrap().entity_id, 6);
    assert_eq!(dr.views[1].sheet_id, 3);
    assert_eq!(dr.texts.len(), 2);
    assert_eq!(dr.texts[0].view_id, 8);
    assert!(dr.texts[0].callout.is_none());
    assert_eq!(dr.texts[1].view_id, 4);
    assert_eq!(dr.texts[1].callout.as_ref().unwrap().entity_id, 7);
    assert!(
        dr.texts
            .iter()
            .all(|t| t.alias.is_none() && t.text.as_deref() == Some("A"))
    );
}

#[test]
fn unrecognized_markup_keeps_the_raw_entry_without_guessing_a_suffix() {
    for rtf in [
        r"{{\fonttblOther}{\colortbl}{\ql\fs12\f1\cf1\expnd0 hidden}}",
        r"{{\fonttbl}{\colortbl}{\ql\fs12\f1\cf1\expnd0 first\unknown last}}",
        r"{{\fonttbl}{\colortbl}{\ql\fs12\f1\cf1\expnd0 missing}",
        r"{{\fonttbl}{\colortbl}{\field{\*\dsindex1}{\fldinst hidden}}}",
    ] {
        let input = drawing(rtf, false);
        let outcome = inspect(&input, &ParseOptions::default());
        assert!(
            outcome
                .report
                .diagnostics
                .iter()
                .any(|d| d.code == Code::DrawingTextUnsupported)
        );
        let metadata = decode(&input);
        assert_eq!(
            metadata.scopes.last().unwrap().state,
            MetadataState::Incomplete
        );
        let dr = metadata.drawing.unwrap();
        assert_eq!(dr.texts[0].rtf.value, rtf);
        assert!(dr.texts[0].text.is_none());
        assert_eq!(dr.texts[2].text.as_deref(), Some(""));
    }
    unassigned(&drawing("x", true), Code::ObjectReferenceInvalid);
}
