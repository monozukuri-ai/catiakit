//! Framing and reference validation. All offsets are logical stream offsets,
//! including those inside a CATProduct Data block.
use super::{Budget, Code, Family, Result, frame_error, issue, reference_error, unsupported};
use std::collections::{BTreeMap, BTreeSet};

/// A cursor constrained to one length-delimited region. A child can never
/// borrow the following frame to complete a truncated value.
#[derive(Clone, Copy)]
pub(super) struct Block<'a> {
    pub bytes: &'a [u8],
    pub offset: u64,
}

impl<'a> Block<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }
    pub fn len(self) -> u64 {
        self.bytes.len() as u64
    }
    pub fn empty(self) -> bool {
        self.bytes.is_empty()
    }
    pub fn take(&mut self, n: u64) -> Result<Self> {
        let (bytes, rest) = self
            .bytes
            .split_at_checked(usize::try_from(n).map_err(|_| frame_error(self.offset))?)
            .ok_or_else(|| frame_error(self.offset))?;
        let result = Self {
            bytes,
            offset: self.offset,
        };
        self.bytes = rest;
        self.offset += n;
        Ok(result)
    }
    pub fn until(mut self, end: u64) -> Result<Self> {
        self.take(
            end.checked_sub(self.offset)
                .ok_or_else(|| frame_error(self.offset))?,
        )
    }
    pub fn done(self) -> Result<()> {
        if self.empty() {
            Ok(())
        } else {
            Err(frame_error(self.offset))
        }
    }
    pub fn peek(self) -> Option<u8> {
        self.bytes.first().copied()
    }
    pub fn expect(&mut self, v: u8) -> Result<()> {
        if self.peek() != Some(v) {
            return Err(frame_error(self.offset));
        }
        self.take(1)?;
        Ok(())
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?.bytes[0])
    }
    fn word<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N as u64)?
            .bytes
            .try_into()
            .map_err(|_| frame_error(self.offset))
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.word()?))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.word()?))
    }
    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.word()?))
    }
    /// The one-byte form starts at zero; the long form stores the value
    /// itself. This also applies to wide entity ids above 5120.
    pub fn atom(&mut self) -> Result<u32> {
        let at = self.offset;
        match self.u8()? {
            0x80 => self.u32(),
            tag @ 0x81..=0xd0 => Ok(u32::from(tag - 0x81)),
            tag @ 0xd1..=0xe4 => Ok(u32::from(tag - 0xd1) * 256 + u32::from(self.u8()?)),
            _ => Err(frame_error(at)),
        }
    }
    pub fn sized(&mut self) -> Result<Self> {
        let len = self.u32()?;
        self.take(u64::from(len))
    }
    fn frame(&mut self, kind: u8) -> Result<Self> {
        let start = self.offset;
        self.expect(0x7c)?;
        self.expect(kind)?;
        let size = self
            .u32()?
            .checked_sub(6)
            .ok_or_else(|| frame_error(start))?;
        self.take(u64::from(size))
    }
    fn units(&mut self, header: u64) -> Result<Self> {
        let size = u64::from(self.u32()?) * 8;
        self.take(
            size.checked_sub(header)
                .ok_or_else(|| frame_error(self.offset))?,
        )
    }
}

/// Walk the eight-byte-unit records of Data, then the typed fields in the
/// application record. Matching both names and the root UUID prevents
/// unrelated application blocks from supplying product attributes.
pub(super) fn data_block<'a>(
    mut data: Block<'a>,
    doc_id: &str,
    budget: &mut Budget<'_>,
) -> Result<Block<'a>> {
    let mut result = None;
    while !data.empty() {
        let offset = data.offset;
        budget.record(offset)?;
        let record = data.u32()?;
        let mut row = data.units(8)?;
        let ty = row.u16()?;
        let count = row.u16()?;
        let ident = row.u32()?;
        if ty != 1 {
            return Err(unsupported(offset));
        }
        let mut fields = [None; 5];
        for i in 0..count {
            let field = row.offset;
            if row.u16()? != i + 1 {
                return Err(frame_error(field));
            }
            let kind = row.u16()?;
            let body = row.units(8)?;
            if let Some(slot) = fields.get_mut(usize::from(i)) {
                *slot = Some((kind, body));
            }
        }
        row.done()?;
        let [
            Some((0x6c, slot)),
            Some((0x2081, name)),
            Some((0xf7, id)),
            Some((0x20c0, owner)),
            Some((0x3ffc, content)),
        ] = fields
        else {
            continue;
        };
        if name.bytes != b"CATProdCont\0CATFeatCont\0" {
            continue;
        }
        if record != 1
            || count != 5
            || ident != 1
            || slot.bytes != 1u64.to_le_bytes()
            || id.len() != 16
            || super::super::hex(id.bytes) != doc_id
            || owner.len() != 72
            || !owner.bytes.starts_with(b"\x01\0\0\0\0\0\0\0V5USERID")
            || owner.bytes[24..32] != 11u64.to_le_bytes()
            || !owner.bytes.ends_with(b"CATProdCont\0\0\0\0\0")
            || result.replace(content).is_some()
        {
            return Err(issue(Code::ObjectOwnerInvalid, offset));
        }
    }
    result.ok_or_else(|| unsupported(0))
}

