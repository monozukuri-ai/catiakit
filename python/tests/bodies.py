"""Transfer bodies for the tests: stored documents and bodies written by hand."""
import copy
import json
import math
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests" / "fixtures" / "topology"
DATA = Path(__file__).resolve().parent / "documents"
X, Y, Z = [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]


def command_line():
    """A built ``catiakit`` command line: ``CATIAKIT_CLI`` or a build under ``target``."""
    named = os.environ.get("CATIAKIT_CLI")
    candidates = [Path(named)] if named else [ROOT / "target" / profile / "catiakit" for profile in ("release", "debug")]
    return next((str(path) for path in candidates if path.is_file()), None)


def stored(name):
    """The body of the stored transfer document of a constructed fixture."""
    return json.loads((DATA / f"{name}.json").read_text())["bodies"][0]


def moved(body, scale, offset, suffix):
    """A scaled and shifted copy of a body of planes and lines, with new ids."""
    out = copy.deepcopy(body)

    def at(p):
        return [scale * p[k] + offset[k] for k in range(3)]

    def name(i):
        return f"{i}{suffix}"

    for surface in out["surfaces"]:
        surface["id"] = name(surface["id"])
        surface["geometry"]["frame"]["origin"] = at(surface["geometry"]["frame"]["origin"])
    for vertex in out["vertices"]:
        vertex["id"] = name(vertex["id"])
        vertex["position"] = at(vertex["position"])
    for edge in out["edges"]:
        edge["id"] = name(edge["id"])
        edge["vertices"] = [name(v) for v in edge["vertices"]]
        edge["curve"]["origin"] = at(edge["curve"]["origin"])
        edge["parameter_range"] = [scale * t for t in edge["parameter_range"]]
    for face in out["faces"]:
        face["id"] = name(face["id"])
        face["surface"] = name(face["surface"])
        face["display"]["points"] = [at(p) for p in face["display"]["points"]]
        face["display"]["interior"] = at(face["display"]["interior"])
        for loop in face["loops"]:
            for coedge in loop["coedges"]:
                coedge["edge"] = name(coedge["edge"])
                coedge["uv"] = [[scale * u, scale * v] for u, v in coedge["uv"]]
                coedge["parameter_range"] = [scale * t for t in coedge["parameter_range"]]
    return out


def turned(body):
    """The same faces with every loop run the other way: the body faces inward."""
    out = copy.deepcopy(body)
    for face in out["faces"]:
        for loop in face["loops"]:
            loop["coedges"].reverse()
            for coedge in loop["coedges"]:
                coedge["forward"] = not coedge["forward"]
                coedge["uv"].reverse()
                coedge["parameter_range"].reverse()
    return out


def joined(*bodies):
    """One body with the faces of several."""
    out = copy.deepcopy(bodies[0])
    for body in bodies[1:]:
        for key in ("surfaces", "vertices", "edges", "faces"):
            out[key] = out[key] + copy.deepcopy(body[key])
    return out


def _frame(origin, x, y, z):
    return {"origin": origin, "x_axis": x, "y_axis": y, "z_axis": z}


def _circle(edge_id, vertex_id, frame, radius):
    return {
        "id": edge_id,
        "vertices": [vertex_id, vertex_id],
        "degenerate": False,
        "curve": {"kind": "circle", "frame": frame, "radius": radius},
        "parameter_range": [0.0, 2.0 * math.pi],
    }


def _disk(face_id, surface_id, edge_id, forward, points):
    loop = {"role": "outer", "coedges": [{"edge": edge_id, "forward": forward}]}
    return {"id": face_id, "ordinal": 0, "surface": surface_id, "loops": [loop], "display": {"points": points}}


def cap_volume(radius, height):
    return math.pi * height * height * (3.0 * radius - height) / 3.0


def ball_with_two_flats():
    """A ball of radius 10 cut by the planes z = -6 and y = 9.

    The spherical face has two loops and no outer one. Every kernel axis has a
    pole on the face or one in each flat.
    """
    r = math.sqrt(19.0)
    round_face = {
        "id": "round",
        "ordinal": 0,
        "surface": "sphere",
        "loops": [
            {"role": "outer", "coedges": [{"edge": "eb", "forward": False}]},
            {"role": "inner", "coedges": [{"edge": "ea", "forward": True}]},
        ],
        "display": {
            "interior": [9.9, 0.0, 0.0],
            "points": [[10.0, 0.0, 0.0], [0.0, 0.0, 10.0], [-10.0, 0.0, 0.0], [0.0, -10.0, 0.0], [6.0, 0.0, 8.0], [0.0, 8.0, 6.0], [0.0, 8.0, -6.0]],
        },
    }
    return {
        "id": "ball",
        "population_id": 0,
        "route": "derivation",
        "native_references": "",
        "surfaces": [
            {"id": "sphere", "geometry": {"kind": "sphere", "radius": 10.0, "frame": _frame([0.0, 0.0, 0.0], X, Y, Z)}},
            {"id": "low", "geometry": {"kind": "plane", "frame": _frame([0.0, 0.0, -6.0], X, Y, Z)}},
            {"id": "side", "geometry": {"kind": "plane", "frame": _frame([0.0, 9.0, 0.0], Z, X, Y)}},
        ],
        "vertices": [{"id": "va", "position": [8.0, 0.0, -6.0]}, {"id": "vb", "position": [0.0, 9.0, r]}],
        "edges": [
            _circle("ea", "va", _frame([0.0, 0.0, -6.0], X, Y, Z), 8.0),
            _circle("eb", "vb", _frame([0.0, 9.0, 0.0], Z, X, Y), r),
        ],
        "faces": [
            round_face,
            _disk("flat_low", "low", "ea", False, [[0.0, 0.0, -6.0], [4.0, 0.0, -6.0], [0.0, -5.0, -6.0]]),
            _disk("flat_side", "side", "eb", True, [[0.0, 9.0, 0.0], [2.0, 9.0, 1.0]]),
        ],
    }


