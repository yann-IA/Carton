//! Files: SVG, PDF, EPS and DXF for the flat pattern, OBJ and STL for the model.

use crate::geom::*;
use crate::layout::{Layout, LineKind};
use crate::stroke::strokes;
use crate::{PaperError, Result};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Dashed folds, optional face colors.
    #[default]
    Print,
    /// One plain color per operation: red cuts, blue mountain folds, green valley folds,
    /// black engraving.
    Laser,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    /// pdf, svg, eps, dxf, obj or stl.
    pub format: String,
    pub style: Style,
    /// Fill faces with their color (print only).
    pub colors: bool,
    /// Write the numbers and piece names.
    pub numbers: bool,
    /// Name of the model: file names and sheet captions.
    pub name: String,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            format: "pdf".into(),
            style: Style::Print,
            colors: false,
            numbers: true,
            name: "model".into(),
        }
    }
}

pub struct File {
    pub name: String,
    pub mime: &'static str,
    pub data: Vec<u8>,
}

/// What a line is for, in drawing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Fill,
    Text,
    Mountain,
    Valley,
    Cut,
}

struct Path {
    layer: Layer,
    pts: Vec<P2>,
    closed: bool,
    fill: Option<[u8; 3]>,
    /// White lines, on a dark face.
    light: bool,
}

/// Whether black lines get lost on this color.
fn dark(c: [u8; 3]) -> bool {
    0.3 * c[0] as f64 + 0.59 * c[1] as f64 + 0.11 * c[2] as f64 <= 90.0
}

fn sheet_paths(l: &Layout, sheet: usize, o: &ExportOptions) -> Vec<Path> {
    let on = |piece: usize| l.pieces[piece].sheet == sheet;
    let print = o.style == Style::Print;
    let mut out = Vec::new();
    if o.colors && print {
        for (f, m) in l.faces.iter().zip(&l.mesh.faces) {
            if on(f.piece)
                && let Some(c) = m.c
            {
                out.push(Path {
                    layer: Layer::Fill,
                    pts: f.pts.clone(),
                    closed: true,
                    fill: Some(c),
                    light: false,
                });
            }
        }
    }
    let on_dark =
        |f: Option<usize>| o.colors && print && f.and_then(|f| l.mesh.faces[f].c).is_some_and(dark);
    let mut text = |t: &crate::layout::Text| {
        for s in strokes(&t.s, t.at, t.rot, t.size) {
            out.push(Path {
                layer: Layer::Text,
                pts: s,
                closed: false,
                fill: None,
                light: on_dark(t.face),
            });
        }
    };
    if o.numbers {
        for (t, _) in l
            .texts
            .iter()
            .zip(&l.text_sheets)
            .filter(|(_, s)| **s == sheet)
        {
            text(t);
        }
        for p in l.pieces.iter().filter(|p| p.sheet == sheet) {
            text(&p.label);
        }
    }
    if print && l.options.margin >= 6.0 {
        let mut s = format!("{}/{}", sheet + 1, l.stats.sheets);
        // The engraving font has Latin letters only.
        if crate::stroke::drawable(&o.name) {
            s = format!("{} - {s}", o.name);
        }
        let w = crate::stroke::width(&s, 2.2);
        text(&crate::layout::Text {
            s,
            at: [l.options.margin + w / 2.0, l.options.margin - 3.0],
            rot: 0.0,
            size: 2.2,
            face: None,
        });
    }
    let layer = |k: LineKind| match k {
        LineKind::Mountain => Some(Layer::Mountain),
        LineKind::Valley => Some(Layer::Valley),
        _ => None,
    };
    let mut seg = |layer: Layer, a: P2, b: P2, light: bool| {
        out.push(Path {
            layer,
            pts: vec![a, b],
            closed: false,
            fill: None,
            light,
        });
    };
    for x in l.lines.iter().filter(|x| on(x.piece)) {
        if let Some(k) = layer(x.kind) {
            seg(k, x.seg[0], x.seg[1], on_dark(Some(x.face)));
        }
    }
    for t in l.tabs.iter().filter(|t| on(t.piece)) {
        // A tab that stays flat still needs its limit drawn.
        let k = layer(t.fold).unwrap_or(Layer::Mountain);
        seg(k, t.poly[0], t.poly[3], false);
    }
    for p in l.pieces.iter().filter(|p| p.sheet == sheet) {
        for pts in &p.outline {
            out.push(Path {
                layer: Layer::Cut,
                pts: pts.clone(),
                closed: true,
                fill: None,
                light: false,
            });
        }
    }
    out
}

