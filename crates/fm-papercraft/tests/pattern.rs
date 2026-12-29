//! What makes a pattern buildable: folding it gives the model back, nothing overlaps,
//! everything is on the sheet, and both sides of a seam carry the same number.

use fm_papercraft::api::prepare;
use fm_papercraft::export::{ExportOptions, export, zip};
use fm_papercraft::geom::*;
use fm_papercraft::layout::LineKind;
use fm_papercraft::{Layout, Options, PaperFace, PaperMesh, TabMode, build, import};

fn grid(nu: usize, nv: usize, f: impl Fn(f64, f64) -> P3) -> PaperMesh {
    let mut m = PaperMesh::default();
    for i in 0..nu {
        for j in 0..nv {
            m.verts.push(f(i as f64 / nu as f64, j as f64 / nv as f64));
        }
    }
    let at = |i: usize, j: usize| ((i % nu) * nv + j % nv) as u32;
    for i in 0..nu {
        for j in 0..nv {
            m.faces.push(PaperFace {
                v: vec![at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                c: Some([200, 90, 40]),
            });
        }
    }
    prepare(m, None, false).unwrap()
}

fn torus(nu: usize, nv: usize) -> PaperMesh {
    let tau = std::f64::consts::TAU;
    grid(nu, nv, |u, v| {
        let r = 3.0 + (v * tau).cos();
        [r * (u * tau).cos(), (v * tau).sin(), r * (u * tau).sin()]
    })
}

/// A prism over an outline.
fn prism(p: &[P2], h: f64) -> PaperMesh {
    let n = p.len() as u32;
    let mut m = PaperMesh::default();
    for y in [0.0, h] {
        m.verts.extend(p.iter().map(|q| [q[0], y, -q[1]]));
    }
    let mut add = |v: Vec<u32>| m.faces.push(PaperFace { v, c: None });
    add((0..n).rev().collect());
    add((n..2 * n).collect());
    for i in 0..n {
        let j = (i + 1) % n;
        add(vec![i, j, n + j, n + i]);
    }
    prepare(m, None, false).unwrap()
}

fn cube() -> PaperMesh {
    prism(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]], 1.0)
}

fn shape_l() -> PaperMesh {
    prism(
        &[[0., 0.], [2., 0.], [2., 1.], [1., 1.], [1., 3.], [0., 3.]],
        1.0,
    )
}

fn rotate(p: P3, a: P3, axis: P3, angle: f64) -> P3 {
    let v = sub(p, a);
    let (s, c) = angle.sin_cos();
    let r = add(
        add(mul(v, c), mul(cross(axis, v), s)),
        mul(axis, dot(axis, v) * (1.0 - c)),
    );
    add(a, r)
}

/// Fold a piece on the table, as a person would, and compare distances with the model.
fn check_folding(l: &Layout) {
    for p in &l.pieces {
        let mut flat: Vec<P3> = Vec::new();
        let mut model: Vec<P3> = Vec::new();
        for &f in &p.faces {
            let mut pts: Vec<P3> = l.faces[f].pts.iter().map(|q| [q[0], q[1], 0.0]).collect();
            let mut k = Some(f);
            while let Some(i) = k {
                let x = &l.faces[i];
                if x.parent.is_some() {
                    let [a, b] = x.hinge.map(|q| [q[0], q[1], 0.0]);
                    let axis = norm(sub(b, a));
                    for q in &mut pts {
                        *q = rotate(*q, a, axis, x.angle);
                    }
                }
                k = x.parent;
            }
            flat.extend(pts);
            model.extend(l.mesh.points(f));
        }
        for i in (0..flat.len()).step_by(1 + flat.len() / 60) {
            for j in 0..flat.len() {
                let (a, b) = (len(sub(flat[i], flat[j])), len(sub(model[i], model[j])));
                assert!((a - b).abs() < 0.05, "piece folds wrong: {a} != {b}");
            }
        }
    }
}

fn check(l: &Layout) {
    check_folding(l);
    let o = &l.options;
    assert_eq!(
        l.pieces.iter().map(|p| p.faces.len()).sum::<usize>(),
        l.mesh.faces.len()
    );
    // (sheet, piece, triangle)
    let mut tris: Vec<(usize, usize, Vec<P2>)> = Vec::new();
    for f in &l.faces {
        let mut p = f.pts.clone();
        if area2(&p) < 0.0 {
            p.reverse();
        }
        for t in triangulate(&p) {
            tris.push((l.pieces[f.piece].sheet, f.piece, t.map(|i| p[i]).to_vec()));
        }
    }
    for t in &l.tabs {
        tris.push((l.pieces[t.piece].sheet, t.piece, t.poly.to_vec()));
    }
    for (i, a) in tris.iter().enumerate() {
        for q in &a.2 {
            assert!(q[0] > o.margin - 0.01 && q[0] < o.page_w - o.margin + 0.01);
            assert!(q[1] > o.margin - 0.01 && q[1] < o.page_h - o.margin + 0.01);
        }
        for b in &tris[..i] {
            if a.0 == b.0 {
                assert!(!convex_overlap(&a.2, &b.2, 0.06), "overlap on a sheet");
            }
        }
    }
    let covered: f64 = tris.iter().map(|t| area2(&t.2).abs()).sum();
    let outlined: f64 = l
        .pieces
        .iter()
        .map(|p| p.outline.iter().map(|q| area2(q)).sum::<f64>().abs())
        .sum();
    assert!(
        (covered - outlined).abs() < covered * 1e-3,
        "outline {outlined} != faces and tabs {covered}"
    );
    let mut nums = std::collections::BTreeMap::new();
    for x in l.lines.iter().filter(|x| x.kind == LineKind::Cut) {
        if let Some(n) = x.num {
            *nums.entry(n).or_insert(0) += 1;
        }
    }
    assert!(nums.values().all(|&c| c == 2));
    assert_eq!(nums.len(), l.stats.seams);
}

