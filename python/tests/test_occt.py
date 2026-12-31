"""Checks of ``catiakit.occt`` on transfer bodies.

The documents under ``documents/`` are what ``catiakit transfer --json --grid 3
3`` writes for the constructed fixtures of the same name under
``tests/fixtures/topology``.
The Rust test ``transfer_documents_for_the_python_tests_are_current`` fails
when one of them no longer matches, and names the command that writes them
again. The other bodies are written by hand in ``bodies.py``.

Run with ``python3 -m unittest discover -s python/tests -t python``. The tests
are skipped when the Open CASCADE bindings are not installed.
"""
import math
import tempfile
import unittest
from pathlib import Path

from . import bodies

try:
    from catiakit import occt
except ImportError:  # the kernel bindings are an optional extra
    occt = None

NEEDS = "needs the OCP bindings"


class Built(unittest.TestCase):
    def check(self, body):
        result = occt.check_body(body)
        self.assertEqual(result.report.faces_failed, [])
        self.assertEqual(result.report.faces_built, len(body["faces"]))
        self.assertTrue(result.report.valid)
        self.assertTrue(result.display["agrees"], result.display)
        return result

    def solid(self, body, solids=1):
        result = self.check(body)
        self.assertTrue(result.report.shell_closed)
        self.assertEqual(result.report.free_edges, 0)
        self.assertTrue(result.accepted)
        metrics = occt.shape_metrics(result.shape)
        self.assertEqual(metrics["counts"]["solids"], solids)
        self.assertEqual(result.report.solids, solids)
        self.assertEqual(metrics["counts"]["faces"], len(body["faces"]))
        return result, metrics


