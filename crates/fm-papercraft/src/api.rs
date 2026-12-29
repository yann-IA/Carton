//! One JSON request in, one JSON answer out: what the web page calls, through WebAssembly.
//!
//! - `{"op":"import","name","data"}` (base64) → `{"mesh"}`: raw file, welded and cleaned
//! - `{"op":"prepare","mesh","max_faces"?}` → `{"mesh","triangles"}`
//! - `{"op":"unfold","mesh","options","folds"?}` → `{"layout"}`
//! - `{"op":"export","layout","export"}` → `{"name","mime","data"}` (a zip if several files)
//!
//! Errors: `{"error":{"code","message"}}`.

use crate::export::{ExportOptions, export, zip};
use crate::layout::{Layout, Options, build};
use crate::mesh::PaperMesh;
use crate::{PaperError, Result, import, simplify};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Import {
        name: String,
        data: String,
    },
    Prepare {
        mesh: PaperMesh,
        #[serde(default)]
        max_faces: Option<usize>,
        /// Whether to merge the vertices of touching parts.
        #[serde(default)]
        weld: bool,
    },
    Unfold {
        mesh: PaperMesh,
        #[serde(default)]
        options: Options,
        #[serde(default)]
        folds: Option<Vec<[u32; 2]>>,
    },
    Export {
        layout: Box<Layout>,
        #[serde(default)]
        export: ExportOptions,
    },
}

/// Clean a mesh and bring it under `max_faces` triangles.
pub fn prepare(mut mesh: PaperMesh, max_faces: Option<usize>, weld: bool) -> Result<PaperMesh> {
    mesh.check()?;
    if weld {
        mesh.weld();
    }
    mesh.clean();
    if let Some(n) = max_faces
        && mesh.triangle_count() > n
    {
        mesh = simplify::simplify(&mesh, n.max(4));
    }
    mesh.check()?;
    Ok(mesh)
}

fn run(req: &[u8]) -> Result<Value> {
    let bad = |e: String| PaperError::new("bad_request", e);
    let req: Request = serde_json::from_slice(req).map_err(|e| bad(e.to_string()))?;
    Ok(match req {
        Request::Import { name, data } => {
            let data = STANDARD.decode(data).map_err(|e| bad(e.to_string()))?;
            json!({ "mesh": prepare(import::read(&name, &data)?, None, true)? })
        }
        Request::Prepare {
            mesh,
            max_faces,
            weld,
        } => {
            let m = prepare(mesh, max_faces, weld)?;
            json!({ "triangles": m.triangle_count(), "mesh": m })
        }
        Request::Unfold {
            mesh,
            options,
            folds,
        } => json!({ "layout": build(&mesh, &options, folds.as_deref())? }),
        Request::Export { layout, export: o } => {
            let mut files = export(&layout, &o)?;
            let f = if files.len() == 1 {
                files.remove(0)
            } else {
                crate::export::File {
                    name: format!("{}-{}.zip", crate::export::file_stem(&o.name), o.format),
                    mime: "application/zip",
                    data: zip(&files),
                }
            };
            json!({ "name": f.name, "mime": f.mime, "data": STANDARD.encode(f.data) })
        }
    })
}

pub fn handle(req: &[u8]) -> Vec<u8> {
    let v =
        run(req).unwrap_or_else(|e| json!({ "error": { "code": e.code, "message": e.message } }));
    serde_json::to_vec(&v).unwrap_or_default()
}
