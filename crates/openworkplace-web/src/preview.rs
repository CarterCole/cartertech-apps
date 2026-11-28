//! A preview of a file. An image or text becomes a page for `iframe sandbox="" srcdoc`,
//! whose own policy allows nothing but a `data:` image and its inline style, so nothing
//! in such a file can run or load anything. A PDF's octets go to the PDF.js frame
//! instead (`pdf/frame.js`), which runs only the app's vendored scripts, in an opaque
//! origin. What a file is, is told from its bytes; what its writer said it is, counts
//! for nothing but to show text.

use data_encoding::BASE64;

/// The largest file previewed.
pub const MAX_PREVIEW: u64 = 32 << 20;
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

/// What is shown of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// The document of a frame that runs and loads nothing.
    Page(String),
    /// A PDF, for the PDF frame.
    Pdf(Vec<u8>),
}

/// What to show of a file, or why there is nothing.
pub fn document(data: Vec<u8>, media_type: &str) -> Result<Preview, &'static str> {
    if data.len() as u64 > MAX_PREVIEW {
        return Err("This file is too large to preview. Download it instead.");
    }
    match kind(&data, media_type) {
        Some(Kind::Image(media)) => Ok(Preview::Page(page(&img(media, &data, "The image")))),
        Some(Kind::Pdf) => Ok(Preview::Pdf(data)),
        Some(Kind::Text) => {
            let text = String::from_utf8_lossy(&data);
            let mut end = text.len().min(MAX_TEXT);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let more = if end < text.len() { "\n…" } else { "" };
            let shown = text.get(..end).unwrap_or_default();
            Ok(Preview::Page(page(&format!(
                "<pre>{}{more}</pre>",
                escaped(shown)
            ))))
        }
        None => Err("There is no preview of this kind of file. Download it instead."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame's document of a file that is not a PDF.
    fn shown(data: Vec<u8>, media_type: &str) -> String {
        match document(data, media_type).unwrap() {
            Preview::Page(page) => page,
            Preview::Pdf(_) => panic!("not a page"),
        }
    }

    #[test]
    fn a_pdf_goes_to_its_frame_as_it_is() {
        // Whatever it holds, and whatever its writer called it, it never becomes markup.
        let data = b"%PDF-1.7 <script>alert(1)</script>".to_vec();
        for media in ["text/html", "application/pdf", ""] {
            assert_eq!(
                document(data.clone(), media),
                Ok(Preview::Pdf(data.clone()))
            );
        }
        let large = vec![b'%'; MAX_PREVIEW as usize + 1];
        assert!(document(large, "application/pdf").is_err());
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
            let shown = shown(hostile.to_vec(), media);
            assert!(!shown.contains("<script") && !shown.contains("<img src=x"));
            assert!(shown.contains("&lt;script"));
            assert!(shown.contains("default-src 'none'"));
        }
        // A file that only begins like an image stays data of an image.
        let fake = b"GIF89a\"><script>alert(1)</script>".to_vec();
        let shown = shown(fake, "image/gif");
        assert!(!shown.contains("<script"));
    }
}
