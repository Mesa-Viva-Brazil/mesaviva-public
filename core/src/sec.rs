//! Security helpers shared by the Worker and the terminal tools (pure Rust, unit-tested here).
//!
//! - Table links: `/m/<slug>?mesa=N&k=<token>`, token = HMAC-SHA256(MV_TABLE_KEY, slug|N),
//!   first 96 bits, base64url. Ordering and calling the waiter need it; browsing does not.
//! - Diner session ids: `<32 hex>_<tag>`, tag = HMAC over (id, slug, table). Issued by the
//!   server with the menu page; `/api/events` rejects ids it did not issue.
//! - `json_for_script`: JSON that is safe inside `<script type="application/json">`.
//! - `sanitize_svg_mark`: allow-list cleaner for restaurant logos (inner SVG of the QR mark).

use sha2::{Digest, Sha256};

/// Minimum length of MV_TABLE_KEY (bytes). Shorter keys are treated as "not configured".
pub const MIN_KEY_LEN: usize = 16;
/// Characters of base64url kept from the HMAC (16 chars = 96 bits).
const TAG_LEN: usize = 16;

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let (mut ipad, mut opad) = ([0x36u8; 64], [0x5cu8; 64]);
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let inner = Sha256::new().chain_update(ipad).chain_update(msg).finalize();
    Sha256::new().chain_update(opad).chain_update(inner).finalize().into()
}

