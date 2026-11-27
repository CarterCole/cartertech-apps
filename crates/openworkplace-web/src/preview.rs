//! A preview of a file, as a page for `iframe sandbox="" srcdoc`: an image or the pages
//! of a PDF as `data:` images, or text. The page's own policy allows nothing but those
//! images and its inline style, so nothing in a file can run or load anything. What a
//! file is, is told from its bytes; what its writer said it is, counts for nothing but
//! to show text.

use std::sync::Arc;

use data_encoding::BASE64;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

/// The largest file previewed.
pub const MAX_PREVIEW: u64 = 32 << 20;
/// The most pages of a PDF drawn.
pub const MAX_PAGES: usize = 10;
/// The widest and tallest a page is drawn, in pixels.
const PAGE: (f32, f32) = (900.0, 1600.0);
/// The most text shown, in octets.
const MAX_TEXT: usize = 200_000;

/// What the bytes are, as far as a preview goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A raster image of this media type. Never SVG, which is a document.
    Image(&'static str),
    /// A PDF.
    Pdf,
    /// UTF-8 text.
    Text,
}

/// What can be shown of `data`, whose writer called it `media_type`.
pub fn kind(data: &[u8], media_type: &str) -> Option<Kind> {
    let image = [
        (&b"\x89PNG\r\n\x1a\n"[..], "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
    ]
    .into_iter()
    .find(|(magic, _)| data.starts_with(magic));
    if let Some((_, media)) = image {
        return Some(Kind::Image(media));
    }
    if data.get(..4) == Some(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Some(Kind::Image("image/webp"));
    }
    if data.get(4..12) == Some(b"ftypavif") {
        return Some(Kind::Image("image/avif"));
    }
    if data.starts_with(b"%PDF-") {
        return Some(Kind::Pdf);
    }
    let textual = media_type.starts_with("text/")
        || matches!(
            media_type,
            "application/json" | "application/xml" | "image/svg+xml"
        );
    (textual && !data.contains(&0) && std::str::from_utf8(data).is_ok()).then_some(Kind::Text)
}

/// A page of the app's own making around `body`, which is markup it wrote.
fn page(body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         img-src data:; style-src 'unsafe-inline'\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <style>body{{margin:0;padding:12px;background:#eceef2;color:#17202e;\
         font:14px/1.5 system-ui,sans-serif}}img{{display:block;max-width:100%;\
         margin:0 auto 12px;background:#fff}}pre{{white-space:pre-wrap;\
         overflow-wrap:anywhere;background:#fff;padding:12px;margin:0}}</style></head>\
         <body>{body}</body></html>"
    )
}

fn escaped(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&#39;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

fn img(media: &str, data: &[u8], what: &str) -> String {
    format!(
        "<img alt=\"{what}\" src=\"data:{media};base64,{}\">",
        BASE64.encode(data)
    )
}

/// The first pages of a PDF, drawn.
fn pdf(data: Vec<u8>) -> Result<String, &'static str> {
    let pdf = Pdf::new(Arc::new(data)).map_err(|_| "This PDF cannot be read here.")?;
    let pages = pdf.pages();
    let cache = RenderCache::new();
    let settings = InterpreterSettings::default();
    let mut body = String::new();
    for (n, one) in pages.iter().take(MAX_PAGES).enumerate() {
        let (width, height) = one.render_dimensions();
        if !(width >= 1.0 && height >= 1.0) {
            continue;
        }
        let scale = (PAGE.0 / width).min(PAGE.1 / height).min(2.0);
        let drawn = hayro::render(
            one,
            &cache,
            &settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let png = drawn
            .into_png()
            .map_err(|_| "A page of this PDF cannot be drawn.")?;
        body.push_str(&img("image/png", &png, &format!("Page {}", n + 1)));
    }
    if body.is_empty() {
        return Err("This PDF has no page that can be drawn.");
    }
    if pages.len() > MAX_PAGES {
        body.push_str(&format!(
            "<p>The first {MAX_PAGES} of {} pages. Download the file to see the rest.</p>",
            pages.len()
        ));
    }
    Ok(page(&body))
}

/// The frame's document for a file, or why there is none.
pub fn document(data: Vec<u8>, media_type: &str) -> Result<String, &'static str> {
    if data.len() as u64 > MAX_PREVIEW {
        return Err("This file is too large to preview. Download it instead.");
    }
    match kind(&data, media_type) {
        Some(Kind::Image(media)) => Ok(page(&img(media, &data, "The image"))),
        Some(Kind::Pdf) => pdf(data),
        Some(Kind::Text) => {
            let text = String::from_utf8_lossy(&data);
            let mut end = text.len().min(MAX_TEXT);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let more = if end < text.len() { "\n…" } else { "" };
            let shown = text.get(..end).unwrap_or_default();
            Ok(page(&format!("<pre>{}{more}</pre>", escaped(shown))))
        }
        None => Err("There is no preview of this kind of file. Download it instead."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF with a filled rectangle, with an offset table that is right.
    fn small_pdf() -> Vec<u8> {
        let content = "1 0 0 rg 10 10 80 80 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            out.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        out.extend(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
        );
        out
    }

    #[test]
    fn a_pdf_page_becomes_an_image() {
        let shown = document(small_pdf(), "application/octet-stream").unwrap();
        assert!(shown.contains("alt=\"Page 1\" src=\"data:image/png;base64,iVBOR"));
        assert!(document(b"%PDF-1.7 nothing else".to_vec(), "").is_err());
    }

    #[test]
    fn what_a_file_is_comes_from_its_bytes() {
        assert_eq!(
            kind(b"\x89PNG\r\n\x1a\nrest", "text/html"),
            Some(Kind::Image("image/png"))
        );
        assert_eq!(
            kind(b"RIFF....WEBPVP8 ", ""),
            Some(Kind::Image("image/webp"))
        );
        assert_eq!(kind(b"<svg/>", "image/svg+xml"), Some(Kind::Text));
        assert_eq!(kind(b"<svg/>", "image/png"), None);
        assert_eq!(kind(b"a\0b", "text/plain"), None);
        assert_eq!(kind(b"MZ", "application/octet-stream"), None);
    }

    #[test]
    fn nothing_in_a_file_becomes_markup_or_a_request() {
        let hostile = b"<script src=\"https://evil.example/x.js\"></script><img src=x>";
        for media in ["text/html", "image/svg+xml", "text/plain"] {
            let shown = document(hostile.to_vec(), media).unwrap();
            assert!(!shown.contains("<script") && !shown.contains("<img src=x"));
            assert!(shown.contains("&lt;script"));
            assert!(shown.contains("default-src 'none'"));
        }
        // A file that only begins like an image stays data of an image.
        let fake = b"GIF89a\"><script>alert(1)</script>".to_vec();
        let shown = document(fake, "image/gif").unwrap();
        assert!(!shown.contains("<script"));
    }
}
