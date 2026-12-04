//! Pratinjau tautan bookmark: judul, deskripsi, dan og:image dari HTML halaman.
//!
//! Hanya http(s), batas waktu, dan batas ukuran: HTML dibaca maksimal [`HTML_LIMIT`] byte (cukup
//! untuk `<head>`), gambar maksimal [`IMAGE_LIMIT`] dan hanya format yang bisa ditampilkan.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use digidaw_finder_core::LinkPreview;
use ureq::ResponseExt;

pub const HTML_LIMIT: u64 = 512 * 1024;
pub const IMAGE_LIMIT: u64 = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh) DigidawFinder/0.1 link-preview";
/// Teks yang disimpan dipotong agar config tetap kecil.
const MAX_TEXT: usize = 300;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(5)
        .user_agent(USER_AGENT)
        .build()
        .new_agent()
}

fn is_http(url: &str) -> bool {
    let l = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    l.starts_with("https://") || l.starts_with("http://")
}

/// Ambil halaman lalu baca metadata-nya. Blocking; jalankan di pool I/O.
pub fn fetch_link_preview(url: &str) -> Result<LinkPreview, String> {
    if !is_http(url) {
        return Err("only http(s) links are fetched".into());
    }
    let mut resp = agent().get(url).call().map_err(|e| e.to_string())?;
    let final_url = resp.get_uri().to_string();
    let mime = resp.body().mime_type().unwrap_or("").to_ascii_lowercase();
    if !mime.is_empty() && !mime.contains("html") {
        // PDF, gambar, dll.: tidak ada metadata yang bisa dibaca.
        return Ok(LinkPreview::default());
    }
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(HTML_LIMIT)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let html = String::from_utf8_lossy(&bytes);
    Ok(parse_preview(&html, &final_url))
}

/// Path cache untuk gambar `url` (tanpa ekstensi; ekstensi mengikuti jenis gambar).
fn cache_stem(url: &str, dir: &Path) -> PathBuf {
    let hash = blake3::hash(url.as_bytes()).to_hex();
    dir.join(&hash.as_str()[..24])
}

const IMAGE_EXTS: [&str; 4] = ["png", "jpg", "gif", "webp"];

/// Gambar yang sudah ada di cache, jika ada.
pub fn cached_image(url: &str, dir: &Path) -> Option<PathBuf> {
    let stem = cache_stem(url, dir);
    IMAGE_EXTS
        .iter()
        .map(|e| stem.with_extension(e))
        .find(|p| p.is_file())
}

