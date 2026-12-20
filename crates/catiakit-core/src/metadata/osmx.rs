//! Read one owned OSMX object stream. Layout reference for the nested
//! frames and selectors: cadmpeg e57c11d, CATIA notes §§7.2–7.3 (CC BY 4.0).
//! The first pass resolves ordinary storage declarations. This second pass
//! never searches the file for record signatures or property names.
use super::{
    Budget, CatalogText, Code, ContainerInfo, Diagnostic, DirectoryKind, EntryKind, Issue,
    MetadataInfo, MetadataScope, MetadataState, ObjectSource, Result, Severity, StorageRole,
    StreamInfo, StreamSpan, diagnostic, issue, reconstruct_stream, span,
};

mod drawing;
mod frames;
mod product;
mod text;
mod values;

use frames::{Block, Dictionary, Object, Objects, Selection};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Part,
    Product,
    Drawing,
}

struct Target<'a> {
    family: Family,
    stream: &'a StreamInfo,
    document_id: &'a str,
}

fn storage_name(id: &str) -> Option<String> {
    if id.len() != 32 || !id.is_ascii() {
        return None;
    }
    let word = |i: usize| u32::from_str_radix(&id[i..i + 8], 16).ok();
    Some(format!(
        "{:x}_{:x}_{:08x}_{:x}",
        word(0)?,
        word(8)?,
        word(16)?,
        word(24)?
    ))
}

/// Resolve the root document before following its application declaration.
/// A drawing container inside a part is not a drawing document.
fn target<'a>(
    container: &'a ContainerInfo,
    info: &'a MetadataInfo,
) -> std::result::Result<Option<Target<'a>>, u32> {
    use EntryKind::{Storage, Stream};
    let storage = &info.storage;
    let Some(doc) = &storage.document else {
        return Ok(None);
    };
    let family = match doc.type_name.as_str() {
        "CATPart" => Family::Part,
        "CATProduct" => Family::Product,
        "CATDrawing" => Family::Drawing,
        _ => return Ok(None),
    };
    let root = container.stream(doc.stream_id).ok_or(doc.stream_id)?;
    let Some(entry) = &root.entry else {
        return Ok(None);
    };
    let dir = root.directory_id;
    let child = |parent, kind, name: &str| container.child(dir, parent, kind, name);
    let native_id = |s: &StreamInfo| s.entry.as_ref().map(|e| e.id);
    let property = "\u{3}CATStorageProperty";
    if storage.state != MetadataState::Present
        || storage
            .declarations
            .iter()
            .filter(|d| d.role == StorageRole::Document)
            .count()
            != 1
        || container.directories[dir as usize].kind != DirectoryKind::Outer
        || child(2, Storage, "CATIA1").and_then(native_id) != Some(entry.parent_id)
        || child(entry.parent_id, Stream, property).map(|s| s.id) != Some(root.id)
    {
        return Err(root.id);
    }
    let stream = if family == Family::Product {
        child(entry.parent_id, Stream, "Data").ok_or(root.id)?
    } else {
        let name = if family == Family::Part {
            "CATProdCont"
        } else {
            "CATDrwCont"
        };
        let mut declared = storage
            .declarations
            .iter()
            .filter(|d| d.role == StorageRole::Container && d.type_name == name);
        let Some(decl) = declared.next() else {
            return Ok(None);
        };
        let id = decl.stream_id;
        let [uuid] = decl.ids_hex.as_slice() else {
            return Err(id);
        };
        if declared.next().is_some() || decl.name != name {
            return Err(id);
        }
        let owner = storage_name(uuid).ok_or(id)?;
        let parent = child(entry.parent_id, Storage, &owner)
            .and_then(native_id)
            .ok_or(id)?;
        if child(parent, Stream, property).map(|s| s.id) != Some(id) {
            return Err(id);
        }
        child(parent, Stream, &format!("Cont_{owner}")).ok_or(id)?
    };
    Ok(Some(Target {
        family,
        stream,
        document_id: &doc.document_id_hex,
    }))
}

/// Only materialize dictionary values that the selected projection uses.
/// Repeated references are charged again so a shared large string cannot
/// amplify a compact stream into unbounded output.
struct Evidence<'a, 'b, 'c> {
    stream: &'a StreamInfo,
    budget: &'b mut Budget<'c>,
    retained: u64,
}

impl Evidence<'_, '_, '_> {
    fn range(&mut self, b: Block<'_>) -> Result<StreamSpan> {
        span(self.stream, b.offset, b.len(), self.budget)
    }
    fn source(&mut self, obj: &Object<'_>) -> Result<ObjectSource> {
        Ok(ObjectSource {
            entity_id: obj.id,
            owner_id: obj.owner,
            record_index: obj.index,
            entity: self.range(obj.entity)?,
            graph: self.range(obj.graph)?,
        })
    }
    fn string(&mut self, value: Selection<'_>) -> Result<CatalogText> {
        let offset = value.selector.offset;
        let len = value.entry.payload.len();
        self.retained = self
            .retained
            .checked_add(len)
            .filter(|&n| n <= self.budget.limits.max_metadata_bytes)
            .ok_or_else(|| issue(Code::MetadataLimitExceeded, offset))?;
        self.budget.work(len, offset)?;
        Ok(CatalogText {
            value: value.entry.text.to_owned(),
            ordinal: value.ordinal,
            source: self.range(value.selector)?,
            dictionary_source: self.range(value.entry.payload)?,
        })
    }
}