@unittest.skipIf(occt is None, NEEDS)
class Fixtures(Built):
    def test_box_is_an_exact_solid(self):
        result, metrics = self.solid(bodies.stored("box"))
        self.assertAlmostEqual(metrics["volume"], 2000.0, places=9)
        self.assertAlmostEqual(metrics["area"], 1200.0, places=9)
        self.assertEqual(result.report.exact_lines, 12)
        self.assertEqual(result.report.interpolated_curves, 0)
        self.assertFalse(result.report.inside_out)
        # Exact geometry leaves only the floor of the tolerances.
        self.assertLess(result.report.max_edge_tolerance, 1.0e-6)
        self.assertLess(result.report.max_vertex_tolerance, 1.0e-6)

    def test_cylinder_closes_through_its_seam(self):
        body = bodies.stored("cylinder")
        result, metrics = self.solid(body)
        cylinder = next(s["geometry"] for s in body["surfaces"] if s["geometry"]["kind"] == "cylinder")
        first, second = (v["position"] for v in body["vertices"])
        height = abs(sum((second[k] - first[k]) * cylinder["frame"]["z_axis"][k] for k in range(3)))
        self.assertAlmostEqual(metrics["volume"], math.pi * cylinder["radius"] ** 2 * height, delta=1.0e-4)
        self.assertEqual(result.report.seam_edges, 1)
        self.assertEqual(result.report.exact_circles, 2)

    def test_slanted_cylinder_keeps_its_ellipses(self):
        self.solid(bodies.stored("slanted-cylinder"))

    def test_inner_loops_cut_a_hole(self):
        body = bodies.stored("through-hole")
        _, metrics = self.solid(body)
        radius = next(s["geometry"]["radius"] for s in body["surfaces"] if s["geometry"]["kind"] == "cylinder")
        self.assertAlmostEqual(metrics["volume"], 2000.0 - math.pi * radius**2 * 5.0, delta=1.0e-4)

    def test_fixed_width_sectors_close(self):
        self.solid(bodies.stored("fixed-closed"))

    def test_rolling_ball_surface_joins_its_neighbours(self):
        result, _ = self.solid(bodies.stored("rolling-ball-patch"))
        self.assertEqual(result.report.approximated_surfaces, 1)
        self.assertLess(result.report.max_edge_tolerance, 1.0e-5)

    def test_apex_takes_a_degenerated_edge(self):
        for name in ("cone-pole", "cone-corner"):
            result = self.check(bodies.stored(name))
            self.assertFalse(result.report.shell_closed)
            self.assertFalse(result.accepted)
            self.assertEqual(result.report.degenerated_edges, 1)

    def test_referenced_records_build_an_open_sheet(self):
        body = bodies.stored("fixed-pair")
        self.assertEqual(body["route"], "native_references")
        result = self.check(body)
        self.assertFalse(result.report.shell_closed)
        self.assertGreater(result.report.free_edges, 0)

    def test_display_polyline_settles_a_use_with_two_loci(self):
        result = self.check(bodies.rectangle_from_loci())
        metrics = occt.shape_metrics(result.shape)
        self.assertAlmostEqual(metrics["area"], 12.0, places=9)
        self.assertEqual(result.report.exact_lines, 4)
        self.assertLess(result.report.max_trim_distance, 1.0e-9)
        # With the line at the lower bound alone, the edge has no curve.
        alone = occt.check_body(bodies.rectangle_from_loci(second=False))
        self.assertEqual(alone.report.faces_built, 0)
        self.assertIn("off the locus", alone.report.faces_failed[0]["error"])

    def test_step_round_trip_keeps_the_solid(self):
        result, expected = self.solid(bodies.stored("through-hole"))
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "body.step"
            occt.write_step(result.shape, target)
            again = occt.shape_metrics(occt.read_step(target))
        self.assertTrue(again["valid"])
        self.assertEqual(again["counts"]["solids"], 1)
        self.assertEqual(again["counts"]["faces"], expected["counts"]["faces"])
        self.assertAlmostEqual(again["volume"], expected["volume"], delta=1.0e-4)

    def test_a_missing_curve_fails_only_its_faces(self):
        body = bodies.stored("box")
        dropped = body["edges"][0]["id"]
        del body["edges"][0]["curve"]
        result = occt.check_body(body)
        using = [f["id"] for f in body["faces"] if any(c["edge"] == dropped for l in f["loops"] for c in l["coedges"])]
        self.assertEqual(len(using), 2)
        self.assertEqual(sorted(f["face"] for f in result.report.faces_failed), sorted(using))
        self.assertEqual(result.report.faces_built, 4)
        self.assertFalse(result.report.shell_closed)
        self.assertFalse(result.accepted)


