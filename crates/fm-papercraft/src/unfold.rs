//! Laying faces flat. Pieces grow face by face across folds; a face joins only if it
//! overlaps nothing and the piece still fits on a sheet, so every net is valid by
//! construction.

use crate::geom::*;
use crate::mesh::{Edge, PaperMesh, Side};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

/// Folds flatter than this (radians) are not worth a crease.
pub const FLAT: f64 = 0.01;
/// Faces may touch, not overlap by more than this (mm).
const EPS: f64 = 0.02;

/// Every face flat in its own frame, with its triangles.
pub struct Flat {
    pub pts: Vec<Vec<P2>>,
    pub tris: Vec<Vec<[P2; 3]>>,
}

impl Flat {
    pub fn new(mesh: &PaperMesh) -> Flat {
        let pts: Vec<Vec<P2>> = (0..mesh.faces.len())
            .map(|f| flatten(&mesh.points(f)))
            .collect();
        let tris = pts
            .iter()
            .map(|p| {
                triangulate(p)
                    .into_iter()
                    .map(|t| t.map(|i| p[i]))
                    .collect()
            })
            .collect();
        Flat { pts, tris }
    }

    /// Ends of a side, in the face frame.
    pub fn side(&self, s: Side) -> (P2, P2) {
        let p = &self.pts[s.face];
        (p[s.i], p[(s.i + 1) % p.len()])
    }
}

/// How to choose the next fold.
#[derive(Debug, Clone, Copy)]
pub struct Strategy {
    /// Weight of the fold angle (prefer soft folds).
    pub angle: f64,
    /// Weight of the edge length (prefer long folds, which saves gluing).
    pub length: f64,
    /// Weight of the distance to the first face (prefer compact pieces).
    pub depth: f64,
}

pub const STRATEGIES: [Strategy; 6] = [
    s(1.0, 0.4, 0.0),
    s(0.2, 1.0, 0.0),
    s(0.6, 0.6, 0.08),
    s(0.0, 0.3, 0.3),
    s(1.0, 0.0, 0.02),
    s(0.0, 1.0, 0.02),
];

const fn s(angle: f64, length: f64, depth: f64) -> Strategy {
    Strategy {
        angle,
        length,
        depth,
    }
}

#[derive(Debug, Clone, Default)]
pub struct Piece {
    pub faces: Vec<usize>,
    /// Face frame → piece frame, for each of `faces`.
    pub xf: Vec<Xf>,
}

/// The unfolded mesh, before tabs and packing.
#[derive(Debug, Clone)]
pub struct Net {
    pub pieces: Vec<Piece>,
    /// For each edge, whether its two faces stay attached there.
    pub joined: Vec<bool>,
    /// For each face, its piece and its place in it.
    pub at: Vec<(usize, usize)>,
}

impl Net {
    pub fn xf(&self, face: usize) -> &Xf {
        let (p, k) = self.at[face];
        &self.pieces[p].xf[k]
    }
}

/// The largest net allowed, tabs excluded.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    pub w: f64,
    pub h: f64,
}

impl Room {
    pub fn fits(&self, hull: &[P2]) -> bool {
        hull_boxes(hull)
            .iter()
            .any(|&(_, _, w, h)| (w <= self.w && h <= self.h) || (h <= self.w && w <= self.h))
    }
}

struct Open {
    cost: f64,
    edge: usize,
    from: usize,
    depth: usize,
}
impl PartialEq for Open {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.edge.cmp(&self.edge))
    }
}

/// A piece being built: placed triangles and the convex hull.
#[derive(Default)]
struct Growing {
    faces: Vec<usize>,
    xf: Vec<Xf>,
    shapes: Vec<(Bb, Vec<[P2; 3]>)>,
    hull: Vec<P2>,
}

fn placed(flat: &Flat, f: usize, x: &Xf) -> (Bb, Vec<[P2; 3]>) {
    let t: Vec<[P2; 3]> = flat.tris[f].iter().map(|t| t.map(|p| x.apply(p))).collect();
    (Bb::of(t.iter().flatten()), t)
}

fn clash(a: &(Bb, Vec<[P2; 3]>), b: &(Bb, Vec<[P2; 3]>)) -> bool {
    a.0.meets(&b.0)
        && a.1
            .iter()
            .any(|s| b.1.iter().any(|t| convex_overlap(s, t, EPS)))
}

impl Growing {
    /// Add faces if they overlap nothing and the whole still fits.
    fn try_add(&mut self, flat: &Flat, add: &[(usize, Xf)], room: Room) -> bool {
        let shapes: Vec<_> = add.iter().map(|(f, x)| placed(flat, *f, x)).collect();
        if shapes
            .iter()
            .any(|s| self.shapes.iter().any(|t| clash(s, t)))
        {
            return false;
        }
        let mut pts = self.hull.clone();
        pts.extend(shapes.iter().flat_map(|s| s.1.iter().flatten().copied()));
        let h = hull(&pts);
        if !self.faces.is_empty() && !room.fits(&h) {
            return false;
        }
        self.hull = h;
        self.shapes.extend(shapes);
        for (f, x) in add {
            self.faces.push(*f);
            self.xf.push(*x);
        }
        true
    }
}

/// Where `to` lands when laid flat next to `from` (placed by `x`).
pub fn across(flat: &Flat, from: Side, to: Side, x: &Xf) -> Xf {
    let (p, q) = flat.side(from);
    let (a, b) = flat.side(to);
    Xf::onto(b, a, x.apply(p), x.apply(q))
}

