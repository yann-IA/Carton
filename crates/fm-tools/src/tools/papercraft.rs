//! Papercraft: open a model, lay it flat with numbered glue tabs, export the sheets.

use super::export::{resolve_output, write_atomic};
use super::preview::{encode_query, open_browser};
use crate::context::ToolContext;
use crate::output::ToolOutput;
use crate::registry::{Scope, ToolKind, ToolSpec};
use fm_core::mesh::Face;
use fm_core::{ToolError, ToolResult};
use fm_papercraft::export::{ExportOptions, Style, export, zip};
use fm_papercraft::layout::{Layout, LineKind, Options, TabMode, build};
use fm_papercraft::mesh::{PaperFace, PaperMesh};
use fm_papercraft::{PaperError, api, import, stroke};
use fm_render::canvas::{Canvas, line};
use fm_scene::Object;
use fm_scene::paint::Rgba;
use glam::Vec3;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

/// Files larger than this are refused.
const MAX_FILE: u64 = 64 << 20;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportParams {
    /// Name of the object to create.
    pub object: String,
    /// File to read: .obj, .stl or .glb. Relative paths are resolved against the project directory.
    pub path: String,
    /// Reduce the model to at most this many triangles (100-300 is comfortable to glue).
    #[serde(default)]
    pub max_faces: Option<usize>,
    /// Size of the largest dimension in meters (default: as in the file).
    #[serde(default)]
    pub size: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TabsParam {
    /// One tab per glued edge.
    #[default]
    Single,
    /// A tab on both sides.
    Double,
    None,
}

/// The sheets. Lengths are in millimeters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetParams {
    /// Largest dimension of the assembled model in mm (default 200).
    #[serde(default)]
    pub size: Option<f64>,
    /// Sheet or machine bed [width, height] in mm (default A4: [210, 297]).
    #[serde(default)]
    pub page: Option<[f64; 2]>,
    /// Unprintable border in mm (default 8).
    #[serde(default)]
    pub margin: Option<f64>,
    /// Glue tabs (default single).
    #[serde(default)]
    pub tabs: TabsParam,
    /// Depth of the tabs in mm (default 7).
    #[serde(default)]
    pub tab_depth: Option<f64>,
    /// Mirror the pattern, so that lines and numbers end up inside the model (default false).
    #[serde(default)]
    pub inside: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnfoldParams {
    pub object: String,
    /// Sheet size, model size and glue tabs.
    #[serde(default)]
    pub sheets: SheetParams,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StyleParam {
    /// Dashed folds, for a printer.
    #[default]
    Print,
    /// One color per operation, for a laser cutter: red cut, blue mountain fold, green valley fold, black engraving.
    Laser,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPaperParams {
    pub object: String,
    /// Output path. Its extension sets the format: .pdf, .svg, .eps or .dxf for the flat pattern, .obj or .stl for the
    /// model in volume, .zip with `format` for one file per sheet.
    pub path: String,
    /// Format of the files in a .zip: "svg", "eps" or "dxf".
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub sheets: SheetParams,
    #[serde(default)]
    pub style: StyleParam,
    /// Print the paint colors (default true). With false, only the outlines, folds and numbers: a version to color by hand.
    #[serde(default)]
    pub colors: Option<bool>,
    /// Write the matching numbers and the piece names (default true).
    #[serde(default)]
    pub numbers: Option<bool>,
    /// Allow writing outside the project directory (default false).
    #[serde(default)]
    pub allow_outside_project: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppParams {
    pub object: String,
    /// Open the page in the default web browser (default true). With false, only the URL is returned.
    #[serde(default)]
    pub open: Option<bool>,
}

pub fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "import_model",
            "papercraft",
            ToolKind::Mutate,
            Scope::Object,
            "Create an object from a 3D file (.obj, .stl or .glb), with its flat colors, reduced to `max_faces` triangles. \
Example: import_model {\"object\":\"fox\",\"path\":\"fox.stl\",\"max_faces\":200}",
            import_model,
        ),
        ToolSpec::new(
            "unfold",
            "papercraft",
            ToolKind::Read,
            Scope::Object,
            "Lay an object flat for papercraft: pieces placed on sheets, with folds, cuts and numbered glue tabs (edges with the \
same number are glued together). Returns the counts and a picture of the sheets. Pieces too large for the sheet are split. \
Parts that go through each other are unfolded one by one: build one closed skin when the model should hold together. \
Example: unfold {\"object\":\"fox\",\"sheets\":{\"size\":250,\"page\":[297,420]}}",
            unfold,
        ),
        ToolSpec::new(
            "export_papercraft",
            "papercraft",
            ToolKind::Read,
            Scope::Object,
            "Write the flat pattern (.pdf with all sheets; .svg, .eps, .dxf: one file per sheet, numbered when there are several, \
or a .zip) or the model in millimeters (.obj, .stl). Same `sheets` as unfold. \
Example: export_papercraft {\"object\":\"fox\",\"path\":\"exports/fox.pdf\",\"sheets\":{\"size\":250}}",
            export_papercraft,
        ),
        ToolSpec::new(
            "cardboard_maker",
            "papercraft",
            ToolKind::Read,
            Scope::Object,
            "Open Cardboard Maker in the web browser with an object: the person sees it fold and unfold, cuts and joins pieces by \
clicking edges, sets the sheets and downloads the files. Example: cardboard_maker {\"object\":\"fox\"}",
            cardboard_maker,
        ),
    ]
}

fn err(e: PaperError) -> ToolError {
    ToolError::invalid(e.message)
}

/// The visible geometry of an object in world space, with its flat colors.
pub fn paper_mesh(o: &Object) -> PaperMesh {
    let mut out = PaperMesh::default();
    for id in o.subtree(o.root()) {
        let Some(mesh) = o.node_mesh(id).filter(|_| o.effective_visible(id)) else {
            continue;
        };
        let world = o.world_matrix(id);
        let mirrored = world.determinant() < 0.0;
        let mut index = std::collections::HashMap::new();
        for (_, f) in mesh.faces() {
            let mut v: Vec<u32> = f
                .verts
                .iter()
                .filter_map(|&v| {
                    let p = mesh.vertex(v)?;
                    Some(*index.entry(v).or_insert_with(|| {
                        let w = world.transform_point3(p);
                        out.verts.push([w.x as f64, w.y as f64, w.z as f64]);
                        out.verts.len() as u32 - 1
                    }))
                })
                .collect();
            if mirrored {
                v.reverse();
            }
            let c = f.paint.map(|slot| {
                let [r, g, b, _] = o.state.paint.face_color(Some(slot)).0;
                [r, g, b]
            });
            out.faces.push(PaperFace { v, c });
        }
    }
    out
}

/// The object ready to unfold.
pub fn prepared(ctx: &ToolContext, object: &str) -> ToolResult<PaperMesh> {
    let mesh = ctx.engine.read(object, |o| Ok(paper_mesh(o)))?;
    if mesh.faces.is_empty() {
        return Err(ToolError::invalid(format!(
            "object '{object}' has no visible geometry"
        )));
    }
    api::prepare(mesh, None, true).map_err(err)
}

fn layout_of(ctx: &ToolContext, object: &str, s: &SheetParams) -> ToolResult<Layout> {
    let mut o = Options::default();
    if let Some(v) = s.size {
        o.size = v;
    }
    if let Some([w, h]) = s.page {
        (o.page_w, o.page_h) = (w, h);
    }
    if let Some(v) = s.margin {
        o.margin = v;
    }
    if let Some(v) = s.tab_depth {
        o.tab_depth = v;
    }
    o.inside = s.inside;
    o.tabs = match s.tabs {
        TabsParam::Single => TabMode::Single,
        TabsParam::Double => TabMode::Double,
        TabsParam::None => TabMode::None,
    };
    build(&prepared(ctx, object)?, &o, None).map_err(err)
}

fn stats(l: &Layout) -> Value {
    let s = &l.stats;
    json!({
        "pieces": s.pieces, "sheets": s.sheets, "glued_edges": s.seams, "tabs": s.tabs,
        "edges_without_tab": s.missing_tabs, "folds": s.folds, "open_edges": s.open_edges,
        "separate_parts": s.shells, "cut_length_mm": s.cut_length.round(),
        "size_mm": l.size.map(|x| (x * 10.0).round() / 10.0),
    })
}

fn import_model(ctx: &ToolContext, p: ImportParams) -> ToolResult<ToolOutput> {
    let path = ctx.engine.project_dir().join(&p.path);
    let io = |e: std::io::Error| ToolError::io(format!("cannot read {}: {e}", path.display()));
    if std::fs::metadata(&path).map_err(io)?.len() > MAX_FILE {
        return Err(ToolError::invalid("the file is larger than 64 MB"));
    }
    let data = std::fs::read(&path).map_err(io)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let raw = import::read(&name, &data).map_err(err)?;
    let mesh = api::prepare(raw, p.max_faces, true).map_err(err)?;
    let k = match p.size {
        Some(s) if !(s.is_finite() && s > 0.0) => {
            return Err(ToolError::invalid("size must be positive"));
        }
        Some(s) => {
            let (lo, hi) = mesh.bounds();
            s as f64 / (0..3).map(|i| hi[i] - lo[i]).fold(1e-9, f64::max)
        }
        None => 1.0,
    };
    let mut o = Object::new(&p.object)?;
    o.history.limit = ctx.engine.config().undo_limit;
    let root = o.root();
    let slots: Vec<Option<u16>> = mesh
        .faces
        .iter()
        .map(|f| {
            f.c.and_then(|[r, g, b]| o.state.paint.find_or_add(Rgba([r, g, b, 255])))
        })
        .collect();
    let m = o.mesh_mut(root);
    m.begin_op();
    let ids: Vec<_> = mesh
        .verts
        .iter()
        .map(|v| m.add_vertex(Vec3::from(v.map(|x| (x * k) as f32))))
        .collect();
    let mut skipped = 0;
    for (f, slot) in mesh.faces.iter().zip(slots) {
        let mut face = Face::new(f.v.iter().map(|&v| ids[v as usize]).collect());
        face.paint = slot;
        skipped += m.add_face(face).is_err() as usize;
    }
    m.end_op();
    o.update_watermarks();
    let (lo, hi) = mesh.bounds();
    let size = [0, 1, 2].map(|i| ((hi[i] - lo[i]) * k) as f32);
    let mut out = json!({
        "object": p.object, "version": o.version, "faces": o.face_count(),
        "triangles": mesh.triangle_count(),
        "size": size,
    });
    if skipped > 0 {
        out["skipped_faces"] = json!(skipped);
    }
    ctx.engine.insert_object(o)?;
    Ok(ToolOutput::json(out))
}

fn unfold(ctx: &ToolContext, p: UnfoldParams) -> ToolResult<ToolOutput> {
    let l = layout_of(ctx, &p.object, &p.sheets)?;
    Ok(ToolOutput::json(stats(&l)).with_image(format!("{}-pattern", p.object), picture(&l)))
}

/// All sheets in one picture.
fn picture(l: &Layout) -> Vec<u8> {
    const SIDE: f64 = 1400.0;
    let (w, h, n) = (l.options.page_w, l.options.page_h, l.stats.sheets.max(1));
    let gap = w.max(h) * 0.04;
    let cols = (1..=n)
        .min_by_key(|&c| {
            let (a, b) = (c as f64 * w, n.div_ceil(c) as f64 * h);
            a.max(b) as i64
        })
        .unwrap_or(1);
    let (tw, th) = (
        cols as f64 * (w + gap) + gap,
        n.div_ceil(cols) as f64 * (h + gap) + gap,
    );
    let k = SIDE / tw.max(th);
    let mut cv = Canvas::new((tw * k) as u32, (th * k) as u32, [31, 74, 156, 255]);
    let origin = |s: usize| {
        [
            gap + (s % cols) as f64 * (w + gap),
            gap + (s / cols) as f64 * (h + gap),
        ]
    };
    for s in 0..n {
        let [x, y] = origin(s).map(|v| (v * k) as i32);
        cv.fill_rect(
            x,
            y,
            x + (w * k) as i32,
            y + (h * k) as i32,
            [251, 250, 246, 255],
        );
    }
    let mut draw = |s: usize, a: [f64; 2], b: [f64; 2], c, width| {
        let o = origin(s);
        let at = |p: [f64; 2]| (((o[0] + p[0]) * k) as f32, ((o[1] + h - p[1]) * k) as f32);
        let (a, b) = (at(a), at(b));
        line(&mut cv, a.0, a.1, b.0, b.1, c, width);
    };
    for x in &l.lines {
        let c = match x.kind {
            LineKind::Mountain => [40, 90, 220, 255],
            LineKind::Valley => [0, 150, 60, 255],
            _ => continue,
        };
        draw(l.pieces[x.piece].sheet, x.seg[0], x.seg[1], c, 1);
    }
    let labels = l.pieces.iter().map(|p| (&p.label, p.sheet));
    for (t, s) in l
        .texts
        .iter()
        .zip(l.text_sheets.iter().copied())
        .chain(labels)
    {
        for path in stroke::strokes(&t.s, t.at, t.rot, t.size) {
            for q in path.windows(2) {
                draw(s, q[0], q[1], [110, 110, 110, 255], 1);
            }
        }
    }
    for t in &l.tabs {
        draw(
            l.pieces[t.piece].sheet,
            t.poly[0],
            t.poly[3],
            [150, 150, 150, 255],
            1,
        );
    }
    for p in &l.pieces {
        for o in &p.outline {
            for i in 0..o.len() {
                draw(p.sheet, o[i], o[(i + 1) % o.len()], [20, 20, 20, 255], 2);
            }
        }
    }
    cv.to_png()
}

fn export_papercraft(ctx: &ToolContext, p: ExportPaperParams) -> ToolResult<ToolOutput> {
    let ext = Path::new(&p.path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let format = match (ext.as_str(), &p.format) {
        ("pdf" | "svg" | "eps" | "dxf" | "obj" | "stl", None) => ext.clone(),
        ("zip", Some(f)) if matches!(f.as_str(), "svg" | "eps" | "dxf") => f.clone(),
        _ => {
            return Err(ToolError::invalid(
                "path must end with .pdf, .svg, .eps, .dxf, .obj or .stl; or .zip with format \"svg\", \"eps\" or \"dxf\"",
            ));
        }
    };
    let path = resolve_output(ctx, &p.path, &ext, p.allow_outside_project)?;
    let l = layout_of(ctx, &p.object, &p.sheets)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let files = export(
        &l,
        &ExportOptions {
            format,
            style: match p.style {
                StyleParam::Print => Style::Print,
                StyleParam::Laser => Style::Laser,
            },
            colors: p.colors.unwrap_or(true),
            numbers: p.numbers.unwrap_or(true),
            name: stem.to_string(),
        },
    )
    .map_err(err)?;
    let mut written = Vec::new();
    if ext == "zip" {
        write_atomic(&path, &zip(&files))?;
        written.push(path.display().to_string());
    } else {
        for (i, f) in files.iter().enumerate() {
            let to = if files.len() == 1 {
                path.clone()
            } else {
                path.with_file_name(format!("{stem}-{}.{ext}", i + 1))
            };
            write_atomic(&to, &f.data)?;
            written.push(to.display().to_string());
        }
    }
    let mut out = stats(&l);
    out["files"] = json!(written);
    Ok(ToolOutput::json(out))
}

fn cardboard_maker(ctx: &ToolContext, p: AppParams) -> ToolResult<ToolOutput> {
    prepared(ctx, &p.object)?;
    let host = ctx.engine.preview_host().ok_or_else(|| {
        ToolError::invalid("Cardboard Maker is not available in this process")
            .hint("run it through the daemon: `forgeron-mcp cardboard_maker` or `forgeron-mcp mcp`")
    })?;
    let base = host.base_url().map_err(ToolError::io)?;
    let url = format!("{base}cardboard?object={}", encode_query(&p.object));
    let opened = p.open.unwrap_or(true) && open_browser(&url).is_ok();
    Ok(ToolOutput::json(json!({ "url": url, "opened": opened })))
}
