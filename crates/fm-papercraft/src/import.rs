//! Reading models: OBJ, STL (binary, ASCII) and glTF binary (.glb).

use crate::geom::P3;
use crate::mesh::{PaperFace, PaperMesh};
use crate::{PaperError, Result};
use serde_json::Value;

fn bad(m: impl Into<String>) -> PaperError {
    PaperError::new("bad_file", m)
}

/// Read a model, choosing the format by extension. The result is raw: [`PaperMesh::weld`]
/// and [`PaperMesh::clean`] come next.
pub fn read(name: &str, data: &[u8]) -> Result<PaperMesh> {
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let m = match ext.as_str() {
        "obj" => obj(&String::from_utf8_lossy(data))?,
        "stl" => stl(data)?,
        "glb" => glb(data)?,
        _ => {
            return Err(PaperError::new(
                "bad_format",
                format!("cannot read .{ext} files: use .obj, .stl or .glb"),
            ));
        }
    };
    m.check()?;
    Ok(m)
}

fn obj(s: &str) -> Result<PaperMesh> {
    let mut m = PaperMesh::default();
    let mut colors: Vec<Option<[f64; 3]>> = Vec::new();
    for (ln, line) in s.lines().enumerate() {
        let mut w = line.split_whitespace();
        match w.next() {
            Some("v") => {
                let x: Vec<f64> = w.filter_map(|t| t.parse().ok()).collect();
                if x.len() < 3 {
                    return Err(bad(format!("line {}: a vertex needs x y z", ln + 1)));
                }
                m.verts.push([x[0], x[1], x[2]]);
                colors.push((x.len() == 6).then(|| [x[3], x[4], x[5]]));
            }
            Some("f") => {
                let n = m.verts.len() as i64;
                let v: Option<Vec<u32>> = w
                    .map(|t| {
                        let i: i64 = t.split('/').next()?.parse().ok()?;
                        let i = if i < 0 { n + i } else { i - 1 };
                        (0..n).contains(&i).then_some(i as u32)
                    })
                    .collect();
                let v = v
                    .filter(|v| v.len() >= 3)
                    .ok_or_else(|| bad(format!("line {}: invalid face", ln + 1)))?;
                let cs: Option<Vec<[f64; 3]>> = v.iter().map(|&i| colors[i as usize]).collect();
                let c = cs.map(|cs| {
                    [0, 1, 2].map(|k| {
                        let sum: f64 = cs.iter().map(|c| c[k]).sum();
                        (sum / cs.len() as f64 * 255.0).round() as u8
                    })
                });
                m.faces.push(PaperFace { v, c });
            }
            _ => {}
        }
    }
    Ok(m)
}

fn f32_at(d: &[u8], o: usize) -> Option<f64> {
    let b = d.get(o..o + 4)?;
    Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64)
}
fn u32_at(d: &[u8], o: usize) -> Option<usize> {
    let b = d.get(o..o + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// STL files are Z-up by custom; here Y is up.
fn z_up(p: P3) -> P3 {
    [p[0], p[2], -p[1]]
}

fn stl(d: &[u8]) -> Result<PaperMesh> {
    let mut m = PaperMesh::default();
    let mut tri = |p: [P3; 3]| {
        let i = m.verts.len() as u32;
        m.verts.extend(p.map(z_up));
        m.faces.push(PaperFace {
            v: vec![i, i + 1, i + 2],
            c: None,
        });
    };
    let count = u32_at(d, 80).unwrap_or(0);
    // Some exporters write "solid" in binary files too: only the size tells.
    let binary =
        d.len() >= 84 && (d.len() - 84) / 50 >= count && (count > 0 || !d.starts_with(b"solid"));
    if binary && !(d.starts_with(b"solid") && d.len() != 84 + 50 * count) {
        for t in 0..count {
            let o = 84 + 50 * t + 12;
            let mut p = [[0.0; 3]; 3];
            for (k, x) in p.iter_mut().flatten().enumerate() {
                *x = f32_at(d, o + 4 * k).ok_or_else(|| bad("truncated STL file"))?;
            }
            tri(p);
        }
    } else {
        let s = String::from_utf8_lossy(d);
        let mut p: Vec<P3> = Vec::new();
        for line in s.lines() {
            let mut w = line.split_whitespace();
            if w.next().is_some_and(|x| x.eq_ignore_ascii_case("vertex")) {
                let x: Vec<f64> = w.filter_map(|t| t.parse().ok()).collect();
                if x.len() != 3 {
                    return Err(bad("invalid vertex in the STL file"));
                }
                p.push([x[0], x[1], x[2]]);
                if p.len() == 3 {
                    tri([p[0], p[1], p[2]]);
                    p.clear();
                }
            }
        }
    }
    Ok(m)
}

type M4 = [f64; 16];

fn m4_mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| {
        let (c, r) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum()
    })
}

