//! The samples of the web page are closed and have a tab nearly everywhere.

use fm_papercraft::{Options, PaperMesh, api::prepare, build};

#[test]
fn samples_unfold() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/samples");
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let raw: PaperMesh = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let m = prepare(raw, None, false).unwrap();
        let l = build(&m, &Options::default(), None).unwrap();
        assert_eq!(l.stats.open_edges, 0, "{}", path.display());
        let tabbed: Vec<u32> = l.tabs.iter().map(|t| t.num).collect();
        for x in &l.lines {
            if let Some(n) = x.num {
                let length = (x.seg[0][0] - x.seg[1][0]).hypot(x.seg[0][1] - x.seg[1][1]);
                assert!(
                    length < 6.0 || tabbed.contains(&n),
                    "{}: seam {n}",
                    path.display()
                );
            }
        }
        n += 1;
    }
    assert!(n >= 3);
}
