//! Low-poly reduction: quadric error edge collapses (Garland & Heckbert) that keep the
//! surface closed, never fold a triangle over, and hold on to borders between colors.

use crate::geom::*;
use crate::mesh::{PaperFace, PaperMesh};
use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap};

/// Symmetric 4×4 quadric, upper triangle.
#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn plane(n: P3, d: f64, w: f64) -> Quadric {
        let p = [n[0], n[1], n[2], d];
        let mut q = [0.0; 10];
        let mut k = 0;
        for i in 0..4 {
            for j in i..4 {
                q[k] = p[i] * p[j] * w;
                k += 1;
            }
        }
        Quadric(q)
    }
    fn add(&mut self, o: &Quadric) {
        for k in 0..10 {
            self.0[k] += o.0[k];
        }
    }
    fn eval(&self, p: P3) -> f64 {
        let q = &self.0;
        let [x, y, z] = p;
        q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9]
    }
    fn minimum(&self) -> Option<P3> {
        let q = &self.0;
        let (r0, r1, r2) = ([q[0], q[1], q[2]], [q[1], q[4], q[5]], [q[2], q[5], q[7]]);
        let det = dot(r0, cross(r1, r2));
        let size = (q[0] + q[4] + q[7]).powi(3);
        if det.abs() < 1e-4 * size || size == 0.0 {
            return None;
        }
        let b = [-q[3], -q[6], -q[8]];
        // The matrix is symmetric: its rows are its columns.
        Some([
            dot(b, cross(r1, r2)) / det,
            dot(r0, cross(b, r2)) / det,
            dot(r0, cross(r1, b)) / det,
        ])
    }
}

struct Candidate {
    cost: f64,
    a: u32,
    b: u32,
    stamp: u64,
    to: P3,
}
impl PartialEq for Candidate {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Candidate {
    fn cmp(&self, o: &Self) -> Ordering {
        // BinaryHeap pops the greatest: the lowest cost, then the lowest IDs.
        o.cost
            .total_cmp(&self.cost)
            .then(o.a.cmp(&self.a))
            .then(o.b.cmp(&self.b))
    }
}

struct Work {
    pos: Vec<P3>,
    q: Vec<Quadric>,
    tris: Vec<Option<[u32; 3]>>,
    of: Vec<BTreeSet<u32>>,
    stamp: Vec<u64>,
}

impl Work {
    fn ring(&self, v: u32) -> BTreeSet<u32> {
        self.of[v as usize]
            .iter()
            .filter_map(|&t| self.tris[t as usize])
            .flatten()
            .filter(|&w| w != v)
            .collect()
    }

    fn candidate(&self, a: u32, b: u32) -> Candidate {
        let (a, b) = (a.min(b), a.max(b));
        let mut q = self.q[a as usize];
        q.add(&self.q[b as usize]);
        let (p, r) = (self.pos[a as usize], self.pos[b as usize]);
        let l = len(sub(p, r));
        let mid = mul(add(p, r), 0.5);
        let mut best = (f64::INFINITY, mid);
        for c in [mid, p, r].into_iter().chain(q.minimum()) {
            let e = q.eval(c).max(0.0);
            if len(sub(c, mid)) <= l * 1.5 && e < best.0 {
                best = (e, c);
            }
        }
        Candidate {
            // The length term chooses among flat areas, where every collapse is free.
            cost: best.0 + l * l * 1e-6,
            a,
            b,
            stamp: self.stamp[a as usize] + self.stamp[b as usize],
            to: best.1,
        }
    }