@unittest.skipIf(occt is None, NEEDS)
class Spheres(Built):
    SPHERE = {"id": "s", "geometry": {"kind": "sphere", "radius": 1.0, "frame": {"origin": [0.0, 0.0, 0.0], "x_axis": bodies.X, "y_axis": bodies.Y, "z_axis": bodies.Z}}}

    @staticmethod
    def arc(a, b, count=16):
        points = []
        for i in range(count):
            q = [a[k] + (b[k] - a[k]) * i / count for k in range(3)]
            n = math.sqrt(sum(c * c for c in q))
            points.append([c / n for c in q])
        return points

    @staticmethod
    def circle(height, count=48):
        r = math.sqrt(1.0 - height * height)
        return [[r * math.cos(t), r * math.sin(t), height] for t in (2.0 * math.pi * i / count for i in range(count))]

    def clearance(self, chart, loops):
        axis = chart.surface.geom.Position().Direction()
        pole = [axis.X(), axis.Y(), axis.Z()]
        return min(
            occt._arc_distance([sign * c for c in pole], c, d)
            for sign in (1.0, -1.0)
            for loop in loops
            for c, d in zip(loop, loop[1:] + loop[:1])
        )

    def test_leg_through_a_boundary_vertex_crosses_once(self):
        x, y, z = bodies.X, bodies.Y, bodies.Z
        south = [0.0, 0.0, -1.0]
        back = [-1.0, 0.0, 0.0]

        def crossings(a, b, boundary):
            n = occt._cross(a, b)
            return sum(occt._arc_crosses(a, b, n, c, d) for c, d in zip(boundary, boundary[1:]))

        # The leg from +Z to +X passes through the vertex +X of the boundary.
        diagonal = [math.sqrt(0.5), 0.0, math.sqrt(0.5)]
        self.assertEqual(crossings(diagonal, [math.sqrt(0.5), 0.0, -math.sqrt(0.5)], [[0.0, -1.0, 0.0], x, y]), 1)
        left = [0.0, math.sqrt(0.5), math.sqrt(0.5)]
        right = [0.0, -math.sqrt(0.5), math.sqrt(0.5)]
        self.assertEqual(crossings(z, x, [left, diagonal, right]), 1)
        self.assertEqual(crossings(z, x, [right, diagonal, left]), 1)
        # A boundary that touches the leg at a vertex and turns back.
        self.assertEqual(crossings(z, x, [left, diagonal, [0.5, 0.5, math.sqrt(0.5)]]) % 2, 0)
        self.assertEqual(crossings(z, x, [right, diagonal, [0.5, -0.5, math.sqrt(0.5)]]) % 2, 0)
        # An arc beyond the end of the leg is not crossed.
        self.assertEqual(crossings(z, diagonal, [[0.0, -1.0, 0.0], x, y]), 0)
        self.assertEqual(crossings(z, x, [south, back]), 0)

    def test_arc_distance_is_measured_to_the_arc(self):
        x, y, z = bodies.X, bodies.Y, bodies.Z
        self.assertAlmostEqual(occt._arc_distance(z, x, y), math.pi / 2.0, places=12)
        diagonal = [math.sqrt(0.5), math.sqrt(0.5), 0.0]
        self.assertAlmostEqual(occt._arc_distance(diagonal, x, y), 0.0, places=12)
        # Beyond the end of the arc the nearest point is that end.
        self.assertAlmostEqual(occt._arc_distance([-c for c in diagonal], x, y), 0.75 * math.pi, places=12)
        self.assertAlmostEqual(occt._arc_distance(x, y, y), math.pi / 2.0, places=12)

    def test_small_face_keeps_both_poles_outside(self):
        x, y, z = bodies.X, bodies.Y, bodies.Z
        loop = self.arc(x, y) + self.arc(y, z) + self.arc(z, x)
        chart = occt.SphereChart(self.SPHERE, [loop], [1.0, 1.0, 1.0])
        self.assertFalse(chart.polar)
        self.assertGreater(self.clearance(chart, [loop]), occt.SphereChart.CLEARANCE)

    def test_hemisphere_takes_a_pole_at_its_middle(self):
        # A pole between two samples of the boundary is on the boundary.
        loop = self.circle(0.0)
        for inside in ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]):
            chart = occt.SphereChart(self.SPHERE, [loop], inside)
            self.assertTrue(chart.polar)
            axis = chart.surface.geom.Position().Direction()
            # The nearest of the candidate directions to the middle.
            self.assertGreater(axis.Z() * inside[2], 0.995)
            self.assertGreater(self.clearance(chart, [loop]), 1.4)

    def test_nearly_half_a_sphere_prefers_the_distant_pole(self):
        # Both poles fit outside only within 0.05 rad of the boundary.
        loop = self.circle(-math.sin(0.05))
        chart = occt.SphereChart(self.SPHERE, [loop], [0.0, 0.0, 1.0])
        self.assertTrue(chart.polar)
        self.assertGreater(self.clearance(chart, [loop]), 1.4)

    def test_poles_are_not_placed_across_a_loop(self):
        # A band between two circles: one pole in each removed cap would make
        # both loops wind. Both poles fit into the larger cap.
        loops = [self.circle(0.9), self.circle(0.5)[::-1]]
        chart = occt.SphereChart(self.SPHERE, loops, [math.sqrt(1.0 - 0.49), 0.0, 0.7])
        self.assertFalse(chart.polar)
        axis = chart.surface.geom.Position().Direction()
        self.assertLess(abs(axis.Z()), 0.5)

    def test_both_poles_inside_is_refused(self):
        loops = [self.circle(0.9), self.circle(-0.9)[::-1]]
        with self.assertRaises(occt.BuildError):
            occt.SphereChart(self.SPHERE, loops, [1.0, 0.0, 0.0])

    def test_halves_of_a_sphere_close_over_their_poles(self):
        for name in ("coordinate-sphere-seam", "native-meridian-tilted-sphere"):
            result, metrics = self.solid(bodies.stored(name))
            self.assertEqual(result.report.polar_sphere_faces, 2)
            self.assertAlmostEqual(metrics["volume"], 4.0 / 3.0 * math.pi * 27.0, delta=1.0e-4)
            self.assertAlmostEqual(metrics["area"], 4.0 * math.pi * 9.0, delta=1.0e-4)

    def test_face_at_the_native_pole_is_rebuilt_away_from_it(self):
        result = self.check(bodies.stored("sphere-pole"))
        self.assertEqual(result.report.polar_sphere_faces, 0)
        self.assertEqual(result.report.degenerated_edges, 0)

    def test_winding_loop_is_closed_wherever_it_is_listed(self):
        result, metrics = self.solid(bodies.ball_with_two_flats())
        self.assertEqual(result.report.polar_sphere_faces, 1)
        self.assertAlmostEqual(metrics["volume"], bodies.BALL_WITH_TWO_FLATS_VOLUME, delta=1.0e-4)

    def test_hole_stays_inside_its_outer_loop(self):
        result, metrics = self.solid(bodies.cap_with_flat())
        self.assertEqual(result.report.polar_sphere_faces, 0)
        self.assertAlmostEqual(metrics["volume"], bodies.CAP_WITH_FLAT_VOLUME, delta=1.0e-4)


