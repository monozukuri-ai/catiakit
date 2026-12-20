//! Counted CB0001 directory. Walk the declared rows forward and verify them
//! against the independent big-endian child list in each storage payload.
use super::{
    Budget, ByteReader, Code, DirectoryEntry, EntryKind, FileRange, ParseLimits, Result,
    StreamInfo, UnadmittedDescriptor, failure, reconstruct_stream,
};

const HEADER: &[u8] = &[0x4e, 3, 0xe8, 0, 0x40, 0, 0x0c];

pub(super) struct Catalog {
    pub first: usize,
    pub end: usize,
    pub count: usize,
    base: u64,
}

impl Catalog {
    pub fn open(
        directory: &[u8],
        base: u64,
        stop: usize,
        limits: &ParseLimits,
    ) -> Result<Option<Self>> {
        let invalid = || failure(Code::DescriptorInvalid, base + 16);
        if !directory[16..].starts_with(HEADER) {
            // Do not let a damaged counted header switch to the unframed
            // scanner. The two independent header fields identify this layout.
            if directory[16..].starts_with(&HEADER[..3])
                || directory.get(19..23) == Some(&HEADER[3..])
            {
                return Err(invalid());
            }
            return Ok(None);
        }
        // The length before CB__END includes the sentinel but not any padding.
        if stop < 76 {
            return Err(invalid());
        }
        let end = stop - 4;
        let mut r = ByteReader::new(directory, base, limits).map_err(|_| invalid())?;
        r.seek(23).map_err(|_| invalid())?;
        let count = usize::from(r.read_u16_be().map_err(|_| invalid())?);
        let last = usize::from(r.read_u16_be().map_err(|_| invalid())?);
        r.seek(64).map_err(|_| invalid())?;
        let first = 72u64 + u64::from(r.read_u32_be().map_err(|_| invalid())?);
        r.seek(end as u64).map_err(|_| invalid())?;
        let size = u64::from(r.read_u32_be().map_err(|_| invalid())?);
        if count == 0 || last != count + 1 || first > end as u64 || size != stop as u64 + 8 {
            return Err(invalid());
        }
        Ok(Some(Self {
            first: first as usize,
            end,
            count,
            base,
        }))
    }

