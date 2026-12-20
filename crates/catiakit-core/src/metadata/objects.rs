//! Observations from the document's product or drafting object graph.
use super::StreamSpan;
use serde::{Deserialize, Serialize};

/// A reference to a UTF-8 dictionary entry. An explicitly stored empty
/// string is distinct from an absent value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogText {
    pub value: String,
    /// One-based dictionary index, normalized across both selector widths.
    pub ordinal: u32,
    /// Exact selector bytes in a definition, attribute or object suffix.
    pub source: StreamSpan,
    /// UTF-8 payload in the dictionary, excluding its length.
    pub dictionary_source: StreamSpan,
}

/// A matched pair in the entity table and object graph of one stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectSource {
    pub entity_id: u32,
    /// Native owner, when present. Ids are local to one object stream.
    pub owner_id: Option<u32>,
    /// Zero-based index in the serialized table, including opaque records.
    pub record_index: u32,
    pub entity: StreamSpan,
    pub graph: StreamSpan,
}

/// Twelve finite components in stored order. The wire form is a numeric
/// array. The Rust representation retains signed zero and exact f64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "[f64; 12]", into = "[f64; 12]")]
pub struct PositionComponents([u64; 12]);

impl TryFrom<[f64; 12]> for PositionComponents {
    type Error = &'static str;

    fn try_from(values: [f64; 12]) -> Result<Self, Self::Error> {
        if !values.iter().all(|v| v.is_finite()) {
            return Err("non-finite position component");
        }
        Ok(Self(values.map(f64::to_bits)))
    }
}

impl From<PositionComponents> for [f64; 12] {
    fn from(components: PositionComponents) -> Self {
        components.values()
    }
}

impl PositionComponents {
    #[must_use]
    pub fn values(self) -> [f64; 12] {
        self.0.map(f64::from_bits)
    }
}

/// One stored _Position on a PRDBAGREP. Units, axes and relative/absolute
/// convention are unqualified. No transform is synthesized or applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionCandidate {
    pub source: ObjectSource,
    /// Referenced bag id inside the instance's external product container.
    pub reference_entity_id: u32,
    pub attribute: StreamSpan,
    pub components: PositionComponents,
}

/// An unnamed occurrence in a subassembly. Its external identifier and
/// link key agree with its containing ProductInstance. The target id is
/// separate from the local entity id in source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentReference {
    pub source: ObjectSource,
    pub reference_entity_id: u32,
}

/// A linked ASMPRODUCT with its own explicit _InstanceName.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductInstance {
    pub source: ObjectSource,
    pub definition_name: CatalogText,
    pub instance_name: CatalogText,
    /// Identifier in the external graph reference. No path lookup is made.
    pub reference_id_hex: String,
    /// Entity id in the referenced container, separate from the local id.
    pub reference_entity_id: u32,
    /// Stored key following the external reference in the graph.
    pub reference_key: u32,
    /// Zero-based ordinal in MetadataInfo.links.items when both the link
    /// index and the locator identifier agree. No target file is opened.
    pub link_ordinal: Option<u32>,
    /// Bags confirmed in both the owner's list and the bag's parent link.
    pub position_candidates: Vec<PositionCandidate>,
    /// Further linked records without an explicit local instance name.
    pub other_components: Vec<ComponentReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductInfo {
    pub source: ObjectSource,
    pub definition_name: CatalogText,
    pub part_number: CatalogText,
    pub revision: Option<CatalogText>,
    pub nomenclature: Option<CatalogText>,
    pub description_ref: Option<CatalogText>,
    pub definition: Option<CatalogText>,
    /// The _Source attribute, separate from the record's source span.
    pub source_value: Option<CatalogText>,
    /// Explicitly named children in the root's _Component order.
    pub instances: Vec<ProductInstance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawingSheet {
    pub source: ObjectSource,
    /// The stored Alias, if any. No locale-dependent default is generated.
    pub alias: Option<CatalogText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawingView {
    pub source: ObjectSource,
    pub sheet_id: u32,
    /// Set for a sketch attached to an operator of another view.
    pub operator: Option<ObjectSource>,
    pub name: Option<CatalogText>,
    pub dress_up: ObjectSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawingTable {
    pub source: ObjectSource,
    pub view_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawingText {
    pub source: ObjectSource,
    pub view_id: u32,
    /// Set only for a verified CellList member.
    pub table_id: Option<u32>,
    /// Enclosing callout when reached through a Text1 or Text2 link.
    pub callout: Option<ObjectSource>,
    /// Explicit DrwAliasName. A missing or null selector stays absent.
    pub alias: Option<CatalogText>,
    pub rtf: CatalogText,
    /// Display text for supported runs and stored field results.
    /// None means unsupported markup, Some("") means an empty run.
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawingInfo {
    pub source: ObjectSource,
    pub sheets: Vec<DrawingSheet>,
    pub views: Vec<DrawingView>,
    pub tables: Vec<DrawingTable>,
    /// Native entity order, including repeated names and shared text.
    pub texts: Vec<DrawingText>,
}
