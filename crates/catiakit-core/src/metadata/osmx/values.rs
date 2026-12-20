//! Sequential typed values in a 7C07 frame and the associated 7C0A links.
//! The byte FE inside a binary64, a wide ordinal, or a counted packet is
//! data. An unknown layout stops the walk; no search for the next key.
use super::{
    Block, Code, Dictionary, Evidence, Object, Objects, Result, Selection, issue, reference_error,
    unsupported, value_error,
};
use crate::metadata::{CatalogText, PositionComponents};
use std::collections::{BTreeMap, BTreeSet};

struct Field<'a> {
    tag: u32,
    payload: Block<'a>,
    packet: Block<'a>,
}

pub(super) struct Fields<'a>(BTreeMap<&'a str, Field<'a>>);

fn scalar(b: &mut Block<'_>) -> Result<f64> {
    let at = b.offset;
    match b.u8()? {
        0xe8 => Ok(0.0),
        0xe7 => Ok(1.0),
        0xe6 => {
            let n = b.f64()?;
            if !n.is_finite() {
                return Err(value_error(at));
            }
            Ok(n)
        }
        _ => Err(value_error(at)),
    }
}

/// Count and zero lower bound of a nonempty serialized sequence.
fn count(b: &mut Block<'_>) -> Result<u32> {
    let at = b.offset;
    let n = b.atom()?;
    if n > 0 && (b.atom()? != 0 || u64::from(n) > b.len()) {
        return Err(value_error(at));
    }
    Ok(n)
}

/// Links use a typed null in the value row. Two link types can encode the
/// same number of atoms, so the payload shape alone cannot establish a role.
fn link_type(key: &str, tag: u32) -> Option<bool> {
    Some(match key {
        "_RefProduct" => tag == 0xc117,
        "_BagRepsList" => matches!(tag, 0xe01a | 0xe01a20),
        "_Component" | "DrwTextList" | "DrwCalloutList" | "Operator" => {
            matches!(tag, 0xe41a | 0xf41a)
        }
        "SheetList" | "ViewList" => tag == 0xe01a,
        "CellList" => tag == 0xe41a,
        "DrwDressUp" | "Sketch" => matches!(tag, 0xc41a | 0xd41a),
        "Name" => tag == 0xc01a,
        "Text1" | "Text2" => tag == 0xc81a,
        _ => return None,
    })
}

fn payload<'a>(key: &str, tag: u32, b: &mut Block<'a>, dict: &Dictionary<'a>) -> Result<()> {
    if let Some(valid) = link_type(key, tag)
        && (!valid || b.peek() != Some(0xfe))
    {
        return Err(value_error(b.offset));
    }
    if b.peek() == Some(0xfe) {
        // Typed null. Unsupported packet types are not resynchronized here.
        b.u8()?;
        return Ok(());
    }
    match tag {
        0xc012 | 0xc112 | 0xd012 | 0xd112 => {
            dict.select(b)?;
        }
        0xc008 | 0xc00a | 0xc01c | 0xc41c | 0xd41c | 0xd41c04 => {
            b.atom()?;
        }
        0xc007 | 0xd407 | 0xd40704 => {
            scalar(b)?;
        }
        0xc018 | 0xc01840 => {
            b.expect(0x81)?;
            b.expect(0xe5)?;
            b.sized()?;
        }
        0xe007 | 0xe01c | 0xe012 | 0xe112 | 0xf407 => {
            let n = count(b)?;
            if tag == 0xf407 && (key != "_Position" || n != 12) {
                return Err(value_error(b.offset));
            }
            for _ in 0..n {
                match tag {
                    0xe007 | 0xf407 => {
                        scalar(b)?;
                    }
                    0xe01c => {
                        b.atom()?;
                    }
                    _ => {
                        dict.select(b)?;
                    }
                }
            }
        }
        _ => return Err(unsupported(b.offset)),
    }
    Ok(())
}

impl<'a> Fields<'a> {
    pub fn read(
        obj: &Object<'a>,
        dict: &Dictionary<'a>,
        ev: &mut Evidence<'_, '_, '_>,
    ) -> Result<Self> {
        let mut b = obj.values;
        let mut fields = BTreeMap::new();
        while b.peek() != Some(0xfe) {
            let start = b;
            let key = dict.select(&mut b)?.entry.text;
            if key.is_empty() {
                return Err(reference_error(start.offset));
            }
            if key.len() as u64 > ev.budget.limits.max_name_bytes {
                return Err(issue(Code::NameLimitExceeded, start.offset));
            }
            ev.budget.work(key.len() as u64, start.offset)?;
            b.atom()?;
            let tag = match b.u8()? {
                0xe8 => u32::from(b.u16()?.swap_bytes()),
                0xe9 => {
                    let high = b.u16()?.swap_bytes();
                    if high < 0x100 {
                        return Err(value_error(b.offset - 2));
                    }
                    (u32::from(high) << 8) | u32::from(b.u8()?)
                }
                _ => return Err(value_error(b.offset - 1)),
            };
            b.expect(0x37)?;
            let raw = b;
            payload(key, tag, &mut b, dict)?;
            let payload = raw.until(b.offset)?;
            b.expect(0xfe)?;
            let field = Field {
                tag,
                payload,
                packet: start.until(b.offset)?,
            };
            if fields.insert(key, field).is_some() {
                return Err(value_error(start.offset));
            }
        }
        b.expect(0xfe)?;
        b.done()?;
        Ok(Self(fields))
    }
    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn selection(&self, dict: &Dictionary<'a>, key: &str) -> Result<Option<Selection<'a>>> {
        let Some(field) = self.0.get(key) else {
            return Ok(None);
        };
        let mut b = field.payload;
        let admissible = match key {
            "_PartNumber" => matches!(field.tag, 0xc112 | 0xd112),
            "Alias" => matches!(field.tag, 0xc012 | 0xd012),
            _ => field.tag == 0xc012,
        };
        if !admissible {
            return Err(value_error(b.offset));
        }
        if b.bytes == [0xfe] {
            return Ok(None);
        }
        let value = dict.select(&mut b)?;
        b.done()?;
        Ok(Some(value))
    }

    pub fn text(
        &self,
        dict: &Dictionary<'a>,
        key: &str,
        ev: &mut Evidence<'_, '_, '_>,
    ) -> Result<Option<CatalogText>> {
        self.selection(dict, key)?
            .map(|value| ev.string(value))
            .transpose()
    }

    pub fn position(&self) -> Result<Option<(Block<'a>, PositionComponents)>> {
        let Some(field) = self.0.get("_Position") else {
            return Ok(None);
        };
        let mut b = field.payload;
        if field.tag != 0xf407 || count(&mut b)? != 12 {
            return Err(value_error(field.packet.offset));
        }
        let mut components = [0.; 12];
        for item in &mut components {
            *item = scalar(&mut b)?;
        }
        b.done()?;
        let values = PositionComponents::try_from(components)
            .map_err(|_| value_error(field.packet.offset))?;
        Ok(Some((field.packet, values)))
    }
}

pub(super) struct Links<'a> {
    entries: BTreeMap<&'a str, Vec<u32>>,
    offset: u64,
}

