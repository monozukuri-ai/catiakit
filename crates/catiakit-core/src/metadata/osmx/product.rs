//! Root attributes and named component records. Preserve stored
//! _Component order; definition order need not agree with display order.
use super::{
    Dictionary, Evidence, Family, Object, Objects, Result, reference_error, unsupported,
    values::{Fields, Links, Walk},
};
use crate::metadata::{
    ComponentReference, LinkInfo, MetadataState, PositionCandidate, ProductInfo, ProductInstance,
    hex,
};
use std::collections::BTreeMap;

fn bags<'a>(
    walk: &mut Walk<'a, '_>,
    dict: &Dictionary<'a>,
    owner: &Object<'a>,
    links: &Links<'a>,
    ev: &mut Evidence<'_, '_, '_>,
) -> Result<Vec<PositionCandidate>> {
    let mut positions = Vec::new();
    for &id in links.list("_BagRepsList") {
        let bag = walk.child(owner, id)?;
        if bag.class != "PRDBAGREP"
            || bag.form != 0x14
            || bag.external.map(|r| r.container()) != owner.external.map(|r| r.container())
        {
            return Err(reference_error(bag.graph.offset));
        }
        let fields = Fields::read(bag, dict, ev)?;
        if let Some((packet, components)) = fields.position()? {
            let target = bag.external.ok_or_else(|| unsupported(bag.graph.offset))?;
            positions.push(PositionCandidate {
                source: ev.source(bag)?,
                reference_entity_id: target.entity_id,
                attribute: ev.range(packet)?,
                components,
            });
        }
    }
    Ok(positions)
}

pub(super) fn read<'a>(
    objects: &Objects<'a>,
    dict: &Dictionary<'a>,
    family: Family,
    ev: &mut Evidence<'_, '_, '_>,
) -> Result<ProductInfo> {
    let mut walk = Walk::new(objects);
    let root = walk.root("ASMPRODUCT")?;
    let fields = Fields::read(root, dict, ev)?;
    let links = Links::read(root, &fields, dict)?;
    let part = fields
        .selection(dict, "_PartNumber")?
        .ok_or_else(|| reference_error(root.values.offset))?;
    // These two references share a dictionary. Agreement checks internal
    // consistency; neither a file name nor a locator supplies a missing value.
    if part.ordinal != root.name.ordinal
        || links.one("_RefProduct")? != root.id
        || fields.has("_InstanceName")
    {
        return Err(reference_error(part.selector.offset));
    }
    // A local root bag can carry attributes, but cannot supply an
    // occurrence's position. Only external bags admit a position above.
    bags(&mut walk, dict, root, &links, ev)?;
    let mut instances = Vec::new();
    for &id in links.list("_Component") {
        let child = walk.child(root, id)?;
        if family != Family::Product || child.class != "ASMPRODUCT" || child.form != 0x14 {
            return Err(reference_error(child.graph.offset));
        }
        let external = child
            .external
            .ok_or_else(|| reference_error(child.graph.offset))?;
        let attributes = Fields::read(child, dict, ev)?;
        let edges = Links::read(child, &attributes, dict)?;
        if attributes.has("_PartNumber") {
            return Err(reference_error(child.values.offset));
        }
        let instance_name = attributes
            .text(dict, "_InstanceName", ev)?
            .ok_or_else(|| reference_error(child.values.offset))?;
        let mut other_components = Vec::new();
        for &nested in edges.list("_Component") {
            let sub = walk.child(child, nested)?;
            if sub.class != "ASMPRODUCT" || sub.form != 0x1c {
                return Err(unsupported(sub.graph.offset));
            }
            let target = sub
                .external
                .ok_or_else(|| reference_error(sub.graph.offset))?;
            if target.container() != external.container() {
                return Err(reference_error(sub.graph.offset));
            }
            let attrs = Fields::read(sub, dict, ev)?;
            if attrs.has("_PartNumber") || attrs.has("_InstanceName") {
                return Err(unsupported(sub.values.offset));
            }
            other_components.push(ComponentReference {
                source: ev.source(sub)?,
                reference_entity_id: target.entity_id,
            });
        }
        instances.push(ProductInstance {
            source: ev.source(child)?,
            definition_name: ev.string(child.name)?,
            instance_name,
            reference_id_hex: hex(external.id),
            reference_entity_id: external.entity_id,
            reference_key: external.key,
            link_ordinal: None,
            position_candidates: bags(&mut walk, dict, child, &edges, ev)?,
            other_components,
        });
    }
    walk.finish()?;
    Ok(ProductInfo {
        source: ev.source(root)?,
        definition_name: ev.string(root.name)?,
        part_number: ev.string(part)?,
        revision: fields.text(dict, "_Revision", ev)?,
        nomenclature: fields.text(dict, "_Nomenclature", ev)?,
        description_ref: fields.text(dict, "_DescriptionRef", ev)?,
        definition: fields.text(dict, "_Definition", ev)?,
        source_value: fields.text(dict, "_Source", ev)?,
        instances,
    })
}

/// The first locator precedes the indexed rows. Several files can share a
/// UUID, and keys need not be consecutive. Require an unambiguous table in
/// the same storage, and cross-check the selected locator before linking.
pub(super) fn attach_links(product: &mut ProductInfo, links: &LinkInfo, stream_id: u32) {
    let Some((first, indexed)) = links.items.split_first() else {
        return;
    };
    if links.state != MetadataState::Present
        || links.index_tag != Some(0x24)
        || links.declared_count != i32::try_from(indexed.len()).ok()
        || indexed.len() != links.index_table.len()
        || first
            .locator
            .as_ref()
            .is_none_or(|l| l.kind != "GenericLocate")
        || links.items.iter().any(|l| l.source.stream_id != stream_id)
    {
        return;
    }
    let mut by_key = BTreeMap::new();
    for (&key, item) in links.index_table.iter().zip(indexed) {
        if by_key.insert(key, item).is_some() {
            return;
        }
    }
    for instance in &mut product.instances {
        if let Some(item) = by_key.get(&instance.reference_key)
            && let Some(loc) = &item.locator
            && loc.kind == "CATIA"
            && matches!(loc.document_type.as_str(), "CATPart" | "CATProduct")
            && (instance.other_components.is_empty() || loc.document_type == "CATProduct")
            && loc.id_hex.strip_prefix("03") == Some(instance.reference_id_hex.as_str())
        {
            instance.link_ordinal = Some(item.ordinal);
        }
    }
}
