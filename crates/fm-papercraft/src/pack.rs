//! Nesting pieces on sheets by their real outline: each piece is drawn on a fine grid and
//! goes to the first free spot, in four orientations.

use crate::geom::*;

/// A piece to place, as the polygons it covers.
pub type Shape = Vec<Vec<P2>>;

#[derive(Debug, Clone, Copy)]
pub struct Placement {
    pub sheet: usize,
    pub xf: Xf,
}

struct Mask {
    rows: Vec<Vec<u64>>,
    /// Cells before the box of the piece, left and below.
    pad: usize,
}

fn mask(shape: &[Vec<P2>], bb: &Bb, cell: f64, grow: f64) -> Mask {
    let pad = (grow / cell).ceil() as usize + 1;
    let size = |k: usize| ((bb.hi[k] - bb.lo[k]) / cell).ceil() as usize + 2 * pad;
    let (w, h) = (size(0), size(1));
    let mut rows = vec![vec![0u64; w / 64 + 1]; h];
    // A cell is covered when its center comes within reach of the shape.
    let reach = grow + cell * 0.71;
    let center = |c: usize, k: usize| bb.lo[k] + (c as f64 + 0.5 - pad as f64) * cell;
    for poly in shape {
        let b = Bb::of(poly);
        let range = |k: usize, n: usize| {
            let lo = ((b.lo[k] - reach - bb.lo[k]) / cell + pad as f64)
                .floor()
                .max(0.0) as usize;
            let hi = ((b.hi[k] + reach - bb.lo[k]) / cell + pad as f64)
                .ceil()
                .max(0.0) as usize;
            lo..hi.min(n)
        };
        for y in range(1, h) {
            for x in range(0, w) {
                if rows[y][x / 64] >> (x % 64) & 1 == 1 {
                    continue;
                }
                let p = [center(x, 0), center(y, 1)];
                if in_polygon(p, poly)
                    || (0..poly.len())
                        .any(|i| seg_dist(p, poly[i], poly[(i + 1) % poly.len()]) <= reach)
                {
                    rows[y][x / 64] |= 1 << (x % 64);
                }
            }
        }
    }
    Mask { rows, pad }
}

struct Sheet {
    rows: Vec<Vec<u64>>,
}

impl Sheet {
    fn hits(&self, m: &Mask, x: i64, y: i64) -> bool {
        m.rows.iter().enumerate().any(|(r, bits)| {
            let yy = y + r as i64;
            if yy < 0 || yy >= self.rows.len() as i64 {
                return false;
            }
            let row = &self.rows[yy as usize];
            shifted(bits, x).any(|(i, b)| row.get(i).is_some_and(|w| w & b != 0))
        })
    }
    fn mark(&mut self, m: &Mask, x: i64, y: i64) {
        for (r, bits) in m.rows.iter().enumerate() {
            let yy = y + r as i64;
            if yy >= 0
                && let Some(row) = self.rows.get_mut(yy as usize)
            {
                for (i, b) in shifted(bits, x) {
                    if let Some(w) = row.get_mut(i) {
                        *w |= b;
                    }
                }
            }
        }
    }
}

/// The words of `bits` moved by `x` cells, with their index.
fn shifted(bits: &[u64], x: i64) -> impl Iterator<Item = (usize, u64)> + '_ {
    let (word, bit) = (x.div_euclid(64), x.rem_euclid(64) as u32);
    bits.iter().enumerate().flat_map(move |(i, &b)| {
        let at = word + i as i64;
        let low = (at >= 0).then_some((at as usize, b << bit));
        let high = (bit > 0 && at + 1 >= 0).then(|| ((at + 1) as usize, b >> (64 - bit)));
        low.into_iter().chain(high).filter(|&(_, b)| b != 0)
    })
}

fn turned(shape: &Shape, r: &Xf) -> (Shape, Bb) {
    let s: Shape = shape
        .iter()
        .map(|p| p.iter().map(|&c| r.apply(c)).collect())
        .collect();
    let b = Bb::of(s.iter().flatten());
    (s, b)
}

