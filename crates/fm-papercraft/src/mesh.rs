//! The mesh being unfolded: shared vertices, polygon faces, a color per face.

use crate::geom::*;
use crate::{PaperError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// More faces than anyone will ever glue; keeps a careless import from freezing the page.
pub const MAX_FACES: usize = 6000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperFace {
    /// Corners, counter-clockwise seen from outside.
    pub v: Vec<u32>,
    /// sRGB color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<[u8; 3]>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperMesh {
    pub verts: Vec<P3>,
    pub faces: Vec<PaperFace>,
}

/// One use of an edge: a face, and which of its sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub face: usize,
    pub i: usize,
}

#[derive(Debug, Clone)]
pub struct Edge {
    /// Vertices, lowest first.
    pub v: [u32; 2],
    pub a: Side,
    /// The face across, unless the mesh is open here.
    pub b: Option<Side>,
    /// Signed fold angle: positive for a ridge (mountain fold), negative for a groove.
    pub angle: f64,
    pub len: f64,
}

impl PaperMesh {
    pub fn points(&self, f: usize) -> Vec<P3> {
        self.faces[f]
            .v
            .iter()
            .map(|&v| self.verts[v as usize])
            .collect()
    }

    pub fn bounds(&self) -> (P3, P3) {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for f in &self.faces {
            for &v in &f.v {
                for k in 0..3 {
                    lo[k] = lo[k].min(self.verts[v as usize][k]);
                    hi[k] = hi[k].max(self.verts[v as usize][k]);
                }
            }
        }
        (lo, hi)
    }

    pub fn diagonal(&self) -> f64 {
        let (lo, hi) = self.bounds();
        if lo[0] <= hi[0] {
            len(sub(hi, lo))
        } else {
            0.0
        }
    }

    pub fn triangle_count(&self) -> usize {
        self.faces.iter().map(|f| f.v.len() - 2).sum()
    }

    /// Check indices and numbers coming from outside.
    pub fn check(&self) -> Result<()> {
        if self.faces.is_empty() {
            return Err(PaperError::new("empty", "the model has no faces"));
        }
        if self.verts.iter().flatten().any(|x| !x.is_finite()) {
            return Err(PaperError::new(
                "bad_file",
                "the model has invalid coordinates",
            ));
        }
        let n = self.verts.len() as u32;
        if self
            .faces
            .iter()
            .any(|f| f.v.len() < 3 || f.v.iter().any(|&v| v >= n))
        {
            return Err(PaperError::new("bad_file", "the model has invalid faces"));
        }
        Ok(())
    }

