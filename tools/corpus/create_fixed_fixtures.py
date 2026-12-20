"""Construct fixed-width records for trimmed patches and a closed surface of revolution."""

import itertools
import json
import math
import struct

from create_allocation_fixtures import reference
from create_native_uv_fixtures import compact, doubles, frame
from create_topology_fixtures import DEST, Model, encode, quad


def tensor(left, gap):
    # A cubic Bernstein representation of (4 + 2x, 3v(1-v)(1-4x^2), 4v).
    # x = u-1 in the left patch and u in the right patch.
    axis = struct.pack("<IIBddB", 3, 2, 4, 0.0, 1.0, 1)
    raw = axis * 2 + bytes(2)
    factor = [1.0, 1.0, -1.0 / 3.0, -3.0]
    if left:
        factor.reverse()
    for i, k in enumerate(factor):
        for j in range(4):
            y = k if j in (1, 2) else 0.0
            if not left and (i, j) == (0, 2):
                y += gap
            raw += doubles(4 + 2 * (i / 3 - int(left)), y, 4 * j / 3)
    return (
        raw
        + struct.pack("<4H", 1, 1, 1, 1)
        + doubles(0, 1, 0, 1, 1, 0, 1, 0)
        + bytes(76)
        + b"\xfe\xff" * 2
    )


def model(cylinder):
    m = Model()

    def point(x, v):
        return m.handle((4 + 2 * x, 3 * v * (1 - v) * (1 - 4 * x * x), 4 * v))

    corners = [(-0.5, 0), (0, 0), (0, 1), (-0.5, 1), (0.5, 0), (0.5, 1)]
    m.points = [point(x, v) for x, v in corners]
    for x in (-0.5, 0.0):
        grid = [[point(x + i / 8, j / 4) for j in range(5)] for i in range(5)]
        triangles = []
        for i in range(4):
            for j in range(4):
                triangles += quad(
                    [grid[i][j], grid[i + 1][j], grid[i + 1][j + 1], grid[i][j + 1]]
                )
        m.face(triangles)
        m.faces[-1]["freeform"] = True
    for i, (a, z) in enumerate(
        [(0, 1), (1, 2), (2, 3), (0, 3), (1, 4), (4, 5), (5, 2)]
    ):
        x, y = corners[a]
        u, v = corners[z]
        path = [point(x + (u - x) * j / 4, y + (v - y) * j / 4) for j in range(5)]
        owners = (
            [0, 1] if i == 1 else [0, int(cylinder) * 2] if i == 3 else [int(i > 3)] * 2
        )
        m.edge(path, owners)
        m.edges[-1]["spline"] = i == 1 or (i == 3 and cylinder)
    if cylinder:
        rings = [
            [
                m.handle(
                    (3 * math.cos(i * math.pi / 16), 3 * math.sin(i * math.pi / 16), z)
                )
                for i in range(9)
            ]
            for z in (0, 4)
        ]
        m.points.extend(r[-1] for r in rings)
        lo, hi = rings
        triangles = []
        for i in range(8):
            # Share all the handles of the straight generator with the first patch.
            if i == 0:
                side = m.edges[3]["handles"]
                triangles.extend([a, z, lo[1]] for a, z in itertools.pairwise(side))
                triangles.append([hi[0], hi[1], lo[1]])
            else:
                triangles += quad([lo[i], hi[i], hi[i + 1], lo[i + 1]])
        m.face(triangles, cylinder=True)
        m.edge(lo, [2, 2], (0, 0, 0, 3))
        m.edge([lo[-1], hi[-1]], [2, 2])
        m.edge(hi[::-1], [2, 2], (0, 0, 4, 3))
    return m


def lanes(u, v, du, dv, ddu, ddv):
    return (
        struct.pack("<IIBddBHH", 5, 2, 4, 0.0, 1.0, 1, 2, 0)
        + doubles(*u, *v, *du, *dv)
        + b"\x01\x00"
        + doubles(*ddu, *ddv, 0, 1)
        + b"\xfe\xff"
    )


def cylinder_record():
    return (
        doubles(0, 0, 0)
        + b"\0"
        + doubles(1, 0, 0, 0, 1, 0, 3, 0, 6 * math.pi, -10, 10)
        + b"\7"
    )