#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    pub text: &'a str,
    pub payload: Block<'a>,
}
#[derive(Clone, Copy)]
pub(super) struct Selection<'a> {
    pub entry: Entry<'a>,
    pub selector: Block<'a>,
    pub ordinal: u32,
}
pub(super) struct Dictionary<'a>(Vec<Entry<'a>>);

impl<'a> Dictionary<'a> {
    fn parse(mut body: Block<'a>, budget: &mut Budget<'_>) -> Result<Self> {
        let count = body.atom()?;
        if count == 0 || u64::from(count) > body.len() {
            return Err(frame_error(body.offset));
        }
        let mut entries = Vec::new();
        let mut unique = BTreeSet::new();
        for _ in 0..count {
            let at = body.offset;
            budget.record(at)?;
            let n = match body.u8()? {
                0 => body.u32()?,
                n => u32::from(n - 1),
            };
            if u64::from(n) > budget.limits.max_property_bytes {
                return Err(issue(Code::PropertyLimitExceeded, at));
            }
            let payload = body.take(u64::from(n))?;
            let text =
                std::str::from_utf8(payload.bytes).map_err(|_| frame_error(payload.offset))?;
            if !unique.insert(text) {
                return Err(reference_error(payload.offset));
            }
            entries.push(Entry { text, payload });
        }
        body.done()?;
        Ok(Self(entries))
    }
    pub fn select(&self, c: &mut Block<'a>) -> Result<Selection<'a>> {
        let start = *c;
        let invalid = || reference_error(start.offset);
        let ordinal = match c.u8()? {
            0x32 => c.u32()?,
            // FE is the null/terminator byte. In particular, ordinal 203
            // uses 32 CB 00 00 00, not FE.
            k @ 0x34..=0xfd => u32::from(k - 0x33),
            _ => return Err(invalid()),
        };
        let index = ordinal.checked_sub(1).ok_or_else(invalid)?;
        let entry = *self.0.get(index as usize).ok_or_else(invalid)?;
        Ok(Selection {
            entry,
            ordinal,
            selector: start.until(c.offset)?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct External<'a> {
    pub id: &'a [u8],
    pub key: u32,
    pub entity_id: u32,
}

impl<'a> External<'a> {
    pub fn container(self) -> (&'a [u8], u32) {
        (self.id, self.key)
    }
}

pub(super) struct Object<'a> {
    pub id: u32,
    pub index: u32,
    pub class: &'a str,
    pub name: Selection<'a>,
    pub entity: Block<'a>,
    pub graph: Block<'a>,
    pub values: Block<'a>,
    pub suffix: Block<'a>,
    pub links: Block<'a>,
    pub form: u8,
    pub owner: Option<u32>,
    pub external: Option<External<'a>>,
}

pub(super) type Objects<'a> = BTreeMap<u32, Object<'a>>;

fn identifier(b: &mut Block<'_>) -> Result<u32> {
    b.expect(0xea)?;
    b.u32()
}

/// Check only the identity prefix of the non-nested records. Retain their
/// complete bytes as opaque even when a class name happens to match.
fn opaque_id<'a>(
    mut row: Block<'a>,
    graph: Block<'a>,
    dict: &Dictionary<'a>,
    lead: u8,
) -> Result<u32> {
    dict.select(&mut row)?;
    dict.select(&mut row)?;
    match lead {
        3 if graph.peek() == Some(0x10) => {}
        8 if graph.bytes == [0xfe] => {
            row.expect(0x80)?;
            row.take(5)?;
            row.atom()?;
            row.atom()?;
        }
        _ => return Err(unsupported(row.offset)),
    }
    identifier(&mut row)
}

/// Walk the suffix to the local type key; fixed-width bytes do not delimit
/// identities. The optional list has its own selector count.
fn definition<'a>(mut d: Block<'a>, dict: &Dictionary<'a>, lead: u8, flags: u8) -> Result<u32> {
    if d.bytes.starts_with(&[0xfe, 0xf6]) {
        d.take(18)?;
    } else {
        d.expect(0x80)?;
        d.take(5)?;
    }
    for _ in 0..3 + u8::from(flags & 8 != 0) {
        d.atom()?;
    }
    if !matches!(d.u8()?, 0 | 2 | 3) {
        return Err(unsupported(d.offset - 1));
    }
    if lead == 8 {
        let n = d.atom()?;
        for _ in 0..n {
            dict.select(&mut d)?;
        }
    }
    let key = d.atom()?;
    d.done()?;
    Ok(key)
}

fn parse_graph<'a>(obj: &mut Object<'a>, mut g: Block<'a>, key: u32) -> Result<()> {
    let invalid = || reference_error(obj.graph.offset);
    obj.form = g.u8()?;
    if obj.form == 1 {
        if obj.index != 0 || obj.class != "CATCatalogManager" {
            return Err(invalid());
        }
        g.expect(0x34)?;
    } else {
        match g.u8()? {
            1 => {
                if g.atom()? != key {
                    return Err(invalid());
                }
            }
            0 => {
                g.expect(0xe5)?;
                let mut reference = g.sized()?;
                reference.expect(0x11)?;
                reference.expect(3)?;
                let id = reference.take(16)?.bytes;
                // The observed envelope around the external entity id.
                // The final four bytes remain uninterpreted.
                if reference.take(7)?.bytes != [7, 0, 0, 0, 5, 0, 9] {
                    return Err(unsupported(reference.offset - 7));
                }
                let entity_id = reference.u32()?;
                if entity_id == 0 {
                    return Err(reference_error(reference.offset - 4));
                }
                if reference.take(13)?.bytes != [0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4] {
                    return Err(unsupported(reference.offset - 13));
                }
                reference.u32()?;
                reference.done()?;
                obj.external = Some(External {
                    id,
                    key: g.atom()?,
                    entity_id,
                });
            }
            _ => return Err(unsupported(g.offset - 1)),
        }
        obj.owner = match obj.form {
            0x04 => None,
            0x14 => Some(g.atom()?),
            0x1c | 0x54 => {
                g.atom()?;
                Some(g.atom()?)
            }
            _ => return Err(unsupported(obj.graph.offset)),
        };
    }
    let links = g.frame(10)?;
    g.done()?;
    if links.bytes.last() != Some(&0xfe) {
        return Err(frame_error(links.offset));
    }
    obj.links = links.until(links.offset + links.len() - 1)?;
    Ok(())
}