@unittest.skipIf(occt is None, NEEDS)
class Shells(Built):
    def setUp(self):
        self.box = bodies.stored("box")
        self.inner = bodies.moved(self.box, 0.5, [0.0, 0.0, 1.25], ":inner")
        self.apart = bodies.moved(self.box, 1.0, [50.0, 0.0, 0.0], ":apart")

    def test_separate_parts_become_separate_solids(self):
        result, metrics = self.solid(bodies.joined(self.box, self.apart), solids=2)
        self.assertEqual(result.report.shells, 2)
        self.assertEqual(result.report.cavities, 0)
        self.assertAlmostEqual(metrics["volume"], 4000.0, places=9)

    def test_inward_shell_inside_a_solid_is_its_cavity(self):
        result, metrics = self.solid(bodies.joined(self.box, bodies.turned(self.inner)))
        self.assertEqual((result.report.shells, result.report.cavities), (2, 1))
        self.assertFalse(result.report.inside_out)
        self.assertAlmostEqual(metrics["volume"], 1750.0, places=9)

    def test_body_stored_inside_out_is_turned_as_a_whole(self):
        result, metrics = self.solid(bodies.turned(self.box))
        self.assertTrue(result.report.inside_out)
        self.assertAlmostEqual(metrics["volume"], 2000.0, places=9)
        # The cavity keeps its side when the whole body is turned.
        result, metrics = self.solid(bodies.joined(bodies.turned(self.box), self.inner))
        self.assertTrue(result.report.inside_out)
        self.assertEqual(result.report.cavities, 1)
        self.assertAlmostEqual(metrics["volume"], 1750.0, places=9)

    def test_inward_shell_with_nothing_around_it_is_turned(self):
        result, metrics = self.solid(bodies.joined(self.box, bodies.turned(self.apart)), solids=2)
        self.assertEqual(result.report.turned_shells, 1)
        self.assertAlmostEqual(metrics["volume"], 4000.0, places=9)

    def test_open_parts_stay_shells(self):
        open_box = bodies.moved(self.box, 1.0, [50.0, 0.0, 0.0], ":open")
        del open_box["faces"][0]
        result = self.check(bodies.joined(self.box, open_box))
        self.assertEqual(result.report.shells, 2)
        self.assertFalse(result.report.shell_closed)
        self.assertEqual(result.report.solids, 0)
        self.assertEqual(result.report.free_edges, 4)
        self.assertFalse(result.accepted)