def make(name, cylinder=True, gap=0.0, bow=0.0, broken_loop=False):
    m = model(cylinder)
    records = {
        1: (0x34, tensor(True, 0.0)),
        2: (0x2E, reference(2, 1)),
        3: (0x34, tensor(False, gap)),
        4: (0x2E, reference(4, 3)),
    }
    # The controls hold U or V constant. Each range follows the edge vertices.
    loops = [
        (
            2,
            [(0, 2, 0, 0.5, 1), (1, 1, 1, 0, 1), (2, 2, 1, 1, 0.5), (3, 1, 0.5, 0, 1)],
            (True, True, True, False),
        ),
        (
            4,
            [(4, 2, 0, 0, 0.5), (5, 1, 0.5, 0, 1), (6, 2, 1, 0.5, 0), (1, 1, 0, 0, 1)],
            (True, True, True, False),
        ),
    ]
    jets = {}
    if cylinder:
        records[5] = (0x28, cylinder_record())
        h = 3 * math.pi / 2
        loops.append(
            (
                5,
                [(3, 1, 0, 0, 1), (9, 2, 4, h, 0), (8, 1, h, 0, 4), (7, 2, 0, 0, h)],
                (True, False, False, False),
            )
        )
        # Varying only the second derivative preserves both endpoints.
        for face, u, dv, dd in ((0, 0.5, 1, bow), (2, 0, 4, 0)):
            jets[face, 3] = lanes((u, u), (0, dv), (0, 0), (dv, dv), (dd, dd), (0, 0))
    return emit(name, m, records, loops, jets, broken_loop)