struct Pen {
    rgb: [u8; 3],
    width: f64,
    dash: &'static [f64],
}

fn pen(l: Layer, o: &ExportOptions) -> Pen {
    // To color by hand: the outlines stand out, the rest stays quiet.
    let ink = if o.colors { [40; 3] } else { [125; 3] };
    let (rgb, width, dash): ([u8; 3], f64, &'static [f64]) = match (o.style, l) {
        (Style::Laser, Layer::Cut) => ([255, 0, 0], 0.1, &[]),
        (Style::Laser, Layer::Mountain) => ([0, 0, 255], 0.1, &[]),
        (Style::Laser, Layer::Valley) => ([0, 160, 0], 0.1, &[]),
        (Style::Laser, _) => ([0, 0, 0], 0.1, &[]),
        (_, Layer::Cut) => ([0, 0, 0], 0.3, &[]),
        (_, Layer::Mountain) => (ink, 0.2, &[2.4, 1.2]),
        (_, Layer::Valley) => (ink, 0.2, &[3.0, 1.0, 0.5, 1.0]),
        (_, _) => (ink, 0.2, &[]),
    };
    Pen { rgb, width, dash }
}

const LAYERS: [(Layer, &str); 5] = [
    (Layer::Fill, "colors"),
    (Layer::Text, "numbers"),
    (Layer::Mountain, "fold-mountain"),
    (Layer::Valley, "fold-valley"),
    (Layer::Cut, "cut"),
];

fn svg(l: &Layout, sheet: usize, o: &ExportOptions) -> String {
    let (w, h) = (l.options.page_w, l.options.page_h);
    let paths = sheet_paths(l, sheet, o);
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" \
width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n"
    );
    for (layer, name) in LAYERS {
        let p = pen(layer, o);
        let _ = write!(
            s,
            "<g id=\"{name}\" inkscape:groupmode=\"layer\" inkscape:label=\"{name}\" stroke-linecap=\"round\" stroke-linejoin=\"round\""
        );
        if layer == Layer::Fill {
            s.push_str(" stroke=\"none\">\n");
        } else {
            let _ = write!(
                s,
                " fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"",
                hex(p.rgb),
                p.width
            );
            if !p.dash.is_empty() {
                let d: Vec<String> = p.dash.iter().map(f64::to_string).collect();
                let _ = write!(s, " stroke-dasharray=\"{}\"", d.join(" "));
            }
            s.push_str(">\n");
        }
        for x in paths.iter().filter(|x| x.layer == layer) {
            s.push_str("<path d=\"");
            for (i, q) in x.pts.iter().enumerate() {
                let _ = write!(
                    s,
                    "{}{:.3} {:.3}",
                    if i == 0 { "M" } else { "L" },
                    q[0],
                    h - q[1]
                );
            }
            if x.closed {
                s.push('Z');
            }
            s.push('"');
            if let Some(c) = x.fill {
                let _ = write!(s, " fill=\"{}\"", hex(c));
            }
            if x.light {
                s.push_str(" stroke=\"#ffffff\"");
            }
            s.push_str("/>\n");
        }
        s.push_str("</g>\n");
    }
    s.push_str("</svg>\n");
    s
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Drawing operators common to PDF and PostScript, whose names differ.
fn operators(l: &Layout, sheet: usize, o: &ExportOptions, ps: bool) -> String {
    const PT: f64 = 72.0 / 25.4;
    let op = |pdf: &'static str, eps: &'static str| if ps { eps } else { pdf };
    let mut s = String::new();
    let paths = sheet_paths(l, sheet, o);
    s.push_str(op("1 J 1 j\n", "1 setlinecap 1 setlinejoin\n"));
    let rgb = |c: [u8; 3]| {
        let c = c.map(|x| x as f64 / 255.0);
        format!("{:.3} {:.3} {:.3}", c[0], c[1], c[2])
    };
    for (layer, _) in LAYERS {
        let p = pen(layer, o);
        let dash: Vec<String> = p.dash.iter().map(|d| format!("{:.2}", d * PT)).collect();
        let _ = writeln!(
            s,
            "{} {} {:.3} {} [{}] 0 {}",
            rgb(p.rgb),
            op("RG", "setrgbcolor"),
            p.width * PT,
            op("w", "setlinewidth"),
            dash.join(" "),
            op("d", "setdash")
        );
        let mut light = false;
        for x in paths.iter().filter(|x| x.layer == layer) {
            if let Some(c) = x.fill {
                let _ = writeln!(s, "{} {}", rgb(c), op("rg", "setrgbcolor"));
            } else if x.light != light {
                light = x.light;
                let c = if light { [255; 3] } else { p.rgb };
                let _ = writeln!(s, "{} {}", rgb(c), op("RG", "setrgbcolor"));
            }
            for (i, q) in x.pts.iter().enumerate() {
                let _ = write!(
                    s,
                    "{:.3} {:.3} {} ",
                    q[0] * PT,
                    q[1] * PT,
                    if i == 0 {
                        op("m", "moveto")
                    } else {
                        op("l", "lineto")
                    }
                );
            }
            if x.closed {
                s.push_str(op("h ", "closepath "));
            }
            s.push_str(if x.fill.is_some() {
                op("f\n", "fill\n")
            } else {
                op("S\n", "stroke\n")
            });
        }
    }
    s
}