    /// Return the offset of the ordinary extent descriptor, after checking
    /// the redundant kind and length and the exact byte count of its name.
    pub fn entry(
        &self,
        directory: &[u8],
        at: usize,
        index: usize,
        limits: &ParseLimits,
        budget: &mut Budget,
    ) -> Result<(usize, DirectoryEntry)> {
        let offset = self.base + at as u64;
        let invalid = || failure(Code::DescriptorInvalid, offset);
        if index >= self.count {
            return Err(invalid());
        }
        let mut r =
            ByteReader::new(&directory[at..self.end], offset, limits).map_err(|_| invalid())?;
        let parent_id = r.read_u32_be().map_err(|_| invalid())?;
        let kind_id = r.read_u32_be().map_err(|_| invalid())?;
        let kind = match kind_id {
            1 => EntryKind::Storage,
            2 => EntryKind::Stream,
            _ => return Err(invalid()),
        };
        let length = r.read_u32_be().map_err(|_| invalid())?;
        r.seek(79).map_err(|_| invalid())?;
        let bytes = u64::from(r.read_u16_le().map_err(|_| invalid())?);
        if bytes < 4 || bytes % 2 != 0 {
            return Err(invalid());
        }
        let name_range = FileRange {
            offset: r.file_offset(),
            length: bytes - 2,
        };
        if name_range.length > limits.max_name_bytes {
            return Err(failure(Code::NameLimitExceeded, name_range.offset));
        }
        let name = r.read_bytes(name_range.length).map_err(|_| invalid())?;
        if r.read_bytes(3).map_err(|_| invalid())? != [0, 0, 0] {
            return Err(invalid());
        }
        budget.charge(name_range.length / 2, limits, name_range.offset)?;
        let mut raw_name = String::new();
        let units = name
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]));
        for unit in char::decode_utf16(units) {
            let c = unit.map_err(|_| invalid())?;
            if c.is_control() && !(raw_name.is_empty() && matches!(c, '\u{3}' | '\u{5}')) {
                return Err(invalid());
            }
            raw_name.push(c);
        }
        let ds = at + r.position() as usize;
        let size = u64::from(r.read_u16_be().map_err(|_| invalid())?);
        let id = r.read_u32_be().map_err(|_| invalid())?;
        if id as usize != index + 2
            || u32::from(r.read_u16_be().map_err(|_| invalid())?) != kind_id
            || r.read_u32_be().map_err(|_| invalid())? != kind_id
            || r.read_u32_be().map_err(|_| invalid())? != length
        {
            return Err(invalid());
        }
        r.read_bytes(64).map_err(|_| invalid())?;
        let extents = u64::from(r.read_u32_be().map_err(|_| invalid())?);
        let entry = DirectoryEntry {
            id,
            parent_id,
            kind,
            raw_name,
            name_range,
        };
        if size != 86 + 20 * extents || entry.display_name().is_empty() {
            return Err(invalid());
        }
        Ok((ds, entry))
    }

    pub fn validate(
        &self,
        data: &[u8],
        streams: &[StreamInfo],
        empty: &[UnadmittedDescriptor],
        limits: &ParseLimits,
        budget: &mut Budget,
    ) -> Result<()> {
        let invalid = || {
            failure(
                Code::DirectoryHierarchyInvalid,
                self.base + self.first as u64,
            )
        };
        let mut entries: Vec<_> = streams
            .iter()
            .filter_map(|s| Some((s.entry.as_ref()?, Some(s))))
            .chain(empty.iter().filter_map(|s| Some((s.entry.as_ref()?, None))))
            .collect();
        if entries.len() != self.count {
            return Err(failure(
                Code::DescriptorInvalid,
                self.base + self.end as u64,
            ));
        }
        // Ids were checked sequentially, including zero-length declarations.
        entries.sort_unstable_by_key(|(e, _)| e.id);
        if entries[0].0.parent_id != 0 || entries[0].0.kind != EntryKind::Storage {
            return Err(invalid());
        }
        let mut seen = vec![false; entries.len()];
        seen[0] = true;
        let mut pending = vec![0];
        while let Some(index) = pending.pop() {
            let (owner, stream) = entries[index];
            let stream = stream.ok_or_else(invalid)?;
            let offset = stream.descriptor_file_offset;
            let bad_list = || failure(Code::DirectoryHierarchyInvalid, offset);
            // A valid child list is always shorter than the source directory.
            if stream.logical_length > self.end as u64 {
                return Err(bad_list());
            }
            let bytes = reconstruct_stream(data, stream, limits)?;
            let mut r = ByteReader::new(&bytes, 0, limits).map_err(|_| bad_list())?;
            if u64::from(r.read_u32_be().map_err(|_| bad_list())?) != stream.logical_length
                || r.read_u32_be().map_err(|_| bad_list())? != owner.id
            {
                return Err(bad_list());
            }
            let count = r.read_u32_be().map_err(|_| bad_list())? as usize;
            if count >= entries.len() {
                return Err(bad_list());
            }
            for _ in 0..count {
                budget.step(limits, offset)?;
                let size = u64::from(r.read_u32_be().map_err(|_| bad_list())?);
                let id = r.read_u32_be().map_err(|_| bad_list())?;
                let child = id.checked_sub(2).ok_or_else(bad_list)? as usize;
                let (entry, _) = entries.get(child).ok_or_else(bad_list)?;
                let kind = r.read_u16_be().map_err(|_| bad_list())?;
                let length = u64::from(r.read_u32_be().map_err(|_| bad_list())?);
                let expected_kind = match entry.kind {
                    EntryKind::Storage => 1,
                    EntryKind::Stream => 2,
                };
                if seen[child]
                    || entry.parent_id != owner.id
                    || kind != expected_kind
                    || size != 14 + length
                    || length != entry.name_range.length + 2
                {
                    return Err(bad_list());
                }
                for unit in entry.raw_name.encode_utf16().chain([0]) {
                    budget.step(limits, offset)?;
                    if r.read_u16_be().map_err(|_| bad_list())? != unit {
                        return Err(bad_list());
                    }
                }
                seen[child] = true;
                if entry.kind == EntryKind::Storage {
                    pending.push(child);
                }
            }
            if r.remaining() != 0 {
                return Err(bad_list());
            }
        }
        if !seen.iter().all(|&v| v) {
            return Err(invalid());
        }
        Ok(())
    }
}