def closed(name, broken_turn=False):
    """Two caps swept from a quadratic profile, joined by four cylinder sectors."""
    m = Model()
    records = {}
    rings = []
    loops = []
    h = 3 * math.pi / 2  # quarter circumference
    for side in (0, 1):
        z = -2 if side == 0 else 7
        slope = 2 if side == 0 else -2
        tag = 4 + 4 * side
        records[tag - 3] = (
            0x27,
            doubles(0, 0, z) + b"\xc0" + doubles(-1, 0, 0, 0, 0, 1),
        )
        records[tag - 2] = (
            0x20,
            reference(tag - 2, tag - 3)
            + lanes((0, -3), (0, slope), (-2, -4), (slope, slope), (-2, -2), (0, 0)),
        )
        records[tag - 1] = (
            0x24,
            b"\x81" + reference(tag - 1, tag - 2) + b"\x0f" + doubles(0, 1),
        )
        mid = 2 * h + (0.1 if side == 0 and broken_turn else 0)
        records[tag] = (
            0x2D,
            reference(tag, tag - 1)
            + doubles(0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 4 * h, 0, 1)
            + struct.pack("<II", 1, 1)
            + doubles(3, 1, 1, 0)
            + bytes(4)
            + doubles(mid),
        )
        # S(t,w) = ((2t+t²) cos(w/3), (2t+t²) sin(w/3), z+slope*t).
        grid = []
        for j in range(5):
            t = j / 4
            radius = t * (2 + t)
            row = [
                m.handle(
                    (
                        radius * math.cos(i * math.pi / 16),
                        radius * math.sin(i * math.pi / 16),
                        z + slope * t,
                    )
                )
                for i in range(32)
            ]
            grid.append(row + [row[0]])
        rim = grid[-1]
        rings.append(rim)
        m.points.extend([grid[0][0], *rim[:-1:8]])
        base = 6 * side
        for half in (0, 1):
            i = 2 * half
            triangles = []
            for k in range(8 * i, 8 * i + 16):
                triangles.append([grid[0][0], grid[1][k], grid[1][k + 1]])
                for j in range(1, 4):
                    triangles += quad(
                        [grid[j][k], grid[j + 1][k], grid[j + 1][k + 1], grid[j][k + 1]]
                    )
            if side == 0:
                triangles = [t[::-1] for t in triangles]
            m.face(triangles)
            m.faces[-1]["freeform"] = True
            m.edge([row[8 * i] for row in grid], [2 * side, 2 * side + 1])
            loops.append(
                (
                    tag,
                    [
                        (base + half, 2, i * h, 0, 1),
                        (base + 2 + i, 1, 1, i * h, (i + 1) * h),
                        (base + 3 + i, 1, 1, (i + 1) * h, (i + 2) * h),
                        (base + 1 - half, 2, (i + 2) * h, 0, 1),
                    ],
                    (True, True, True, False),
                )
            )
        for i in range(4):
            m.edge(rim[8 * i : 8 * i + 9], [2 * side + i // 2, 4 + i])
    for e in m.edges:
        e["spline"] = True
    records[9] = (0x28, cylinder_record())
    low, high = rings
    for i in range(4):
        triangles = []
        for k in range(8 * i, 8 * i + 8):
            triangles += quad([low[k], low[k + 1], high[k + 1], high[k]])
        m.face(triangles, cylinder=True)
        m.edge([low[8 * i], high[8 * i]], [4 + (i + 3) % 4, 4 + i])
        a, z = i * h, (i + 1) * h
        loops.append(
            (
                9,
                [
                    (2 + i, 2, 0, a, z),
                    (12 + (i + 1) % 4, 1, z, 0, 5),
                    (8 + i, 2, 5, a, z),
                    (12 + i, 1, a, 0, 5),
                ],
                (True, True, False, False),
            )
        )
    return emit(name, m, records, loops, {})


def emit(name, m, records, loops, jets, broken_loop=False):
    """Assemble a factory using the same ordinal tags as the indexed geometry."""

    def put(tag, cls, payload):
        assert tag not in records
        records[tag] = (cls, payload)

    def refs(tag, *targets):
        return b"".join(reference(tag, t) for t in targets)

    uses = [[] for _ in m.edges]
    for face, (support, programs, senses) in enumerate(loops):
        loop = 210 + face
        put(200 + face, 0x5F, b"\x82" + refs(200 + face, support, loop) + b"\x01\0")
        pairs, flags = [], 0
        for slot, ((edge, control, value, a, z), forward) in enumerate(
            zip(programs, senses, strict=True)
        ):
            uv = 10 + 4 * face + slot
            uses[edge].append((uv, a, z))
            if (face, edge) in jets:
                put(uv, 0x20, refs(uv, support) + jets[face, edge])
            else:
                put(
                    uv,
                    0x18,
                    refs(uv, support)
                    + struct.pack("<Hddd", control, value, min(a, z), max(a, z)),
                )
            flags |= (int(forward) | (4 if (a < z) == forward else 0)) << (3 * slot)
            pairs.extend([uv, 100 + edge])
        if broken_loop and face == 0:
            flags ^= 1
        put(
            loop,
            0x62,
            b"\x89"
            + refs(loop, *pairs, support)
            + b"\x84\x41"
            + struct.pack("<HH", flags, 0),
        )
    vertices = list(range(90, 90 + len(m.points)))
    for tag in vertices:
        put(tag, 0x5D, b"\3\0")
    map_start = max(40, 10 + 4 * len(loops))
    point_start = min(60, 90 - 2 * len(m.edges))
    assert map_start + len(m.edges) <= point_start and vertices[-1] < 100
    for i, edge in enumerate(m.edges):
        tag, mp, first = 100 + i, map_start + i, point_start + 2 * i
        va, vz = [vertices[m.points.index(edge["handles"][j])] for j in (0, -1)]
        uv, a, z = uses[i][0]
        assert all((a, z) == u[1:] for u in uses[i])
        ids = [u for u, _, _ in uses[i]]
        has_jet = any(records[u][0] == 0x20 for u in ids)
        if len(ids) == 1:
            put(
                mp,
                0x24,
                b"\x81" + refs(mp, uv) + b"\x0f" + doubles(min(a, z), max(a, z)),
            )
        elif (
            has_jet
            or edge.get("spline")
            and not all(m.faces[f].get("freeform", False) for f in edge["faces"])
        ):
            # The jet's first operand is on the cylinder. The arc's first
            # operand belongs to a cap. Both use identity correspondences.
            if has_jet:
                ids.reverse()
            put(
                mp,
                0x23 if has_jet else 0x25,
                b"\x82"
                + refs(mp, *ids)
                + b"\x0a\x03\0"
                + doubles(a, z, 0.01, a, z, 1, 0, a, z, 0.01),
            )
        else:
            put(
                mp,
                0x24,
                b"\x82" + refs(mp, *ids) + b"\x0a\x01\0" + doubles(a, z, 0, a, z, 0),
            )
        put(
            tag,
            0x5E,
            refs(tag, va, vz, first, first + 1) + bytes([0x21 if a < z else 0x22]),
        )
        for k, t in enumerate((a, z)):
            coords = ids[:1] if has_jet else ids
            row = bytes([129 + len(coords)]) + refs(first + k, mp, *coords)
            put(first + k, 6, row + struct.pack("<dI", t, 1) * (1 + len(coords)))
    prev, data = 0, b""
    for tag, (cls, payload) in sorted(records.items()):
        family = "A" if cls in (0x34, 0x20, 0x2D) else "B"
        data += frame(
            cls,
            payload,
            operand=tag - prev,
            width=len(compact(tag - prev)),
            family=family,
        )
        prev = tag
    return encode(
        name + ".cfv2", m, extra_streams=[("Factory", data)], vertex_tags=vertices
    )


if __name__ == "__main__":
    rows = [
        make("fixed-pair"),
        make("fixed-side", cylinder=False),
        make("fixed-row-gap", gap=0.01),
        make("fixed-jet-bow", bow=0.1),
        make("fixed-loop-conflict", broken_loop=True),
        closed("fixed-closed"),
        closed("fixed-broken-turn", broken_turn=True),
    ]
    (DEST / "fixed-expected.json").write_text(
        json.dumps({"provenance": "constructed", "fixtures": rows}, indent=2) + "\n"
    )