fn eps(l: &Layout, sheet: usize, o: &ExportOptions) -> String {
    let pt = |x: f64| x * 72.0 / 25.4;
    let (w, h) = (pt(l.options.page_w), pt(l.options.page_h));
    format!(
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 {} {}\n%%HiResBoundingBox: 0 0 {w:.4} {h:.4}\n\
%%Creator: Cardboard Maker\n%%LanguageLevel: 2\n%%Pages: 1\n%%EndComments\n%%Page: 1 1\ngsave\n{}grestore\nshowpage\n%%EOF\n",
        w.ceil(),
        h.ceil(),
        operators(l, sheet, o, true)
    )
}

fn pdf(l: &Layout, o: &ExportOptions) -> Vec<u8> {
    let pt = |x: f64| x * 72.0 / 25.4;
    let n = l.stats.sheets;
    let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    objects.push(format!(
        "<< /Type /Pages /Count {n} /Kids [{}] >>",
        kids.join(" ")
    ));
    for i in 0..n {
        let s = operators(l, i, o, false);
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.3} {:.3}] /Resources << >> /Contents {} 0 R >>",
            pt(l.options.page_w),
            pt(l.options.page_h),
            4 + 2 * i
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{s}\nendstream",
            s.len() + 1
        ));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut at = Vec::new();
    for (i, x) in objects.iter().enumerate() {
        at.push(out.len());
        let _ = write!(out, "{} 0 obj\n{x}\nendobj\n", i + 1);
    }
    let xref = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for a in at {
        let _ = writeln!(out, "{a:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    out.into_bytes()
}

/// AutoCAD R12, which every cutter reads: one layer per operation, millimeters.
fn dxf(l: &Layout, sheet: usize, o: &ExportOptions) -> String {
    let mut s = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n4\n",
    );
    let name = |l: Layer| match l {
        Layer::Cut => ("CUT", 1),
        Layer::Mountain => ("FOLD_MOUNTAIN", 5),
        Layer::Valley => ("FOLD_VALLEY", 3),
        _ => ("NUMBERS", 7),
    };
    for l in [Layer::Cut, Layer::Mountain, Layer::Valley, Layer::Text] {
        let (n, c) = name(l);
        let _ = write!(s, "0\nLAYER\n2\n{n}\n70\n0\n62\n{c}\n6\nCONTINUOUS\n");
    }
    s.push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    let plain = ExportOptions {
        colors: false,
        style: Style::Laser,
        ..o.clone()
    };
    for p in sheet_paths(l, sheet, &plain) {
        let (n, _) = name(p.layer);
        let _ = write!(
            s,
            "0\nPOLYLINE\n8\n{n}\n66\n1\n70\n{}\n10\n0\n20\n0\n30\n0\n",
            p.closed as u8
        );
        for q in &p.pts {
            let _ = write!(
                s,
                "0\nVERTEX\n8\n{n}\n10\n{:.4}\n20\n{:.4}\n30\n0\n",
                q[0], q[1]
            );
        }
        let _ = write!(s, "0\nSEQEND\n8\n{n}\n");
    }
    s.push_str("0\nENDSEC\n0\nEOF\n");
    s
}

