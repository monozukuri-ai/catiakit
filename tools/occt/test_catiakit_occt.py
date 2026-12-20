"""Kernel-backed tests for the optional OCCT adapter, without external CAD files."""
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from importlib.util import find_spec
from pathlib import Path
from unittest.mock import patch

if find_spec("OCP"):
    from OCP.BRep import BRep_Builder, BRep_Tool
    from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox
    from OCP.TopAbs import TopAbs_EDGE, TopAbs_VERTEX
    from OCP.TopExp import TopExp_Explorer
    from OCP.TopoDS import TopoDS

    import catiakit_occt as adapter
    import compare_step


@unittest.skipUnless(find_spec("OCP"), "requires cadquery-ocp")
class IntegrationTests(unittest.TestCase):
    def test_adaptive_range_error_preserves_fixed_order_measurements(self):
        shape = BRepPrimAPI_MakeBox(2.0, 3.0, 4.0).Shape()
        expected = adapter.shape_metrics(shape)
        volume = adapter.BRepGProp.VolumeProperties_s

        def limited_integrator(*args):
            if len(args) == 3:
                raise adapter.Standard_OutOfRange("NCollection_Array1::ChangeValue")
            return volume(*args)

        with patch.object(adapter, "BRepGProp", wraps=adapter.BRepGProp) as kernel:
            kernel.VolumeProperties_s.side_effect = limited_integrator
            actual = adapter.shape_metrics(shape)
            self.assertIn("Standard_OutOfRange", actual.pop("adaptive_error"))
            self.assertIsNone(actual["adaptive_volume"])
            self.assertIsNone(actual["adaptive_principal_moments"])
            self.assertEqual(actual, dict(expected, adaptive_volume=None, adaptive_principal_moments=None))
            self.assertTrue(compare_step.compare(actual, expected)["invariants_within_tolerance"])
            kernel.VolumeProperties_s.side_effect = adapter.Standard_OutOfRange("primary")
            with self.assertRaises(adapter.Standard_OutOfRange):
                adapter.shape_metrics(shape)


@unittest.skipUnless(find_spec("OCP"), "requires cadquery-ocp")
class RepairTests(unittest.TestCase):
    def test_repair_cannot_mutate_original_edges_or_vertices(self):
        shape = BRepPrimAPI_MakeBox(2.0, 3.0, 4.0).Shape()
        metrics = adapter.shape_metrics(shape)

        def first_edge_and_vertex(s):
            return (
                TopoDS.Edge_s(TopExp_Explorer(s, TopAbs_EDGE).Current()),
                TopoDS.Vertex_s(TopExp_Explorer(s, TopAbs_VERTEX).Current()),
            )

        originals = first_edge_and_vertex(shape)
        tolerances = [BRep_Tool.Tolerance_s(item) for item in originals]
        real_fixer = adapter.ShapeFix_Shape

        def mutating_fixer(candidate):
            # Force the side effect even on kernel versions that leave a box alone.
            edge, vertex = first_edge_and_vertex(candidate)
            builder = BRep_Builder()
            builder.UpdateEdge(edge, 0.02)
            builder.UpdateVertex(vertex, 0.03)
            return real_fixer(candidate)

        with patch.object(adapter, "ShapeFix_Shape", side_effect=mutating_fixer):
            fixed = adapter._repair_copy(shape, 1e-3)
        self.assertFalse(fixed.IsPartner(shape))
        self.assertEqual(tolerances, [BRep_Tool.Tolerance_s(item) for item in originals])
        self.assertEqual(metrics, adapter.shape_metrics(shape))

    def test_optional_repair_preserves_an_open_shell_even_if_the_fixer_fails(self):
        geometry = {"surfaces": [], "curves": [], "points": []}
        topology = {"vertices": [], "edges": [], "coedges": [], "loops": [], "faces": []}
        outcome = {"value": {"geometry": geometry, "topology": topology}}
        samples = {"edges": [], "pcurves": [], "surface_grids": []}
        with patch.object(adapter, "_repair_copy", side_effect=RuntimeError("repair failed")) as fix:
            original, repaired, report = adapter.build_shape(outcome, samples, repair=False)
            fix.assert_not_called()
            self.assertIsNone(report.repair_error)
            self.assertIsNone(repaired)
            self.assertFalse(original.IsNull())
            original, repaired, report = adapter.build_shape(outcome, samples)
            fix.assert_called_once()
            self.assertFalse(original.IsNull())
            self.assertIsNone(repaired)
            self.assertFalse(report.repaired)
            self.assertIsNone(report.repaired_solid_valid)
            self.assertIn("repair failed", report.repair_error)

    def test_a_matching_repair_cannot_change_step_status_or_export(self):
        original = BRepPrimAPI_MakeBox(1., 2., 3.).Shape()
        repaired = BRepPrimAPI_MakeBox(2., 2., 3.).Shape()
        build = adapter.BuildReport(shell_closed=True, free_edges=0, repaired=True)
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "tests/corpus").mkdir(parents=True)
            (root / "tests/corpus-manifest.toml").write_text(
                '[[file]]\nkind="catpart"\nsplit="development"\ncase_id="box"\n'
                'path="test"\nsha256="fixture"\nauthoring_version="test"\n'
            )
            (root / "tests/corpus/inventory.json").write_text(json.dumps({
                "files": [{"kind": "catpart", "path": "test", "step_candidates": [{"path": "ref"}]}],
            }))
            output = root / "out.json"
            with (
                patch.object(compare_step, "ROOT", root),
                patch.object(sys, "argv", ["compare_step", "--output", str(output), "--step-dir", temp]),
                patch.object(compare_step, "digest", return_value="fixture"),
                patch.object(compare_step, "decode", return_value={"report": {"features": {"topology": "complete"}}}),
                patch.object(compare_step, "sample", return_value={"edges": [], "surface_grids": []}),
                patch.object(adapter, "build_shape", return_value=(original, repaired, build)),
                patch.object(adapter, "read_step", return_value=repaired),
                patch.object(adapter, "write_step") as writer,
                redirect_stdout(io.StringIO()),
            ):
                compare_step.main()
            self.assertIs(writer.call_args.args[0], original)
            report = json.loads(output.read_bytes())
            self.assertEqual(report["repair_mode"], "independent_copy")
            item = report["files"][0]
            self.assertEqual(item["status"], "differs")
            self.assertFalse(item["comparison"]["volume_within_tolerance"])
            self.assertTrue(item["references"][0]["comparison_after_repair"]["volume_within_tolerance"])