/// Unfold. `allowed` restricts the folds to the given edges (vertex pairs).
pub fn unfold(
    mesh: &PaperMesh,
    edges: &[Edge],
    flat: &Flat,
    room: Room,
    st: Strategy,
    allowed: Option<&HashSet<[u32; 2]>>,
) -> Net {
    let n = mesh.faces.len();
    let mut around: Vec<Vec<(usize, Side, Side)>> = vec![Vec::new(); n];
    let longest = edges.iter().map(|e| e.len).fold(1e-9, f64::max);
    for (i, e) in edges.iter().enumerate() {
        if let Some(b) = e.b
            && allowed.is_none_or(|a| a.contains(&e.v))
        {
            around[e.a.face].push((i, e.a, b));
            around[b.face].push((i, b, e.a));
        }
    }
    let cost = |i: usize, depth: usize| {
        let e = &edges[i];
        if e.angle.abs() < FLAT {
            return -10.0 + depth as f64 * 1e-3;
        }
        st.angle * e.angle.abs() / std::f64::consts::PI - st.length * (e.len / longest).sqrt()
            + st.depth * depth as f64
    };
    let area: Vec<f64> = flat.pts.iter().map(|p| area2(p).abs()).collect();
    let mut seeds: Vec<usize> = (0..n).collect();
    seeds.sort_by(|&a, &b| area[b].total_cmp(&area[a]).then(a.cmp(&b)));

    let mut joined = vec![false; edges.len()];
    let mut owner = vec![usize::MAX; n];
    let mut pieces: Vec<Growing> = Vec::new();
    for seed in seeds {
        if owner[seed] != usize::MAX {
            continue;
        }
        let id = pieces.len();
        let mut g = Growing::default();
        g.try_add(flat, &[(seed, Xf::ID)], room);
        owner[seed] = id;
        let mut heap = BinaryHeap::new();
        let mut last = (0, 0);
        loop {
            // Offer the sides of the face just placed.
            let (k, depth) = last;
            for (s, &(edge, _, _)) in around[g.faces[k]].iter().enumerate() {
                heap.push((
                    Open {
                        cost: cost(edge, depth),
                        edge,
                        from: k,
                        depth: depth + 1,
                    },
                    s,
                ));
            }
            let mut grown = false;
            while let Some((o, s)) = heap.pop() {
                let (_, from, to) = around[g.faces[o.from]][s];
                if owner[to.face] != usize::MAX {
                    continue;
                }
                let x = across(flat, from, to, &g.xf[o.from]);
                if g.try_add(flat, &[(to.face, x)], room) {
                    owner[to.face] = id;
                    joined[o.edge] = true;
                    last = (g.faces.len() - 1, o.depth);
                    grown = true;
                    break;
                }
            }
            if !grown {
                break;
            }
        }
        pieces.push(g);
    }

    // Small leftovers may still fit as a whole on another side of a neighbor.
    let mut order: Vec<usize> = (0..edges.len())
        .filter(|&i| !joined[i] && edges[i].b.is_some())
        .collect();
    order.sort_by(|&a, &b| cost(a, 0).total_cmp(&cost(b, 0)).then(a.cmp(&b)));
    loop {
        let mut merged = false;
        for &i in &order {
            let e = &edges[i];
            let Some(b) = e.b else { continue };
            if joined[i] || allowed.is_some_and(|a| !a.contains(&e.v)) {
                continue;
            }
            let (pa, pb) = (owner[e.a.face], owner[b.face]);
            if pa == pb {
                continue;
            }
            let (big, small, from, to) = if pieces[pa].faces.len() >= pieces[pb].faces.len() {
                (pa, pb, e.a, b)
            } else {
                (pb, pa, b, e.a)
            };
            let find = |p: &Growing, f: usize| p.faces.iter().position(|&x| x == f).unwrap_or(0);
            let xf = pieces[big].xf[find(&pieces[big], from.face)];
            let old = pieces[small].xf[find(&pieces[small], to.face)];
            let motion = across(flat, from, to, &xf).after(&old.inverse());
            let add: Vec<(usize, Xf)> = pieces[small]
                .faces
                .iter()
                .zip(&pieces[small].xf)
                .map(|(&f, x)| (f, motion.after(x)))
                .collect();
            if pieces[big].try_add(flat, &add, room) {
                for (f, _) in &add {
                    owner[*f] = big;
                }
                pieces[small] = Growing::default();
                joined[i] = true;
                merged = true;
            }
        }
        if !merged {
            break;
        }
    }

    let pieces: Vec<Piece> = pieces
        .into_iter()
        .filter(|g| !g.faces.is_empty())
        .map(|g| Piece {
            faces: g.faces,
            xf: g.xf,
        })
        .collect();
    let mut at = vec![(0, 0); n];
    for (p, piece) in pieces.iter().enumerate() {
        for (k, &f) in piece.faces.iter().enumerate() {
            at[f] = (p, k);
        }
    }
    let mut net = Net { pieces, joined, at };
    // Faces of a flat area that came back side by side need no cut between them.
    for (i, e) in edges.iter().enumerate() {
        if let Some(b) = e.b
            && !net.joined[i]
            && e.angle.abs() < FLAT
            && net.at[e.a.face].0 == net.at[b.face].0
        {
            let ((p, q), (r, t)) = (flat.side(e.a), flat.side(b));
            let (x, y) = (net.xf(e.a.face), net.xf(b.face));
            if dist2(x.apply(p), y.apply(t)) < EPS && dist2(x.apply(q), y.apply(r)) < EPS {
                net.joined[i] = true;
            }
        }
    }
    net
}