/// The model as OBJ: millimeters, Y up.
fn obj(l: &Layout, name: &str) -> String {
    let mut s = format!("# Cardboard Maker, millimeters, Y up\no {name}\n");
    for v in &l.mesh.verts {
        let _ = writeln!(s, "v {:.4} {:.4} {:.4}", v[0], v[1], v[2]);
    }
    for f in &l.mesh.faces {
        s.push('f');
        for v in &f.v {
            let _ = write!(s, " {}", v + 1);
        }
        s.push('\n');
    }
    s
}

/// The model as binary STL: millimeters, Z up, as 3D printing programs expect.
fn stl(l: &Layout) -> Vec<u8> {
    let mut tris: Vec<[P3; 3]> = Vec::new();
    for f in 0..l.mesh.faces.len() {
        let p = l.mesh.points(f);
        for t in triangulate(&flatten(&p)) {
            tris.push(t.map(|i| [p[i][0], -p[i][2], p[i][1]]));
        }
    }
    let mut out = vec![0u8; 80];
    out[..15].copy_from_slice(b"Cardboard Maker");
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        let n = norm(newell(&t));
        for x in [n, t[0], t[1], t[2]].iter().flatten() {
            out.extend((*x as f32).to_le_bytes());
        }
        out.extend([0, 0]);
    }
    out
}

/// A name safe on every system.
pub fn file_stem(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() { "model".into() } else { s }
}

/// Write the files of one format. Formats without pages give a file per sheet.
pub fn export(l: &Layout, o: &ExportOptions) -> Result<Vec<File>> {
    let stem = file_stem(&o.name);
    let one = |ext: &str, mime, data| {
        Ok(vec![File {
            name: format!("{stem}.{ext}"),
            mime,
            data,
        }])
    };
    let each = |ext: &str, mime, f: &dyn Fn(usize) -> String| {
        let n = l.stats.sheets;
        Ok((0..n)
            .map(|i| File {
                name: if n == 1 {
                    format!("{stem}.{ext}")
                } else {
                    format!("{stem}-{}.{ext}", i + 1)
                },
                mime,
                data: f(i).into_bytes(),
            })
            .collect())
    };
    match o.format.as_str() {
        "pdf" => one("pdf", "application/pdf", pdf(l, o)),
        "obj" => one("obj", "model/obj", obj(l, &stem).into_bytes()),
        "stl" => one("stl", "model/stl", stl(l)),
        "svg" => each("svg", "image/svg+xml", &|i| svg(l, i, o)),
        "eps" => each("eps", "application/postscript", &|i| eps(l, i, o)),
        "dxf" => each("dxf", "image/vnd.dxf", &|i| dxf(l, i, o)),
        f => Err(PaperError::new(
            "bad_format",
            format!("unknown format '{f}': use pdf, svg, eps, dxf, obj or stl"),
        )),
    }
}

fn crc32(d: &[u8]) -> u32 {
    !d.iter().fold(!0u32, |c, &b| {
        (0..8).fold(c ^ b as u32, |c, _| {
            if c & 1 == 1 {
                c >> 1 ^ 0xEDB8_8320
            } else {
                c >> 1
            }
        })
    })
}

/// Several files in one uncompressed archive, for a single download.
pub fn zip(files: &[File]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for f in files {
        let at = out.len() as u32;
        let n = f.data.len() as u32;
        // Version, UTF-8 names, stored, 1980-01-01, checksum, sizes, name length.
        let mut head: Vec<u8> = Vec::new();
        for x in [20u16, 0x0800, 0, 0, 0x21] {
            head.extend(x.to_le_bytes());
        }
        for x in [crc32(&f.data), n, n] {
            head.extend(x.to_le_bytes());
        }
        head.extend((f.name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(f.name.as_bytes());
        out.extend(&f.data);
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&head);
        dir.extend([0u8; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(f.name.as_bytes());
    }
    let at = out.len() as u32;
    let n = files.len() as u16;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}
