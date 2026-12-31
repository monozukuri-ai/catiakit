"""Build Open CASCADE solids from catiakit transfer bodies.

A transfer body (``catiakit transfer --json``) lists faces, loops and edge
uses with exact supports. This module turns one body into a kernel shape:

- Surfaces are exact kernel primitives (plane, cylinder, cone, sphere, torus,
  NURBS) in the transferred chart. An offset surface is the kernel offset of
  its source. A rolling-ball surface is interpolated from its definition to a
  measured error and recorded as approximated.
- An edge is one 3D curve between its two vertices. A derived body carries the
  exact curve and its interval. A body joined by native references carries, per
  edge use, the parametric curve of the face as an untrimmed locus; the edge is
  that locus lifted through the face's surface and trimmed between the display
  vertices. Lines and circles stay exact kernel curves.
- The parametric curve of every other edge use is the projection of the 3D
  curve onto that face's surface, so both sides of an edge share one curve and
  one parameter. The stored distance between the two sides is not hidden: it
  becomes the measured tolerance of the edge.
- Tolerances are measured, not assumed: an edge tolerance is the largest
  distance between its 3D curve and each surface along its parametric curve,
  and a vertex tolerance covers the ends of its edges.

No kernel repair runs on the result. ``verify_display`` compares the built
faces with the display triangles stored in the same file; a body is accepted
when the kernel finds it valid, its shell is closed and every face agrees with
its triangles. ``build_file`` does all of this for the bodies of one file.

Requires the ``OCP`` bindings (``pip install catiakit[occt]``).
"""
from __future__ import annotations

import math
from dataclasses import dataclass, field

try:
    from OCP.BRep import BRep_Builder, BRep_Tool
    from OCP.BRepAdaptor import BRepAdaptor_Surface
    from OCP.BRepBndLib import BRepBndLib
    from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeSolid, BRepBuilderAPI_MakeVertex
    from OCP.BRepCheck import BRepCheck_Analyzer
    from OCP.BRepExtrema import BRepExtrema_DistShapeShape
    from OCP.BRepGProp import BRepGProp
    from OCP.BRepClass3d import BRepClass3d_SolidClassifier
    from OCP.BRepTopAdaptor import BRepTopAdaptor_FClass2d
    from OCP.Bnd import Bnd_Box
    from OCP.Geom import (
        Geom_BSplineCurve,
        Geom_BSplineSurface,
        Geom_Circle,
        Geom_ConicalSurface,
        Geom_CylindricalSurface,
        Geom_Ellipse,
        Geom_Line,
        Geom_OffsetSurface,
        Geom_Plane,
        Geom_SphericalSurface,
        Geom_ToroidalSurface,
    )
    from OCP.Geom2d import Geom2d_BSplineCurve, Geom2d_Circle, Geom2d_Ellipse, Geom2d_Line, Geom2d_TrimmedCurve
    from OCP.Geom2dAPI import Geom2dAPI_InterCurveCurve, Geom2dAPI_Interpolate, Geom2dAPI_ProjectPointOnCurve
    from OCP.GeomAPI import GeomAPI, GeomAPI_Interpolate
    from OCP.GProp import GProp_GProps
    from OCP.gp import gp_Ax2, gp_Ax2d, gp_Ax3, gp_Dir, gp_Dir2d, gp_Pnt, gp_Pnt2d, gp_Vec, gp_Vec2d
    from OCP.ShapeAnalysis import ShapeAnalysis_FreeBounds, ShapeAnalysis_Surface
    from OCP.TColgp import (
        TColgp_Array1OfPnt,
        TColgp_Array1OfPnt2d,
        TColgp_Array2OfPnt,
        TColgp_HArray1OfPnt,
        TColgp_HArray1OfPnt2d,
    )
    from OCP.TColStd import TColStd_Array1OfInteger, TColStd_Array1OfReal, TColStd_Array2OfReal, TColStd_HArray1OfReal
    from OCP.TopAbs import (
        TopAbs_EDGE,
        TopAbs_FACE,
        TopAbs_FORWARD,
        TopAbs_IN,
        TopAbs_ON,
        TopAbs_REVERSED,
        TopAbs_SHELL,
        TopAbs_SOLID,
        TopAbs_VERTEX,
    )
    from OCP.TopExp import TopExp, TopExp_Explorer
    from OCP.TopoDS import TopoDS, TopoDS_Compound, TopoDS_Edge, TopoDS_Face, TopoDS_Shell, TopoDS_Vertex, TopoDS_Wire
    from OCP.TopTools import TopTools_IndexedMapOfShape
except ImportError as error:  # pragma: no cover - depends on the environment
    raise ImportError("catiakit.occt needs the OCP bindings of Open CASCADE: pip install catiakit[occt]") from error

TAU = 2.0 * math.pi
HALF_PI = math.pi / 2.0
# Largest distance, in millimetres, at which two curve ends that share a
# vertex count as meeting. The measured gap becomes the vertex tolerance.
JOINT = 1.0e-3
# Two uses that meet at a vertex can cross a little away from it, most of all
# where they meet tangentially. A crossing up to this distance from the vertex
# is taken as the meeting itself and enters the vertex tolerance.
CROSSING = 1.0e-2


class BuildError(ValueError):
    """The body cannot be built as it is given."""


def _is_failure(error):
    """Whether ``error`` reports that a shape could not be made: a
    ``BuildError`` or an exception of the kernel. Anything else is a defect
    and is not caught."""
    return isinstance(error, (BuildError, RuntimeError)) or type(error).__module__.split(".")[0] == "OCP"


def _describe(error):
    text = str(error).strip()
    return text if isinstance(error, BuildError) else f"{type(error).__name__}: {text}".rstrip(": ")


# --------------------------------------------------------------------------
# Small kernel helpers


def _pnt(p):
    return gp_Pnt(float(p[0]), float(p[1]), float(p[2]))


def _xyz(p):
    return [p.X(), p.Y(), p.Z()]


def _dir(v):
    return gp_Dir(float(v[0]), float(v[1]), float(v[2]))


def _ax3(origin, z_axis, x_axis):
    return gp_Ax3(_pnt(origin), _dir(z_axis), _dir(x_axis))


def _ax2(frame):
    return gp_Ax2(_pnt(frame["origin"]), _dir(frame["z_axis"]), _dir(frame["x_axis"]))


def _unit(v):
    n = math.sqrt(sum(c * c for c in v))
    if n == 0.0:
        raise BuildError("zero direction")
    return [c / n for c in v]


def _cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def _dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def _real_array(values):
    array = TColStd_Array1OfReal(1, len(values))
    for i, v in enumerate(values, start=1):
        array.SetValue(i, float(v))
    return array


def _integer_array(values):
    array = TColStd_Array1OfInteger(1, len(values))
    for i, v in enumerate(values, start=1):
        array.SetValue(i, int(v))
    return array


def _unique_knots(knots):
    unique, mults = [], []
    for k in knots:
        if unique and k == unique[-1]:
            mults[-1] += 1
        else:
            unique.append(k)
            mults.append(1)
    return unique, mults


def _merge_bezier_junctions(points, weights, knots, degree, tolerance=1.0e-7):
    """Reduce interior knots of multiplicity degree+1 to degree.

    Multi-arc curves are stored as polynomial arcs that share their junction
    pole; the kernel accepts interior multiplicities up to the degree only.
    Dropping the duplicated pole is exact when the arcs meet at the same pole,
    with the following arc's weights rescaled to the junction weight.
    """
    unique, mults = _unique_knots(knots)
    points = [list(p) for p in points]
    weights = [float(w) for w in weights]
    drop = set()
    first = 0
    for i, multiplicity in enumerate(mults):
        if 0 < i < len(unique) - 1 and multiplicity > degree:
            if multiplicity > degree + 1:
                raise BuildError(f"interior knot multiplicity {multiplicity} exceeds degree+1")
            a, b = first - 1, first
            if math.dist(points[a], points[b]) > tolerance:
                raise BuildError(f"multi-arc curve is discontinuous at knot {unique[i]}")
            factor = weights[a] / weights[b]
            if factor != 1.0:
                for j in range(b, len(weights)):
                    weights[j] *= factor
            drop.add(b)
            mults[i] = degree
        first += multiplicity
    kept = [j for j in range(len(points)) if j not in drop]
    return [points[j] for j in kept], [weights[j] for j in kept], unique, mults, len(drop)


def _merge_surface_junctions(poles, weights, knots, degree, tolerance=1.0e-7):
    """Row-wise counterpart of ``_merge_bezier_junctions`` for a pole grid."""
    unique, mults = _unique_knots(knots)
    poles = [[list(p) for p in row] for row in poles]
    weights = [[float(w) for w in row] for row in weights]
    drop = set()
    first = 0
    for i, multiplicity in enumerate(mults):
        if 0 < i < len(unique) - 1 and multiplicity > degree:
            if multiplicity > degree + 1:
                raise BuildError(f"interior knot multiplicity {multiplicity} exceeds degree+1")
            a, b = first - 1, first
            gap = max(math.dist(pa, pb) for pa, pb in zip(poles[a], poles[b]))
            if gap > tolerance:
                raise BuildError(f"multi-arc surface is discontinuous at knot {unique[i]}")
            factors = {wa / wb for wa, wb in zip(weights[a], weights[b])}
            if len(factors) != 1:
                raise BuildError(f"multi-arc surface junction at knot {unique[i]} has non-proportional weights")
            factor = factors.pop()
            if factor != 1.0:
                for r in range(b, len(weights)):
                    weights[r] = [w * factor for w in weights[r]]
            drop.add(b)
            mults[i] = degree
        first += multiplicity
    kept = [r for r in range(len(poles)) if r not in drop]
    return [poles[r] for r in kept], [weights[r] for r in kept], unique, mults, len(drop)


def interpolate_3d(points, parameters, tolerance=1.0e-9):
    """C2 B-spline through ``points`` at strictly increasing parameters."""
    array = TColgp_HArray1OfPnt(1, len(points))
    params = TColStd_HArray1OfReal(1, len(points))
    for i, (p, t) in enumerate(zip(points, parameters), start=1):
        array.SetValue(i, _pnt(p))
        params.SetValue(i, float(t))
    builder = GeomAPI_Interpolate(array, params, False, tolerance)
    builder.Perform()
    if not builder.IsDone():
        raise BuildError("3D interpolation failed")
    return builder.Curve()


def interpolate_2d(points, parameters, tolerance=1.0e-9):
    array = TColgp_HArray1OfPnt2d(1, len(points))
    params = TColStd_HArray1OfReal(1, len(points))
    for i, (p, t) in enumerate(zip(points, parameters), start=1):
        array.SetValue(i, gp_Pnt2d(float(p[0]), float(p[1])))
        params.SetValue(i, float(t))
    builder = Geom2dAPI_Interpolate(array, params, False, tolerance)
    builder.Perform()
    if not builder.IsDone():
        raise BuildError("2D interpolation failed")
    return builder.Curve()


