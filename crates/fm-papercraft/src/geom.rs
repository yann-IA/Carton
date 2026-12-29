//! Small 2D / 3D vector helpers (f64).

pub type P3 = [f64; 3];
pub type P2 = [f64; 2];

pub fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn mul(a: P3, s: f64) -> P3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn len(a: P3) -> f64 {
    dot(a, a).sqrt()
}
pub fn norm(a: P3) -> P3 {
    let l = len(a);
    if l > 0.0 { mul(a, 1.0 / l) } else { a }
}

/// Newell normal: its length is twice the area of the polygon.
pub fn newell(p: &[P3]) -> P3 {
    let mut n = [0.0; 3];
    for i in 0..p.len() {
        n = add(n, cross(p[i], p[(i + 1) % p.len()]));
    }
    n
}

pub fn sub2(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn lerp2(a: P2, b: P2, t: f64) -> P2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
pub fn dist2(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
pub fn perp(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
/// Twice the signed area of `o a b`.
pub fn orient(o: P2, a: P2, b: P2) -> f64 {
    perp(sub2(a, o), sub2(b, o))
}
pub fn area2(p: &[P2]) -> f64 {
    (0..p.len())
        .map(|i| perp(p[i], p[(i + 1) % p.len()]))
        .sum::<f64>()
        / 2.0
}

/// Rigid motion of the plane: rotation (c, s) then translation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Xf {
    pub c: f64,
    pub s: f64,
    pub t: P2,
}

impl Xf {
    pub const ID: Xf = Xf {
        c: 1.0,
        s: 0.0,
        t: [0.0, 0.0],
    };
    pub fn apply(&self, p: P2) -> P2 {
        [
            self.c * p[0] - self.s * p[1] + self.t[0],
            self.s * p[0] + self.c * p[1] + self.t[1],
        ]
    }
    /// `self` after `o`.
    pub fn after(&self, o: &Xf) -> Xf {
        Xf {
            c: self.c * o.c - self.s * o.s,
            s: self.s * o.c + self.c * o.s,
            t: self.apply(o.t),
        }
    }
    pub fn inverse(&self) -> Xf {
        let r = Xf {
            c: self.c,
            s: -self.s,
            t: [0.0, 0.0],
        };
        let t = r.apply(self.t);
        Xf {
            t: [-t[0], -t[1]],
            ..r
        }
    }
    /// The motion bringing segment `a b` onto `p q` (same lengths).
    pub fn onto(a: P2, b: P2, p: P2, q: P2) -> Xf {
        let (u, v) = (sub2(b, a), sub2(q, p));
        let l = (u[0].hypot(u[1]) * v[0].hypot(v[1])).max(1e-300);
        let (c, s) = ((u[0] * v[0] + u[1] * v[1]) / l, perp(u, v) / l);
        let n = c.hypot(s).max(1e-300);
        let r = Xf {
            c: c / n,
            s: s / n,
            t: [0.0, 0.0],
        };
        let (m, w) = (r.apply(lerp2(a, b, 0.5)), lerp2(p, q, 0.5));
        Xf { t: sub2(w, m), ..r }
    }
}

/// Axis-aligned box.
#[derive(Debug, Clone, Copy)]
pub struct Bb {
    pub lo: P2,
    pub hi: P2,
}

impl Bb {
    pub fn of<'a>(pts: impl IntoIterator<Item = &'a P2>) -> Bb {
        let mut b = Bb {
            lo: [f64::INFINITY; 2],
            hi: [f64::NEG_INFINITY; 2],
        };
        for p in pts {
            b.lo = [b.lo[0].min(p[0]), b.lo[1].min(p[1])];
            b.hi = [b.hi[0].max(p[0]), b.hi[1].max(p[1])];
        }
        b
    }
    pub fn meets(&self, o: &Bb) -> bool {
        (0..2).all(|k| self.lo[k] < o.hi[k] && o.lo[k] < self.hi[k])
    }
}

/// Whether two convex polygons share more than a sliver `eps` wide.
pub fn convex_overlap(a: &[P2], b: &[P2], eps: f64) -> bool {
    for (p, q) in [(a, b), (b, a)] {
        for i in 0..p.len() {
            let d = sub2(p[(i + 1) % p.len()], p[i]);
            let l = d[0].hypot(d[1]);
            if l < 1e-12 {
                continue;
            }
            let n = [d[1] / l, -d[0] / l];
            let range = |s: &[P2]| {
                s.iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                        let v = x[0] * n[0] + x[1] * n[1];
                        (lo.min(v), hi.max(v))
                    })
            };
            let ((l0, h0), (l1, h1)) = (range(p), range(q));
            if h0.min(h1) - l0.max(l1) <= eps {
                return false;
            }
        }
    }
    true
}

