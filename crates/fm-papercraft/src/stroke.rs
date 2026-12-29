//! A single-line font: numbers a laser can engrave and any program can open, with no
//! font to install. Glyphs are drawn on a grid 4 wide and 6 high.

use crate::geom::P2;

/// Strokes as digit pairs "xy", separated by spaces.
fn glyph(c: char) -> &'static str {
    match c {
        '0' => "103041453616050110",
        '1' => "152620 1030",
        '2' => "05163645440040",
        '3' => "0516364544332313 334241301001",
        '4' => "30360242",
        '5' => "460604344341301001",
        '6' => "4536160501103041423303",
        '7' => "064610",
        '8' => "13040516364544331302011030414233",
        '9' => "0110304145361605041343",
        'A' => "002640 1232",
        'B' => "00063645443342413000 0333",
        'C' => "4536160501103041",
        'D' => "00062644422000",
        'E' => "46060040 0333",
        'F' => "460600 0333",
        'G' => "453616050110304143 2343",
        'H' => "0006 4046 0343",
        'I' => "1030 1636 2026",
        'J' => "4641301001",
        'K' => "0006 460340",
        'L' => "060040",
        'M' => "0006234640",
        'N' => "00064046",
        'O' => "103041453616050110",
        'P' => "00063645443303",
        'Q' => "103041453616050110 2240",
        'R' => "00063645443303 2340",
        'S' => "453616050413334241301001",
        'T' => "0646 2620",
        'U' => "060110304146",
        'V' => "062046",
        'W' => "0610233046",
        'X' => "0046 0640",
        'Y' => "062346 2320",
        'Z' => "06460040",
        '-' => "1333",
        '/' => "0046",
        '.' => "2021",
        ':' => "2122 2425",
        _ => "",
    }
}

fn plain(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'À' | 'Â' | 'Ä' | 'Á' | 'Ã' => 'A',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'E',
        'î' | 'ï' | 'í' | 'ì' | 'Î' | 'Ï' | 'Í' | 'Ì' => 'I',
        'ô' | 'ö' | 'ó' | 'õ' | 'ò' | 'Ô' | 'Ö' | 'Ó' | 'Õ' | 'Ò' => 'O',
        'ù' | 'û' | 'ü' | 'ú' | 'Ù' | 'Û' | 'Ü' | 'Ú' => 'U',
        'ç' | 'Ç' => 'C',
        'ß' => 'S',
        'ñ' | 'Ñ' => 'N',
        '_' => '-',
        c => c.to_ascii_uppercase(),
    }
}

/// Whether every character of `text` has a glyph.
pub fn drawable(text: &str) -> bool {
    text.chars()
        .all(|c| c == ' ' || !glyph(plain(c)).is_empty())
}

/// Width of `text` at a given height.
pub fn width(text: &str, size: f64) -> f64 {
    (text.chars().count() as f64 * 5.5 - 1.5).max(0.0) * size / 6.0
}

/// The strokes of `text`, centered on `at`, turned by `angle` (radians).
pub fn strokes(text: &str, at: P2, angle: f64, size: f64) -> Vec<Vec<P2>> {
    let k = size / 6.0;
    let (s, c) = angle.sin_cos();
    let x0 = -width(text, size) / 2.0;
    let mut out = Vec::new();
    for (i, ch) in text.chars().enumerate() {
        for line in glyph(plain(ch)).split(' ') {
            let b = line.as_bytes();
            let pts: Vec<P2> = b
                .chunks_exact(2)
                .map(|p| {
                    let x = x0 + (i as f64 * 5.5 + (p[0] - b'0') as f64) * k;
                    let y = ((p[1] - b'0') as f64 - 3.0) * k;
                    [at[0] + c * x - s * y, at[1] + s * x + c * y]
                })
                .collect();
            if pts.len() > 1 {
                out.push(pts);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::drawable;

    #[test]
    fn knows_what_it_can_write() {
        assert!(drawable("Köche à l_eau 12"));
        assert!(!drawable("Звездолёт"));
        assert!(!drawable("宇宙船"));
    }
}
