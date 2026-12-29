//! The finished pattern: pieces on sheets, fold lines, tabs, numbers. Screens draw it and
//! exporters write it, so both show the same thing.
//!
//! Sheet coordinates are millimeters from the bottom left corner of the page, Y up.

use crate::geom::*;
use crate::mesh::{Edge, MAX_FACES, PaperMesh, Side};
use crate::tabs::{self, Tab};
use crate::unfold::{self, FLAT, Flat, Net, Room, STRATEGIES};
use crate::{PaperError, Result, pack};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabMode {
    /// One tab per glued edge.
    #[default]
    Single,
    /// A tab on both sides, glued to each other: stronger, for thick card.
    Double,
    /// No tabs, for tape or edge gluing. Edges stay numbered.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Largest dimension of the finished object (mm).
    pub size: f64,
    pub page_w: f64,
    pub page_h: f64,
    /// Blank border of each sheet (mm).
    pub margin: f64,
    /// Space between pieces (mm).
    pub gap: f64,
    pub tabs: TabMode,
    pub tab_depth: f64,
    /// Print on the back: lines and numbers end up inside the object.
    pub inside: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            size: 200.0,
            page_w: 210.0,
            page_h: 297.0,
            margin: 8.0,
            gap: 3.0,
            tabs: TabMode::Single,
            tab_depth: 7.0,
            inside: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Cut,
    /// Fold away from you.
    Mountain,
    /// Fold towards you.
    Valley,
    /// Inside a flat area: nothing to do.
    Flat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Text {
    pub s: String,
    pub at: P2,
    /// Radians.
    pub rot: f64,
    /// Height (mm).
    pub size: f64,
    /// The face it is written on; none on a tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<usize>,
}

/// One edge of the mesh as seen on one piece.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    pub kind: LineKind,
    /// The mesh edge (vertices), to name it in `folds`.
    pub v: [u32; 2],
    pub seg: [P2; 2],
    pub face: usize,
    pub piece: usize,
    /// The other piece, for a cut between two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mate: Option<usize>,
    /// Matching number of a glued edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabOut {
    pub piece: usize,
    /// The face it hangs from.
    pub face: usize,
    pub num: u32,
    pub poly: [P2; 4],
    /// Rotation around its base that closes the fold, as in [`FaceOut`].
    pub angle: f64,
    /// Crease at the base of the tab.
    pub fold: LineKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaceOut {
    pub piece: usize,
    pub pts: Vec<P2>,
    /// The face this one hangs from when folding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    /// Fold axis, and rotation around it (right-handed) that closes the fold.
    pub hinge: [P2; 2],
    pub angle: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PieceOut {
    pub label: Text,
    pub sheet: usize,
    /// Faces, each after its parent.
    pub faces: Vec<usize>,
    /// Which separate shell of the model it belongs to.
    pub shell: usize,
    /// Outline to cut, tabs included. More than one loop when there are holes.
    pub outline: Vec<Vec<P2>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stats {
    pub pieces: usize,
    pub sheets: usize,
    pub tabs: usize,
    /// Edges to glue.
    pub seams: usize,
    pub folds: usize,
    pub faces: usize,
    /// Length of the outlines (mm).
    pub cut_length: f64,
    pub shells: usize,
    /// Glued edges with no room for a tab.
    pub missing_tabs: usize,
    /// Edges belonging to one face only: the model is open there.
    pub open_edges: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Layout {
    pub options: Options,
    /// The model at its final size (mm). Faces too large for a sheet were cut.
    pub mesh: PaperMesh,
    /// Finished size (mm): width, height, depth.
    pub size: P3,
    pub pieces: Vec<PieceOut>,
    /// Same order as `mesh.faces`.
    pub faces: Vec<FaceOut>,
    pub tabs: Vec<TabOut>,
    pub lines: Vec<Line>,
    pub texts: Vec<Text>,
    /// The sheet of each text.
    pub text_sheets: Vec<usize>,
    /// The folded edges. Pass them back, edited, to change how the model is cut.
    pub folds: Vec<[u32; 2]>,
    pub stats: Stats,
}

fn upright(a: f64) -> f64 {
    use std::f64::consts::{FRAC_PI_2, PI};
    if a > FRAC_PI_2 + 1e-6 {
        a - PI
    } else if a <= -FRAC_PI_2 + 1e-6 {
        a + PI
    } else {
        a
    }
}

pub fn letters(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 {
            return s;
        }
        i = i / 26 - 1;
    }
}

fn check(o: &Options) -> Result<()> {
    let bad = |m: &str| Err(PaperError::new("bad_options", m));
    let all = [o.size, o.page_w, o.page_h, o.margin, o.gap, o.tab_depth];
    if all.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return bad("sizes must be positive numbers");
    }
    if !(1.0..=20_000.0).contains(&o.size) {
        return bad("the object size must be between 1 mm and 20 m");
    }
    if o.page_w > 10_000.0 || o.page_h > 10_000.0 {
        return bad("sheets are limited to 10 m");
    }
    let least = 2.0 * o.margin + 4.0 * o.tab_depth + 10.0;
    if o.page_w < least || o.page_h < least {
        return bad("the sheet is too small for these margins and tabs");
    }
    Ok(())
}

struct Attempt {
    net: Net,
    tabs: Vec<Tab>,
    missing: Vec<usize>,
}

/// A seam this long (mm) really wants a tab; shorter ones hold by their neighbors.
const LONG_SEAM: f64 = 6.0;

impl Attempt {
    fn cost(&self, edges: &[Edge]) -> usize {
        let bare: usize = self
            .missing
            .iter()
            .map(|&i| if edges[i].len > LONG_SEAM { 8 } else { 1 })
            .sum();
        self.net.pieces.len() * 6 + bare
    }

    /// The folds between the two faces of a seam that lie in the same piece.
    fn folds_between(&self, edges: &[Edge], seam: usize) -> Vec<usize> {
        let (a, Some(b)) = (edges[seam].a.face, edges[seam].b) else {
            return Vec::new();
        };
        let mut near: std::collections::HashMap<usize, Vec<(usize, usize)>> = Default::default();
        for (i, e) in edges.iter().enumerate() {
            if let Some(o) = e.b.filter(|_| self.net.joined[i]) {
                near.entry(e.a.face).or_default().push((i, o.face));
                near.entry(o.face).or_default().push((i, e.a.face));
            }
        }
        let mut from = std::collections::HashMap::from([(a, None)]);
        let mut queue = std::collections::VecDeque::from([a]);
        while let Some(f) = queue.pop_front() {
            for &(i, g) in near.get(&f).into_iter().flatten() {
                from.entry(g).or_insert_with(|| {
                    queue.push_back(g);
                    Some((i, f))
                });
            }
        }
        let mut path = Vec::new();
        let mut f = b.face;
        while let Some(Some((i, g))) = from.get(&f) {
            path.push(*i);
            f = *g;
        }
        path
    }
}

/// Unfold a clean mesh and lay it out. `folds` keeps exactly these edges folded (as far as
/// geometry allows) instead of choosing them.
pub fn build(source: &PaperMesh, o: &Options, folds: Option<&[[u32; 2]]>) -> Result<Layout> {
    check(o)?;
    source.check()?;
    let too_many = || {
        PaperError::new(
            "too_many_faces",
            format!("more than {MAX_FACES} faces: simplify the model first"),
        )
    };
    if source.faces.len() > MAX_FACES {
        return Err(too_many());
    }
    let mut mesh = source.clone();
    let (lo, hi) = mesh.bounds();
    let dims = sub(hi, lo);
    let largest = dims.iter().copied().fold(0.0, f64::max);
    if largest <= 0.0 {
        return Err(PaperError::new("empty", "the model has no size"));
    }
    let k = o.size / largest;
    let mid = [(lo[0] + hi[0]) / 2.0, lo[1], (lo[2] + hi[2]) / 2.0];
    for v in &mut mesh.verts {
        *v = mul(sub(*v, mid), k);
    }

    let (w, h) = (o.page_w - 2.0 * o.margin, o.page_h - 2.0 * o.margin);
    let reach = if o.tabs == TabMode::None {
        0.0
    } else {
        2.0 * o.tab_depth
    };
    let room = Room {
        w: w - reach,
        h: h - reach,
    };
    let mut f = 0;
    while f < mesh.faces.len() {
        if room.fits(&hull(&flatten(&mesh.points(f)))) {
            f += 1;
        } else if mesh.faces.len() >= MAX_FACES {
            return Err(too_many());
        } else {
            let before = mesh.faces.len();
            mesh.split_face(f);
            if mesh.faces.len() == before {
                f += 1;
            }
        }
    }

    let edges = mesh.edges();
    let flat = Flat::new(&mesh);
    let allowed: Option<HashSet<[u32; 2]>> =
        folds.map(|f| f.iter().map(|e| [e[0].min(e[1]), e[0].max(e[1])]).collect());
    let tries = match (&allowed, mesh.faces.len()) {
        (Some(_), _) => 1,
        (_, n) if n > 2500 => 2,
        _ => STRATEGIES.len(),
    };
    let attempt = |st, allowed: Option<&HashSet<[u32; 2]>>| {
        let net = unfold::unfold(&mesh, &edges, &flat, room, st, allowed);
        let (tabs, missing) = tabs::place(&edges, &flat, &net, o.tabs, o.tab_depth);
        Attempt { net, tabs, missing }
    };
    let best = STRATEGIES[..tries]
        .iter()
        .map(|&st| attempt(st, allowed.as_ref()))
        .min_by_key(|a| a.cost(&edges));
    let Some(mut best) = best else {
        return Err(PaperError::new("empty", "the model has no faces"));
    };
    // Where a long seam has no room for a tab, detach a part of the piece to make some.
    // Patterns edited by hand are left as they are.
    let mut trials = if allowed.is_some() {
        0
    } else {
        40_000 / mesh.faces.len()
    };
    let mut hopeless = HashSet::new();
    while let Some(&seam) = best
        .missing
        .iter()
        .find(|&&i| edges[i].len > LONG_SEAM && !hopeless.contains(&i))
    {
        let path = best.folds_between(&edges, seam);
        let mut better: Option<Attempt> = None;
        for &cut in path.iter().step_by(1 + path.len() / 12) {
            if trials == 0 {
                break;
            }
            trials -= 1;
            let folds: HashSet<[u32; 2]> = (0..edges.len())
                .filter(|&i| best.net.joined[i] && i != cut)
                .map(|i| edges[i].v)
                .collect();
            let a = attempt(STRATEGIES[0], Some(&folds));
            if a.cost(&edges) < better.as_ref().unwrap_or(&best).cost(&edges) {
                better = Some(a);
            }
        }
        match better {
            Some(a) => best = a,
            None => {
                hopeless.insert(seam);
            }
        }
    }
    let Attempt { net, tabs, missing } = best;
    Ok(draw(
        mesh,
        o,
        &edges,
        &flat,
        net,
        tabs,
        missing.len(),
        [w, h],
    ))
}

fn draw(
    mesh: PaperMesh,
    o: &Options,
    edges: &[Edge],
    flat: &Flat,
    net: Net,
    tabs: Vec<Tab>,
    missing: usize,
    usable: P2,
) -> Layout {
    let side_sign = if o.inside { -1.0 } else { 1.0 };
    let flip = |p: P2| [p[0] * side_sign, p[1]];
    let mut shapes: Vec<pack::Shape> = net
        .pieces
        .iter()
        .map(|p| {
            p.faces
                .iter()
                .zip(&p.xf)
                .map(|(&f, x)| flat.pts[f].iter().map(|&c| flip(x.apply(c))).collect())
                .collect()
        })
        .collect();
    for t in &tabs {
        shapes[net.at[t.side.face].0].push(t.poly.iter().map(|&c| flip(c)).collect());
    }
    let places = pack::pack(&shapes, usable[0], usable[1], o.gap);
    let put = |piece: usize, p: P2| {
        let q = places[piece].xf.apply(flip(p));
        [q[0] + o.margin, q[1] + o.margin]
    };

    // Name pieces in reading order: sheet by sheet, from the top left.
    let corner: Vec<P2> = shapes
        .iter()
        .zip(&places)
        .map(|(s, pl)| {
            let q: Vec<P2> = s.iter().flatten().map(|&c| pl.xf.apply(c)).collect();
            let b = Bb::of(&q);
            [b.lo[0], b.hi[1]]
        })
        .collect();
    let mut order: Vec<usize> = (0..net.pieces.len()).collect();
    order.sort_by(|&a, &b| {
        let row = |i: usize| (corner[i][1] / 25.0).round();
        places[a]
            .sheet
            .cmp(&places[b].sheet)
            .then(row(b).total_cmp(&row(a)))
            .then(corner[a][0].total_cmp(&corner[b][0]))
            .then(a.cmp(&b))
    });
    let mut rank = vec![0; order.len()];
    for (r, &p) in order.iter().enumerate() {
        rank[p] = r;
    }

    let mut use_of: Vec<Vec<(usize, Option<Side>)>> = mesh
        .faces
        .iter()
        .map(|f| vec![(usize::MAX, None); f.v.len()])
        .collect();
    for (i, e) in edges.iter().enumerate() {
        use_of[e.a.face][e.a.i] = (i, e.b);
        if let Some(b) = e.b {
            use_of[b.face][b.i] = (i, Some(e.a));
        }
    }

    // Fold trees, from the largest face of each piece.
    let area = |f: usize| area2(&flat.pts[f]).abs();
    let mut faces: Vec<FaceOut> = (0..mesh.faces.len())
        .map(|f| {
            let p = net.at[f].0;
            FaceOut {
                piece: rank[p],
                pts: flat.pts[f]
                    .iter()
                    .map(|&c| put(p, net.xf(f).apply(c)))
                    .collect(),
                parent: None,
                hinge: [[0.0; 2]; 2],
                angle: 0.0,
            }
        })
        .collect();
    let mut trees: Vec<Vec<usize>> = Vec::new();
    for &p in &order {
        let root = net.pieces[p]
            .faces
            .iter()
            .copied()
            .max_by(|&a, &b| area(a).total_cmp(&area(b)).then(b.cmp(&a)))
            .unwrap_or(0);
        let mut seen = HashSet::from([root]);
        let mut list = vec![root];
        let mut k = 0;
        while k < list.len() {
            let f = list[k];
            k += 1;
            for (i, &(e, to)) in use_of[f].iter().enumerate() {
                let Some(to) = to else { continue };
                if net.joined[e] && seen.insert(to.face) {
                    let n = faces[f].pts.len();
                    let hinge = [faces[f].pts[i], faces[f].pts[(i + 1) % n]];
                    let g = &mut faces[to.face];
                    g.parent = Some(f);
                    g.hinge = hinge;
                    g.angle = edges[e].angle;
                    list.push(to.face);
                }
            }
        }
        trees.push(list);
    }

    // Numbers follow the pieces, so that neighbors on the sheet get close numbers.
    let mut num = vec![0u32; edges.len()];
    let mut next = 0;
    for f in trees.iter().flatten() {
        for &(e, b) in &use_of[*f] {
            if e != usize::MAX && b.is_some() && !net.joined[e] && num[e] == 0 {
                next += 1;
                num[e] = next;
            }
        }
    }

    let fold_kind = |angle: f64| {
        if angle.abs() < FLAT {
            LineKind::Flat
        } else if (angle > 0.0) != o.inside {
            LineKind::Mountain
        } else {
            LineKind::Valley
        }
    };
    let mut lines = Vec::new();
    let mut texts = Vec::new();
    let mut text_sheets = Vec::new();
    let mut folds = Vec::new();
    let mut stats = Stats {
        pieces: order.len(),
        sheets: places.iter().map(|p| p.sheet + 1).max().unwrap_or(0),
        tabs: tabs.len(),
        faces: mesh.faces.len(),
        missing_tabs: missing,
        ..Default::default()
    };
    let mut tab_at: std::collections::HashMap<(usize, usize), &Tab> = Default::default();
    for t in &tabs {
        tab_at.insert((t.side.face, t.side.i), t);
    }
    let mut write = |s: String, at: P2, rot: f64, size: f64, sheet: usize, face: Option<usize>| {
        texts.push(Text {
            s,
            at,
            rot: upright(rot),
            size,
            face,
        });
        text_sheets.push(sheet);
    };
    for (i, e) in edges.iter().enumerate() {
        let sides: Vec<(Side, Option<Side>)> = match e.b {
            Some(b) if !net.joined[i] => vec![(e.a, Some(b)), (b, Some(e.a))],
            _ => vec![(e.a, e.b)],
        };
        if net.joined[i] {
            folds.push(e.v);
            if e.angle.abs() >= FLAT {
                stats.folds += 1;
            }
        } else if e.b.is_some() {
            stats.seams += 1;
        } else {
            stats.open_edges += 1;
        }
        for (s, mate) in sides {
            let p = &faces[s.face].pts;
            let seg = [p[s.i], p[(s.i + 1) % p.len()]];
            let cut = !net.joined[i];
            lines.push(Line {
                kind: if cut {
                    LineKind::Cut
                } else {
                    fold_kind(e.angle)
                },
                v: e.v,
                seg,
                face: s.face,
                piece: faces[s.face].piece,
                mate: mate.filter(|_| cut).map(|m| faces[m.face].piece),
                num: (cut && num[i] > 0).then_some(num[i]),
            });
            if !cut || num[i] == 0 {
                continue;
            }
            // The number, just inside the edge.
            let d = sub2(seg[1], seg[0]);
            let l = d[0].hypot(d[1]).max(1e-9);
            let inward = [-d[1] / l * side_sign, d[0] / l * side_sign];
            let deep = p
                .iter()
                .map(|c| (c[0] - seg[0][0]) * inward[0] + (c[1] - seg[0][1]) * inward[1])
                .fold(0.0, f64::max);
            let label = num[i].to_string();
            let wide = crate::stroke::width(&label, 1.0);
            let size = 2.6f64.min(l * 0.5 / wide).min(deep * 0.3);
            if size >= 0.7 {
                let m = lerp2(seg[0], seg[1], 0.5);
                let at = [
                    m[0] + inward[0] * size * 0.95,
                    m[1] + inward[1] * size * 0.95,
                ];
                let sheet = places[net.at[s.face].0].sheet;
                write(label, at, d[1].atan2(d[0]), size, sheet, Some(s.face));
            }
        }
    }

    let tabs_out: Vec<TabOut> = tabs
        .iter()
        .map(|t| {
            let p = net.at[t.side.face].0;
            let poly = t.poly.map(|c| put(p, c));
            let label = num[t.edge].to_string();
            let depth = seg_dist(poly[1], poly[0], poly[3]);
            let base = lerp2(poly[0], poly[3], 0.5);
            let tip = lerp2(poly[1], poly[2], 0.5);
            let mean = (dist2(poly[0], poly[3]) + dist2(poly[1], poly[2])) / 2.0;
            let size = 3.2f64
                .min(depth * 0.62)
                .min(mean * 0.8 / crate::stroke::width(&label, 1.0));
            let d = sub2(poly[3], poly[0]);
            write(
                label,
                lerp2(base, tip, 0.5),
                d[1].atan2(d[0]),
                size.max(0.7),
                places[p].sheet,
                None,
            );
            TabOut {
                piece: rank[p],
                face: t.side.face,
                num: num[t.edge],
                poly,
                angle: edges[t.edge].angle,
                fold: fold_kind(edges[t.edge].angle),
            }
        })
        .collect();

    let (shell, shells) = mesh.shells();
    stats.shells = shells;
    let pieces: Vec<PieceOut> = order
        .iter()
        .zip(trees)
        .enumerate()
        .map(|(r, (&p, tree))| {
            // The name goes in the middle of the largest triangle.
            let (mut at, mut most, mut on) = ([0.0; 2], -1.0, None);
            for &f in &tree {
                for t in &flat.tris[f] {
                    let a = orient(t[0], t[1], t[2]).abs();
                    if a > most {
                        most = a;
                        on = Some(f);
                        let c = [0, 1].map(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0);
                        at = put(p, net.xf(f).apply(c));
                    }
                }
            }
            let outline = outline(&tree, &use_of, &net, &faces, &tab_at, |c| put(p, c));
            for l in &outline {
                stats.cut_length += (0..l.len())
                    .map(|i| dist2(l[i], l[(i + 1) % l.len()]))
                    .sum::<f64>();
            }
            PieceOut {
                label: Text {
                    s: letters(r),
                    at,
                    rot: 0.0,
                    size: (most.max(0.0).sqrt() * 0.16).clamp(1.2, 7.0),
                    face: on,
                },
                sheet: places[p].sheet,
                shell: tree.first().map_or(0, |&f| shell[f]),
                faces: tree,
                outline,
            }
        })
        .collect();

    let (lo, hi) = mesh.bounds();
    Layout {
        options: o.clone(),
        size: sub(hi, lo),
        mesh,
        pieces,
        faces,
        tabs: tabs_out,
        lines,
        texts,
        text_sheets,
        folds,
        stats,
    }
}

/// Walk around a piece, going out around each tab.
fn outline(
    tree: &[usize],
    use_of: &[Vec<(usize, Option<Side>)>],
    net: &Net,
    faces: &[FaceOut],
    tab_at: &std::collections::HashMap<(usize, usize), &Tab>,
    put: impl Fn(P2) -> P2,
) -> Vec<Vec<P2>> {
    let is_cut = |s: (usize, usize)| {
        let e = use_of[s.0][s.1].0;
        e == usize::MAX || !net.joined[e]
    };
    let mut done = HashSet::new();
    let mut loops = Vec::new();
    for &f in tree {
        for i in 0..use_of[f].len() {
            if !is_cut((f, i)) || done.contains(&(f, i)) {
                continue;
            }
            let mut pts: Vec<P2> = Vec::new();
            let mut s = (f, i);
            while done.insert(s) {
                pts.push(faces[s.0].pts[s.1]);
                if let Some(t) = tab_at.get(&s) {
                    pts.push(put(t.poly[1]));
                    pts.push(put(t.poly[2]));
                }
                s.1 = (s.1 + 1) % use_of[s.0].len();
                // Cross the folds met at this corner.
                for _ in 0..10_000 {
                    if is_cut(s) {
                        break;
                    }
                    let Some(m) = use_of[s.0][s.1].1 else { break };
                    s = (m.face, (m.i + 1) % use_of[m.face].len());
                }
            }
            loops.push(pts);
        }
    }
    loops
}