/// Place every shape on sheets of `w` × `h` mm, `gap` mm apart.
pub fn pack(shapes: &[Shape], w: f64, h: f64, gap: f64) -> Vec<Placement> {
    let cell = (w.max(h) / 260.0).max(0.5);
    let (cols, rows) = ((w / cell).floor() as i64, (h / cell).floor() as i64);
    let mut out = vec![
        Placement {
            sheet: 0,
            xf: Xf::ID
        };
        shapes.len()
    ];
    let mut order: Vec<usize> = (0..shapes.len()).collect();
    let area: Vec<f64> = shapes
        .iter()
        .map(|s| s.iter().map(|p| area2(p).abs()).sum())
        .collect();
    order.sort_by(|&a, &b| area[b].total_cmp(&area[a]).then(a.cmp(&b)));
    let mut sheets: Vec<Sheet> = Vec::new();
    for i in order {
        // Lay the piece along the tightest box that fits, then turn it by quarters.
        let pts: Vec<P2> = shapes[i].iter().flatten().copied().collect();
        let base = hull_boxes(&hull(&pts))
            .into_iter()
            .filter(|&(_, _, a, b)| (a <= w && b <= h) || (b <= w && a <= h))
            .min_by(|a, b| (a.2 * a.3).total_cmp(&(b.2 * b.3)))
            .map_or(Xf::ID, |(c, s, _, _)| Xf {
                c,
                s,
                t: [0.0, 0.0],
            });
        let turns: Vec<(Xf, Bb, Mask, i64, i64)> = (0..4)
            .filter_map(|q| {
                let (c, s) = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][q];
                let r = Xf {
                    c,
                    s,
                    t: [0.0, 0.0],
                }
                .after(&base);
                let (s, b) = turned(&shapes[i], &r);
                let (bw, bh) = (b.hi[0] - b.lo[0], b.hi[1] - b.lo[1]);
                (bw <= w + 1e-6 && bh <= h + 1e-6).then(|| {
                    let m = mask(&s, &b, cell, gap / 2.0);
                    let nx = ((w - bw).max(0.0) / cell).floor() as i64;
                    let ny = ((h - bh).max(0.0) / cell).floor() as i64;
                    (r, b, m, nx, ny)
                })
            })
            .collect();
        let mut n = 0;
        let (r, b, m, x, y) = loop {
            if n == sheets.len() {
                sheets.push(Sheet {
                    rows: vec![vec![0; cols as usize / 64 + 2]; rows as usize + 1],
                });
            }
            let mut best: Option<(i64, usize, i64, i64)> = None;
            for (t, (_, b, m, nx, ny)) in turns.iter().enumerate() {
                let pad = m.pad as i64;
                let top = ((b.hi[1] - b.lo[1]) / cell).ceil() as i64;
                'rows: for y in 0..=*ny {
                    // Lowest top edge first: rows fill up before the sheet grows.
                    if best.is_some_and(|b| b.0 <= (y + top) * 10_000) {
                        break;
                    }
                    for x in 0..=*nx {
                        if !sheets[n].hits(m, x - pad, y - pad) {
                            best = Some(((y + top) * 10_000 + x, t, x, y));
                            break 'rows;
                        }
                    }
                }
            }
            if let Some((_, t, x, y)) = best {
                let (r, b, m, _, _) = &turns[t];
                break (*r, *b, m, x, y);
            }
            if turns.is_empty() {
                // Larger than a sheet: the caller never lets it happen, but do not hang.
                let (_, b) = turned(&shapes[i], &base);
                out[i] = Placement {
                    sheet: n,
                    xf: Xf {
                        t: [-b.lo[0], -b.lo[1]],
                        ..base
                    },
                };
                break (base, b, &EMPTY, i64::MIN, 0);
            }
            n += 1;
        };
        if x == i64::MIN {
            continue;
        }
        sheets[n].mark(m, x - m.pad as i64, y - m.pad as i64);
        out[i] = Placement {
            sheet: n,
            xf: Xf {
                t: [x as f64 * cell - b.lo[0], y as f64 * cell - b.lo[1]],
                ..r
            },
        };
    }
    out
}

static EMPTY: Mask = Mask {
    rows: Vec::new(),
    pad: 0,
};
