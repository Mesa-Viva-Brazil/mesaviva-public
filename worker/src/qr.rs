//! Table QR codes as SVG, with the restaurant's mark set into the middle.
//! Error correction H (30%) so the covered centre (~6% of the code) never stops a scan.
//! Data modules are drawn as merged horizontal runs (crisp, small file); the three finder
//! patterns are rounded, which every phone camera still reads.

use qrcode::{bits, canvas::{Canvas, MaskPattern}, ec, Color, EcLevel};

const QUIET: usize = 4;

/// Default mark when a restaurant has no logo: the Mesa Viva leaf (48x48 viewBox).
pub const LEAF_MARK: &str = r#"<path d="M11 37c0-15 10-27 27-27 0 17-12 27-27 27Zm0 0 15-15" fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>"#;

/// Bump when the drawing below changes: cached table SVGs (edge.rs) are keyed by it.
pub const STYLE_V: &str = "1";

const MASKS: [MaskPattern; 8] = [
    MaskPattern::Checkerboard,
    MaskPattern::HorizontalLines,
    MaskPattern::VerticalLines,
    MaskPattern::DiagonalLines,
    MaskPattern::LargeCheckerboard,
    MaskPattern::Fields,
    MaskPattern::Diamonds,
    MaskPattern::Meadow,
];

/// Penalty of one row or column: runs of 5+ same-colour modules, and finder-like patterns.
fn line_penalty(l: &[bool]) -> u32 {
    let n = l.len();
    let mut s = 0;
    let mut len = 1;
    for j in 1..=n {
        if j < n && l[j] == l[j - 1] {
            len += 1;
        } else {
            if len >= 5 {
                s += len - 2;
            }
            len = 1;
        }
    }
    const P: [bool; 7] = [true, false, true, true, true, false, true];
    for j in 0..n.saturating_sub(6) {
        if l[j..j + 7] != P {
            continue;
        }
        let before = l[j.saturating_sub(4)..j].iter().any(|d| *d);
        let after = l[(j + 7).min(n)..(j + 11).min(n)].iter().any(|d| *d);
        if !before || !after {
            s += 40;
        }
    }
    s
}

/// The qrcode crate's mask penalty (same four rules, same scores) on a plain bool grid.
fn penalty(m: &[bool], n: usize) -> u32 {
    let mut s = 0;
    let mut col = vec![false; n];
    for i in 0..n {
        s += line_penalty(&m[i * n..(i + 1) * n]);
        for (y, c) in col.iter_mut().enumerate() {
            *c = m[y * n + i];
        }
        s += line_penalty(&col);
    }
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let a = m[y * n + x];
            if a == m[y * n + x + 1] && a == m[(y + 1) * n + x] && a == m[(y + 1) * n + x + 1] {
                s += 3;
            }
        }
    }
    let r = m.iter().filter(|d| **d).count() * 200 / m.len();
    s + r.abs_diff(100) as u32
}

/// Modules (row-major, true = dark), identical to `QrCode::with_error_correction_level(.., H)`
/// (checked against it for every table URL 1-999) but about 4x cheaper: the crate scores the
/// eight masks with a boxed closure per module, which was most of the QR sheet's CPU time.
fn matrix(data: &str) -> (usize, Vec<bool>) {
    let b = bits::encode_auto(data.as_bytes(), EcLevel::H).expect("qr fits");
    let version = b.version();
    let raw = b.into_bytes();
    let (d, e) = ec::construct_codewords(&raw, version, EcLevel::H).expect("qr fits");
    let mut c = Canvas::new(version, EcLevel::H);
    c.draw_all_functional_patterns();
    c.draw_data(&d, &e);
    let n = version.width() as usize;
    let mut best: Option<(u32, Vec<bool>)> = None;
    for p in MASKS {
        let mut masked = c.clone();
        masked.apply_mask(p);
        let v: Vec<bool> = masked.into_colors().into_iter().map(|c| c == Color::Dark).collect();
        let s = penalty(&v, n);
        if best.as_ref().is_none_or(|b| s < b.0) {
            best = Some((s, v));
        }
    }
    (n, best.expect("eight masks").1)
}

/// Returns `<svg>` markup. `mark` is inner SVG for a 0 0 48 48 viewBox, drawn in `dark`.
pub fn svg(data: &str, mark: &str, dark: &str, light: &str, standalone: bool) -> String {
    let (n, dark_mod) = matrix(data);
    let total = n + QUIET * 2;
    let t = total as f64;
    let (cx, cy) = (t / 2.0, t / 2.0);
    let r = t * 0.118; // logo radius
    let hole = r * 1.16; // light disc around it
    let in_finder = |x: usize, y: usize| (x < 7 && y < 7) || (x >= n - 7 && y < 7) || (x < 7 && y >= n - 7);

    let mut d = String::new();
    for y in 0..n {
        let mut x = 0;
        while x < n {
            let dark_at = |x: usize| {
                dark_mod[y * n + x] && !in_finder(x, y) && {
                    let (mx, my) = ((x + QUIET) as f64 + 0.5, (y + QUIET) as f64 + 0.5);
                    ((mx - cx).powi(2) + (my - cy).powi(2)).sqrt() >= hole
                }
            };
            if dark_at(x) {
                let start = x;
                while x < n && dark_at(x) {
                    x += 1;
                }
                d += &format!("M{} {}h{}v1h-{}z", start + QUIET, y + QUIET, x - start, x - start);
            } else {
                x += 1;
            }
        }
    }
    let finder = |fx: usize, fy: usize| {
        let (x, y) = ((fx + QUIET) as f64, (fy + QUIET) as f64);
        format!(
            // 7x7 ring (radius 2) with a 5x5 hole (radius 1), and the 3x3 centre
            r#"<path fill-rule="evenodd" d="M{a} {y}h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2h-3a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2ZM{a} {b}a1 1 0 0 0-1 1v3a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-3a1 1 0 0 0-1-1Z"/><rect x="{a}" y="{c}" width="3" height="3" rx="0.9"/>"#,
            a = x + 2.0,
            b = y + 1.0,
            c = y + 2.0
        )
    };
    let ns = if standalone { r#" xmlns="http://www.w3.org/2000/svg""# } else { "" };
    format!(
        r#"<svg{ns} viewBox="0 0 {t} {t}" shape-rendering="crispEdges" role="img" aria-label="QR code"><rect width="{t}" height="{t}" fill="{light}"/><g fill="{dark}"><path d="{d}"/><g shape-rendering="geometricPrecision">{f1}{f2}{f3}</g></g><circle cx="{cx}" cy="{cy}" r="{hole:.3}" fill="{light}" shape-rendering="geometricPrecision"/><svg x="{lx:.3}" y="{lx:.3}" width="{lw:.3}" height="{lw:.3}" viewBox="0 0 48 48" color="{dark}" shape-rendering="geometricPrecision">{mark}</svg></svg>"#,
        f1 = finder(0, 0),
        f2 = finder(n - 7, 0),
        f3 = finder(0, n - 7),
        lx = cx - r,
        lw = r * 2.0,
    )
}

/// The same code as a module bitmap (row-major, '1' = dark), for the landing page's
/// photo-to-QR dissolve. Returns (modules per side, bits). The animation ends on `svg()`.
pub fn modules(data: &str) -> (usize, String) {
    let (n, m) = matrix(data);
    (n, m.iter().map(|d| if *d { '1' } else { '0' }).collect())
}