enum Observation {
    Product(Box<super::ProductInfo>),
    Drawing(Box<super::DrawingInfo>),
}

fn parse(
    bytes: &[u8],
    target: &Target<'_>,
    budget: &mut Budget<'_>,
    scope: &mut MetadataScope,
) -> Result<Observation> {
    let input = Block::new(bytes);
    // The frame walk and the attribute walk each consume bounded slices.
    budget.work(2 * input.len(), 0)?;
    let content = if target.family == Family::Product {
        frames::data_block(input, target.document_id, budget)?
    } else {
        input
    };
    let (dict, objects, opaque) = frames::decode(content, target.family, budget)?;
    let mut evidence = Evidence {
        stream: target.stream,
        budget,
        retained: 0,
    };
    if content.offset > 0 {
        scope
            .opaque_ranges
            .push(evidence.range(input.until(content.offset)?)?);
    }
    for range in opaque {
        scope.opaque_ranges.push(evidence.range(range)?);
    }
    let mut rest = input;
    rest.take(content.offset + content.len())?;
    if !rest.empty() {
        scope.opaque_ranges.push(evidence.range(rest)?);
    }
    if target.family == Family::Drawing {
        drawing::read(&objects, &dict, &mut evidence)
            .map(Box::new)
            .map(Observation::Drawing)
    } else {
        product::read(&objects, &dict, target.family, &mut evidence)
            .map(Box::new)
            .map(Observation::Product)
    }
}

pub(super) fn inspect(
    data: &[u8],
    container: &ContainerInfo,
    info: &mut MetadataInfo,
    budget: &mut Budget<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> std::result::Result<(), Box<Diagnostic>> {
    let target = match target(container, info) {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(()),
        Err(id) => {
            diagnostics.push(diagnostic(
                issue(Code::ObjectOwnerInvalid, 0),
                id,
                Severity::Warning,
            ));
            return Ok(());
        }
    };
    let stream = target.stream;
    let fatal = |e| Box::new(diagnostic(e, stream.id, Severity::Error));
    budget.record(0).map_err(fatal)?;
    budget.bytes = budget
        .bytes
        .checked_add(stream.logical_length)
        .filter(|&n| n <= budget.limits.max_metadata_bytes)
        .ok_or_else(|| fatal(issue(Code::MetadataLimitExceeded, 0)))?;
    if stream.logical_length > budget.limits.max_read_bytes {
        return Err(fatal(issue(Code::ReadLimitExceeded, 0)));
    }
    let bytes = reconstruct_stream(data, stream, budget.limits)?;
    let mut scope = MetadataScope {
        stream_id: stream.id,
        grammar: if target.family == Family::Drawing {
            "drawing_objects"
        } else {
            "product_objects"
        }
        .into(),
        state: MetadataState::Present,
        opaque_ranges: Vec::new(),
    };
    // Commit only after all frames, owning links and relevant fields close.
    match parse(&bytes, &target, budget, &mut scope) {
        Ok(Observation::Product(mut value)) => {
            if !value.instances.is_empty()
                && let Some(entry) = &stream.entry
                && let Some(table) = container.child(
                    stream.directory_id,
                    entry.parent_id,
                    EntryKind::Stream,
                    "\u{3}CATDocumentProperty",
                )
            {
                product::attach_links(&mut value, &info.links, table.id);
            }
            if let Some(i) = value.instances.iter().find(|i| i.link_ordinal.is_none()) {
                scope.state = MetadataState::Incomplete;
                diagnostics.push(diagnostic(
                    issue(Code::ProductLinkUnresolved, i.source.graph.logical_offset),
                    stream.id,
                    Severity::Warning,
                ));
            }
            info.product = Some(value);
        }
        Ok(Observation::Drawing(value)) => {
            if let Some(t) = value.texts.iter().find(|t| t.text.is_none()) {
                scope.state = MetadataState::Incomplete;
                diagnostics.push(diagnostic(
                    issue(
                        Code::DrawingTextUnsupported,
                        t.rtf.dictionary_source.logical_offset,
                    ),
                    stream.id,
                    Severity::Warning,
                ));
            }
            info.drawing = Some(value);
        }
        Err(error) if error.code.is_resource_limit() => return Err(fatal(error)),
        Err(error) => {
            scope.state = if error.code == Code::MetadataScopeUnsupported {
                MetadataState::Unsupported
            } else {
                MetadataState::Invalid
            };
            scope.opaque_ranges =
                vec![span(stream, 0, stream.logical_length, budget).map_err(fatal)?];
            diagnostics.push(diagnostic(error, stream.id, Severity::Warning));
        }
    }
    info.scopes.push(scope);
    Ok(())
}

fn frame_error(offset: u64) -> Issue {
    issue(Code::ObjectFrameInvalid, offset)
}
fn reference_error(offset: u64) -> Issue {
    issue(Code::ObjectReferenceInvalid, offset)
}
fn value_error(offset: u64) -> Issue {
    issue(Code::ObjectValueInvalid, offset)
}
fn unsupported(offset: u64) -> Issue {
    issue(Code::MetadataScopeUnsupported, offset)
}