def segment_2d(a, b, lo, hi):
    """The straight parametric curve from ``a`` at ``lo`` to ``b`` at ``hi``."""
    poles = TColgp_Array1OfPnt2d(1, 2)
    poles.SetValue(1, gp_Pnt2d(float(a[0]), float(a[1])))
    poles.SetValue(2, gp_Pnt2d(float(b[0]), float(b[1])))
    return Geom2d_BSplineCurve(poles, _real_array([lo, hi]), _integer_array([2, 2]), 1)


def signed_area(polygon):
    area = 0.0
    for (x0, y0), (x1, y1) in zip(polygon, polygon[1:] + polygon[:1]):
        area += x0 * y1 - x1 * y0
    return area / 2.0


def _inside(polygon, point):
    """Even-odd test of one closed polygon."""
    x, y = point
    inside = False
    for (x0, y0), (x1, y1) in zip(polygon, polygon[1:] + polygon[:1]):
        if (y0 > y) != (y1 > y) and x < x0 + (y - y0) * (x1 - x0) / (y1 - y0):
            inside = not inside
    return inside


# --------------------------------------------------------------------------
# Surfaces


@dataclass
class Surface:
    geom: object
    kind: str
    period_u: float | None = None
    period_v: float | None = None
    # v values where the surface degenerates to one point
    singular_v: tuple = ()
    approximated: str | None = None
    multi_arc: bool = False
    # An offset surface that lies on the side opposite to its stored sign.
    reversed_offset: bool = False
    analysis: object = None

    def __post_init__(self):
        self.analysis = ShapeAnalysis_Surface(self.geom)

    def value(self, uv):
        return self.geom.Value(float(uv[0]), float(uv[1]))

    def singular_point(self, v):
        return self.geom.Value(0.0, v)

    def project(self, point, seed=None, precision=1.0e-9):
        """Parameters of the surface point nearest to ``point``, continued from ``seed``."""
        if seed is None:
            uv = self.analysis.ValueOfUV(point, precision)
        else:
            uv = self.analysis.NextValueOfUV(gp_Pnt2d(float(seed[0]), float(seed[1])), point, precision)
        u, v = uv.X(), uv.Y()
        if seed is not None:
            # Stay on the branch of the seed.
            if self.period_u:
                u += round((seed[0] - u) / self.period_u) * self.period_u
            if self.period_v:
                v += round((seed[1] - v) / self.period_v) * self.period_v
        return [u, v]


def _nurbs_surface(s):
    nu, nv = s["control_counts"]
    du, dv = (int(d) for d in s["degrees"])
    grid = [[s["control_points"][i * nv + j] for j in range(nv)] for i in range(nu)]
    scalars = [[s["weights"][i * nv + j] for j in range(nv)] for i in range(nu)]
    grid, scalars, u_knots, u_mults, merged_u = _merge_surface_junctions(grid, scalars, s["knots"][0], du)
    transposed_grid = [list(column) for column in zip(*grid)]
    transposed_scalars = [list(column) for column in zip(*scalars)]
    transposed_grid, transposed_scalars, v_knots, v_mults, merged_v = _merge_surface_junctions(
        transposed_grid, transposed_scalars, s["knots"][1], dv
    )
    grid = [list(row) for row in zip(*transposed_grid)]
    scalars = [list(row) for row in zip(*transposed_scalars)]
    nu, nv = len(grid), len(grid[0])
    poles = TColgp_Array2OfPnt(1, nu, 1, nv)
    weights = TColStd_Array2OfReal(1, nu, 1, nv)
    for i in range(nu):
        for j in range(nv):
            poles.SetValue(i + 1, j + 1, _pnt(grid[i][j]))
            weights.SetValue(i + 1, j + 1, float(scalars[i][j]))
    surface = Geom_BSplineSurface(
        poles, weights, _real_array(u_knots), _real_array(v_knots), _integer_array(u_mults), _integer_array(v_mults), du, dv
    )
    return surface, bool(merged_u or merged_v)


def make_surface(record, display=None):
    """Kernel surface of a transfer surface, in the same parameterization.

    Spheres are not built here: their kernel chart is chosen per face. An
    offset surface is the kernel offset of its source. The side of the source
    is the one on which the display points of the face lie, when ``display``
    gives them; the stored sign is used otherwise.
    """
    surface = _source_surface(record)
    distance = float(record.get("offset") or 0.0)
    if distance == 0.0:
        return surface
    sides = [Geom_OffsetSurface(surface.geom, distance), Geom_OffsetSurface(surface.geom, -distance)]
    chosen = sides[0]
    if display:
        errors = []
        for side in sides:
            analysis = ShapeAnalysis_Surface(side)
            worst = 0.0
            for p in display[:8]:
                point = _pnt(p)
                uv = analysis.ValueOfUV(point, 1.0e-7)
                worst = max(worst, side.Value(uv.X(), uv.Y()).Distance(point))
            errors.append(worst)
        if errors[1] < errors[0]:
            chosen = sides[1]
    return Surface(
        chosen,
        "offset",
        period_u=surface.period_u,
        period_v=surface.period_v,
        approximated=surface.approximated,
        multi_arc=surface.multi_arc,
        reversed_offset=chosen is sides[1],
    )


def _source_surface(record):
    g = record["geometry"]
    kind = g["kind"]
    f = g.get("frame")
    if kind == "plane":
        return Surface(Geom_Plane(_ax3(f["origin"], f["z_axis"], f["x_axis"])), kind)
    if kind == "cylinder":
        return Surface(Geom_CylindricalSurface(_ax3(f["origin"], f["z_axis"], f["x_axis"]), float(g["radius"])), kind, period_u=TAU)
    if kind == "cone":
        # Both parameterizations place the apex at v = 0 with the same half angle.
        return Surface(
            Geom_ConicalSurface(_ax3(f["origin"], f["z_axis"], f["x_axis"]), float(g["half_angle"]), 0.0),
            kind,
            period_u=TAU,
            singular_v=(0.0,),
        )
    if kind == "torus":
        return Surface(
            Geom_ToroidalSurface(_ax3(f["origin"], f["z_axis"], f["x_axis"]), float(g["major_radius"]), float(g["minor_radius"])),
            kind,
            period_u=TAU,
            period_v=TAU,
        )
    if kind == "nurbs":
        surface, merged = _nurbs_surface(g["surface"])
        return Surface(surface, kind, multi_arc=merged)
    if kind == "rolling_ball":
        surface, error, counts = rolling_ball_surface(g["surface"])
        return Surface(
            surface,
            kind,
            approximated=f"interpolated through {counts[0]}x{counts[1]} points of the surface, within {error:.1e} mm at the points checked",
        )
    raise BuildError(f"unsupported surface kind {kind} for {record['id']}")


class RollingBall:
    """A rolling-ball surface: a circular arc that moves along a spine.

    Each station ``t`` has two limit points, a centre and the included angle,
    all piecewise quintic in ``t``. The point at ``(t, phi)`` lies on the arc
    from the first limit point towards the second, at the fraction ``phi`` of
    the included angle.
    """

    def __init__(self, jet):
        self.knots = [float(k) for k in jet["knots"]]
        self.positions, self.first, self.second = jet["positions"], jet["first"], jet["second"]
        self.range = [float(r) for r in jet["parameter_range"]]

    def row(self, t):
        knots = self.knots
        i = 0
        while i + 2 < len(knots) and knots[i + 1] <= t:
            i += 1
        h = knots[i + 1] - knots[i]
        q = (t - knots[i]) / h
        p0, p1 = self.positions[i], self.positions[i + 1]
        d0, d1 = self.first[i], self.first[i + 1]
        s0, s1 = self.second[i], self.second[i + 1]
        out = []
        for d in range(10):
            c = [
                p0[d],
                p0[d] + h * d0[d] / 5.0,
                p0[d] + 2.0 * h * d0[d] / 5.0 + h * h * s0[d] / 20.0,
                p1[d] - 2.0 * h * d1[d] / 5.0 + h * h * s1[d] / 20.0,
                p1[d] - h * d1[d] / 5.0,
                p1[d],
            ]
            for width in range(5, 0, -1):
                for k in range(width):
                    c[k] = (1.0 - q) * c[k] + q * c[k + 1]
            out.append(c[0])
        return out

    @staticmethod
    def arc(row, phi):
        centre = row[6:9]
        a = [row[k] - centre[k] for k in range(3)]
        b = [row[3 + k] - centre[k] for k in range(3)]
        axis = _cross(a, b)
        n = math.sqrt(_dot(axis, axis))
        if n <= 1.0e-20:
            return [centre[k] + a[k] for k in range(3)]
        axis = [x / n for x in axis]
        angle = phi * row[9]
        side = _cross(axis, a)
        along = _dot(axis, a) * (1.0 - math.cos(angle))
        return [centre[k] + a[k] * math.cos(angle) + side[k] * math.sin(angle) + axis[k] * along for k in range(3)]

    def point(self, t, phi):
        return self.arc(self.row(t), phi)


def _tensor_interpolant(us, vs, points):
    """C2 cubic B-spline surface through ``points[i][j]`` at parameters ``(us[i], vs[j])``."""

    def curve(pts, parameters):
        """The interpolating curve, or ``None`` when all points are one point."""
        array = TColgp_HArray1OfPnt(1, len(pts))
        params = TColStd_HArray1OfReal(1, len(pts))
        for k, (q, t) in enumerate(zip(pts, parameters), start=1):
            array.SetValue(k, _pnt(q))
            params.SetValue(k, float(t))
        try:
            builder = GeomAPI_Interpolate(array, params, False, 1.0e-12)
            builder.Perform()
        except Exception as error:
            if not _is_failure(error):
                raise
            # The kernel refuses coincident points. Where the surface closes
            # to a point, a whole line of the net is that point.
            if all(math.dist(q, pts[0]) <= 1.0e-9 for q in pts):
                return None
            raise BuildError(f"surface interpolation failed: {_describe(error)}") from None
        if not builder.IsDone():
            raise BuildError("surface interpolation failed")
        return builder.Curve()

    def knots_of(c):
        knots = TColStd_Array1OfReal(1, c.NbKnots())
        mults = TColStd_Array1OfInteger(1, c.NbKnots())
        c.Knots(knots)
        c.Multiplicities(mults)
        return knots, mults

    # Along u for every v, then across v for every row of poles.
    columns = [curve([points[i][j] for i in range(len(us))], us) for j in range(len(vs))]
    if any(c is None for c in columns):
        raise BuildError("surface interpolation failed: a parameter line is one point along the spine")
    u_knots, u_mults = knots_of(columns[0])
    rows = columns[0].NbPoles()
    nets = [[_xyz(columns[j].Pole(a)) for j in range(len(vs))] for a in range(1, rows + 1)]
    lines = [curve(net, vs) for net in nets]
    model = next((line for line in lines if line is not None), None)
    if model is None:
        raise BuildError("surface interpolation failed: the surface is one curve")
    v_knots, v_mults = knots_of(model)
    cols = model.NbPoles()
    poles = TColgp_Array2OfPnt(1, rows, 1, cols)
    for a in range(rows):
        for b in range(1, cols + 1):
            poles.SetValue(a + 1, b, lines[a].Pole(b) if lines[a] is not None else _pnt(nets[a][0]))
    return Geom_BSplineSurface(poles, u_knots, v_knots, u_mults, v_mults, columns[0].Degree(), model.Degree())