/// Convex hull, counter-clockwise.
pub fn hull(pts: &[P2]) -> Vec<P2> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let mut h: Vec<P2> = Vec::with_capacity(p.len() + 1);
    for pass in 0..2 {
        let base = h.len();
        let mut step = |q: P2| {
            while h.len() >= base + 2 && orient(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        };
        if pass == 0 {
            p.iter().copied().for_each(&mut step);
        } else {
            p.iter().rev().copied().for_each(&mut step);
        }
        h.pop();
    }
    h
}

/// Every way to lay a convex hull with one side horizontal: `(cos, sin, width, height)`.
pub fn hull_boxes(h: &[P2]) -> Vec<(f64, f64, f64, f64)> {
    let mut out = Vec::new();
    for i in 0..h.len() {
        let d = sub2(h[(i + 1) % h.len()], h[i]);
        let l = d[0].hypot(d[1]);
        if l < 1e-9 {
            continue;
        }
        let r = Xf {
            c: d[0] / l,
            s: -d[1] / l,
            t: [0.0, 0.0],
        };
        let q: Vec<P2> = h.iter().map(|&p| r.apply(p)).collect();
        let b = Bb::of(&q);
        out.push((r.c, r.s, b.hi[0] - b.lo[0], b.hi[1] - b.lo[1]));
    }
    out
}

pub fn in_polygon(p: P2, poly: &[P2]) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}

pub fn seg_dist(p: P2, a: P2, b: P2) -> f64 {
    let d = sub2(b, a);
    let l = d[0] * d[0] + d[1] * d[1];
    let t = if l > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist2(p, lerp2(a, b, t))
}

/// Ear clipping of a counter-clockwise polygon, taking the best-shaped ear first.
pub fn triangulate(p: &[P2]) -> Vec<[usize; 3]> {
    let mut idx: Vec<usize> = (0..p.len()).collect();
    let mut out = Vec::new();
    let scale = area2(p).abs().max(1e-300);
    while idx.len() > 3 {
        let m = idx.len();
        let mut best = (f64::NEG_INFINITY, 0);
        for k in 0..m {
            let (a, b, c) = (p[idx[(k + m - 1) % m]], p[idx[k]], p[idx[(k + 1) % m]]);
            let ar = orient(a, b, c);
            let blocked = idx.iter().any(|&j| {
                let q = p[j];
                q != a
                    && q != b
                    && q != c
                    && orient(a, b, q) >= -1e-9 * scale
                    && orient(b, c, q) >= -1e-9 * scale
                    && orient(c, a, q) >= -1e-9 * scale
            });
            let e = dist2(a, b).max(dist2(b, c)).max(dist2(c, a));
            let mut q = ar / (e * e).max(1e-300);
            if ar <= 1e-9 * scale || blocked {
                q -= 10.0;
            }
            if q > best.0 {
                best = (q, k);
            }
        }
        let k = best.1;
        out.push([idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]]);
        idx.remove(k);
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// A face laid flat in its own plane, counter-clockwise, first corner at the origin.
pub fn flatten(p: &[P3]) -> Vec<P2> {
    let n = norm(newell(p));
    let far = p
        .iter()
        .copied()
        .max_by(|a, b| len(sub(*a, p[0])).total_cmp(&len(sub(*b, p[0]))))
        .unwrap_or(p[0]);
    let d = sub(far, p[0]);
    let u = norm(sub(d, mul(n, dot(d, n))));
    let v = cross(n, u);
    p.iter()
        .map(|q| {
            let q = sub(*q, p[0]);
            [dot(q, u), dot(q, v)]
        })
        .collect()
}