impl<'a> Links<'a> {
    pub fn read(obj: &Object<'a>, fields: &Fields<'a>, dict: &Dictionary<'a>) -> Result<Self> {
        let mut entries = BTreeMap::new();
        let mut b = obj.links;
        while !b.empty() {
            let start = b.offset;
            let key = dict.select(&mut b)?.entry.text;
            let field = fields.0.get(key).ok_or_else(|| reference_error(start))?;
            if field.payload.bytes != [0xfe] || entries.contains_key(key) {
                return Err(reference_error(start));
            }
            let mut ids = Vec::new();
            match field.tag {
                0xc017 | 0xc117 | 0xc417 | 0xd417 | 0xc01a | 0xc11a | 0xc41a | 0xc81a | 0xd41a => {
                    ids.push(b.atom()?);
                }
                0xf417 | 0xe417 if key == "Geometries" && b.peek() == Some(0xfd) => {
                    b.u8()?;
                    b.atom()?;
                    dict.select(&mut b)?;
                }
                0xe01a | 0xe41a | 0xf41a | 0xe01a20 | 0xe017 | 0xe417 | 0xf417 => {
                    let n = count(&mut b)?;
                    if u64::from(n) > b.len() / 2 {
                        return Err(reference_error(start));
                    }
                    for _ in 0..n {
                        // An external PSLink has a length-bounded locator
                        // before the two atoms. It is not a local child.
                        let external = matches!(field.tag, 0xe417 | 0xf417)
                            && key == "PSLinks"
                            && b.peek() == Some(0xe5);
                        if external {
                            b.u8()?;
                            b.sized()?;
                        }
                        let id = b.atom()?;
                        b.atom()?;
                        if !external {
                            ids.push(id);
                        }
                    }
                }
                _ => return Err(unsupported(start)),
            }
            entries.insert(key, ids);
        }
        Ok(Self {
            entries,
            offset: obj.links.offset,
        })
    }
    pub fn list(&self, key: &str) -> &[u32] {
        self.entries.get(key).map_or(&[], Vec::as_slice)
    }
    pub fn one(&self, key: &str) -> Result<u32> {
        let [id] = self.list(key) else {
            return Err(reference_error(self.offset));
        };
        Ok(*id)
    }
}

/// A projected child must exist at the referenced id, have the expected
/// class, agree on the parent, and occur only once across the walk.
pub(super) struct Walk<'a, 'b> {
    objects: &'b Objects<'a>,
    visited: BTreeSet<u32>,
}

impl<'a, 'b> Walk<'a, 'b> {
    pub fn new(objects: &'b Objects<'a>) -> Self {
        Self {
            objects,
            visited: BTreeSet::new(),
        }
    }
    pub fn root(&mut self, class: &str) -> Result<&'b Object<'a>> {
        let mut roots = self
            .objects
            .values()
            .filter(|o| o.class == class && o.form == 4);
        let obj = roots.next().ok_or_else(|| {
            reference_error(self.objects.values().next().map_or(0, |o| o.entity.offset))
        })?;
        if roots.next().is_some() || obj.owner.is_some() || obj.external.is_some() {
            return Err(reference_error(obj.graph.offset));
        }
        self.visited.insert(obj.id);
        Ok(obj)
    }
    pub fn child(&mut self, parent: &Object<'_>, id: u32) -> Result<&'b Object<'a>> {
        let obj = self
            .objects
            .get(&id)
            .ok_or_else(|| reference_error(parent.graph.offset))?;
        if obj.owner != Some(parent.id) || !self.visited.insert(id) {
            return Err(reference_error(obj.graph.offset));
        }
        Ok(obj)
    }
    pub fn local(&mut self, parent: &Object<'_>, id: u32, class: &str) -> Result<&'b Object<'a>> {
        let obj = self.child(parent, id)?;
        if obj.class != class || obj.external.is_some() || obj.form != 0x14 {
            return Err(reference_error(obj.graph.offset));
        }
        Ok(obj)
    }
    pub fn finish(self) -> Result<()> {
        if let Some(o) = self
            .objects
            .values()
            .find(|o| !self.visited.contains(&o.id))
        {
            return Err(reference_error(o.entity.offset));
        }
        Ok(())
    }
}