def rolling_ball_surface(jet, tolerance=1.0e-6, limit=1600):
    """Kernel surface of a rolling-ball surface, in its own parameters.

    The surface has no exact kernel counterpart. It is interpolated through
    points of the surface itself; stations are added where the interpolant
    leaves the surface by more than ``tolerance``. Returns the surface, the
    largest distance found at the points checked, and the point counts.
    """
    ball = RollingBall(jet)
    lo, hi = ball.range
    stations = sorted({lo, hi, *[k for k in ball.knots if lo < k < hi]})
    us = []
    for a, b in zip(stations, stations[1:]):
        us.extend(a + (b - a) * k / 8.0 for k in range(8))
    us.append(hi)
    widest = max(abs(ball.row(t)[9]) for t in us)
    nv = max(9, min(129, int(math.ceil(widest / 0.04)) + 1))
    vs = [j / (nv - 1) for j in range(nv)]
    probes = [0.0, 0.13, 0.31, 0.5, 0.69, 0.87, 1.0]
    worst = float("inf")
    for _ in range(8):
        rows = {t: ball.row(t) for t in us}
        points = [[ball.arc(rows[t], phi) for phi in vs] for t in us]
        surface = _tensor_interpolant(us, vs, points)
        worst = 0.0
        refined = [us[0]]
        for a, b in zip(us, us[1:]):
            middle = (a + b) / 2.0
            row = ball.row(middle)
            error = max(surface.Value(middle, phi).Distance(_pnt(ball.arc(row, phi))) for phi in probes)
            worst = max(worst, error)
            if error > tolerance:
                refined.append(middle)
            refined.append(b)
        if len(refined) == len(us) or len(refined) > limit:
            break
        us = refined
    return surface, worst, (len(us), nv)


def _fibonacci_directions(count=240):
    golden = math.pi * (3.0 - math.sqrt(5.0))
    out = []
    for i in range(count):
        z = 1.0 - (2.0 * i + 1.0) / count
        r = math.sqrt(max(0.0, 1.0 - z * z))
        out.append([r * math.cos(golden * i), r * math.sin(golden * i), z])
    return out


def _arc_crosses(a, b, n, c, d):
    """Whether the boundary arc ``cd`` crosses the great-circle leg ``ab``.

    ``n`` is ``a x b``. A boundary point on the great circle of the leg counts
    to its negative side, so a leg through a boundary vertex crosses exactly
    one of the two arcs that meet there, and none where the boundary only
    touches it.
    """
    sc, sd = _dot(n, c), _dot(n, d)
    if (sc > 0.0) == (sd > 0.0):
        return False
    # Where the arc meets the great circle, up to a positive factor.
    p = [c[i] * abs(sd) + d[i] * abs(sc) for i in range(3)]
    return _dot(_cross(a, p), n) >= 0.0 and _dot(_cross(p, b), n) >= 0.0


def _arc_distance(p, c, d):
    """Angle between the unit vector ``p`` and the great-circle arc ``cd``."""
    n = _cross(c, d)
    length = math.sqrt(_dot(n, n))
    if length > 1.0e-12:
        n = [x / length for x in n]
        # The nearest point of the great circle lies on the arc.
        if _dot(_cross(c, p), n) >= 0.0 and _dot(_cross(p, d), n) >= 0.0:
            return math.asin(min(1.0, abs(_dot(p, n))))
    return min(math.acos(max(-1.0, min(1.0, _dot(p, c)))), math.acos(max(-1.0, min(1.0, _dot(p, d)))))


class SphereChart:
    """Kernel chart of one spherical face.

    A kernel sphere is singular at two poles and has a seam between them. The
    axis is chosen per face so that the poles stay away from the face
    boundary. With both poles outside the face, in one region of its
    complement, no loop winds around the axis and the boundary is used as it
    is. With one pole inside, the loop that winds around the axis is closed
    around that pole with a seam and a polar degenerated edge. The first kind
    is preferred while its poles keep ``CLEARANCE`` from the boundary;
    otherwise the axis with the larger distance wins.

    A point lies inside the face when the great-circle path from a known
    interior point to it crosses the boundary an even number of times; the
    interior point comes from the display triangles of the face.
    """

    #: Angle from the boundary, in radians, below which no pole is placed.
    MINIMUM = 0.02
    #: Angle from the boundary that an axis with both poles outside must keep
    #: to be preferred over one with a pole inside the face.
    CLEARANCE = 0.1

    def __init__(self, record, loops_points, interior):
        g = record["geometry"]
        self.frame = g["frame"]
        self.radius = float(g["radius"])
        self.center = self.frame["origin"]
        if interior is None:
            raise BuildError("spherical face has no display point to tell its inside")
        self.loops = [[self._direction(p) for p in loop] for loop in loops_points]
        self.interior = self._direction(interior)
        boundary = [p for loop in self.loops for p in loop]
        arcs = [(c, d) for loop in self.loops for c, d in zip(loop, loop[1:] + loop[:1])]

        def rank(polar, clearance):
            return (0 if not polar and clearance >= self.CLEARANCE else 1, -clearance)

        best = None
        for d in _fibonacci_directions():
            opposite = [-c for c in d]
            # A pole is no farther from the boundary than from its samples.
            bound = math.acos(max(-1.0, min(1.0, max(abs(_dot(d, p)) for p in boundary))))
            if bound <= self.MINIMUM:
                continue
            north, south = self._contains(d), self._contains(opposite)
            if north and south:
                continue  # both poles inside is not built
            # An inside pole goes to +Z.
            axis, polar = (opposite, True) if south else (d, north)
            if best is not None and rank(polar, bound) >= best[0]:
                continue
            if not polar and self._separated(d, opposite):
                continue  # each separating loop would wind around the axis
            clearance = min(min(_arc_distance(d, c, e), _arc_distance(opposite, c, e)) for c, e in arcs)
            if clearance > self.MINIMUM and (best is None or rank(polar, clearance) < best[0]):
                best = (rank(polar, clearance), axis, polar)
        if best is None:
            raise BuildError("no kernel sphere axis keeps its poles off the face boundary")
        _, z, self.polar = best
        helper = [1.0, 0.0, 0.0] if abs(z[0]) < 0.9 else [0.0, 1.0, 0.0]
        x = _unit([helper[i] - _dot(helper, z) * z[i] for i in range(3)])
        y = _cross(z, x)
        if self.polar:
            # The seam goes through the first boundary point.
            first = self.loops[0][0]
            x = _unit([first[i] - _dot(first, z) * z[i] for i in range(3)])
        else:
            # The boundary's mean direction goes to u = pi, away from the seam.
            cx = sum(_dot(p, x) for p in boundary)
            cy = sum(_dot(p, y) for p in boundary)
            if math.hypot(cx, cy) > 1.0e-9:
                x = _unit([-(cx * x[i] + cy * y[i]) for i in range(3)])
        self.surface = Surface(
            Geom_SphericalSurface(_ax3(self.center, z, x), self.radius),
            "sphere",
            period_u=TAU,
            singular_v=(HALF_PI, -HALF_PI),
        )

    def _direction(self, p):
        return _unit([p[i] - self.center[i] for i in range(3)])

    def _waypoint(self, start):
        """A direction between ``start`` and its antipode, away from the boundary samples."""
        helper = [1.0, 0.0, 0.0] if abs(start[0]) < 0.9 else [0.0, 1.0, 0.0]
        e1 = _unit(_cross(start, helper))
        e2 = _cross(start, e1)
        best = None
        for polar in (math.pi / 2.0, math.pi / 3.0, 2.0 * math.pi / 3.0):
            for k in range(8):
                angle = 0.37 + k * math.pi / 4.0
                way = [
                    math.cos(polar) * start[i] + math.sin(polar) * (math.cos(angle) * e1[i] + math.sin(angle) * e2[i])
                    for i in range(3)
                ]
                nearest = max(_dot(way, p) for loop in self.loops for p in loop)
                if best is None or nearest < best[0] - 1.0e-12:
                    best = (nearest, way)
        return best[1]

    def _crossings(self, start, target):
        """Crossings of each loop on a great-circle path from ``start`` to ``target``."""
        legs = [(start, target)]
        if _dot(start, target) < -0.9:
            # Nearly antipodal: go by a waypoint so that each leg is a short arc.
            way = self._waypoint(start)
            legs = [(start, way), (way, target)]
        legs = [(a, b, _cross(a, b)) for a, b in legs]
        return [
            sum(1 for a, b, n in legs for c, d in zip(loop, loop[1:] + loop[:1]) if _arc_crosses(a, b, n, c, d))
            for loop in self.loops
        ]

    def _contains(self, target):
        """Parity of boundary crossings on the way from the interior point."""
        return sum(self._crossings(self.interior, target)) % 2 == 0

    def _separated(self, a, b):
        """Whether a loop of the boundary lies between ``a`` and ``b``."""
        return any(count % 2 for count in self._crossings(a, b))


# --------------------------------------------------------------------------
# Curves


def make_curve(geometry):
    """Exact kernel curve of a transfer curve; returns ``(curve, shift, kind, multi_arc)``.

    ``shift`` maps transfer parameters to kernel parameters.
    """
    kind = geometry["kind"]
    if kind == "line":
        return Geom_Line(_pnt(geometry["origin"]), _dir(geometry["direction"])), 0.0, kind, False
    if kind == "circle":
        return Geom_Circle(_ax2(geometry["frame"]), float(geometry["radius"])), 0.0, kind, False
    if kind == "ellipse":
        a, b = float(geometry["major_radius"]), float(geometry["minor_radius"])
        f = geometry["frame"]
        if a >= b:
            return Geom_Ellipse(_ax2(f), a, b), 0.0, kind, False
        # Kernel ellipses need the major axis first: rotate the frame by a
        # quarter turn and shift the parameter accordingly.
        swapped = {"origin": f["origin"], "x_axis": f["y_axis"], "z_axis": f["z_axis"]}
        return Geom_Ellipse(_ax2(swapped), b, a), -HALF_PI, kind, False
    if kind == "nurbs":
        c = geometry["curve"]
        degree = int(c["degree"])
        points, scalars, unique, mults, merged = _merge_bezier_junctions(c["control_points"], c["weights"], c["knots"], degree)
        poles = TColgp_Array1OfPnt(1, len(points))
        weights = TColStd_Array1OfReal(1, len(points))
        for i, (p, w) in enumerate(zip(points, scalars), start=1):
            poles.SetValue(i, _pnt(p))
            weights.SetValue(i, w)
        return Geom_BSplineCurve(poles, weights, _real_array(unique), _integer_array(mults), degree), 0.0, kind, bool(merged)
    raise BuildError(f"curve kind {kind} has no exact kernel counterpart")


