//! Follow SheetList -> ViewList -> DrwDressUp -> DrwTextList and,
//! for tables, CellList. A name by itself never assigns a text to a view.
use super::{
    Dictionary, Evidence, Object, Objects, Result, reference_error, text, unsupported,
    values::{Fields, Links, Walk},
};
use crate::metadata::{
    CatalogText, DrawingInfo, DrawingSheet, DrawingTable, DrawingText, DrawingView,
};
use std::collections::VecDeque;

fn links<'a>(
    obj: &Object<'a>,
    dict: &Dictionary<'a>,
    ev: &mut Evidence<'_, '_, '_>,
) -> Result<Links<'a>> {
    let attrs = Fields::read(obj, dict, ev)?;
    Links::read(obj, &attrs, dict)
}

/// Only the paired String/Name child supplies the display name. The other
/// String records (prefix, suffix, formula inputs, etc.) have distinct roles.
fn view_name<'a>(
    obj: &Object<'a>,
    dict: &Dictionary<'a>,
    ev: &mut Evidence<'_, '_, '_>,
) -> Result<Option<CatalogText>> {
    let mut b = obj.suffix;
    if obj.name.entry.text != "Name"
        || b.u8()? != 0x84
        || b.u8()? != 0x93
        || !matches!(b.u8()?, 0x81 | 0x82)
    {
        return Err(unsupported(obj.suffix.offset));
    }
    if dict.select(&mut b)?.entry.text != "String" {
        return Err(reference_error(b.offset));
    }
    let v = dict.select(&mut b)?;
    if !matches!(b.bytes, [0x81, 0x09 | 0x49]) {
        return Err(unsupported(b.offset));
    }
    ev.string(v).map(Some)
}

fn read_text<'a>(
    obj: &Object<'a>,
    dict: &Dictionary<'a>,
    view_id: u32,
    table_id: Option<u32>,
    ev: &mut Evidence<'_, '_, '_>,
) -> Result<DrawingText> {
    let attrs = Fields::read(obj, dict, ev)?;
    let rtf = attrs
        .text(dict, "RTFString", ev)?
        .ok_or_else(|| reference_error(obj.values.offset))?;
    let text = text::display(&rtf.value);
    Ok(DrawingText {
        source: ev.source(obj)?,
        view_id,
        table_id,
        callout: None,
        alias: attrs.text(dict, "DrwAliasName", ev)?,
        rtf,
        text,
    })
}

pub(super) fn read<'a>(
    objects: &Objects<'a>,
    dict: &Dictionary<'a>,
    ev: &mut Evidence<'_, '_, '_>,
) -> Result<DrawingInfo> {
    let mut walk = Walk::new(objects);
    let root = walk.root("DrwDrawing")?;
    let mut drawing = DrawingInfo {
        source: ev.source(root)?,
        sheets: Vec::new(),
        views: Vec::new(),
        tables: Vec::new(),
        texts: Vec::new(),
    };
    let root_links = links(root, dict, ev)?;
    for &sheet_id in root_links.list("SheetList") {
        let sheet = walk.local(root, sheet_id, "Sheet")?;
        let attrs = Fields::read(sheet, dict, ev)?;
        let sheet_links = Links::read(sheet, &attrs, dict)?;
        drawing.sheets.push(DrawingSheet {
            source: ev.source(sheet)?,
            alias: attrs.text(dict, "Alias", ev)?,
        });
        let mut pending = VecDeque::new();
        for &id in sheet_links.list("ViewList") {
            pending.push_back((walk.local(sheet, id, "View")?, None));
        }
        // Sketch views can have their own child records. Each enqueued
        // view is checked and marked visited before any further traversal.
        while let Some((view, operator)) = pending.pop_front() {
            let view_id = view.id;
            let view_links = links(view, dict, ev)?;
            let name = if view_links.list("Name").is_empty() {
                None
            } else {
                let value = walk.local(view, view_links.one("Name")?, "String")?;
                view_name(value, dict, ev)?
            };
            let dress = walk.local(view, view_links.one("DrwDressUp")?, "DrwDressUp")?;
            drawing.views.push(DrawingView {
                source: ev.source(view)?,
                sheet_id,
                operator,
                name,
                dress_up: ev.source(dress)?,
            });
            let annotations = links(dress, dict, ev)?;
            for &id in annotations.list("DrwTextList") {
                let annotation = walk.child(dress, id)?;
                if annotation.form != 0x14 || annotation.external.is_some() {
                    return Err(reference_error(annotation.graph.offset));
                }
                match annotation.class {
                    "DrwText" => drawing
                        .texts
                        .push(read_text(annotation, dict, view_id, None, ev)?),
                    "DrwTable" => {
                        drawing.tables.push(DrawingTable {
                            source: ev.source(annotation)?,
                            view_id,
                        });
                        let cells = links(annotation, dict, ev)?;
                        for &cell in cells.list("CellList") {
                            let value = walk.local(annotation, cell, "DrwText")?;
                            drawing
                                .texts
                                .push(read_text(value, dict, view_id, Some(id), ev)?);
                        }
                    }
                    // These are valid list members with no DrwText payload.
                    "DftBalloon" | "DrwWelding" | "DftGDT" | "DftRough" | "DrwDatumFeature" => {}
                    _ => return Err(reference_error(annotation.entity.offset)),
                }
            }
            for &id in view_links.list("DrwCalloutList") {
                let callout = walk.child(view, id)?;
                if !matches!(
                    callout.class,
                    "DrwSectionCallout" | "DrwDetailCallout" | "DrwProjectionCallout"
                ) || callout.form != 0x14
                    || callout.external.is_some()
                {
                    return Err(unsupported(callout.entity.offset));
                }
                let linked = links(callout, dict, ev)?;
                for role in ["Text1", "Text2"] {
                    if !linked.list(role).is_empty() {
                        let child = walk.local(callout, linked.one(role)?, "DrwText")?;
                        let mut value = read_text(child, dict, view_id, None, ev)?;
                        value.callout = Some(ev.source(callout)?);
                        drawing.texts.push(value);
                    }
                }
            }
            for &id in view_links.list("Operator") {
                let operator = walk.child(view, id)?;
                if operator.class == "DrwBox3D" {
                    continue;
                }
                if !matches!(operator.class, "Section" | "QuickDetail" | "Projection")
                    || operator.form != 0x14
                    || operator.external.is_some()
                {
                    return Err(unsupported(operator.entity.offset));
                }
                let sketch_id = links(operator, dict, ev)?.one("Sketch")?;
                let sketch = walk.local(operator, sketch_id, "View")?;
                pending.push_back((sketch, Some(ev.source(operator)?)));
            }
        }
    }
    walk.finish()?;
    drawing.texts.sort_by_key(|t| t.source.record_index);
    Ok(drawing)
}