    /// Merge vertices closer than a hair, as STL and game formats repeat them per face.
    pub fn weld(&mut self) {
        let eps = (self.diagonal() * 1e-5).max(1e-12);
        let key = |p: P3| p.map(|x| (x / eps / 2.0).floor() as i64);
        let mut grid: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
        let mut verts: Vec<P3> = Vec::new();
        let map: Vec<u32> = self
            .verts
            .iter()
            .map(|&p| {
                let k = key(p);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            if let Some(c) = grid.get(&[k[0] + dx, k[1] + dy, k[2] + dz])
                                && let Some(&v) =
                                    c.iter().find(|&&v| len(sub(verts[v as usize], p)) <= eps)
                            {
                                return v;
                            }
                        }
                    }
                }
                let v = verts.len() as u32;
                verts.push(p);
                grid.entry(k).or_default().push(v);
                v
            })
            .collect();
        for f in &mut self.faces {
            for v in &mut f.v {
                *v = map[*v as usize];
            }
        }
        self.verts = verts;
    }

    /// Drop collapsed and repeated faces, cut bent polygons into triangles, forget unused
    /// vertices and give every shell a consistent outside.
    pub fn clean(&mut self) {
        let diag = self.diagonal();
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for f in std::mem::take(&mut self.faces) {
            let mut v = f.v;
            v.dedup();
            while v.len() > 1 && v.first() == v.last() {
                v.pop();
            }
            if v.len() < 3 {
                continue;
            }
            let pts: Vec<P3> = v.iter().map(|&i| self.verts[i as usize]).collect();
            let n = newell(&pts);
            let mut sorted = v.clone();
            sorted.sort_unstable();
            let twice = sorted.windows(2).any(|w| w[0] == w[1]);
            if len(n) < diag * diag * 1e-10 && v.len() == 3 {
                continue;
            }
            if !seen.insert(sorted) {
                continue;
            }
            let un = norm(n);
            let bent = pts
                .iter()
                .any(|p| dot(sub(*p, pts[0]), un).abs() > diag * 2e-4);
            if v.len() > 3 && (bent || twice || len(n) < diag * diag * 1e-10) {
                for t in triangulate(&flatten(&pts)) {
                    let tv = t.map(|k| v[k]);
                    let area = len(newell(&tv.map(|i| self.verts[i as usize])));
                    if tv[0] != tv[1]
                        && tv[1] != tv[2]
                        && tv[2] != tv[0]
                        && area > diag * diag * 1e-10
                    {
                        out.push(PaperFace {
                            v: tv.to_vec(),
                            c: f.c,
                        });
                    }
                }
            } else {
                out.push(PaperFace { v, c: f.c });
            }
        }
        self.faces = out;
        self.compact();
        self.orient();
    }

    pub fn compact(&mut self) {
        let mut map = vec![u32::MAX; self.verts.len()];
        let mut verts = Vec::new();
        for f in &mut self.faces {
            for v in &mut f.v {
                let m = &mut map[*v as usize];
                if *m == u32::MAX {
                    *m = verts.len() as u32;
                    verts.push(self.verts[*v as usize]);
                }
                *v = *m;
            }
        }
        self.verts = verts;
    }

    /// Uses of each edge, keyed by its vertices (lowest first).
    pub fn uses(&self) -> BTreeMap<[u32; 2], Vec<Side>> {
        let mut m: BTreeMap<[u32; 2], Vec<Side>> = BTreeMap::new();
        for (face, f) in self.faces.iter().enumerate() {
            for i in 0..f.v.len() {
                let (a, b) = (f.v[i], f.v[(i + 1) % f.v.len()]);
                m.entry([a.min(b), a.max(b)])
                    .or_default()
                    .push(Side { face, i });
            }
        }
        m
    }

    /// Shells: a number per face, faces sharing an edge having the same.
    pub fn shells(&self) -> (Vec<usize>, usize) {
        let mut nb = vec![Vec::new(); self.faces.len()];
        for u in self.uses().values() {
            for w in u.windows(2) {
                nb[w[0].face].push(w[1].face);
                nb[w[1].face].push(w[0].face);
            }
        }
        let mut id = vec![usize::MAX; self.faces.len()];
        let mut n = 0;
        for s in 0..id.len() {
            if id[s] != usize::MAX {
                continue;
            }
            let mut stack = vec![s];
            id[s] = n;
            while let Some(f) = stack.pop() {
                for &g in &nb[f] {
                    if id[g] == usize::MAX {
                        id[g] = n;
                        stack.push(g);
                    }
                }
            }
            n += 1;
        }
        (id, n)
    }

    fn orient(&mut self) {
        let uses = self.uses();
        let forward = |m: &PaperMesh, s: Side| {
            let v = &m.faces[s.face].v;
            v[s.i] < v[(s.i + 1) % v.len()]
        };
        let mut nb = vec![Vec::new(); self.faces.len()];
        for u in uses.values().filter(|u| u.len() == 2) {
            let same = forward(self, u[0]) == forward(self, u[1]);
            nb[u[0].face].push((u[1].face, same));
            nb[u[1].face].push((u[0].face, same));
        }
        let mut flip = vec![None; self.faces.len()];
        for s in 0..flip.len() {
            if flip[s].is_some() {
                continue;
            }
            flip[s] = Some(false);
            let (mut stack, mut shell) = (vec![s], vec![s]);
            while let Some(f) = stack.pop() {
                for &(g, same) in &nb[f] {
                    if flip[g].is_none() {
                        flip[g] = Some(flip[f].unwrap_or(false) != same);
                        stack.push(g);
                        shell.push(g);
                    }
                }
            }
            let closed = shell.iter().all(|&f| nb[f].len() == self.faces[f].v.len());
            let turned = shell.iter().filter(|&&f| flip[f] == Some(true)).count();
            let volume: f64 = shell
                .iter()
                .map(|&f| {
                    let p = self.points(f);
                    let v = dot(p[0], newell(&p));
                    if flip[f] == Some(true) { -v } else { v }
                })
                .sum();
            // An open shell has no inside: trust the majority of the file.
            let invert = if closed {
                volume < 0.0
            } else {
                turned * 2 > shell.len()
            };
            if invert {
                for &f in &shell {
                    flip[f] = flip[f].map(|x| !x);
                }
            }
        }
        for (f, x) in self.faces.iter_mut().zip(flip) {
            if x == Some(true) {
                f.v.reverse();
            }
        }
    }

    /// Edges with the two faces they join. Where more than two faces meet, they are paired
    /// around the matter between them.
    pub fn edges(&self) -> Vec<Edge> {
        let normals: Vec<P3> = (0..self.faces.len())
            .map(|f| norm(newell(&self.points(f))))
            .collect();
        let mut out = Vec::new();
        let forward = |s: Side| {
            let v = &self.faces[s.face].v;
            v[s.i] < v[(s.i + 1) % v.len()]
        };
        for (v, u) in self.uses() {
            let (p, q) = (self.verts[v[0] as usize], self.verts[v[1] as usize]);
            let e = norm(sub(q, p));
            let length = len(sub(q, p));
            let mut push = |a: Side, b: Option<Side>| {
                let angle = b.map_or(0.0, |b| {
                    let av = &self.faces[a.face].v;
                    let d = if av[a.i] == v[0] { e } else { mul(e, -1.0) };
                    let (na, nb) = (normals[a.face], normals[b.face]);
                    dot(cross(na, nb), d).atan2(dot(na, nb))
                });
                out.push(Edge {
                    v,
                    a,
                    b,
                    angle,
                    len: length,
                });
            };
            match u.len() {
                1 => push(u[0], None),
                2 if u[0].face != u[1].face && forward(u[0]) != forward(u[1]) => {
                    push(u[0], Some(u[1]))
                }
                _ => {
                    let r = if e[0].abs() < 0.9 {
                        [1.0, 0.0, 0.0]
                    } else {
                        [0.0, 1.0, 0.0]
                    };
                    let x = norm(cross(e, r));
                    let y = cross(e, x);
                    // Faces around the edge by angle; matter lies after a backward face.
                    let mut ring: Vec<(f64, bool, Side)> = u
                        .iter()
                        .map(|&s| {
                            let fwd = self.faces[s.face].v[s.i] == v[0];
                            let d = if fwd { e } else { mul(e, -1.0) };
                            let w = cross(normals[s.face], d);
                            (dot(w, y).atan2(dot(w, x)), fwd, s)
                        })
                        .collect();
                    ring.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    let mut used = vec![false; ring.len()];
                    for i in 0..ring.len() {
                        if ring[i].1 || used[i] {
                            continue;
                        }
                        let j = (i + 1) % ring.len();
                        if ring[j].1 && !used[j] && ring[j].2.face != ring[i].2.face {
                            used[i] = true;
                            used[j] = true;
                            push(ring[i].2, Some(ring[j].2));
                        }
                    }
                    for (i, r) in ring.iter().enumerate() {
                        if !used[i] {
                            push(r.2, None);
                        }
                    }
                }
            }
        }
        out
    }

    /// Cut face `f` in two across its longest dimension. Neighbors get the new corners, so
    /// the mesh stays closed.
    pub fn split_face(&mut self, f: usize) {
        let v = self.faces[f].v.clone();
        let flat = flatten(&self.points(f));
        if self.faces[f].v.len() > 3 {
            let n = flat.len();
            let convex = (0..n).all(|i| {
                orient(flat[i], flat[(i + 1) % n], flat[(i + 2) % n]) >= -1e-9 * area2(&flat).abs()
            });
            if !convex {
                let c = self.faces[f].c;
                let mut parts = triangulate(&flat).into_iter().map(|t| PaperFace {
                    v: t.map(|k| v[k]).to_vec(),
                    c,
                });
                if let Some(first) = parts.next() {
                    self.faces[f] = first;
                }
                self.faces.extend(parts);
                return;
            }
        }
        let (mut a, mut b, mut far) = (0, 1, 0.0);
        for i in 0..flat.len() {
            for j in 0..i {
                let d = dist2(flat[i], flat[j]);
                if d > far {
                    (a, b, far) = (j, i, d);
                }
            }
        }
        let dir = sub2(flat[b], flat[a]);
        let mid = lerp2(flat[a], flat[b], 0.5);
        let h: Vec<f64> = flat
            .iter()
            .map(|p| {
                let d = ((p[0] - mid[0]) * dir[0] + (p[1] - mid[1]) * dir[1]) / far;
                if d.abs() < far * 1e-3 { 0.0 } else { d }
            })
            .collect();
        let (mut lo, mut hi) = (Vec::new(), Vec::new());
        for i in 0..v.len() {
            let j = (i + 1) % v.len();
            if h[i] <= 0.0 {
                lo.push(v[i]);
            }
            if h[i] >= 0.0 {
                hi.push(v[i]);
            }
            if h[i] * h[j] < 0.0 {
                let t = h[i] / (h[i] - h[j]);
                let (p, q) = (self.verts[v[i] as usize], self.verts[v[j] as usize]);
                let m = self.verts.len() as u32;
                self.verts.push(add(p, mul(sub(q, p), t)));
                lo.push(m);
                hi.push(m);
                for (g, face) in self.faces.iter_mut().enumerate() {
                    if g == f {
                        continue;
                    }
                    let n = face.v.len();
                    if let Some(k) = (0..n).find(|&k| {
                        let e = (face.v[k], face.v[(k + 1) % n]);
                        e == (v[i], v[j]) || e == (v[j], v[i])
                    }) {
                        face.v.insert(k + 1, m);
                    }
                }
            }
        }
        if lo.len() < 3 || hi.len() < 3 {
            return;
        }
        let c = self.faces[f].c;
        self.faces[f].v = lo;
        self.faces.push(PaperFace { v: hi, c });
    }
}