@unittest.skipIf(occt is None, NEEDS)
class Documents(unittest.TestCase):
    def broken(self):
        """A body from referenced records with two faces that cannot be built."""
        body = bodies.stored("box")
        body["route"] = "native_references"
        del body["edges"][0]["curve"]
        return body

    def test_accepted_body_does_not_ask_for_its_derivation(self):
        asked = []
        results = occt.build_document({"bodies": [bodies.stored("box")]}, derivation=asked.append)
        self.assertEqual([r.accepted for r in results], [True])
        self.assertEqual(asked, [])

    def test_derivation_replaces_a_body_that_is_not_accepted(self):
        asked = []

        def derivation(population_id):
            asked.append(population_id)
            return bodies.stored("box")

        (result,) = occt.build_document({"bodies": [self.broken()]}, derivation=derivation)
        self.assertEqual(asked, [0])
        self.assertTrue(result.accepted)
        self.assertEqual(result.body["route"], "derivation")

    def test_first_result_stays_without_a_better_one(self):
        for derivation in (None, lambda population_id: None, lambda population_id: self.broken()):
            (result,) = occt.build_document({"bodies": [self.broken()]}, derivation=derivation)
            self.assertFalse(result.accepted)
            self.assertEqual(result.body["route"], "native_references")
            self.assertEqual(len(result.report.faces_failed), 2)

    def test_derived_body_is_not_built_twice(self):
        body = bodies.stored("box")
        del body["edges"][0]["curve"]
        asked = []
        (result,) = occt.build_document({"bodies": [body]}, derivation=asked.append)
        self.assertFalse(result.accepted)
        self.assertEqual(asked, [])


@unittest.skipIf(occt is None or bodies.command_line() is None, "needs the OCP bindings and a built catiakit command line")
class Files(unittest.TestCase):
    def test_file_gives_a_result_for_each_body(self):
        results, skipped = occt.build_file(bodies.FIXTURES / "through-hole.cfv2", executable=bodies.command_line())
        self.assertEqual(skipped, [])
        self.assertEqual([r.accepted for r in results], [True])
        self.assertEqual(results[0].body["route"], "derivation")
        self.assertEqual(results[0].report.solids, 1)

    def test_route_restricts_the_file(self):
        results, skipped = occt.build_file(bodies.FIXTURES / "box.cfv2", executable=bodies.command_line(), route="references")
        self.assertEqual(results, [])
        self.assertEqual([s["population_id"] for s in skipped], [0])

    def test_open_body_from_referenced_records_is_kept(self):
        # Its derivation is open as well, so the first result stays.
        results, skipped = occt.build_file(bodies.FIXTURES / "fixed-pair.cfv2", executable=bodies.command_line())
        self.assertEqual(skipped, [])
        self.assertEqual(len(results), 1)
        self.assertFalse(results[0].accepted)
        self.assertEqual(results[0].body["route"], "native_references")
        self.assertTrue(results[0].report.valid)
        self.assertTrue(results[0].display["agrees"])