fn relevant(family: Family, class: &str, name: &str) -> bool {
    match family {
        Family::Drawing => {
            matches!(
                class,
                "DrwDrawing"
                    | "Sheet"
                    | "View"
                    | "DrwDressUp"
                    | "DrwTable"
                    | "DrwText"
                    | "DftBalloon"
                    | "DrwWelding"
                    | "DftGDT"
                    | "DftRough"
                    | "DrwDatumFeature"
                    | "DrwSectionCallout"
                    | "DrwDetailCallout"
                    | "DrwProjectionCallout"
                    | "DrwBox3D"
                    | "Section"
                    | "QuickDetail"
                    | "Projection"
            ) || (class == "String" && name == "Name")
        }
        _ => matches!(class, "ASMPRODUCT" | "PRDBAGREP"),
    }
}

fn push_opaque<'a>(ranges: &mut Vec<Block<'a>>, input: Block<'a>, block: Block<'a>) -> Result<()> {
    if let Some(last) = ranges.last_mut()
        && last.offset + last.len() == block.offset
    {
        let mut source = input;
        source.take(last.offset - input.offset)?;
        *last = source.take(last.len() + block.len())?;
    } else if !block.empty() {
        ranges.push(block);
    }
    Ok(())
}

/// Parse the header up to the object table. The dictionary offset is
/// relative to OSMX, independently of the enclosing stream's start.
fn header(b: &mut Block<'_>) -> Result<(u64, u32)> {
    let origin = b.offset;
    if !b.bytes.starts_with(b"OSMX") {
        return Err(unsupported(origin));
    }
    b.take(4)?;
    let version = b.u8()?;
    if !matches!(version, 0xa4 | 0xa5 | 0xa7) {
        return Err(unsupported(origin + 4));
    }
    b.expect(0x82)?;
    b.expect(0)?;
    b.sized()?;
    let size = b
        .u8()?
        .checked_sub(1)
        .ok_or_else(|| frame_error(b.offset - 1))?;
    b.take(u64::from(size))?;
    b.expect(0xe7)?;
    if !matches!(b.u8()?, 4 | 5) {
        return Err(unsupported(b.offset - 1));
    }
    if version == 0xa7 && b.take(4)?.bytes != b"LS=0" {
        return Err(unsupported(b.offset - 4));
    }
    let dictionary = origin + u64::from(b.u32()?);
    b.frame(12)?;
    let largest = b.atom()?;
    Ok((dictionary, largest))
}