/// base64url without padding.
pub fn b64url(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut s = String::with_capacity(b.len() * 4 / 3 + 3);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() {
            s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    s
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn tag(key: &[u8], parts: &[&str]) -> String {
    let msg = parts.join("\u{0}");
    let mut t = b64url(&hmac_sha256(key, msg.as_bytes()));
    t.truncate(TAG_LEN);
    t
}

fn key_ok(key: &[u8]) -> bool {
    key.len() >= MIN_KEY_LEN
}

/// Token printed in the table's QR link. `None` when the key is missing/short or the table
/// is outside 1..=999.
pub fn table_token(key: &[u8], slug: &str, table: i64) -> Option<String> {
    (key_ok(key) && (1..=999).contains(&table)).then(|| tag(key, &["mv-table", slug, &table.to_string()]))
}

pub fn table_token_ok(key: &[u8], slug: &str, table: i64, k: Option<&str>) -> bool {
    match (table_token(key, slug, table), k) {
        (Some(want), Some(got)) => ct_eq(want.as_bytes(), got.as_bytes()),
        _ => false,
    }
}

/// Signed diner session id for `raw` (32 lowercase hex chars), bound to restaurant and table.
/// Without a usable key the raw id is returned (it never verifies: events are refused).
pub fn sign_sid(key: &[u8], raw: &str, slug: &str, table: i64) -> String {
    if !key_ok(key) {
        return raw.to_string();
    }
    format!("{raw}_{}", tag(key, &["mv-sid", raw, slug, &table.to_string()]))
}

pub fn sid_ok(key: &[u8], sid: &str, slug: &str, table: i64) -> bool {
    let Some((raw, got)) = sid.split_once('_') else { return false };
    if !key_ok(key) || raw.len() != 32 || !raw.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return false;
    }
    ct_eq(tag(key, &["mv-sid", raw, slug, &table.to_string()]).as_bytes(), got.as_bytes())
}

/// The simulator key (`x-key`) is honoured only in local development (MV_DEV=1), only when
/// configured with 16+ characters, and compared in constant time.
pub fn api_key_ok(dev: bool, configured: Option<&str>, presented: Option<&str>) -> bool {
    match (dev, configured, presented) {
        (true, Some(k), Some(v)) => k.len() >= 16 && ct_eq(k.as_bytes(), v.as_bytes()),
        _ => false,
    }
}

/// Serialized JSON made safe for an inline `<script type="application/json">` block:
/// `<`, `>`, `&` and the JS line separators become `\uXXXX` escapes. They can only occur
/// inside JSON strings, where the escape means the same character.
pub fn json_for_script(json: &str) -> String {
    let mut s = String::with_capacity(json.len() + 16);
    for c in json.chars() {
        match c {
            '<' => s.push_str("\\u003c"),
            '>' => s.push_str("\\u003e"),
            '&' => s.push_str("\\u0026"),
            '\u{2028}' => s.push_str("\\u2028"),
            '\u{2029}' => s.push_str("\\u2029"),
            c => s.push(c),
        }
    }
    s
}

// ---------- restaurant logo (QR mark) ----------

const SVG_ELEMENTS: &[&str] = &["g", "path", "circle", "ellipse", "rect", "line", "polyline", "polygon"];
/// Metadata elements dropped with their content.
const SVG_SKIP: &[&str] = &["title", "desc", "metadata"];
const SVG_ATTRS: &[&str] = &[
    "d", "cx", "cy", "r", "rx", "ry", "x", "y", "x1", "y1", "x2", "y2", "width", "height", "points", "transform",
    "fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-dasharray",
    "stroke-dashoffset", "fill-rule", "clip-rule", "opacity", "fill-opacity", "stroke-opacity", "vector-effect",
];
/// Attributes that carry behaviour, styles or references: the file is refused.
fn dangerous_attr(n: &str) -> bool {
    let n = n.to_ascii_lowercase();
    n.starts_with("on") || n == "style" || n == "href" || n.ends_with(":href") || n == "src" || n == "filter" || n == "mask" || n == "clip-path" || n == "begin"
}

fn safe_value(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    v.len() <= 8192
        && v.bytes().all(|b| b.is_ascii_alphanumeric() || b" .,+-#()%\t\n\r".contains(&b))
        && !l.contains("url")
        && !l.contains("expression")
        && !l.contains("javascript")
}

fn parse_nums(s: &str) -> Vec<f64> {
    s.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect()
}

/// Cleans an uploaded logo into inner SVG for the QR's 0 0 48 48 mark box. Only shapes and
/// presentation attributes survive; scripts, event handlers, styles, links, images, `<use>`,
/// entities and external references make it fail with a message. A root `<svg>` with another
/// viewBox is scaled and centred into 48x48.
pub fn sanitize_svg_mark(src: &str) -> Result<String, String> {
    if src.len() > 64 * 1024 {
        return Err("file too large (max 64 KB)".into());
    }
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = String::new();
    let mut stack: Vec<String> = Vec::new(); // open elements (name as written in the output, or "" = not emitted)
    let mut skip_depth = 0usize; // inside <title>/<desc>/<metadata>
    let (mut shapes, mut elements) = (0usize, 0usize);
    let find = |from: usize, pat: &str| src[from..].find(pat).map(|p| from + p);
    while i < b.len() {
        if b[i] != b'<' {
            let end = find(i, "<").unwrap_or(b.len());
            if skip_depth == 0 && !src[i..end].trim().is_empty() {
                return Err("text outside of elements is not allowed".into());
            }
            i = end;
            continue;
        }
        if src[i..].starts_with("<!--") {
            i = find(i, "-->").ok_or("unterminated comment")? + 3;
            continue;
        }
        if src[i..].starts_with("<?") {
            i = find(i, "?>").ok_or("unterminated <?")? + 2;
            continue;
        }
        if src[i..].starts_with("<!") {
            return Err("DOCTYPE, entities and CDATA are not allowed".into());
        }
        let end = find(i, ">").ok_or("unterminated tag")?;
        let tagtxt = &src[i + 1..end];
        i = end + 1;
        if let Some(name) = tagtxt.strip_prefix('/') {
            let name = name.trim();
            let open = stack.pop().ok_or("unexpected closing tag")?;
            let (written, real) = open.split_once('|').unwrap_or(("", &open));
            if real != name {
                return Err(format!("</{name}> does not match <{real}>"));
            }
            if SVG_SKIP.contains(&real) {
                skip_depth -= 1;
            } else if !written.is_empty() && skip_depth == 0 {
                out += &format!("</{written}>");
            }
            continue;
        }
        let self_close = tagtxt.ends_with('/');
        let tagtxt = tagtxt.trim_end_matches('/');
        let name_end = tagtxt.find(|c: char| c.is_whitespace()).unwrap_or(tagtxt.len());
        let name = &tagtxt[..name_end];
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b":_-.".contains(&c)) {
            return Err("malformed tag".into());
        }
        // attributes: name="value" or name='value'
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut rest = tagtxt[name_end..].trim_start();
        while !rest.is_empty() {
            let eq = rest.find('=').ok_or_else(|| format!("attribute without value in <{name}>"))?;
            let an = rest[..eq].trim();
            let after = rest[eq + 1..].trim_start();
            let q = after.chars().next().filter(|c| *c == '"' || *c == '\'').ok_or_else(|| format!("unquoted attribute in <{name}>"))?;
            let close = after[1..].find(q).ok_or("unterminated attribute value")? + 1;
            attrs.push((an.to_string(), after[1..close].to_string()));
            rest = after[close + 1..].trim_start();
        }
        if skip_depth > 0 || SVG_SKIP.contains(&name) {
            if !self_close {
                if SVG_SKIP.contains(&name) {
                    skip_depth += 1;
                }
                stack.push(format!("|{name}"));
            }
            continue;
        }
        if name == "svg" {
            if !stack.is_empty() {
                return Err("nested <svg> is not allowed".into());
            }
            let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            let vb = get("viewBox").map(parse_nums).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).or_else(|| {
                let (w, h) = (get("width").map(parse_nums)?.first().copied()?, get("height").map(parse_nums)?.first().copied()?);
                (w > 0.0 && h > 0.0).then(|| vec![0.0, 0.0, w, h])
            });
            let written = match vb {
                Some(v) if v != [0.0, 0.0, 48.0, 48.0] => {
                    let s = 48.0 / v[2].max(v[3]);
                    let (tx, ty) = (-v[0] * s + (48.0 - v[2] * s) / 2.0, -v[1] * s + (48.0 - v[3] * s) / 2.0);
                    out += &format!(r#"<g transform="translate({} {}) scale({})">"#, round(tx), round(ty), round(s));
                    "g"
                }
                _ => "",
            };
            if !self_close {
                stack.push(format!("{written}|svg"));
            } else if !written.is_empty() {
                out += "</g>";
            }
            continue;
        }
        if !SVG_ELEMENTS.contains(&name) {
            return Err(format!("<{name}> is not allowed (only shapes: {})", SVG_ELEMENTS.join(", ")));
        }
        elements += 1;
        if elements > 500 || stack.len() > 16 {
            return Err("logo too complex".into());
        }
        if name != "g" {
            shapes += 1;
        }
        out += &format!("<{name}");
        for (an, av) in &attrs {
            if dangerous_attr(an) {
                return Err(format!("attribute {an} is not allowed"));
            }
            if !SVG_ATTRS.contains(&an.as_str()) {
                continue; // id, class, editor metadata, xmlns...
            }
            if !safe_value(av) {
                return Err(format!("unsafe value in {an}"));
            }
            out += &format!(r#" {an}="{av}""#);
        }
        if self_close {
            out += "/>";
        } else {
            out += ">";
            stack.push(format!("{name}|{name}"));
        }
    }
    if !stack.is_empty() {
        return Err("unclosed element".into());
    }
    if shapes == 0 {
        return Err("no shapes found".into());
    }
    if out.len() > 32 * 1024 {
        return Err("logo too large after cleaning (max 32 KB)".into());
    }
    Ok(out)
}

fn round(x: f64) -> String {
    let s = format!("{:.4}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hexs(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn hmac_rfc4231() {
        assert_eq!(hexs(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        // key longer than the block size (case 6)
        let k = [0xaau8; 131];
        assert_eq!(hexs(&hmac_sha256(&k, b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }

    #[test]
    fn base64url() {
        assert_eq!(b64url(b""), "");
        assert_eq!(b64url(b"f"), "Zg");
        assert_eq!(b64url(b"fo"), "Zm8");
        assert_eq!(b64url(b"foo"), "Zm9v");
        assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn table_tokens() {
        let key = b"0123456789abcdef0123";
        let t = table_token(key, "casa-oliva", 7).unwrap();
        assert_eq!(t.len(), 16);
        assert!(table_token_ok(key, "casa-oliva", 7, Some(&t)));
        assert!(!table_token_ok(key, "casa-oliva", 8, Some(&t)));
        assert!(!table_token_ok(key, "casa-oliva-a", 7, Some(&t)));
        assert!(!table_token_ok(key, "casa-oliva", 7, None));
        assert!(!table_token_ok(b"short", "casa-oliva", 7, Some(&t)));
        assert!(table_token(key, "casa-oliva", 0).is_none());
        assert!(!table_token_ok(b"0123456789abcdef0124", "casa-oliva", 7, Some(&t)));
    }

    #[test]
    fn sids() {
        let key = b"0123456789abcdef0123";
        let raw = "0123456789abcdef0123456789abcdef";
        let s = sign_sid(key, raw, "casa-oliva", 7);
        assert!(s.len() <= 64 && s.starts_with(raw));
        assert!(sid_ok(key, &s, "casa-oliva", 7));
        assert!(!sid_ok(key, &s, "casa-oliva", 8));
        assert!(!sid_ok(key, &s, "outra", 7));
        assert!(!sid_ok(key, raw, "casa-oliva", 7));
        assert!(!sid_ok(key, &format!("{raw}_AAAAAAAAAAAAAAAA"), "casa-oliva", 7));
        assert!(!sid_ok(b"", &s, "casa-oliva", 7));
        assert_eq!(sign_sid(b"", raw, "casa-oliva", 7), raw);
    }

    #[test]
    fn api_key_needs_dev() {
        let k = "ci-only-dummy-key-not-a-secref";
        assert!(api_key_ok(true, Some(k), Some(k)));
        assert!(!api_key_ok(false, Some(k), Some(k)), "x-key must be ignored without MV_DEV=1");
        assert!(!api_key_ok(true, Some("short"), Some("short")));
        assert!(!api_key_ok(true, Some(k), Some("ci-only-dummy-key-not-a-secreX")));
        assert!(!api_key_ok(true, None, Some(k)));
    }

    #[test]
    fn script_json() {
        let j = r#"{"a":"</script><!-- & \u2028"}"#;
        let s = json_for_script(j);
        assert!(!s.contains('<') && !s.contains('>') && !s.contains('&'));
        assert!(s.contains("\\u003c/script\\u003e\\u003c!-- \\u0026"));
    }

    #[test]
    fn svg_keeps_seeded_logo() {
        let logo = r#"<g fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 41C17 31 26 20 39 8"/><path d="M17 31c-6-1-9-5-9-10 6 0 9 4 9 10Z"/></g><ellipse cx="12.5" cy="33" rx="3.3" ry="4.3" transform="rotate(-35 12.5 33)" fill="currentColor"/>"#;
        assert_eq!(sanitize_svg_mark(logo).unwrap(), logo);
    }

    #[test]
    fn svg_root_scaled_and_metadata_dropped() {
        let f = r##"<?xml version="1.0"?><!-- made in X --><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96" id="x"><title>Logo</title><circle cx="48" cy="48" r="40" fill="#c0392b" class="a"/></svg>"##;
        assert_eq!(sanitize_svg_mark(f).unwrap(), r##"<g transform="translate(0 0) scale(0.5)"><circle cx="48" cy="48" r="40" fill="#c0392b"/></g>"##);
    }

    #[test]
    fn svg_rejects_active_content() {
        for bad in [
            r#"<script>alert(1)</script>"#,
            r#"<path d="M0 0" onload="alert(1)"/>"#,
            r##"<path d="M0 0" fill="url(#x)"/>"##,
            r#"<path d="M0 0" fill="url(https://evil/x)"/>"#,
            r#"<image href="https://evil/x.png"/>"#,
            r##"<use xlink:href="#a"/>"##,
            r#"<a href="javascript:alert(1)"><path d="M0 0"/></a>"#,
            r#"<foreignObject><div>x</div></foreignObject>"#,
            r#"<path d="M0 0" style="fill:red"/>"#,
            r#"<!DOCTYPE svg [<!ENTITY x "y">]><path d="M0 0"/>"#,
            r#"<path d="M0 0"/></g>"#,
            r#"<g><path d="M0 0"/>"#,
            r#"<path d="M0 0" fill="red"/>text"#,
            r#"<path d="M0 0" fill="&quot;"/>"#,
            r#"<path d="M0 0" fill='x"><script>'/>"#,
            r#"<style>*{}</style>"#,
            r#"<animate attributeName="href" begin="0"/>"#,
            r#""#,
        ] {
            assert!(sanitize_svg_mark(bad).is_err(), "should refuse: {bad}");
        }
    }
}
