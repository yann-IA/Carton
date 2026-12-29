//! Papercraft tools: a model goes flat, to files, and back.

mod common;
use common::*;
use serde_json::json;

#[test]
fn house_to_files_and_back() {
    let env = Env::new("papercraft");
    build_house(&env);
    env.call(
        "paint_faces",
        json!({"object": "house", "selector": {"all": true}, "color": "#C83020"}),
    );
    let out = env.call(
        "unfold",
        json!({"object": "house", "sheets": {"size": 150}}),
    );
    assert_eq!(out.images.len(), 1);
    assert_eq!(out.json["open_edges"], 0);
    assert!(out.json["pieces"].as_u64().unwrap() >= 1);
    let size: Vec<f64> = serde_json::from_value(out.json["size_mm"].clone()).unwrap();
    assert!((size.iter().copied().fold(0.0, f64::max) - 150.0).abs() < 0.2);

    let dir = env.engine.project_dir().to_path_buf();
    for (file, start) in [
        ("a.pdf", "%PDF"),
        ("a.stl", ""),
        ("a.obj", ""),
        ("a.eps", "%!PS"),
    ] {
        let out = env.call(
            "export_papercraft",
            json!({"object": "house", "path": file, "sheets": {"size": 60, "page": [297, 420]}}),
        );
        let path = out.json["files"][0].as_str().unwrap().to_string();
        let data = std::fs::read(&path).unwrap();
        assert!(data.starts_with(start.as_bytes()), "{file}");
    }
    env.call(
        "export_papercraft",
        json!({"object": "house", "path": "b.zip", "format": "dxf", "style": "laser"}),
    );
    assert!(std::fs::read(dir.join("b.zip")).unwrap().starts_with(b"PK"));
    env.err(
        "export_papercraft",
        json!({"object": "house", "path": "../../b.pdf"}),
    );
    env.err(
        "export_papercraft",
        json!({"object": "house", "path": "b.png"}),
    );

    let back = env.call(
        "import_model",
        json!({"object": "again", "path": "a.stl", "size": 2.0}),
    );
    assert_eq!(back.json["size"].as_array().unwrap().len(), 3);
    let v = env.call("validate_mesh", json!({"object": "again"}));
    assert_eq!(v.json["valid"], true, "{}", v.json);
    env.err(
        "import_model",
        json!({"object": "x", "path": "missing.stl"}),
    );
}
