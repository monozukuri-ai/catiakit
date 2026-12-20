//! Evaluate source-linked UV uses independently of the reconstructed B-rep.
//!
//! Input is a `decode --topology --json` outcome. The optional argument is
//! samples per interval (default 65). A common fraction always runs from the
//! first indexed vertex to the last, but does not imply a common parameter.
//! Unresolved sites are null. No correspondence is interpolated.
use catiakit_core::{
    GeometryDocument, ParseLimits, ParseOutcome,
    geometry::CurveRecord,
    topology::{NativeBoundUvUse, NativeBoundaryUv, NativeUvModel, validate_analytic_partial},
    validate_topology,
};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn sample_side(u: &NativeBoundUvUse, native: &NativeUvModel, count: usize) -> Value {
    let sites: Vec<_> = (0..count)
        .map(|i| {
            let direction = u.orientation.as_ref()?;
            let j = if direction.edge_forward {
                i
            } else {
                count - 1 - i
            };
            let t = u.parameter_in_loop(j as f64 / (count - 1) as f64).ok()?;
            let uv = u.evaluate(t, native).ok()?;
            Some(json!({"t":t, "uv":uv, "xyz":u.lift(t,native).ok()}))
        })
        .collect();
    json!({
        "face":u.face_ordinal, "loop":u.loop_tag, "slot":u.loop_slot, "uv_tag":u.uv_tag,
        "orientation":u.orientation, "sites":sites
    })
}

#[derive(Serialize)]
struct Report<'a> {
    count: usize,
    edges: Vec<EdgeSamples<'a>>,
}

struct EdgeSamples<'a> {
    binding: &'a NativeBoundaryUv,
    native: &'a NativeUvModel,
    curve: &'a CurveRecord,
    uses: Vec<&'a NativeBoundUvUse>,
    count: usize,
}

// Defer sampling until all bindings are checked. Keep only one edge's
// evaluated sites in memory even at the highest sampling density.
impl Serialize for EdgeSamples<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (binding, native, curve, count) = (self.binding, self.native, self.curve, self.count);
        let points = curve.parameter_interval.map(|[a, z]| {
            (0..count)
                .map(|i| {
                    let t = if i + 1 == count {
                        z
                    } else {
                        a + (z - a) * (i as f64 / (count - 1) as f64)
                    };
                    curve.geometry.evaluate(t).ok()
                })
                .collect::<Vec<_>>()
        });
        let sides: Vec<_> = self
            .uses
            .iter()
            .map(|u| sample_side(u, native, count))
            .collect();
        let tag = curve.native_allocation_tag;
        let traversal = binding.edge_map_traversal(tag).ok();
        let endpoint_images = binding.paired_edge(tag, native).ok().and_then(|pair| {
            let first = pair.coordinate_reference();
            let vertices = first
                .fixed_trim
                .as_ref()
                .map(|t| t.vertex_tags)
                .or_else(|| first.edge_trim.as_ref().map(|t| t.vertex_tags))?;
            Some(vertices.map(|v| pair.endpoint_images(v).ok()))
        });
        json!({
            "population": binding.population_id, "edge": curve.record_ordinal, "tag": tag,
            "traversal": traversal, "endpoint_images": endpoint_images,
            "range": curve.parameter_interval, "points": points, "sides": sides
        })
        .serialize(serializer)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(65);
    if !(2..=4097).contains(&count) {
        return Err("expected 2 to 4097 samples per interval".into());
    }
    let outcome: ParseOutcome<GeometryDocument> = serde_json::from_reader(std::io::stdin().lock())?;
    let d = outcome.value.ok_or("missing document")?;
    let topo = d.topology.as_ref().ok_or("missing topology")?;
    let limits = ParseLimits::default();
    validate_topology(&d.geometry, topo, &limits)?;
    let mut edges = Vec::new();
    for binding in &topo.native_boundary_uv {
        let pid = binding.population_id;
        let native = topo.native_uv.as_ref().ok_or("missing native UV")?;
        let boundary = topo
            .boundaries
            .iter()
            .find(|b| b.population_id == pid)
            .ok_or("missing boundary")?;
        let curves = if let Some(p) = topo
            .analytic_partials
            .iter()
            .find(|p| p.population_id == pid)
        {
            validate_analytic_partial(&d.geometry, boundary, p, &limits)?;
            &p.curves
        } else {
            &d.geometry.curves
        };
        let curves: BTreeMap<_, _> = curves
            .iter()
            .filter(|c| c.population_id == pid)
            .map(|c| (c.record_ordinal, c))
            .collect();
        let mut by_edge = BTreeMap::<u32, Vec<_>>::new();
        for u in &binding.uses {
            by_edge.entry(u.edge_ordinal).or_default().push(u);
        }
        for edge in &boundary.edges {
            let id = edge.native_ordinal;
            let curve = *curves.get(&id).ok_or("missing edge curve")?;
            edges.push(EdgeSamples {
                binding,
                native,
                curve,
                uses: by_edge.remove(&id).unwrap_or_default(),
                count,
            });
        }
    }
    let mut writer = std::io::BufWriter::new(std::io::stdout().lock());
    serde_json::to_writer(&mut writer, &Report { count, edges })?;
    std::io::Write::flush(&mut writer)?;
    Ok(())
}