@unittest.skipIf(occt is None, NEEDS)
class Surfaces(unittest.TestCase):
    def jet(self):
        """A ball of radius 2 rolling along Z from 0 to 3, a quarter turn wide."""

        def row(t):
            return [2.0, 0.0, t, 0.0, 2.0, t, 0.0, 0.0, t, math.pi / 2.0]

        slope = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0]
        return {
            "knots": [0.0, 3.0],
            "positions": [row(0.0), row(3.0)],
            "first": [slope, slope],
            "second": [[0.0] * 10, [0.0] * 10],
            "parameter_range": [0.0, 3.0],
        }

    def test_rolling_ball_point_lies_on_its_arc(self):
        point = occt.RollingBall(self.jet()).point(1.5, 0.5)
        self.assertAlmostEqual(point[0], math.sqrt(2.0), places=12)
        self.assertAlmostEqual(point[1], math.sqrt(2.0), places=12)
        self.assertAlmostEqual(point[2], 1.5, places=12)

    def test_rolling_ball_surface_states_its_error(self):
        surface, error, _ = occt.rolling_ball_surface(self.jet())
        self.assertLessEqual(error, 1.0e-6)
        ball = occt.RollingBall(self.jet())
        worst = 0.0
        for i in range(21):
            for j in range(21):
                t, phi = 3.0 * i / 20.0, j / 20.0
                worst = max(worst, surface.Value(t, phi).Distance(occt._pnt(ball.point(t, phi))))
        self.assertLess(worst, 1.0e-5)

    def test_offset_surface_takes_the_side_of_the_display(self):
        frame = {"origin": [0.0, 0.0, 0.0], "x_axis": bodies.X, "y_axis": bodies.Y, "z_axis": bodies.Z}
        plane = {"id": "s", "geometry": {"kind": "plane", "frame": frame}, "offset": 1.5}
        above = occt.make_surface(plane)
        self.assertEqual(above.kind, "offset")
        self.assertAlmostEqual(above.value([2.0, 3.0]).Z(), 1.5, places=12)
        self.assertFalse(above.reversed_offset)
        below = occt.make_surface(plane, [[0.0, 0.0, -1.5], [4.0, 1.0, -1.5]])
        self.assertAlmostEqual(below.value([2.0, 3.0]).Z(), -1.5, places=12)
        self.assertTrue(below.reversed_offset)


@unittest.skipIf(occt is None, NEEDS)
class Programs(unittest.TestCase):
    def test_constant_lines_are_parameterized_by_the_free_coordinate(self):
        u = occt.make_program({"kind": "line", "origin": [2.5, 7.0], "direction": [0.0, 3.0]})
        self.assertEqual(u.iso, (0, 2.5))
        self.assertEqual(u.parameter([2.5, -4.0])[0], -4.0)
        v = occt.make_program({"kind": "line", "origin": [9.0, 1.5], "direction": [-2.0, 0.0]})
        self.assertEqual(v.iso, (1, 1.5))
        self.assertEqual(v.parameter([6.0, 1.5])[0], 6.0)

    def test_circle_parameter_follows_the_previous_one(self):
        circle = occt.make_program({"kind": "circle", "center": [1.0, 1.0], "radii": [2.0, 2.0], "rate": 0.5})
        t, distance = circle.parameter([1.0, 3.0], near=occt.TAU)
        self.assertAlmostEqual(circle.curve.Value(t).X(), 1.0, places=9)
        self.assertAlmostEqual(circle.curve.Value(t).Y(), 3.0, places=9)
        self.assertAlmostEqual(distance, 0.0, places=9)
        self.assertLess(abs(t - occt.TAU), math.pi)

    def test_jet_is_the_same_quintic(self):
        jet = {
            "knots": [0.0, 1.0],
            "positions": [[0.0, 0.0], [1.0, 1.0]],
            "first": [[1.0, 0.0], [1.0, 2.0]],
            "second": [[0.0, 0.0], [0.0, 0.0]],
            "parameter_range": [0.0, 1.0],
        }
        program = occt.make_program({"kind": "jet", "jet": jet})
        middle = program.curve.Value(0.5)
        # Quintic Hermite through (0, 0) and (1, 1) with those end slopes.
        self.assertAlmostEqual(middle.X(), 0.5, places=12)
        self.assertAlmostEqual(middle.Y(), 0.5 - 2.0 * 5.0 / 32.0, places=12)


if __name__ == "__main__":
    unittest.main()