BALL_WITH_TWO_FLATS_VOLUME = 4.0 / 3.0 * math.pi * 1000.0 - cap_volume(10.0, 4.0) - cap_volume(10.0, 1.0)


def cap_with_flat():
    """The part of a ball of radius 10 above z = 5, with a flat cut 30 degrees off its top.

    The spherical face has an outer loop and a hole. An axis near the equator
    keeps both poles in the removed part below the base.
    """
    d = [0.0, 0.5, math.sqrt(0.75)]
    side = [0.0, math.sqrt(0.75), -0.5]
    inward = [-c for c in d]
    height = 10.0 * math.cos(math.radians(15.0))
    r = 10.0 * math.sin(math.radians(15.0))
    centre = [height * c for c in d]

    def on(u, v):
        return [centre[k] + u * X[k] + v * side[k] for k in range(3)]

    round_face = {
        "id": "round",
        "ordinal": 0,
        "surface": "sphere",
        "loops": [
            {"role": "outer", "coedges": [{"edge": "ea", "forward": True}]},
            {"role": "inner", "coedges": [{"edge": "eb", "forward": True}]},
        ],
        "display": {
            "interior": [0.0, 0.0, 9.9],
            "points": [[0.0, 0.0, 10.0], [6.0, 0.0, 8.0], [-6.0, 0.0, 8.0], [0.0, -6.0, 8.0], [8.0, 0.0, 6.0]],
        },
    }
    return {
        "id": "cap",
        "population_id": 0,
        "route": "derivation",
        "native_references": "",
        "surfaces": [
            {"id": "sphere", "geometry": {"kind": "sphere", "radius": 10.0, "frame": _frame([0.0, 0.0, 0.0], X, Y, Z)}},
            {"id": "base", "geometry": {"kind": "plane", "frame": _frame([0.0, 0.0, 5.0], X, Y, Z)}},
            {"id": "cut", "geometry": {"kind": "plane", "frame": _frame(centre, X, side, inward)}},
        ],
        "vertices": [{"id": "va", "position": [math.sqrt(75.0), 0.0, 5.0]}, {"id": "vb", "position": on(r, 0.0)}],
        "edges": [
            _circle("ea", "va", _frame([0.0, 0.0, 5.0], X, Y, Z), math.sqrt(75.0)),
            _circle("eb", "vb", _frame(centre, X, side, inward), r),
        ],
        "faces": [
            round_face,
            _disk("flat_base", "base", "ea", False, [[0.0, 0.0, 5.0], [4.0, 0.0, 5.0], [0.0, -5.0, 5.0]]),
            _disk("flat_cut", "cut", "eb", False, [centre, on(1.0, 0.5)]),
        ],
    }


CAP_WITH_FLAT_VOLUME = cap_volume(10.0, 5.0) - cap_volume(10.0, 10.0 - 10.0 * math.cos(math.radians(15.0)))


def rectangle_from_loci(second=True):
    """A 4 x 3 rectangle on the plane z = 0, as a body from referenced records.

    The use at u = 0 carries the line at u = -5, the lower bound of a wider
    parameter rectangle, and with ``second`` also the line at zero.
    """
    corners = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 3.0, 0.0], [0.0, 3.0, 0.0]]
    loci = [
        {"kind": "line", "origin": [0.0, 0.0], "direction": [1.0, 0.0]},
        {"kind": "line", "origin": [4.0, 0.0], "direction": [0.0, 1.0]},
        {"kind": "line", "origin": [0.0, 3.0], "direction": [1.0, 0.0]},
        {"kind": "line", "origin": [-5.0, 0.0], "direction": [0.0, 1.0]},
    ]
    coedges = [{"edge": f"e{i}", "forward": True, "uv": [], "program": loci[i]} for i in range(4)]
    if second:
        coedges[3]["alternative"] = {"kind": "line", "origin": [0.0, 0.0], "direction": [0.0, 1.0]}
    edges = [
        {"id": f"e{i}", "vertices": [f"v{i}", f"v{(i + 1) % 4}"], "degenerate": False, "witness": [corners[i], corners[(i + 1) % 4]]}
        for i in range(4)
    ]
    face = {
        "id": "f",
        "ordinal": 0,
        "surface": "s",
        "loops": [{"coedges": coedges}],
        "display": {"points": [[1.0, 1.0, 0.0], [3.0, 2.0, 0.0], [0.0, 0.0, 0.0], [4.0, 3.0, 0.0]]},
    }
    return {
        "id": "sheet",
        "population_id": 0,
        "route": "native_references",
        "surfaces": [{"id": "s", "geometry": {"kind": "plane", "frame": _frame([0.0, 0.0, 0.0], X, Y, Z)}}],
        "vertices": [{"id": f"v{i}", "position": corner} for i, corner in enumerate(corners)],
        "edges": edges,
        "faces": [face],
    }