type Decoded<'a> = (Dictionary<'a>, Objects<'a>, Vec<Block<'a>>);

pub(super) fn decode<'a>(
    input: Block<'a>,
    family: Family,
    budget: &mut Budget<'_>,
) -> Result<Decoded<'a>> {
    let mut cursor = input;
    let (dictionary, largest) = header(&mut cursor)?;
    let mut rows = cursor.frame(4)?;
    let mut graphs = cursor.frame(8)?;
    let extra = cursor.offset;
    cursor.frame(11)?;
    cursor.expect(0xfe)?;
    if cursor.offset != dictionary {
        return Err(frame_error(cursor.offset));
    }
    let dict = Dictionary::parse(cursor.frame(2)?, budget)?;
    if family == Family::Product && cursor.len() < 8 && cursor.bytes.iter().all(|&b| b == 0) {
        cursor.take(cursor.len())?;
    }
    cursor.done()?;
    let mut result = Objects::new();
    let mut skipped = vec![input.until(rows.offset - 6)?];
    let mut other_graphs = Vec::new();
    let mut previous = 0;
    let mut index = 0u32;
    while rows.peek() != Some(0xde) {
        budget.record(rows.offset)?;
        let start = rows;
        let mut row = rows.frame(5)?;
        let entity = start.until(rows.offset)?;
        let begin = graphs;
        let g = graphs.frame(9)?;
        let graph = begin.until(graphs.offset)?;
        let lead = row.u8()?;
        let mut kept = false;
        let id = match lead {
            0 | 2 => {
                let mut d = row.frame(6)?;
                let values = row.frame(7)?;
                let layout = d.u8()?;
                let flags = d.u8()?;
                if !matches!(layout, 0 | 1 | 8) || flags & !0x0d != 0 {
                    return Err(unsupported(d.offset - 2));
                }
                let class = dict.select(&mut d)?.entry.text;
                let name = dict.select(&mut d)?;
                let id = identifier(&mut d)?;
                let field = definition(d, &dict, layout, flags)?;
                let mut obj = Object {
                    id,
                    index,
                    class,
                    name,
                    entity,
                    graph,
                    values,
                    suffix: row,
                    links: g,
                    form: 0,
                    owner: None,
                    external: None,
                };
                parse_graph(&mut obj, g, field)?;
                if index == 0 && (obj.form != 1 || id != 1) {
                    return Err(reference_error(entity.offset));
                }
                if relevant(family, class, name.entry.text) {
                    let valid_tail =
                        matches!(row.bytes, [0x81, 0x49 | 0x09] | [0x80, _, _, _, _, _])
                            || (row.len() == 18 && row.bytes.starts_with(&[0xfe, 0xf6]));
                    if class != "String" && (lead != 0 || !valid_tail) {
                        return Err(unsupported(row.offset));
                    }
                    result.insert(id, obj);
                    kept = true;
                }
                id
            }
            3 | 8 if index != 0 => opaque_id(row, g, &dict, lead)?,
            _ => return Err(unsupported(entity.offset)),
        };
        if id <= previous || id > largest {
            return Err(reference_error(entity.offset));
        }
        previous = id;
        if !kept {
            push_opaque(&mut skipped, input, entity)?;
            push_opaque(&mut other_graphs, input, graph)?;
        }
        index = index
            .checked_add(1)
            .ok_or_else(|| frame_error(entity.offset))?;
    }
    rows.expect(0xde)?;
    rows.done()?;
    graphs.done()?;
    skipped.extend(other_graphs);
    let mut tail = input;
    tail.take(extra - input.offset)?;
    skipped.push(tail.until(dictionary)?);
    Ok((dict, result, skipped))
}