@dataclass
class Program:
    """An untrimmed parametric locus on one surface, as a kernel 2D curve."""

    curve: object
    kind: str  # line, circle, jet
    period: float | None = None
    iso: tuple | None = None  # (axis kept constant, value)
    domain: tuple | None = None

    def parameter(self, uv, near=None):
        """Parameter of the locus point nearest to ``uv``, and its distance."""
        if self.kind == "line":
            line = self.curve.Lin2d()
            origin, direction = line.Location(), line.Direction()
            t = (uv[0] - origin.X()) * direction.X() + (uv[1] - origin.Y()) * direction.Y()
            q = self.curve.Value(t)
            return t, math.hypot(q.X() - uv[0], q.Y() - uv[1])
        point = gp_Pnt2d(float(uv[0]), float(uv[1]))
        projector = Geom2dAPI_ProjectPointOnCurve(point, self.curve)
        found = [(projector.Parameter(i), projector.Distance(i)) for i in range(1, projector.NbPoints() + 1)]
        if not self.period or not found:
            # The nearest point of a bounded curve can be one of its ends,
            # where no normal of the curve passes through the point.
            found += [(t, self.curve.Value(t).Distance(point)) for t in (self.curve.FirstParameter(), self.curve.LastParameter())]
        best = None
        for t, distance in found:
            if self.period and near is not None:
                t += round((near - t) / self.period) * self.period
            score = (round(distance, 9), abs(t - near) if near is not None else 0.0)
            if best is None or score < best[0]:
                best = (score, t, distance)
        return best[1], best[2]


def make_program(program):
    kind = program["kind"]
    if kind == "line":
        o, d = program["origin"], program["direction"]
        if d[0] == 0.0 and d[1] != 0.0:
            # Constant u: the canonical line is parameterized by v itself.
            return Program(Geom2d_Line(gp_Pnt2d(float(o[0]), 0.0), gp_Dir2d(0.0, 1.0)), "line", iso=(0, float(o[0])))
        if d[1] == 0.0 and d[0] != 0.0:
            return Program(Geom2d_Line(gp_Pnt2d(0.0, float(o[1])), gp_Dir2d(1.0, 0.0)), "line", iso=(1, float(o[1])))
        return Program(Geom2d_Line(gp_Pnt2d(float(o[0]), float(o[1])), gp_Dir2d(float(d[0]), float(d[1]))), "line")
    if kind == "circle":
        c, (ru, rv) = program["center"], program["radii"]
        ru, rv = abs(float(ru)), abs(float(rv))
        center = gp_Pnt2d(float(c[0]), float(c[1]))
        if abs(ru - rv) <= 1.0e-12 * max(ru, rv):
            return Program(Geom2d_Circle(gp_Ax2d(center, gp_Dir2d(1.0, 0.0)), ru), "circle", period=TAU)
        if ru > rv:
            return Program(Geom2d_Ellipse(gp_Ax2d(center, gp_Dir2d(1.0, 0.0)), ru, rv), "circle", period=TAU)
        return Program(Geom2d_Ellipse(gp_Ax2d(center, gp_Dir2d(0.0, 1.0)), rv, ru), "circle", period=TAU)
    if kind == "jet":
        jet = program["jet"]
        knots = jet["knots"]
        poles = []
        for i in range(len(knots) - 1):
            h = knots[i + 1] - knots[i]
            p0, p1 = jet["positions"][i], jet["positions"][i + 1]
            d0, d1 = jet["first"][i], jet["first"][i + 1]
            s0, s1 = jet["second"][i], jet["second"][i + 1]
            # Quintic Hermite arc as a Bezier arc.
            arc = [
                p0,
                [p0[k] + h * d0[k] / 5.0 for k in range(2)],
                [p0[k] + 2.0 * h * d0[k] / 5.0 + h * h * s0[k] / 20.0 for k in range(2)],
                [p1[k] - 2.0 * h * d1[k] / 5.0 + h * h * s1[k] / 20.0 for k in range(2)],
                [p1[k] - h * d1[k] / 5.0 for k in range(2)],
                p1,
            ]
            poles.extend(arc if i == 0 else arc[1:])
        array = TColgp_Array1OfPnt2d(1, len(poles))
        for i, p in enumerate(poles, start=1):
            array.SetValue(i, gp_Pnt2d(float(p[0]), float(p[1])))
        mults = [6] + [5] * (len(knots) - 2) + [6]
        curve = Geom2d_BSplineCurve(array, _real_array(knots), _integer_array(mults), 5)
        return Program(curve, "jet", domain=(knots[0], knots[-1]))
    raise BuildError(f"unsupported program kind {kind}")


# --------------------------------------------------------------------------
# Report


@dataclass
class BuildReport:
    route: str = ""
    faces_built: int = 0
    faces_failed: list = field(default_factory=list)
    faces_reversed: int = 0
    edges_built: int = 0
    exact_lines: int = 0
    exact_circles: int = 0
    exact_curves: int = 0
    interpolated_curves: int = 0
    approximated_surfaces: int = 0
    offset_surfaces: int = 0
    reversed_offsets: int = 0
    multi_arc_curves: int = 0
    multi_arc_surfaces: int = 0
    degenerated_edges: int = 0
    seam_edges: int = 0
    polar_sphere_faces: int = 0
    max_edge_tolerance: float = 0.0
    max_vertex_tolerance: float = 0.0
    max_trim_distance: float = 0.0
    shell_closed: bool | None = None  # every shell is closed
    shells: int = 0  # groups of faces joined through shared edges
    solids: int = 0
    cavities: int = 0  # inward shells inside a solid
    inside_out: bool = False  # the body faced inward as stored and was turned as a whole
    turned_shells: int = 0  # inward shells with no solid around them, turned on their own
    free_edges: int | None = None
    valid: bool | None = None
    faces: list = field(default_factory=list)  # (face id, TopoDS_Face) in body order


@dataclass
class _Edge:
    curve: object
    lo: float
    hi: float
    swapped: bool  # the kernel edge runs from the second vertex to the first
    kind: str
    pcurves: dict = field(default_factory=dict)  # face id -> exact pcurve of the use the curve was lifted from
    shape: object = None
    periodic: float | None = None
    offset: float = 0.0  # kernel parameter minus transfer parameter


# --------------------------------------------------------------------------
# Edges


def _curve_period(curve):
    return curve.Period() if curve.IsPeriodic() else None


def _edge_from_derivation(edge, report):
    geometry = edge.get("curve")
    a, b = (float(x) for x in edge["parameter_range"])
    if geometry is not None:
        curve, shift, kind, multi_arc = make_curve(geometry)
        report.multi_arc_curves += int(multi_arc)
        if kind == "line":
            report.exact_lines += 1
        elif kind == "circle":
            report.exact_circles += 1
        else:
            report.exact_curves += 1
    else:
        points = edge.get("points") or []
        if len(points) < 2:
            raise BuildError(f"edge {edge['id']} has neither a curve nor samples")
        ascending = a <= b
        lo, hi = (a, b) if ascending else (b, a)
        ordered = points if ascending else points[::-1]
        n = len(ordered)
        parameters = [lo + (hi - lo) * i / (n - 1) for i in range(n)]
        curve, shift, kind = interpolate_3d(ordered, parameters), 0.0, "interpolated"
        report.interpolated_curves += 1
    lo, hi = a + shift, b + shift
    swapped = lo > hi
    if swapped:
        lo, hi = hi, lo
    return _Edge(curve, lo, hi, swapped, kind, periodic=_curve_period(curve), offset=shift)


def _lift(surface, program, lo, hi, report):
    """3D curve of a parametric locus on a surface over ``[lo, hi]``, with the same parameter."""
    if surface.kind == "plane":
        curve = GeomAPI.To3d_s(program.curve, surface.geom.Pln())
        kind = {"line": "line", "circle": "circle"}.get(program.kind, "exact")
    elif program.iso is not None and surface.kind in ("cylinder", "cone", "sphere", "torus", "nurbs"):
        axis, value = program.iso
        curve = surface.geom.UIso(value) if axis == 0 else surface.geom.VIso(value)
        name = type(curve).__name__
        kind = "line" if "Line" in name else "circle" if "Circle" in name else "exact"
    else:
        # A curve on a curved surface: interpolate the lift until its
        # midpoints agree with the surface.
        n = 17
        while True:
            parameters = [lo + (hi - lo) * i / (n - 1) for i in range(n)]
            points = []
            for t in parameters:
                uv = program.curve.Value(t)
                points.append(_xyz(surface.geom.Value(uv.X(), uv.Y())))
            curve = interpolate_3d(points, parameters)
            worst = 0.0
            for t0, t1 in zip(parameters, parameters[1:]):
                t = (t0 + t1) / 2.0
                uv = program.curve.Value(t)
                worst = max(worst, curve.Value(t).Distance(surface.geom.Value(uv.X(), uv.Y())))
            if worst <= 1.0e-7 or n >= 1025:
                break
            n = 2 * n - 1
        report.interpolated_curves += 1
        return curve, "interpolated"
    if kind == "line":
        report.exact_lines += 1
    elif kind == "circle":
        report.exact_circles += 1
    else:
        report.exact_curves += 1
    return curve, kind


_RANK = {"plane": 0, "cylinder": 1, "cone": 2, "torus": 3, "sphere": 4, "nurbs": 5}


def _edge_from_references(edge, uses, surfaces, report):
    """Lift one use's locus and trim it between the display vertices.

    ``uses`` are ``(face id, program dict)`` of the edge uses that carry a
    locus. A use whose record leaves its coordinate to one of two values is
    listed with both loci; the one that leaves the display polyline fails.
    """
    witness = edge.get("witness") or []
    if len(witness) < 2:
        raise BuildError(f"edge {edge['id']} has no display polyline")
    candidates = []
    for face_id, raw in uses:
        surface = surfaces.get(face_id)
        if surface is None:
            continue
        program = make_program(raw)
        iso = 0 if program.iso is not None else 1
        candidates.append((_RANK.get(surface.kind, 9), iso, {"line": 0, "circle": 1, "jet": 2}[program.kind], face_id, surface, program))
    if not candidates:
        raise BuildError(f"edge {edge['id']} has no parametric curve on a chartable face")
    candidates.sort(key=lambda c: c[:3])
    last_error = None
    for _, _, _, face_id, surface, program in candidates:
        try:
            return _trim_program(edge, witness, face_id, surface, program, report)
        except Exception as error:
            if not _is_failure(error):
                raise
            last_error = BuildError(_describe(error))
    raise last_error


