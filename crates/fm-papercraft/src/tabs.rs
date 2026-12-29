//! Glue tabs: a trapezoid on one side of each cut, shaped to hide behind the face it is
//! glued to, and clear of everything else in its piece.

use crate::geom::*;
use crate::layout::TabMode;
use crate::mesh::{Edge, Side};
use crate::unfold::{Flat, Net, across};

#[derive(Debug, Clone)]
pub struct Tab {
    pub edge: usize,
    pub side: Side,
    /// Base start, tip start, tip end, base end, in the piece frame.
    pub poly: [P2; 4],
}

/// Below this depth (mm) a tab cannot be glued.
const MIN_DEPTH: f64 = 1.5;

/// Bevel angles to try (radians): steep first, then sharper where the net leaves only a
/// narrow gap, as around the corners of a rounded shape.
const BEVELS: [f64; 5] = [1.05, 0.7, 0.42, 0.24, 0.14];

/// Every tab that could go on a side, largest first.
fn shapes(flat: &Flat, net: &Net, side: Side, mate: Side, depth: f64) -> Vec<[P2; 4]> {
    let x = net.xf(side.face);
    let (p, q) = flat.side(side);
    let (p, q) = (x.apply(p), x.apply(q));
    let l = dist2(p, q);
    if l < 1.0 {
        return Vec::new();
    }
    let u = [(q[0] - p[0]) / l, (q[1] - p[1]) / l];
    let out = [u[1], -u[0]];
    let m = across(flat, side, mate, x);
    let poly: Vec<P2> = flat.pts[mate.face].iter().map(|&c| m.apply(c)).collect();
    let n = poly.len();
    // Interior angles of the receiving face at both ends; the tab must stay within.
    // mate corner i lies on q, corner i + 1 on p.
    let limit = |a: f64| {
        let a = if a <= 0.0 { std::f64::consts::PI } else { a };
        (a - 0.035).clamp(0.12, std::f64::consts::FRAC_PI_3)
    };
    let at_p = {
        let c = poly[(mate.i + 1) % n];
        let d = sub2(poly[(mate.i + 2) % n], c);
        limit((d[0] * out[0] + d[1] * out[1]).atan2(d[0] * u[0] + d[1] * u[1]))
    };
    let at_q = {
        let c = poly[mate.i];
        let d = sub2(poly[(mate.i + n - 1) % n], c);
        limit((d[0] * out[0] + d[1] * out[1]).atan2(-(d[0] * u[0] + d[1] * u[1])))
    };
    let height = poly
        .iter()
        .map(|c| (c[0] - p[0]) * out[0] + (c[1] - p[1]) * out[1])
        .fold(0.0, f64::max);
    let mut found = Vec::new();
    for bp in BEVELS {
        for bq in BEVELS {
            let (cp, cq) = (1.0 / at_p.min(bp).tan(), 1.0 / at_q.min(bq).tan());
            let most = (0.85 * l / (cp + cq)).min(0.7 * height);
            for f in [1.0, 0.75, 0.5, 0.33] {
                let d = (depth * f).min(most);
                if d < MIN_DEPTH {
                    break;
                }
                let at = |x: f64, away: f64| {
                    [
                        p[0] + u[0] * x + out[0] * away,
                        p[1] + u[1] * x + out[1] * away,
                    ]
                };
                let (a, b) = (at(cp * d, d), at(l - cq * d, d));
                if in_polygon(a, &poly) && in_polygon(b, &poly) {
                    found.push((d * (l - (cp + cq) * d / 2.0), [p, a, b, q]));
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.dedup_by(|a, b| a.0 == b.0);
    found.into_iter().map(|t| t.1).collect()
}

/// Place the tabs. Also returns the cut edges left without one.
pub fn place(
    edges: &[Edge],
    flat: &Flat,
    net: &Net,
    mode: TabMode,
    depth: f64,
) -> (Vec<Tab>, Vec<usize>) {
    let mut out: Vec<Tab> = Vec::new();
    let mut missing = Vec::new();
    if mode == TabMode::None {
        return (out, missing);
    }
    let mut taken: Vec<Vec<(Bb, Vec<P2>)>> = net
        .pieces
        .iter()
        .map(|p| {
            p.faces
                .iter()
                .zip(&p.xf)
                .flat_map(|(&f, x)| {
                    flat.tris[f].iter().map(move |t| {
                        let t: Vec<P2> = t.iter().map(|&c| x.apply(c)).collect();
                        (Bb::of(&t), t)
                    })
                })
                .collect()
        })
        .collect();
    let mut count = vec![0usize; net.pieces.len()];
    let mut order: Vec<usize> = (0..edges.len())
        .filter(|&i| !net.joined[i] && edges[i].b.is_some())
        .collect();
    order.sort_by(|&a, &b| edges[b].len.total_cmp(&edges[a].len).then(a.cmp(&b)));
    for i in order {
        let (a, Some(b)) = (edges[i].a, edges[i].b) else {
            continue;
        };
        let mut sides = [(a, b), (b, a)];
        // Share the tabs among the pieces.
        if count[net.at[b.face].0] < count[net.at[a.face].0] {
            sides.swap(0, 1);
        }
        // The largest free tab of a side, with its area.
        let free = |(s, m): (Side, Side), taken: &[Vec<(Bb, Vec<P2>)>]| {
            let x = net.xf(s.face);
            let (p, q) = flat.side(s);
            let ends = Bb::of(&[x.apply(p), x.apply(q)]);
            let zone = Bb {
                lo: [ends.lo[0] - depth, ends.lo[1] - depth],
                hi: [ends.hi[0] + depth, ends.hi[1] + depth],
            };
            let near: Vec<&(Bb, Vec<P2>)> = taken[net.at[s.face].0]
                .iter()
                .filter(|(o, _)| o.meets(&zone))
                .collect();
            shapes(flat, net, s, m, depth)
                .into_iter()
                .find(|poly| {
                    let bb = Bb::of(poly);
                    !near
                        .iter()
                        .any(|(o, t)| o.meets(&bb) && convex_overlap(poly, t, 0.05))
                })
                .map(|poly| (area2(&poly).abs(), poly, s))
        };
        let mut put = |(_, poly, s): (f64, [P2; 4], Side), taken: &mut [Vec<(Bb, Vec<P2>)>]| {
            let p = net.at[s.face].0;
            taken[p].push((Bb::of(&poly), poly.to_vec()));
            count[p] += 1;
            out.push(Tab {
                edge: i,
                side: s,
                poly,
            });
        };
        let mut done = false;
        if mode == TabMode::Double {
            for s in sides {
                if let Some(t) = free(s, &taken) {
                    put(t, &mut taken);
                    done = true;
                }
            }
        } else {
            let (x, y) = (free(sides[0], &taken), free(sides[1], &taken));
            // The other side only when it holds clearly better.
            let pick = match (x, y) {
                (Some(x), Some(y)) if y.0 > 1.3 * x.0 => Some(y),
                (x, y) => x.or(y),
            };
            if let Some(t) = pick {
                put(t, &mut taken);
                done = true;
            }
        }
        if !done {
            missing.push(i);
        }
    }
    (out, missing)
}