#[test]
fn cube_is_one_cross() {
    let l = build(&cube(), &Options::default(), None).unwrap();
    check(&l);
    // 200 mm sides do not fit together on A4.
    assert!(l.stats.pieces > 1);
    let l = build(
        &cube(),
        &Options {
            size: 40.0,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    check(&l);
    assert_eq!(
        (l.stats.pieces, l.stats.folds, l.stats.seams, l.stats.tabs),
        (1, 5, 7, 7)
    );
}

#[test]
fn shapes_and_options() {
    for (i, m) in [cube(), shape_l(), torus(12, 8), torus(20, 10)]
        .iter()
        .enumerate()
    {
        for inside in [false, true] {
            for tabs in [TabMode::Single, TabMode::Double, TabMode::None] {
                for size in [60.0, 180.0] {
                    let o = Options {
                        size,
                        tabs,
                        inside,
                        ..Default::default()
                    };
                    let l = build(m, &o, None).unwrap();
                    check(&l);
                    assert_eq!(l.stats.open_edges, 0, "shape {i} is closed");
                    if tabs == TabMode::Single && size > 100.0 {
                        assert!(
                            l.stats.missing_tabs <= 1 + l.stats.seams / 20,
                            "shape {i}, {size} mm: {} of {} seams without a tab",
                            l.stats.missing_tabs,
                            l.stats.seams
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn faces_larger_than_a_sheet_are_cut() {
    let o = Options {
        size: 900.0,
        ..Default::default()
    };
    for m in [cube(), shape_l()] {
        let l = build(&m, &o, None).unwrap();
        check(&l);
        assert!(l.mesh.faces.len() > m.faces.len());
        assert_eq!(l.stats.open_edges, 0);
    }
}

#[test]
fn cutting_and_joining_by_hand() {
    let o = Options {
        size: 40.0,
        ..Default::default()
    };
    let l = build(&cube(), &o, None).unwrap();
    let mut folds = l.folds.clone();
    let gone = folds.remove(2);
    let cut = build(&cube(), &o, Some(&folds)).unwrap();
    check(&cut);
    assert_eq!(cut.stats.pieces, 2);
    assert!(!cut.folds.contains(&gone));
    folds.push(gone);
    let back = build(&cube(), &o, Some(&folds)).unwrap();
    assert_eq!(back.stats.pieces, 1);
    let t = torus(20, 10);
    let a = build(&t, &o, None).unwrap();
    let b = build(&t, &o, Some(&a.folds)).unwrap();
    assert_eq!(
        a.folds, b.folds,
        "asking for the same folds changes nothing"
    );
}

#[test]
fn simplify_keeps_the_surface_closed() {
    let t = torus(48, 24);
    for target in [600, 200, 80] {
        let s = prepare(t.clone(), Some(target), false).unwrap();
        assert!(s.triangle_count() <= target, "{}", s.triangle_count());
        let (a, b) = (s.bounds(), t.bounds());
        for k in 0..3 {
            assert!((a.0[k] - b.0[k]).abs() < 0.5 && (a.1[k] - b.1[k]).abs() < 0.5);
        }
        let l = build(&s, &Options::default(), None).unwrap();
        check(&l);
        assert_eq!(l.stats.open_edges, 0);
    }
}

#[test]
fn files_read_back() {
    let l = build(&shape_l(), &Options::default(), None).unwrap();
    let get = |format: &str| {
        export(
            &l,
            &ExportOptions {
                format: format.into(),
                name: "L à plat".into(),
                ..Default::default()
            },
        )
        .unwrap()
    };
    for f in ["obj", "stl"] {
        let file = get(f).remove(0);
        assert_eq!(file.name, format!("L-à-plat.{f}"));
        let m = prepare(import::read(&file.name, &file.data).unwrap(), None, true).unwrap();
        let (lo, hi) = m.bounds();
        for k in 0..3 {
            assert!((hi[k] - lo[k] - l.size[k]).abs() < 0.01, "{f}");
        }
        assert_eq!(m.edges().iter().filter(|e| e.b.is_none()).count(), 0);
    }
    for f in ["svg", "eps", "dxf"] {
        assert_eq!(get(f).len(), l.stats.sheets);
    }
    assert!(get("pdf")[0].data.starts_with(b"%PDF"));
    assert!(zip(&get("svg")).starts_with(b"PK"));
    assert!(import::read("x.glb", b"glTF").is_err());
    assert!(import::read("x.stl", &[0; 90]).is_err());
}