def _trim_program(edge, witness, face_id, surface, program, report):
    # Parameters of the display polyline along the locus, in its order.
    parameters = []
    previous_uv = None
    worst = 0.0
    for p in witness:
        point = _pnt(p)
        uv = surface.project(point, previous_uv)
        previous_uv = uv
        best = None
        shifts_u = [k * surface.period_u for k in (-2, -1, 0, 1, 2)] if surface.period_u else [0.0]
        shifts_v = [k * surface.period_v for k in (-2, -1, 0, 1, 2)] if surface.period_v else [0.0]
        for du in shifts_u:
            for dv in shifts_v:
                t, distance = program.parameter([uv[0] + du, uv[1] + dv], parameters[-1] if parameters else None)
                if best is None or distance < best[1] - 1.0e-12:
                    best = (t, distance)
        t, distance = best
        if program.period and parameters:
            t += round((parameters[-1] - t) / program.period) * program.period
        # Distance on the surface of the display point from the locus.
        q = program.curve.Value(t)
        worst = max(worst, surface.geom.Value(q.X(), q.Y()).Distance(point))
        parameters.append(t)
    scale = max(1.0, max(abs(c) for p in witness for c in p))
    if worst > max(1.0e-2, 1.0e-5 * scale):
        raise BuildError(f"edge {edge['id']}: display polyline is {worst:.3g} mm off the locus of face {face_id}")
    report.max_trim_distance = max(report.max_trim_distance, worst)
    t0, t1 = parameters[0], parameters[-1]
    if program.iso is not None and program.iso[0] == 0:
        # A ruling that ends at a singular point ends exactly there; the
        # display vertex only says so within its rounding.
        snapped = []
        for t in (t0, t1):
            for v in surface.singular_v:
                if surface.singular_point(v).Distance(surface.geom.Value(program.iso[1], t)) <= JOINT:
                    t = v
            snapped.append(t)
        t0, t1 = snapped
    closed = math.dist(witness[0], witness[-1]) <= 1.0e-6 * scale and edge["vertices"][0] == edge["vertices"][1]
    if closed and program.period:
        # A closed edge on a periodic locus is one full turn, in the direction
        # of its display polyline.
        direction = 1.0 if sum(b - a for a, b in zip(parameters, parameters[1:])) >= 0.0 else -1.0
        t1 = t0 + direction * program.period
    if abs(t1 - t0) <= 1.0e-12 * max(1.0, abs(t0)):
        raise BuildError(f"edge {edge['id']}: zero-length trim on the locus of face {face_id}")
    swapped = t0 > t1
    lo, hi = (t1, t0) if swapped else (t0, t1)
    if program.domain is not None:
        slack = 1.0e-9 * max(1.0, abs(program.domain[0]), abs(program.domain[1]))
        if lo < program.domain[0] - slack or hi > program.domain[1] + slack:
            raise BuildError(f"edge {edge['id']}: trim leaves the locus of face {face_id}")
        lo, hi = max(lo, program.domain[0]), min(hi, program.domain[1])
    curve, kind = _lift(surface, program, lo, hi, report)
    built = _Edge(curve, lo, hi, swapped, kind, periodic=_curve_period(curve))
    built.pcurves[face_id] = program.curve
    return built


# --------------------------------------------------------------------------
# Parametric curves of edge uses


def _is_singular(surface, point, uv):
    """The singular parameter line that ``point`` lies on, within the joint tolerance."""
    for v in surface.singular_v:
        if abs(uv[1] - v) < 1.0e-7 or surface.singular_point(v).Distance(point) <= JOINT:
            return v
    return None


def _nodes(surface, curve, parameters, seed):
    """Project curve points onto the surface, walking outward from the middle."""
    n = len(parameters)
    points = [curve.Value(t) for t in parameters]
    uvs = [None] * n
    mid = n // 2
    uvs[mid] = surface.project(points[mid], seed)
    for i in range(mid + 1, n):
        uvs[i] = surface.project(points[i], uvs[i - 1])
    for i in range(mid - 1, -1, -1):
        uvs[i] = surface.project(points[i], uvs[i + 1])
    # At a singular point every u is a solution: continue the u of the curve.
    for end, neighbour in ((0, 1), (n - 1, n - 2)):
        v = _is_singular(surface, points[end], uvs[end])
        if v is not None:
            uvs[end] = [uvs[neighbour][0], v]
    residual = max(surface.value(uv).Distance(p) for uv, p in zip(uvs, points))
    return uvs, residual


def _project_pcurve(surface, edge, seed):
    """Parametric curve of ``edge`` on ``surface`` with the edge's parameter.

    Returns ``(curve2d, deviation)``; the deviation is the largest distance
    found between the 3D curve and the surface along the parametric curve.
    """
    lo, hi = edge.lo, edge.hi
    n = 9
    while True:
        parameters = [lo + (hi - lo) * i / (n - 1) for i in range(n)]
        uvs, residual = _nodes(surface, edge.curve, parameters, seed)
        # An affine parametric curve is exact with two poles.
        a, b = uvs[0], uvs[-1]
        scale = max(1.0, abs(a[0]), abs(a[1]), abs(b[0]), abs(b[1]))
        straight = all(
            abs(uv[0] - (a[0] + (b[0] - a[0]) * i / (n - 1))) + abs(uv[1] - (a[1] + (b[1] - a[1]) * i / (n - 1))) <= 1.0e-10 * scale
            for i, uv in enumerate(uvs)
        )
        if straight:
            pcurve = segment_2d(a, b, lo, hi)
        else:
            keep = [0] + [i for i in range(1, n) if parameters[i] > parameters[i - 1]]
            pcurve = interpolate_2d([uvs[i] for i in keep], [parameters[i] for i in keep])
        worst = residual
        for t0, t1 in zip(parameters, parameters[1:]):
            t = (t0 + t1) / 2.0
            uv = pcurve.Value(t)
            worst = max(worst, edge.curve.Value(t).Distance(surface.geom.Value(uv.X(), uv.Y())))
        if straight or worst <= max(1.0e-7, 1.5 * residual) or n >= 513:
            return pcurve, worst, uvs
        n = 2 * n - 1


# The kernel validates an edge at this many uniform points of its range.
_CONTROL = 23


def _deviation(surface, edge, pcurve, samples=65):
    """Largest distance found between the 3D curve of ``edge`` and the surface
    point of ``pcurve`` at the same parameter."""
    worst = 0.0
    for count in (_CONTROL, samples):
        for i in range(count):
            t = edge.lo + (edge.hi - edge.lo) * i / (count - 1)
            uv = pcurve.Value(t)
            worst = max(worst, edge.curve.Value(t).Distance(surface.geom.Value(uv.X(), uv.Y())))
    return worst


def _sampled_pcurve(edge, uv, parameter_range):
    """Parametric curve through stored samples, uniform in the edge parameter."""
    n = len(uv)
    if n < 2:
        return None
    r0, r1 = (float(r) + edge.offset for r in parameter_range)
    parameters = [r0 + (r1 - r0) * i / (n - 1) for i in range(n)]
    points = [list(q) for q in uv]
    if r0 > r1:
        parameters.reverse()
        points.reverse()
    slack = 1.0e-9 * max(1.0, abs(edge.lo), abs(edge.hi))
    if abs(parameters[0] - edge.lo) > slack or abs(parameters[-1] - edge.hi) > slack:
        return None
    parameters[0], parameters[-1] = edge.lo, edge.hi
    if any(b <= a for a, b in zip(parameters, parameters[1:])):
        return None
    a, b = points[0], points[-1]
    scale = max(1.0, abs(a[0]), abs(a[1]), abs(b[0]), abs(b[1]))
    if all(
        abs(q[0] - (a[0] + (b[0] - a[0]) * i / (n - 1))) + abs(q[1] - (a[1] + (b[1] - a[1]) * i / (n - 1))) <= 1.0e-10 * scale
        for i, q in enumerate(points)
    ):
        return segment_2d(a, b, edge.lo, edge.hi)
    try:
        return interpolate_2d(points, parameters)
    except Exception as error:
        if not _is_failure(error):
            raise
        return None


def _image_length(surface, uv, step):
    """First-order length of the image of a parametric step taken at ``uv``."""
    point, du, dv = gp_Pnt(), gp_Vec(), gp_Vec()
    surface.geom.D1(float(uv[0]), float(uv[1]), point, du, dv)
    return math.sqrt(sum((du.Coord(k) * step[0] + dv.Coord(k) * step[1]) ** 2 for k in (1, 2, 3)))


def _collapsed(surface, a, b):
    """Whether the straight parametric segment from ``a`` to ``b`` maps to one point."""
    origin = surface.value(a)
    return all(
        surface.value([a[0] + (b[0] - a[0]) * k / 8.0, a[1] + (b[1] - a[1]) * k / 8.0]).Distance(origin) <= JOINT for k in range(1, 9)
    )


def _crossings(surface, first, second):
    """Points where the parametric curves of two edge uses cross, as 3D points."""
    a = Geom2d_TrimmedCurve(first["pcurve"], first["edge"].lo, first["edge"].hi)
    b = Geom2d_TrimmedCurve(second["pcurve"], second["edge"].lo, second["edge"].hi)
    try:
        found = Geom2dAPI_InterCurveCurve(a, b, 1.0e-10)
        return [surface.value([found.Point(i).X(), found.Point(i).Y()]) for i in range(1, found.NbPoints() + 1)]
    except Exception as error:
        if not _is_failure(error):
            raise
        return []


def _move(coedge, du, dv):
    """Move one edge use by whole periods."""
    if du or dv:
        moved = coedge["pcurve"].Copy()
        moved.Translate(gp_Vec2d(du, dv))
        coedge["pcurve"] = moved
        coedge["samples"] = [[u + du, v + dv] for u, v in coedge["samples"]]


def _sample_pcurve(pcurve, lo, hi, count=13):
    out = []
    for i in range(count):
        p = pcurve.Value(lo + (hi - lo) * i / (count - 1))
        out.append([p.X(), p.Y()])
    return out


# --------------------------------------------------------------------------
# Body