fn floats<const N: usize>(v: &Value, default: [f64; N]) -> [f64; N] {
    let mut out = default;
    if let Some(a) = v.as_array().filter(|a| a.len() == N) {
        for (o, x) in out.iter_mut().zip(a) {
            *o = x.as_f64().unwrap_or(*o);
        }
    }
    out
}

fn node_matrix(n: &Value) -> M4 {
    if n["matrix"].is_array() {
        return floats(&n["matrix"], [0.0; 16]);
    }
    let t = floats(&n["translation"], [0.0; 3]);
    let [x, y, z, w] = floats(&n["rotation"], [0.0, 0.0, 0.0, 1.0]);
    let s = floats(&n["scale"], [1.0; 3]);
    [
        (1.0 - 2.0 * (y * y + z * z)) * s[0],
        2.0 * (x * y + z * w) * s[0],
        2.0 * (x * z - y * w) * s[0],
        0.0,
        2.0 * (x * y - z * w) * s[1],
        (1.0 - 2.0 * (x * x + z * z)) * s[1],
        2.0 * (y * z + x * w) * s[1],
        0.0,
        2.0 * (x * z + y * w) * s[2],
        2.0 * (y * z - x * w) * s[2],
        (1.0 - 2.0 * (x * x + y * y)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

struct Glb<'a> {
    j: Value,
    bin: &'a [u8],
}

impl Glb<'_> {
    /// Byte offset of each element of an accessor, with its component type.
    fn accessor(&self, i: usize) -> Result<(Vec<usize>, u64)> {
        let a = &self.j["accessors"][i];
        let v = &self.j["bufferViews"][a["bufferView"]
            .as_u64()
            .ok_or_else(|| bad("this .glb is compressed (Draco or meshopt): export it without"))?
            as usize];
        if v["buffer"].as_u64() != Some(0) {
            return Err(bad(
                "this .glb refers to external files: export a single .glb",
            ));
        }
        let ty = a["componentType"].as_u64().unwrap_or(0);
        let size = match ty {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let comps = if a["type"] == "VEC3" { 3 } else { 1 };
        let u = |x: &Value| x.as_u64().unwrap_or(0) as usize;
        let start = u(&v["byteOffset"]) + u(&a["byteOffset"]);
        let stride = match u(&v["byteStride"]) {
            0 => size * comps,
            s => s,
        };
        let count = u(&a["count"]);
        if count > self.bin.len() || start + stride * count.saturating_sub(1) > self.bin.len() {
            return Err(bad("truncated .glb file"));
        }
        Ok(((0..count).map(|k| start + k * stride).collect(), ty))
    }

    fn walk(&self, n: usize, parent: &M4, depth: usize, out: &mut PaperMesh) -> Result<()> {
        let node = &self.j["nodes"][n];
        if depth > 64 || !node.is_object() {
            return Err(bad("invalid node hierarchy"));
        }
        let m = m4_mul(parent, &node_matrix(node));
        if let Some(mesh) = node["mesh"].as_u64() {
            for p in self.j["meshes"][mesh as usize]["primitives"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if p["mode"].as_u64().unwrap_or(4) != 4 {
                    continue;
                }
                self.primitive(p, &m, out)?;
            }
        }
        for c in node["children"].as_array().into_iter().flatten() {
            self.walk(c.as_u64().unwrap_or(u64::MAX) as usize, &m, depth + 1, out)?;
        }
        Ok(())
    }

    fn primitive(&self, p: &Value, m: &M4, out: &mut PaperMesh) -> Result<()> {
        let pos = p["attributes"]["POSITION"]
            .as_u64()
            .ok_or_else(|| bad("a mesh has no positions"))?;
        let (at, ty) = self.accessor(pos as usize)?;
        if ty != 5126 {
            return Err(bad("quantized positions are not supported"));
        }
        let base = out.verts.len() as u32;
        for o in at {
            let mut v = [0.0; 3];
            for (k, x) in v.iter_mut().enumerate() {
                *x = f32_at(self.bin, o + 4 * k).ok_or_else(|| bad("truncated .glb file"))?;
            }
            out.verts.push(
                [0, 1, 2].map(|r| m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2] + m[12 + r]),
            );
        }
        let count = out.verts.len() as u32 - base;
        let idx: Vec<u32> = match p["indices"].as_u64() {
            None => (0..count).collect(),
            Some(i) => {
                let (at, ty) = self.accessor(i as usize)?;
                at.iter()
                    .map(|&o| match ty {
                        5121 => self.bin.get(o).map(|&b| b as u32),
                        5123 => self
                            .bin
                            .get(o..o + 2)
                            .map(|b| u16::from_le_bytes([b[0], b[1]]) as u32),
                        _ => u32_at(self.bin, o).map(|x| x as u32),
                    })
                    .collect::<Option<_>>()
                    .ok_or_else(|| bad("truncated .glb file"))?
            }
        };
        let c = p["material"].as_u64().map(|i| {
            let f = floats(
                &self.j["materials"][i as usize]["pbrMetallicRoughness"]["baseColorFactor"],
                [1.0; 4],
            );
            [0, 1, 2].map(|k| {
                let x = f[k].clamp(0.0, 1.0);
                let s = if x <= 0.0031308 {
                    12.92 * x
                } else {
                    1.055 * x.powf(1.0 / 2.4) - 0.055
                };
                (s * 255.0).round() as u8
            })
        });
        let mirrored = {
            let col = |i: usize| [m[i], m[i + 1], m[i + 2]];
            crate::geom::dot(crate::geom::cross(col(0), col(4)), col(8)) < 0.0
        };
        for t in idx.chunks_exact(3) {
            let mut v: Vec<u32> = t.iter().map(|&i| i.saturating_add(base)).collect();
            if mirrored {
                v.reverse();
            }
            out.faces.push(PaperFace { v, c });
        }
        Ok(())
    }
}

fn glb(d: &[u8]) -> Result<PaperMesh> {
    if !d.starts_with(b"glTF") {
        return Err(bad("not a .glb file"));
    }
    let jl = u32_at(d, 12).unwrap_or(0);
    let json = d
        .get(20..20usize.saturating_add(jl))
        .ok_or_else(|| bad("truncated .glb file"))?;
    let g = Glb {
        j: serde_json::from_slice(json).map_err(|e| bad(format!("invalid .glb file: {e}")))?,
        bin: d.get(28 + jl..).unwrap_or_default(),
    };
    let mut out = PaperMesh::default();
    let scene = g.j["scene"].as_u64().unwrap_or(0) as usize;
    let id: M4 = std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 });
    for r in g.j["scenes"][scene]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
    {
        g.walk(r.as_u64().unwrap_or(u64::MAX) as usize, &id, 0, &mut out)?;
    }
    Ok(out)
}
