#!/usr/bin/env python3
"""Builds the sample models of the web page (web/samples/*.json) from lofts and extrusions."""
import json
import math
import pathlib

RED, WHITE, INK, GLASS = [214, 64, 44], [240, 236, 226], [44, 46, 54], [92, 170, 200]
STEEL, ORANGE, YELLOW = [150, 156, 166], [226, 112, 40], [242, 186, 60]


class Mesh:
    def __init__(self):
        self.verts, self.faces = [], []

    def add(self, pts):
        i = len(self.verts)
        self.verts += [list(map(float, p)) for p in pts]
        return list(range(i, i + len(pts)))

    def face(self, v, c):
        self.faces.append({"v": v, "c": c})
        return len(self.faces) - 1

    def loft(self, rings, color):
        """Skin between rings of equal size; returns the face index of [ring][side]."""
        ids = [self.add(r) for r in rings]
        n = len(rings[0])
        self.start = self.face(ids[0][::-1], color)
        out = []
        for a, b in zip(ids, ids[1:]):
            out.append([self.face([a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]], color) for i in range(n)])
        self.end = self.face(ids[-1], color)
        return out

    def extrude(self, f, move, scale=(1, 1, 1), color=None):
        """Pull a face out; it keeps its index, sides are new faces."""
        old = self.faces[f]["v"]
        c = [sum(self.verts[v][k] for v in old) / len(old) for k in range(3)]
        new = self.add([[c[k] + (self.verts[v][k] - c[k]) * scale[k] + move[k] for k in range(3)] for v in old])
        col = color or self.faces[f]["c"]
        n = len(old)
        sides = [self.face([old[i], old[(i + 1) % n], new[(i + 1) % n], new[i]], col) for i in range(n)]
        self.faces[f] = {"v": new, "c": col}
        return sides

    def paint(self, faces, c):
        for f in faces:
            self.faces[f]["c"] = c

    def save(self, name):
        path = pathlib.Path(__file__).parent.parent / "web/samples" / f"{name}.json"
        verts = [[round(x, 4) for x in v] for v in self.verts]
        path.write_text(json.dumps({"verts": verts, "faces": self.faces}, separators=(",", ":")) + "\n")


def ship():
    m = Mesh()

    def ring(z, w, top, bottom, shoulder):
        # Counter-clockwise seen from the front (+Z).
        return [(w, shoulder, z), (w * 0.45, top, z), (-w * 0.45, top, z), (-w, shoulder, z), (-w * 0.55, bottom, z), (w * 0.55, bottom, z)]

    s = m.loft([ring(-4, 0.9, 0.75, -0.55, 0.05), ring(-2.6, 1.25, 1.0, -0.7, 0.05), ring(-0.4, 1.2, 1.15, -0.7, 0.05), ring(1.3, 0.95, 0.75, -0.6, 0.0), ring(3.2, 0.55, 0.3, -0.42, -0.08), ring(5.2, 0.14, -0.05, -0.24, -0.14)], WHITE)
    m.paint([s[2][1]], GLASS)
    m.paint([s[2][0], s[2][2]], GLASS)
    m.paint(s[4] + [m.end], RED)
    m.paint([x[4] for x in s[:4]], STEEL)
    for side, f in ((1, s[1][5]), (-1, s[1][3])):
        # Wings out of the lower flanks, then their raised tips.
        m.extrude(f, (side * 2.6, -0.25, -0.9), (0.2, 0.22, 0.62), RED)
        m.extrude(f, (side * 0.75, 0.75, -0.55), (0.6, 0.6, 0.6), INK)
    m.extrude(s[0][1], (0, 1.25, -0.95), (0.18, 0.3, 0.55), RED)
    m.extrude(m.start, (0, 0, -0.35), (0.72, 0.72, 1), STEEL)
    m.extrude(m.start, (0, 0, -0.55), (1.25, 1.25, 1), INK)
    m.save("vaisseau")


def car():
    m = Mesh()

    def ring(z, w, belt, bottom):
        return [(w, belt, z), (-w, belt, z), (-w, bottom, z), (w, bottom, z)]

    s = m.loft([ring(-3.3, 1.2, 1.25, 0.6), ring(-2.7, 1.4, 1.5, 0.4), ring(-1.9, 1.45, 1.55, 0.4), ring(0.7, 1.45, 1.5, 0.4), ring(2.6, 1.35, 1.25, 0.4), ring(3.4, 1.1, 0.95, 0.6)], RED)
    m.paint([x[2] for x in s], INK)
    m.paint([m.start], INK)
    m.paint([m.end], WHITE)
    m.paint([s[3][0]], WHITE)
    roof = s[2][0]
    windows = m.extrude(roof, (0, 1.05, -0.25), (0.74, 1, 0.58), GLASS)
    m.paint([roof], RED)
    m.paint([windows[0]], INK)
    for x in (-1, 1):
        for z in (-1.95, 1.75):
            n = 10
            circle = [(math.cos(a) * 0.62, math.sin(a) * 0.62) for a in (i * math.tau / n for i in range(n))]
            a, b = (1.5, 2.0) if x > 0 else (-2.0, -1.5)
            m.loft([[(a, 0.55 + p[0], z + p[1]) for p in circle], [(b, 0.55 + p[0], z + p[1]) for p in circle]], INK)
            m.paint([m.end if x > 0 else m.start], STEEL)
    m.save("voiture")


def fox():
    m = Mesh()

    def ring(y, w, front, back):
        # Seen from above, front is +Z.
        return [(w, y, (front + back) / 2), (w * 0.55, y, back), (-w * 0.55, y, back), (-w, y, (front + back) / 2), (-w * 0.5, y, front), (w * 0.5, y, front)]

    s = m.loft([ring(0, 1.25, 1.5, -1.4), ring(0.9, 1.4, 1.35, -1.5), ring(2.3, 0.95, 1.0, -0.75), ring(3.1, 0.7, 0.75, -0.45), ring(3.5, 1.15, 1.25, -0.6), ring(4.5, 1.3, 1.2, -0.7), ring(5.2, 0.95, 0.75, -0.5)], ORANGE)
    m.paint([x[4] for x in s[:4]], WHITE)
    m.paint([s[4][4]], WHITE)
    # Snout, then nose.
    m.extrude(s[4][4], (0, -0.12, 1.15), (0.42, 0.42, 0.3), WHITE)
    m.extrude(s[4][4], (0, 0.05, 0.22), (0.6, 0.6, 1), INK)
    for side, f in ((1, s[5][0]), (-1, s[5][2])):
        m.extrude(f, (side * 0.32, 1.35, 0.05), (0.12, 0.12, 0.12), ORANGE)
        m.paint([f], INK)
    # Tail out of the back.
    t = s[0][1]
    m.extrude(t, (0.35, 0.35, -1.2), (0.9, 1.1, 1), ORANGE)
    m.extrude(t, (0.75, 1.0, -0.75), (0.95, 1.1, 1), ORANGE)
    m.extrude(t, (0.3, 1.3, -0.1), (0.25, 0.3, 0.4), WHITE)
    m.save("renard")


ship()
car()
fox()