def build_body(body):
    """Build one transfer body. Returns ``(shape, report)``.

    Faces joined through shared edges make one shell. The shape is a solid
    when every shell closes, or a compound of solids when the body has
    several separate parts; an inward shell inside a solid is its cavity.
    Otherwise the shape is the open shell, or a compound of the shells.
    """
    report = BuildReport(route=body.get("route", ""))
    builder = BRep_Builder()
    surface_records = {s["id"]: s for s in body["surfaces"]}
    edge_records = {e["id"]: e for e in body["edges"]}
    vertex_records = {v["id"]: v for v in body["vertices"]}

    # Surfaces that keep the transfer chart. A sphere's kernel chart is chosen
    # later, from its edges; its own chart only lifts the loci stored on it.
    surfaces = {}
    lifting = {}
    surface_errors = {}
    for face in body["faces"]:
        record = surface_records[face["surface"]]
        g = record["geometry"]
        if g["kind"] == "sphere_stereographic":
            continue
        if g["kind"] == "sphere":
            f = g["frame"]
            lifting[face["id"]] = Surface(
                Geom_SphericalSurface(_ax3(f["origin"], f["z_axis"], f["x_axis"]), float(g["radius"])), "sphere", period_u=TAU
            )
            continue
        try:
            surfaces[face["id"]] = make_surface(record, (face.get("display") or {}).get("points"))
            lifting[face["id"]] = surfaces[face["id"]]
        except Exception as error:
            if not _is_failure(error):
                raise
            surface_errors[face["id"]] = _describe(error)

    # 3D curves.
    uses = {}
    for face in body["faces"]:
        for loop in face["loops"]:
            for coedge in loop["coedges"]:
                if coedge.get("program") is not None:
                    uses.setdefault(coedge["edge"], []).append((face["id"], coedge["program"]))
                    if coedge.get("alternative") is not None:
                        uses[coedge["edge"]].append((face["id"], coedge["alternative"]))
    edges = {}
    edge_errors = {}
    for record in body["edges"]:
        if record.get("degenerate"):
            continue
        try:
            if record.get("curve") is not None or record.get("points"):
                edges[record["id"]] = _edge_from_derivation(record, report)
            else:
                edges[record["id"]] = _edge_from_references(record, uses.get(record["id"], []), lifting, report)
        except Exception as error:
            if not _is_failure(error):
                raise
            edge_errors[record["id"]] = _describe(error)

    # Vertices at the mean of the curve ends that meet there.
    ends = {}
    for edge_id, edge in edges.items():
        first, second = edge_records[edge_id]["vertices"]
        at_lo, at_hi = (second, first) if edge.swapped else (first, second)
        ends.setdefault(at_lo, []).append(edge.curve.Value(edge.lo))
        ends.setdefault(at_hi, []).append(edge.curve.Value(edge.hi))
    vertices = {}
    for vertex_id, record in vertex_records.items():
        points = ends.get(vertex_id)
        if points:
            position = [sum(p.Coord(k) for p in points) / len(points) for k in (1, 2, 3)]
        else:
            position = record["position"]
        vertex = BRepBuilderAPI_MakeVertex(_pnt(position)).Vertex()
        gap = max((gp_Pnt(*position).Distance(p) for p in points or []), default=0.0)
        builder.UpdateVertex(vertex, gap * 1.01 + 1.0e-7)
        vertices[vertex_id] = vertex

    for edge_id, edge in edges.items():
        first, second = edge_records[edge_id]["vertices"]
        v_lo, v_hi = (second, first) if edge.swapped else (first, second)
        maker = BRepBuilderAPI_MakeEdge(edge.curve, vertices[v_lo], vertices[v_hi], edge.lo, edge.hi)
        if not maker.IsDone():
            edge_errors[edge_id] = f"kernel edge could not be built (status {maker.Error()})"
            continue
        edge.shape = maker.Edge()
        # The kernel moves parameters of periodic curves into the base period.
        kernel_lo, kernel_hi = BRep_Tool.Range_s(edge.shape)
        if abs((kernel_hi - kernel_lo) - (edge.hi - edge.lo)) > 1.0e-9 * max(1.0, abs(edge.hi - edge.lo)):
            edge_errors[edge_id] = "kernel changed the edge range"
            edge.shape = None
            continue
        shift = kernel_lo - edge.lo
        if shift != 0.0:
            edge.lo, edge.hi = kernel_lo, kernel_hi
            edge.offset += shift
            for face_id, pcurve in list(edge.pcurves.items()):
                # Same locus, parameter moved with the edge.
                edge.pcurves[face_id] = _reparameterized(pcurve, shift)
        report.edges_built += 1

    faces = []
    deviations = {}  # edge id -> largest measured deviation
    gaps = {}  # vertex id -> largest distance of a parametric curve end from the vertex
    for face in body["faces"]:
        try:
            if face["id"] in surface_errors:
                raise BuildError(surface_errors[face["id"]])
            shape = _build_face(face, surface_records, surfaces, edges, edge_errors, edge_records, vertices, builder, deviations, gaps, report)
            faces.append(shape)
            report.faces.append((face["id"], shape))
            report.faces_built += 1
        except Exception as error:
            if not _is_failure(error):
                raise
            report.faces_failed.append({"face": face["id"], "error": _describe(error)})

    _finalize_tolerances(edges, deviations, gaps, vertices, builder, report)

    shells = []
    for group in _connected_faces(body, report.faces):
        shell = TopoDS_Shell()
        builder.MakeShell(shell)
        for shape in group:
            builder.Add(shell, shape)
        shell.Closed(BRep_Tool.IsClosed_s(shell))
        shells.append(shell)
    closed = bool(shells) and not report.faces_failed and all(shell.Closed() for shell in shells)
    report.shells = len(shells)
    report.shell_closed = closed
    shape = _gathered(shells, builder)
    report.free_edges = free_edge_count(shape)
    if closed:
        shape = _solids(shells, builder, report)
    report.valid = bool(faces) and BRepCheck_Analyzer(shape).IsValid()
    return shape, report


def _connected_faces(body, built):
    """Shapes of the built faces, grouped by the edges they share."""
    parent = {face_id: face_id for face_id, _ in built}

    def root(face_id):
        while parent[face_id] != face_id:
            parent[face_id] = parent[parent[face_id]]
            face_id = parent[face_id]
        return face_id

    owner = {}
    for face in body["faces"]:
        if face["id"] not in parent:
            continue
        for loop in face["loops"]:
            for coedge in loop["coedges"]:
                parent[root(face["id"])] = root(owner.setdefault(coedge["edge"], face["id"]))
    groups = {}
    for face_id, shape in built:
        groups.setdefault(root(face_id), []).append(shape)
    return list(groups.values())


def _gathered(shapes, builder):
    """The one shape, or a compound of several."""
    if len(shapes) == 1:
        return shapes[0]
    compound = TopoDS_Compound()
    builder.MakeCompound(compound)
    for shape in shapes:
        builder.Add(compound, shape)
    return compound


def _solids(shells, builder, report):
    """Solids of closed shells: each outward shell with the cavities inside it."""
    volumes = []
    for shell in shells:
        props = GProp_GProps()
        BRepGProp.VolumeProperties_s(shell, props)
        volumes.append(props.Mass())
    # The largest shell bounds material: a body that faces inward as stored
    # is turned as a whole.
    if volumes[max(range(len(shells)), key=lambda i: abs(volumes[i]))] < 0.0:
        shells = [TopoDS.Shell_s(shell.Reversed()) for shell in shells]
        volumes = [-volume for volume in volumes]
        report.inside_out = True
    outward = sorted((i for i, volume in enumerate(volumes) if volume > 0.0), key=lambda i: volumes[i])
    solids = {i: BRepBuilderAPI_MakeSolid(shells[i]).Solid() for i in outward}
    for i, shell in enumerate(shells):
        if i in solids:
            continue
        # An inward shell is a cavity of the smallest solid around it.
        explorer = TopExp_Explorer(shell, TopAbs_VERTEX)
        point = BRep_Tool.Pnt_s(TopoDS.Vertex_s(explorer.Current()))
        home = next((j for j in outward if BRepClass3d_SolidClassifier(solids[j], point, 1.0e-7).State() == TopAbs_IN), None)
        if home is None:
            # No solid around it: it bounds material of its own.
            solids[i] = BRepBuilderAPI_MakeSolid(TopoDS.Shell_s(shell.Reversed())).Solid()
            report.turned_shells += 1
        else:
            builder.Add(solids[home], shell)
            report.cavities += 1
    report.solids = len(solids)
    return _gathered([solids[i] for i in sorted(solids)], builder)


def _reparameterized(pcurve, shift):
    """The same parametric locus with its parameter moved by ``shift``."""
    if isinstance(pcurve, Geom2d_BSplineCurve):
        copy = Geom2d_BSplineCurve.DownCast_s(pcurve.Copy())
        count = copy.NbKnots()
        knots = TColStd_Array1OfReal(1, count)
        copy.Knots(knots)
        for i in range(1, count + 1):
            knots.SetValue(i, knots(i) + shift)
        copy.SetKnots(knots)
        return copy
    if isinstance(pcurve, Geom2d_Line):
        line = pcurve.Lin2d()
        origin, direction = line.Location(), line.Direction()
        return Geom2d_Line(gp_Pnt2d(origin.X() - shift * direction.X(), origin.Y() - shift * direction.Y()), direction)
    # A circle or ellipse: the parameter is periodic and the kernel only moved
    # it by whole periods.
    return pcurve