/// Unduh gambar ke cache (atau pakai yang sudah ada). Blocking.
pub fn fetch_image(url: &str, dir: &Path) -> Result<PathBuf, String> {
    if let Some(p) = cached_image(url, dir) {
        return Ok(p);
    }
    if !is_http(url) {
        return Err("only http(s) images are fetched".into());
    }
    let mut resp = agent().get(url).call().map_err(|e| e.to_string())?;
    let ext = match resp.body().mime_type().unwrap_or("") {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        other => return Err(format!("unsupported image type “{other}”")),
    };
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(IMAGE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > IMAGE_LIMIT {
        return Err("image is too large".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = cache_stem(url, dir).with_extension(ext);
    // Tulis ke file sementara lalu rename agar pembaca tidak melihat file setengah jadi.
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

// ---- Parsing HTML ------------------------------------------------------------------------------

/// Baca judul/deskripsi/gambar dari HTML. `base` = URL akhir (setelah redirect) untuk
/// menyelesaikan path gambar relatif.
pub fn parse_preview(html: &str, base: &str) -> LinkPreview {
    let mut og_title = None;
    let mut og_desc = None;
    let mut desc = None;
    let mut image = None;
    for tag in tags(html, "meta") {
        let key = attr(tag, "property")
            .or_else(|| attr(tag, "name"))
            .map(|k| k.to_ascii_lowercase());
        let Some(content) = attr(tag, "content").map(|c| clean(&c)) else {
            continue;
        };
        if content.is_empty() {
            continue;
        }
        match key.as_deref() {
            Some("og:title" | "twitter:title") => {
                og_title.get_or_insert(content);
            }
            Some("og:description" | "twitter:description") => {
                og_desc.get_or_insert(content);
            }
            Some("description") => {
                desc.get_or_insert(content);
            }
            Some("og:image" | "og:image:url" | "og:image:secure_url" | "twitter:image") => {
                image.get_or_insert(content);
            }
            _ => {}
        }
    }
    let title = og_title
        .or_else(|| title_tag(html))
        .filter(|t| !t.is_empty());
    LinkPreview {
        title,
        description: og_desc.or(desc),
        image_url: image.and_then(|i| resolve_url(base, &i)),
    }
}

fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let n = needle.len();
    let bytes = hay.as_bytes();
    if from + n > bytes.len() {
        return None;
    }
    (from..=bytes.len() - n).find(|&i| bytes[i..i + n].eq_ignore_ascii_case(needle.as_bytes()))
}

/// Isi atribut setiap tag `<name …>` (teks di antara nama tag dan `>`).
fn tags<'a>(html: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    let open = format!("<{name}");
    let mut pos = 0;
    std::iter::from_fn(move || {
        loop {
            let start = find_ci(html, &open, pos)?;
            let after = start + open.len();
            // Pastikan nama tag utuh (`<meta ` bukan `<metadata`).
            let next = html.as_bytes().get(after).copied();
            let end = html[after..].find('>').map(|e| after + e)?;
            pos = end + 1;
            if matches!(next, Some(b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
                return Some(&html[after..end]);
            }
        }
    })
}

/// Nilai atribut (dengan kutip tunggal/ganda atau tanpa kutip).
fn attr(tag: &str, name: &str) -> Option<String> {
    let mut pos = 0;
    while let Some(i) = find_ci(tag, name, pos) {
        pos = i + name.len();
        let before_ok = i == 0 || tag.as_bytes()[i - 1].is_ascii_whitespace();
        let rest = tag[pos..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let value = match rest.chars().next()? {
            q @ ('"' | '\'') => rest[1..].split(q).next()?,
            _ => rest.split(|c: char| c.is_whitespace() || c == '/').next()?,
        };
        return Some(decode_entities(value));
    }
    None
}

fn title_tag(html: &str) -> Option<String> {
    let start = find_ci(html, "<title", 0)?;
    let open_end = start + html[start..].find('>')? + 1;
    let close = find_ci(html, "</title", open_end)?;
    Some(clean(&decode_entities(&html[open_end..close])))
}

/// Rapikan spasi dan potong teks panjang di batas karakter.
fn clean(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() <= MAX_TEXT {
        return joined;
    }
    let mut out: String = joined.chars().take(MAX_TEXT).collect();
    out.push('…');
    out
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // Entitas pendek (`&#x1F600;` = 9 byte); `;` jauh di belakang bukan entitas.
        let Some(end) = rest.find(';').filter(|&e| e <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Selesaikan URL relatif terhadap `base`. Hanya menghasilkan http(s).
pub fn resolve_url(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if is_http(href) {
        return Some(href.to_string());
    }
    let scheme_end = base.find("://")?;
    let scheme = &base[..scheme_end];
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    if href.contains(':') && !href.starts_with('/') && !href.starts_with('.') {
        // data:, javascript:, dll.
        let before_slash = href.split('/').next().unwrap_or(href);
        if before_slash.contains(':') {
            return None;
        }
    }
    let after_scheme = &base[scheme_end + 3..];
    let host_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let origin = &base[..scheme_end + 3 + host_end];
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    // Relatif terhadap folder halaman (tanpa query/fragmen).
    let path = &after_scheme[host_end..];
    let path = path.split(['?', '#']).next().unwrap_or("");
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for seg in href.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    Some(format!("{origin}/{}", parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_graph_and_fallbacks() {
        let html = r#"<!doctype html><html><head>
            <meta charset="utf-8"><metadata content="ignored">
            <TITLE> Plain   title &amp; more </TITLE>
            <meta name="description" content="Page description">
            <meta property='og:title' content="OG &quot;title&quot;" />
            <meta content="/img/card.png" property="og:image">
            </head><body>…</body></html>"#;
        let p = parse_preview(html, "https://example.com/blog/post?x=1");
        assert_eq!(p.title.as_deref(), Some("OG \"title\""));
        assert_eq!(p.description.as_deref(), Some("Page description"));
        assert_eq!(
            p.image_url.as_deref(),
            Some("https://example.com/img/card.png")
        );

        assert_eq!(decode_entities("a & b; é &amp;"), "a & b; é &");
        assert_eq!(decode_entities("café&"), "café&");
        let p = parse_preview("<title>Only &#x41;&#66;</title>", "https://a.b/");
        assert_eq!(p.title.as_deref(), Some("Only AB"));
        assert_eq!((p.description, p.image_url), (None, None));
        assert_eq!(parse_preview("", "https://a.b/"), LinkPreview::default());
    }

    #[test]
    fn long_text_is_trimmed() {
        let long = "word ".repeat(200);
        let p = parse_preview(&format!("<title>{long}</title>"), "https://a.b/");
        let t = p.title.unwrap();
        assert!(t.chars().count() == MAX_TEXT + 1 && t.ends_with('…'));
    }

    #[test]
    fn resolves_relative_urls() {
        let base = "https://example.com/a/b/page.html?q#f";
        assert_eq!(
            resolve_url(base, "img.png").unwrap(),
            "https://example.com/a/b/img.png"
        );
        assert_eq!(
            resolve_url(base, "../x.png").unwrap(),
            "https://example.com/a/x.png"
        );
        assert_eq!(
            resolve_url(base, "/root.png").unwrap(),
            "https://example.com/root.png"
        );
        assert_eq!(
            resolve_url(base, "//cdn.example.com/c.png").unwrap(),
            "https://cdn.example.com/c.png"
        );
        assert_eq!(
            resolve_url("https://example.com", "x.png").unwrap(),
            "https://example.com/x.png"
        );
        assert_eq!(
            resolve_url(base, "http://other.org/i.jpg").unwrap(),
            "http://other.org/i.jpg"
        );
        assert!(resolve_url(base, "data:image/png;base64,AAA").is_none());
        assert!(resolve_url(base, "javascript:alert(1)").is_none());
        assert!(resolve_url("file:///x", "a.png").is_none());
    }

    #[test]
    fn image_cache_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        let url = "https://example.com/og.png";
        assert!(cached_image(url, tmp.path()).is_none());
        let p = cache_stem(url, tmp.path()).with_extension("png");
        std::fs::write(&p, b"x").unwrap();
        assert_eq!(cached_image(url, tmp.path()), Some(p.clone()));
        // Sudah di cache → tidak ada akses jaringan.
        assert_eq!(fetch_image(url, tmp.path()).unwrap(), p);
        assert!(fetch_link_preview("file:///etc/hosts").is_err());
    }

    /// Butuh jaringan: `cargo test -p digidaw-finder-index live_link_preview -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_link_preview() {
        let p = fetch_link_preview("https://www.rust-lang.org").unwrap();
        eprintln!("{p:?}");
        assert!(p.title.is_some());
    }
}