    fn allowed(&self, c: &Candidate) -> bool {
        let shared: Vec<u32> = self.of[c.a as usize]
            .intersection(&self.of[c.b as usize])
            .copied()
            .collect();
        let (ra, rb) = (self.ring(c.a), self.ring(c.b));
        // Link condition: otherwise the surface pinches onto itself.
        if shared.is_empty()
            || ra.intersection(&rb).count() != shared.len()
            || ra.union(&rb).count() < 5
        {
            return false;
        }
        for (v, other) in [(c.a, c.b), (c.b, c.a)] {
            for &t in &self.of[v as usize] {
                let Some(tri) = self.tris[t as usize] else {
                    continue;
                };
                if tri.contains(&other) {
                    continue;
                }
                let old = newell(&tri.map(|i| self.pos[i as usize]));
                let new = newell(&tri.map(|i| if i == v { c.to } else { self.pos[i as usize] }));
                if dot(old, new) < 0.2 * len(old) * len(new) || len(new) < 1e-3 * len(old) {
                    return false;
                }
            }
        }
        true
    }
}

/// Reduce the mesh to at most `target` triangles, as far as its shape allows.
pub fn simplify(mesh: &PaperMesh, target: usize) -> PaperMesh {
    let mut colors = Vec::new();
    let mut tris: Vec<Option<[u32; 3]>> = Vec::new();
    for (i, f) in mesh.faces.iter().enumerate() {
        let parts = if f.v.len() == 3 {
            vec![[0, 1, 2]]
        } else {
            triangulate(&flatten(&mesh.points(i)))
        };
        for t in parts {
            tris.push(Some(t.map(|k| f.v[k])));
            colors.push(f.c);
        }
    }
    let n = mesh.verts.len();
    let mut w = Work {
        pos: mesh.verts.clone(),
        q: vec![Quadric::default(); n],
        of: vec![BTreeSet::new(); n],
        stamp: vec![0; n],
        tris,
    };
    let mut edges: std::collections::BTreeMap<(u32, u32), Vec<usize>> = Default::default();
    for (i, t) in w.tris.iter().enumerate() {
        let Some(t) = t else { continue };
        let p = t.map(|v| mesh.verts[v as usize]);
        let nn = newell(&p);
        let area = len(nn) / 2.0;
        let u = norm(nn);
        let q = Quadric::plane(u, -dot(u, p[0]), area);
        for k in 0..3 {
            w.q[t[k] as usize].add(&q);
            w.of[t[k] as usize].insert(i as u32);
            let (a, b) = (t[k], t[(k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    for (&(a, b), ts) in &edges {
        let border = ts.len() != 2;
        if border || colors[ts[0]] != colors[ts[1]] {
            // A wall standing on the border keeps it in place.
            let (p, r) = (mesh.verts[a as usize], mesh.verts[b as usize]);
            for &t in ts {
                let Some(tri) = w.tris[t] else { continue };
                let m = norm(cross(
                    sub(r, p),
                    newell(&tri.map(|v| mesh.verts[v as usize])),
                ));
                let l = len(sub(r, p));
                let q = Quadric::plane(m, -dot(m, p), l * l * if border { 10.0 } else { 0.5 });
                w.q[a as usize].add(&q);
                w.q[b as usize].add(&q);
            }
        }
    }
    let mut heap: BinaryHeap<Candidate> = edges.keys().map(|&(a, b)| w.candidate(a, b)).collect();
    let mut count = w.tris.len();
    while count > target {
        let Some(c) = heap.pop() else { break };
        if w.of[c.a as usize].is_empty()
            || w.of[c.b as usize].is_empty()
            || w.stamp[c.a as usize] + w.stamp[c.b as usize] != c.stamp
            || !w.allowed(&c)
        {
            continue;
        }
        let moved = std::mem::take(&mut w.of[c.b as usize]);
        for t in moved {
            let Some(tri) = w.tris[t as usize] else {
                continue;
            };
            if tri.contains(&c.a) {
                w.tris[t as usize] = None;
                for v in tri {
                    w.of[v as usize].remove(&t);
                }
                count -= 1;
            } else {
                w.tris[t as usize] = Some(tri.map(|v| if v == c.b { c.a } else { v }));
                w.of[c.a as usize].insert(t);
            }
        }
        w.pos[c.a as usize] = c.to;
        let qb = w.q[c.b as usize];
        w.q[c.a as usize].add(&qb);
        let ring = w.ring(c.a);
        w.stamp[c.a as usize] += 1;
        // The neighborhood changed: collapses refused there may now be possible.
        for &v in &ring {
            w.stamp[v as usize] += 1;
        }
        let mut again = BTreeSet::new();
        for &v in ring.iter().chain([&c.a]) {
            for u in w.ring(v) {
                again.insert((u.min(v), u.max(v)));
            }
        }
        for (a, b) in again {
            heap.push(w.candidate(a, b));
        }
    }
    let mut out = PaperMesh {
        verts: w.pos,
        faces: w
            .tris
            .iter()
            .zip(colors)
            .filter_map(|(t, c)| t.map(|t| PaperFace { v: t.to_vec(), c }))
            .collect(),
    };
    out.clean();
    out
}