def _build_face(face, surface_records, surfaces, edges, edge_errors, edge_records, vertices, builder, deviations, gaps, report):
    record = surface_records[face["surface"]]
    kind = record["geometry"]["kind"]
    chart = None
    # Edge uses of the face, in loop order.
    loops = []
    for loop in face["loops"]:
        coedges = []
        for coedge in loop["coedges"]:
            edge_id = coedge["edge"]
            if edge_records[edge_id].get("degenerate"):
                continue  # a zero-length use becomes a connector below
            edge = edges.get(edge_id)
            if edge is None or edge.shape is None:
                raise BuildError(f"edge {edge_id}: {edge_errors.get(edge_id, 'not built')}")
            coedges.append(
                {
                    "edge_id": edge_id,
                    "edge": edge,
                    "along": coedge["forward"] != edge.swapped,
                    "seed": coedge.get("uv") or None,
                    "range": coedge.get("parameter_range"),
                }
            )
        if coedges:
            loops.append(coedges)
    if not loops:
        raise BuildError("face has no boundary")
    if kind in ("sphere", "sphere_stereographic"):
        loops_points = []
        for coedges in loops:
            points = []
            for c in coedges:
                e = c["edge"]
                samples = [_xyz(e.curve.Value(e.lo + (e.hi - e.lo) * i / 16.0)) for i in range(16)]
                points.extend(samples if c["along"] else [_xyz(e.curve.Value(e.hi - (e.hi - e.lo) * i / 16.0)) for i in range(16)])
            loops_points.append(points)
        chart = SphereChart(record, loops_points, (face.get("display") or {}).get("interior"))
        surface = chart.surface
    else:
        surface = surfaces[face["id"]]
    native_chart = chart is None
    if surface.approximated:
        report.approximated_surfaces += 1
    if surface.multi_arc:
        report.multi_arc_surfaces += 1
    if surface.kind == "offset":
        report.offset_surfaces += 1
        report.reversed_offsets += int(surface.reversed_offset)

    # Parametric curves, each on its own branch first.
    for coedges in loops:
        for c in coedges:
            edge = c["edge"]
            exact = edge.pcurves.get(face["id"]) if native_chart else None  # a re-charted sphere projects
            if exact is not None and not any(o is not c and o.get("pcurve") is exact for l in loops for o in l):
                c["pcurve"] = exact
                c["deviation"] = _deviation(surface, edge, exact)
            else:
                seed = None
                if native_chart and c["seed"]:
                    seed = c["seed"][len(c["seed"]) // 2]
                c["pcurve"], _, _ = _project_pcurve(surface, edge, seed)
                c["deviation"] = _deviation(surface, edge, c["pcurve"])
                if native_chart and c["seed"] and c["range"] and (c["deviation"] > 1.0e-6 or surface.approximated):
                    # The stored samples of this use, when they follow the
                    # 3D curve more closely than its projection does.
                    stored = _sampled_pcurve(edge, c["seed"], c["range"])
                    if stored is not None:
                        deviation = _deviation(surface, edge, stored)
                        if deviation < c["deviation"]:
                            c["pcurve"], c["deviation"] = stored, deviation
            c["samples"] = _sample_pcurve(c["pcurve"], edge.lo, edge.hi)
            if not c["along"]:
                c["samples"].reverse()

    # Continue each loop through its uses; a use may sit one period away.
    # At a singular point the angular parameter is free, so a loop that
    # passes through one is continued from there: the jump stays at the
    # singular point, where a degenerated edge takes it.
    turns = []
    for coedges in loops:
        count = len(coedges)

        def at_singular(position, coedges=coedges, count=count):
            """Whether the use at ``position`` and the next one meet at a singular point."""
            end, start = coedges[position]["samples"][-1], coedges[(position + 1) % count]["samples"][0]
            found = _is_singular(surface, surface.value(end), end)
            return found is not None and found == _is_singular(surface, surface.value(start), start)

        if surface.singular_v:
            first = next((position + 1 for position in range(count) if at_singular(position)), 0) % count
            if first:
                coedges[:] = coedges[first:] + coedges[:first]
        previous = None
        for c in coedges:
            if previous is not None:
                du = dv = 0.0
                if surface.period_u:
                    du = round((previous[0] - c["samples"][0][0]) / surface.period_u) * surface.period_u
                if surface.period_v:
                    dv = round((previous[1] - c["samples"][0][1]) / surface.period_v) * surface.period_v
                _move(c, du, dv)
            previous = c["samples"][-1]
        first, last = coedges[0]["samples"][0], coedges[-1]["samples"][-1]
        turns.append([last[0] - first[0], last[1] - first[1]])
    # Around an inside pole exactly one loop winds; it is closed over the pole.
    polar_loop = max(range(len(loops)), key=lambda i: abs(turns[i][0])) if chart and chart.polar else None

    # Each loop was continued on its own: bring the other loops to the period
    # in which they lie inside the largest one.
    if (surface.period_u or surface.period_v) and len(loops) > 1:
        outlines = [[uv for c in coedges for uv in c["samples"][:-1]] for coedges in loops]
        if polar_loop is None:
            outer = max(range(len(loops)), key=lambda i: abs(signed_area(outlines[i])))
        else:
            # The winding loop bounds the face together with the pole.
            outer = polar_loop
            first, last = loops[outer][0]["samples"][0], loops[outer][-1]["samples"][-1]
            outlines[outer] = outlines[outer] + [list(last), [last[0], HALF_PI], [first[0], HALF_PI]]
        centre = [sum(uv[k] for uv in outlines[outer]) / len(outlines[outer]) for k in (0, 1)]
        for i, coedges in enumerate(loops):
            if i == outer:
                continue
            probe = outlines[i][0]
            mean = [sum(uv[k] for uv in outlines[i]) / len(outlines[i]) for k in (0, 1)]
            best = None
            for ku in range(-2, 3) if surface.period_u else (0,):
                for kv in range(-2, 3) if surface.period_v else (0,):
                    du, dv = ku * (surface.period_u or 0.0), kv * (surface.period_v or 0.0)
                    inside = _inside(outlines[outer], [probe[0] + du, probe[1] + dv])
                    rank = (0 if inside else 1, math.hypot(mean[0] + du - centre[0], mean[1] + dv - centre[1]))
                    if best is None or rank < best[0]:
                        best = (rank, du, dv)
            for c in coedges:
                _move(c, best[1], best[2])

    # Move the whole face into the base period.
    flat = [uv for coedges in loops for c in coedges for uv in c["samples"]]
    mean_u = sum(uv[0] for uv in flat) / len(flat)
    mean_v = sum(uv[1] for uv in flat) / len(flat)
    du = -math.floor(mean_u / surface.period_u) * surface.period_u if surface.period_u and not (chart and chart.polar) else 0.0
    dv = -math.floor(mean_v / surface.period_v) * surface.period_v if surface.period_v else 0.0
    for coedges in loops:
        for c in coedges:
            _move(c, du, dv)

    shape = TopoDS_Face()
    builder.MakeFace(shape, surface.geom, 1.0e-7)
    wires = []
    polygons = []
    by_edge = {}
    polar_seams = []
    tolerance_uv = 1.0e-6
    # Uses that meet at a vertex may end a little apart: each was trimmed at
    # the vertex on its own. The gap goes into the vertex tolerance.
    joint = JOINT
    for index, coedges in enumerate(loops):
        wire = TopoDS_Wire()
        builder.MakeWire(wire)
        polygon = []
        count = len(coedges)
        for position, c in enumerate(coedges):
            edge = c["edge"]
            orientation = TopAbs_FORWARD if c["along"] else TopAbs_REVERSED
            by_edge.setdefault(c["edge_id"], {})[orientation] = c["pcurve"]
            deviations[c["edge_id"]] = max(deviations.get(c["edge_id"], 0.0), c["deviation"])
            ends = edge_records[c["edge_id"]]["vertices"]
            last = 0 if (c["along"] == edge.swapped) else 1
            for vertex_id, uv in ((ends[1 - last], c["samples"][0]), (ends[last], c["samples"][-1])):
                gap = BRep_Tool.Pnt_s(vertices[vertex_id]).Distance(surface.value(uv))
                gaps[vertex_id] = max(gaps.get(vertex_id, 0.0), gap)
            builder.Add(wire, TopoDS.Edge_s(edge.shape.Oriented(orientation)))
            polygon.extend(c["samples"][:-1])
            # Where two uses meet, their parametric ends can differ. A gap that
            # is as small on the surface as it is in the chart is covered by
            # the vertex tolerance. A longer parametric segment that still
            # maps to one point lies in a singular point of the surface (an
            # apex, a pole, the end of a vanishing blend): it becomes a
            # degenerated edge.
            following = coedges[(position + 1) % count]
            end, start = c["samples"][-1], following["samples"][0]
            if position + 1 == count and index == polar_loop:
                continue  # closed by the polar seam below
            jump = [start[0] - end[0], start[1] - end[1]]
            if abs(jump[0]) <= tolerance_uv and abs(jump[1]) <= tolerance_uv:
                continue
            where = f"edge {c['edge_id']} ends at ({end[0]:.9g}, {end[1]:.9g}), edge {following['edge_id']} starts at ({start[0]:.9g}, {start[1]:.9g})"
            if surface.value(end).Distance(surface.value(start)) > joint:
                raise BuildError(f"loop is open by ({jump[0]:.3g}, {jump[1]:.3g}) in its chart: {where}")
            far = max(_image_length(surface, c["samples"][0], jump), _image_length(surface, following["samples"][-1], jump))
            if far <= 10.0 * joint:
                continue
            if not _collapsed(surface, end, start):
                raise BuildError(f"loop winds around a closed surface without a seam: {where}")
            near = max(_image_length(surface, end, jump), _image_length(surface, start, jump))
            if near > 1.0e-3 * far:
                continue
            vertex_id = edge_records[c["edge_id"]]["vertices"][0 if (c["along"] == c["edge"].swapped) else 1]
            connector = _degenerated(builder, shape, vertices[vertex_id], end, start)
            builder.Add(wire, connector)
            polygon.append(list(end))
            report.degenerated_edges += 1
        if index == polar_loop:
            turn = turns[index][0]
            if abs(abs(turn) - TAU) > 1.0e-3:
                raise BuildError(f"polar sphere loop winds {turn:.4f} rad instead of one turn")
            first, last = coedges[0]["samples"][0], coedges[-1]["samples"][-1]
            c0 = coedges[0]
            start_vertex_id = edge_records[c0["edge_id"]]["vertices"][1 if (c0["along"] == c0["edge"].swapped) else 0]
            seam, connector, up, down = _polar_closure(builder, shape, surface, vertices[start_vertex_id], first, last, turn)
            polar_seams.append((seam, up, down))
            builder.Add(wire, TopoDS.Edge_s(seam.Oriented(TopAbs_FORWARD)))
            builder.Add(wire, connector)
            builder.Add(wire, TopoDS.Edge_s(seam.Oriented(TopAbs_REVERSED)))
            polygon = polygon + [list(last), [last[0], HALF_PI], [first[0], HALF_PI]]
            report.seam_edges += 1
            report.degenerated_edges += 1
            report.polar_sphere_faces += 1
        elif abs(turns[index][0]) > 1.0e-6 and not surface.singular_v and surface.period_u and abs(abs(turns[index][0]) - surface.period_u) < 1.0e-6:
            raise BuildError("loop winds around a closed surface without a seam")
        wires.append(wire)
        polygons.append(polygon)

    # Uses that meet at a vertex and cross close to it meet there.
    for coedges in loops:
        if len(coedges) < 2:
            continue
        pairs = [(coedges[0], coedges[1])] if len(coedges) == 2 else list(zip(coedges, coedges[1:] + coedges[:1]))
        for c, following in pairs:
            shared = set(edge_records[c["edge_id"]]["vertices"]) & set(edge_records[following["edge_id"]]["vertices"])
            if not shared:
                continue
            for point in _crossings(surface, c, following):
                distance, vertex_id = min((BRep_Tool.Pnt_s(vertices[v]).Distance(point), v) for v in shared)
                if distance <= CROSSING:
                    gaps[vertex_id] = max(gaps.get(vertex_id, 0.0), distance)

    # The face lies on the left of its largest loop.
    areas = [signed_area(p) for p in polygons]
    outer = max(range(len(areas)), key=lambda i: abs(areas[i]))
    reverse = areas[outer] < 0.0
    # A reversed wire uses the two pcurves of a seam the other way round.
    first_side, second_side = (TopAbs_REVERSED, TopAbs_FORWARD) if reverse else (TopAbs_FORWARD, TopAbs_REVERSED)
    for edge_id, sides in by_edge.items():
        edge = edges[edge_id].shape
        if len(sides) == 2:
            builder.UpdateEdge(edge, sides[first_side], sides[second_side], shape, BRep_Tool.Tolerance_s(edge))
            report.seam_edges += 1
        else:
            (pcurve,) = sides.values()
            builder.UpdateEdge(edge, pcurve, shape, BRep_Tool.Tolerance_s(edge))
    for seam, up, down in polar_seams:
        if reverse:
            builder.UpdateEdge(seam, down, up, shape, 1.0e-7)
        else:
            builder.UpdateEdge(seam, up, down, shape, 1.0e-7)
    for wire in wires:
        builder.Add(shape, TopoDS.Wire_s(wire.Reversed()) if reverse else wire)
    if reverse:
        shape = TopoDS.Face_s(shape.Reversed())
        report.faces_reversed += 1
    return shape


def _degenerated(builder, face, vertex, start, end):
    """Connector along a singular parameter line, from ``start`` to ``end``."""
    delta = [end[0] - start[0], end[1] - start[1]]
    length = math.hypot(*delta)
    connector = TopoDS_Edge()
    builder.MakeEdge(connector)
    builder.Degenerated(connector, True)
    line = Geom2d_Line(gp_Pnt2d(float(start[0]), float(start[1])), gp_Dir2d(delta[0], delta[1]))
    builder.UpdateEdge(connector, line, face, 1.0e-7)
    builder.Range(connector, face, 0.0, length)
    a = TopoDS.Vertex_s(vertex.Oriented(TopAbs_FORWARD))
    b = TopoDS.Vertex_s(vertex.Oriented(TopAbs_REVERSED))
    builder.Add(connector, a)
    builder.Add(connector, b)
    builder.UpdateVertex(a, 0.0, connector, face, 1.0e-7)
    builder.UpdateVertex(b, length, connector, face, 1.0e-7)
    return connector


def _polar_closure(builder, face, surface, start_vertex, first, last, turn):
    """Seam from the loop's first point up to the pole, and the polar edge."""
    meridian = surface.geom.UIso(first[0])
    pole = surface.geom.Value(first[0], HALF_PI)
    pole_vertex = BRepBuilderAPI_MakeVertex(pole).Vertex()
    lo, hi = first[1], HALF_PI
    gap = BRep_Tool.Pnt_s(start_vertex).Distance(meridian.Value(lo))
    if gap > BRep_Tool.Tolerance_s(start_vertex):
        builder.UpdateVertex(start_vertex, gap * 1.01 + 1.0e-7)
    maker = BRepBuilderAPI_MakeEdge(meridian, start_vertex, pole_vertex, lo, hi)
    if not maker.IsDone():
        raise BuildError(f"polar seam could not be built (status {maker.Error()})")
    seam = maker.Edge()
    # The kernel moves parameters of periodic curves into the base period.
    kernel_lo, kernel_hi = BRep_Tool.Range_s(seam)
    if abs((kernel_hi - kernel_lo) - (hi - lo)) > 1.0e-9:
        raise BuildError("kernel changed the range of the polar seam")
    # Upward on the side where the loop ended, downward where it started.
    up = segment_2d([last[0], lo], [last[0], hi], kernel_lo, kernel_hi)
    down = segment_2d([first[0], lo], [first[0], hi], kernel_lo, kernel_hi)
    connector = TopoDS_Edge()
    builder.MakeEdge(connector)
    builder.Degenerated(connector, True)
    length = abs(turn)
    line = Geom2d_Line(gp_Pnt2d(last[0], HALF_PI), gp_Dir2d(-1.0 if turn > 0 else 1.0, 0.0))
    builder.UpdateEdge(connector, line, face, 1.0e-7)
    builder.Range(connector, face, 0.0, length)
    a = TopoDS.Vertex_s(pole_vertex.Oriented(TopAbs_FORWARD))
    b = TopoDS.Vertex_s(pole_vertex.Oriented(TopAbs_REVERSED))
    builder.Add(connector, a)
    builder.Add(connector, b)
    builder.UpdateVertex(a, 0.0, connector, face, 1.0e-7)
    builder.UpdateVertex(b, length, connector, face, 1.0e-7)
    return seam, connector, up, down


def _finalize_tolerances(edges, deviations, gaps, vertices, builder, report):
    """Edge tolerances from the measured deviations; vertex tolerances from
    the ends of every curve and parametric curve that meets the vertex."""
    for vertex_id, gap in gaps.items():
        needed = gap * 1.05 + 1.0e-7
        if needed > BRep_Tool.Tolerance_s(vertices[vertex_id]):
            builder.UpdateVertex(vertices[vertex_id], needed)
    for edge_id, edge in edges.items():
        if edge.shape is None:
            continue
        tolerance = deviations.get(edge_id, 0.0) * 1.05 + 1.0e-7
        if tolerance > BRep_Tool.Tolerance_s(edge.shape):
            builder.UpdateEdge(edge.shape, tolerance)
        report.max_edge_tolerance = max(report.max_edge_tolerance, BRep_Tool.Tolerance_s(edge.shape))
        first, last = TopoDS_Vertex(), TopoDS_Vertex()
        TopExp.Vertices_s(TopoDS.Edge_s(edge.shape.Oriented(TopAbs_FORWARD)), first, last)
        for vertex, t in ((first, edge.lo), (last, edge.hi)):
            if vertex.IsNull():
                continue
            needed = BRep_Tool.Pnt_s(vertex).Distance(edge.curve.Value(t)) + BRep_Tool.Tolerance_s(edge.shape)
            needed = needed * 1.05 + 1.0e-7
            if needed > BRep_Tool.Tolerance_s(vertex):
                builder.UpdateVertex(vertex, needed)
    for vertex in vertices.values():
        report.max_vertex_tolerance = max(report.max_vertex_tolerance, BRep_Tool.Tolerance_s(vertex))


# --------------------------------------------------------------------------
# Checks and exchange


def free_edge_count(shape, tolerance=1.0e-3):
    analysis = ShapeAnalysis_FreeBounds(shape, tolerance, False, False)
    n = 0
    for compound in (analysis.GetClosedWires(), analysis.GetOpenWires()):
        explorer = TopExp_Explorer(compound, TopAbs_EDGE)
        while explorer.More():
            n += 1
            explorer.Next()
    return n


def verify_display(body, report, *, distance=1.0e-2):
    """Compare the built faces with the display triangles of the same file.

    A face agrees when its area is positive and every retained triangle vertex
    lies on it: on the surface within ``distance`` (plus the binary32 rounding
    of the display coordinate) and inside or on the trimmed boundary. Returns a
    dict with the counts and the worst distance.
    """
    display = {f["id"]: f.get("display") for f in body["faces"]}
    result = {"faces_checked": 0, "faces_off": 0, "faces_negative": 0, "faces_without_display": 0, "worst_distance": 0.0, "off": []}
    for face_id, shape in report.faces:
        data = display.get(face_id)
        if not data or not data.get("points"):
            result["faces_without_display"] += 1
            continue
        result["faces_checked"] += 1
        props = GProp_GProps()
        BRepGProp.SurfaceProperties_s(shape, props)
        if props.Mass() <= 0.0:
            result["faces_negative"] += 1
        forward = TopoDS.Face_s(shape.Oriented(TopAbs_FORWARD))
        adaptor = BRepAdaptor_Surface(forward, False)
        analysis = ShapeAnalysis_Surface(BRep_Tool.Surface_s(forward))
        classifier = BRepTopAdaptor_FClass2d(forward, 1.0e-7)
        worst = 0.0
        for p in data["points"]:
            point = _pnt(p)
            allowed = distance + 1.0e-6 * max(1.0, abs(p[0]), abs(p[1]), abs(p[2]))
            uv = analysis.ValueOfUV(point, 1.0e-7)
            gap = adaptor.Value(uv.X(), uv.Y()).Distance(point)
            if gap <= allowed and classifier.Perform(uv, True) in (TopAbs_IN, TopAbs_ON):
                worst = max(worst, gap)
                continue
            # Near the boundary, or the nearest surface point is on another
            # branch: measure against the trimmed face itself.
            vertex = BRepBuilderAPI_MakeVertex(point).Vertex()
            measure = BRepExtrema_DistShapeShape(vertex, forward)
            worst = max(worst, measure.Value() if measure.IsDone() else float("inf"))
        result["worst_distance"] = max(result["worst_distance"], worst)
        if worst > distance + 1.0e-6 * max(1.0, max(abs(c) for p in data["points"] for c in p)):
            result["faces_off"] += 1
            result["off"].append({"face": face_id, "distance": worst})
    result["agrees"] = result["faces_checked"] > 0 and result["faces_off"] == 0 and result["faces_negative"] == 0 and result["faces_without_display"] == 0
    return result


@dataclass
class BodyResult:
    """A transfer body, the shape built from it and its checks."""

    body: dict
    #: A solid when the shell is closed, otherwise the shell.
    shape: object
    report: BuildReport
    #: Result of :func:`verify_display`.
    display: dict
    #: The kernel finds the shape valid, its shell is closed and every face
    #: agrees with the display triangles.
    accepted: bool


def check_body(body):
    """Build one transfer body and compare it with its display triangles."""
    shape, report = build_body(body)
    display = verify_display(body, report)
    return BodyResult(body, shape, report, display, bool(report.valid and report.shell_closed and display["agrees"]))


def build_document(document, *, derivation=None):
    """Build and check every body of a transfer document.

    ``derivation`` is called with the population id of a body from referenced
    records that is not accepted, and returns the derived body of that
    population or ``None``. The derived body replaces the other one when it
    is accepted.
    """
    results = []
    for body in document["bodies"]:
        result = check_body(body)
        if not result.accepted and derivation is not None and body["route"] == "native_references":
            other = derivation(body["population_id"])
            if other is not None:
                again = check_body(other)
                if again.accepted:
                    result = again
        results.append(result)
    return results


def build_file(path, *, executable="catiakit", route="auto", timeout=None):
    """Build and check the bodies of the part at ``path``.

    Returns the results in the order of the transfer document, and the
    populations that have no body with the reason for each route. With
    ``route="auto"`` a body from referenced records that is not accepted is
    built again from the population's completed derivation.
    """
    from . import read_transfer

    document = read_transfer(path, executable=executable, route=route, timeout=timeout)
    derived = None

    def derivation(population_id):
        nonlocal derived
        if derived is None:
            other = read_transfer(path, executable=executable, route="derivation", timeout=timeout)
            derived = {body["population_id"]: body for body in other["bodies"]}
        return derived.get(population_id)

    return build_document(document, derivation=derivation if route == "auto" else None), document["skipped"]


def shape_metrics(shape):
    volume = GProp_GProps()
    BRepGProp.VolumeProperties_s(shape, volume)
    area = GProp_GProps()
    BRepGProp.SurfaceProperties_s(shape, area)
    box = Bnd_Box()
    BRepBndLib.AddOptimal_s(shape, box, False, False)
    xmin, ymin, zmin, xmax, ymax, zmax = box.Get()
    counts = {}
    for name, kind in (("solids", TopAbs_SOLID), ("shells", TopAbs_SHELL), ("faces", TopAbs_FACE), ("edges", TopAbs_EDGE), ("vertices", TopAbs_VERTEX)):
        found = TopTools_IndexedMapOfShape()
        TopExp.MapShapes_s(shape, kind, found)
        counts[name] = found.Extent()
    centre = volume.CentreOfMass()
    return {
        "volume": volume.Mass(),
        "area": area.Mass(),
        "centroid": [centre.X(), centre.Y(), centre.Z()],
        "bounding_box": [[xmin, ymin, zmin], [xmax, ymax, zmax]],
        "counts": counts,
        "valid": BRepCheck_Analyzer(shape).IsValid(),
    }


def solids_only(shape):
    """Keep the solids of a transferred file; a file without one is returned as read."""
    solids = []
    explorer = TopExp_Explorer(shape, TopAbs_SOLID)
    while explorer.More():
        solids.append(explorer.Current())
        explorer.Next()
    if not solids:
        return shape
    if len(solids) == 1:
        return solids[0]
    compound = TopoDS_Compound()
    builder = BRep_Builder()
    builder.MakeCompound(compound)
    for solid in solids:
        builder.Add(compound, solid)
    return compound


def read_step(path):
    from OCP.IFSelect import IFSelect_RetDone
    from OCP.STEPControl import STEPControl_Reader

    reader = STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone:
        raise BuildError(f"STEP file could not be read: {path}")
    reader.TransferRoots()
    return solids_only(reader.OneShape())


def write_step(shape, path, *, parametric_curves=False):
    """Write one shape as STEP AP214, in millimetres.

    The 3D curves and surfaces define the model. Parametric curves are left
    out by default: a reader computes its own, and files stay small.
    """
    from OCP.IFSelect import IFSelect_RetDone
    from OCP.Interface import Interface_Static
    from OCP.STEPControl import STEPControl_AsIs, STEPControl_Writer

    writer = STEPControl_Writer()
    Interface_Static.SetIVal_s("write.surfacecurve.mode", 1 if parametric_curves else 0)
    Interface_Static.SetCVal_s("write.step.unit", "MM")
    writer.Transfer(shape, STEPControl_AsIs)
    if writer.Write(str(path)) != IFSelect_RetDone:
        raise BuildError(f"STEP file could not be written: {path}")
