//! The hostile corpus of docs/research/tracking.md: nothing remote may survive.
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)
)]

mod support;
#[path = "support/vectors.rs"]
mod vectors;

use openworkplace_sanitizer::{Document, Options, RefKind, sanitize_html, to_html};
use support::assert_inert;
use vectors::VECTORS;

fn run(html: &str) -> Document {
    sanitize_html(html, &Options::default()).unwrap()
}

/// Everything a renderer can see: the tree, the style rules and the serialized form.
fn surfaces(doc: &Document) -> String {
    format!(
        "{:?}\n{:?}\n{}",
        doc.nodes().collect::<Vec<_>>(),
        doc.styles(),
        to_html(doc)
    )
}

#[test]
fn corpus_is_complete() {
    assert_eq!(VECTORS.len(), 136);
}

#[test]
fn no_vector_leaves_anything_remote() {
    for v in VECTORS {
        let doc = run(v.html);
        let seen = surfaces(&doc);
        assert!(!seen.contains("canary"), "{} survived: {seen}", v.id);
        assert_inert(&to_html(&doc));
    }
}

#[test]
fn vectors_survive_wrapping_in_hostile_contexts() {
    let wrappers = [
        ("<table>", "</table>"),
        ("<svg>", "</svg>"),
        ("<math><mtext>", "</mtext></math>"),
        ("<p><b><i>", "</p>x</i></b>"),
        ("<template>", "</template>"),
        ("<noscript>", "</noscript>"),
        ("<form><math><mtext></form><form><mglyph><style></math>", ""),
        ("<html><head>", "</head><body></body></html>"),
        ("<textarea>", "</textarea>"),
        ("<select>", "</select>"),
        ("<!doctype html><frameset>", "</frameset>"),
    ];
    for v in VECTORS {
        for (before, after) in wrappers {
            let doc = run(&format!("{before}{}{after}", v.html));
            let html = to_html(&doc);
            assert!(
                !format!("{:?}", doc.styles()).contains("canary"),
                "{}",
                v.id
            );
            assert_inert(&html);
        }
    }
}

/// Vectors whose URL is code, inert text, a click target or not a URL at all.
const NO_REF: &[&str] = &[
    "c30", "h17", "h33", "h37", "h38", "h39", "h40", "h44", "h45", "h49", "h54", "s15", "u08",
];

#[test]
fn every_removed_reference_is_listed() {
    for v in VECTORS {
        let doc = run(v.html);
        let found = doc.remote_refs().iter().any(|r| r.url.contains("canary"));
        assert_eq!(
            found,
            !NO_REF.contains(&v.id),
            "{}: {:?}",
            v.id,
            doc.remote_refs()
        );
    }
}

#[test]
fn the_six_that_pass_sandbox_and_csp() {
    // prerender, preconnect, dns-prefetch, iframe, frame (and meta refresh with scripts).
    let expected = [
        ("h28", RefKind::LinkHint),
        ("h63", RefKind::LinkHint),
        ("h27", RefKind::LinkHint),
        ("h64", RefKind::LinkHint),
        ("h26", RefKind::LinkHint),
        ("h16", RefKind::Frame),
        ("h18", RefKind::Frame),
        ("h32", RefKind::Refresh),
    ];
    for (id, kind) in expected {
        let v = VECTORS.iter().find(|v| v.id == id).unwrap();
        let doc = run(v.html);
        assert!(
            doc.remote_refs().iter().any(|r| r.kind == kind),
            "{id}: {:?}",
            doc.remote_refs()
        );
        let html = to_html(&doc);
        for word in ["<link", "<meta", "<iframe", "<frame", "canary"] {
            assert!(!html.contains(word), "{id}: {html}");
        }
    }
}

#[test]
fn obfuscated_urls_resolve_as_a_browser_would() {
    for id in ["u01", "u02", "u03", "u04", "u05", "u06", "u07", "u09"] {
        let v = VECTORS.iter().find(|v| v.id == id).unwrap();
        let doc = run(v.html);
        let host = format!("v{id}.canary.test");
        let r = &doc.remote_refs()[0];
        assert!(
            r.url.starts_with(&format!("http://{host}/"))
                || r.url.starts_with(&format!("https://{host}/")),
            "{id}: {}",
            r.url
        );
        assert_eq!(r.kind, RefKind::Image);
    }
}

#[test]
fn base_href_resolves_for_the_list_only() {
    let doc = run(r#"<base href="https://t.example/p/"><img src="rel.png">"#);
    assert!(
        doc.remote_refs()
            .iter()
            .any(|r| r.url == "https://t.example/p/rel.png")
    );
    assert!(!to_html(&doc).contains("t.example"));
}

#[test]
fn relative_urls_without_a_base_are_not_remote() {
    let doc = run(r##"<img src="rel.png"><a href="#x">y</a><a href="/z">z</a>"##);
    assert!(doc.remote_refs().is_empty());
    assert!(doc.links().is_empty());
}

#[test]
fn ordinary_mail_keeps_its_content_and_formatting() {
    let doc = run(concat!(
        r#"<html><head><style>.big{font-size:20px;color:#ff0000}"#,
        r#"@media only screen and (max-width: 600px){td.col{display:block;width:100% !important}}"#,
        r##"</style></head><body bgcolor="#eeeeee" style="margin:0">"##,
        r#"<table width="600" cellpadding="0"><tr><td class="col" align="center">"#,
        r#"<h1 style="font-family:'Helvetica Neue', Arial, sans-serif">Hello</h1>"#,
        r#"<p class="big">See <a href="https://example.com/offer">the offer</a>.</p>"#,
        r#"<ul><li>one</li></ul></td></tr></table></body></html>"#,
    ));
    let html = to_html(&doc);
    for part in [
        "Hello",
        "<h1",
        "Helvetica Neue",
        "font-size:20px",
        "color:#ff0000",
        "max-width:600px",
        "width:100%!important",
        r##"href="#ow-link-0""##,
        r#"width="600""#,
        r##"bgcolor="#eeeeee""##,
        r#"class="ow-big""#,
        "<li>one</li>",
    ] {
        assert!(html.contains(part), "missing {part} in {html}");
    }
    assert_eq!(doc.links()[0].url, "https://example.com/offer");
    assert!(doc.remote_refs().is_empty());
    assert!(doc.text().contains("See the offer."));
    assert_inert(&html);
}

#[test]
fn background_shorthand_keeps_the_colour() {
    let doc = run(r#"<div style="background:#aaa url('https://t.example/p')">x</div>"#);
    let html = to_html(&doc);
    assert!(html.contains("background-color:#aaaaaa"), "{html}");
    assert_eq!(doc.remote_refs()[0].kind, RefKind::Background);
}

#[test]
fn data_images_are_kept_only_for_raster_types() {
    let gif = "data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==";
    let doc = run(&format!(
        r#"<img src="{gif}"><img src="data:text/html;base64,PHA+"><img src="data:image/png;base64,PHN2Zz4=">"#
    ));
    let html = to_html(&doc);
    assert_eq!(html.matches("data:").count(), 1, "{html}");
    assert!(html.contains(gif));
}

#[test]
fn cid_images_become_part_references() {
    let doc = run(r#"<img src="cid:logo@x" alt="logo">"#);
    assert_eq!(doc.parts()[0].content_id, "logo@x");
    assert!(to_html(&doc).contains(r#"data-ow-part="0""#));
    assert!(doc.remote_refs().is_empty());
}

#[test]
fn script_and_odd_schemes_never_become_links() {
    let doc = run(concat!(
        r#"<a href="javascript:alert(1)">a</a><a href=" JaVa&#9;script:alert(1)">b</a>"#,
        r#"<a href="vbscript:x">c</a><a href="data:text/html,x">d</a>"#,
        r#"<a href="file:///etc/passwd">e</a><a href="mailto:a@example.com">f</a>"#,
    ));
    assert_eq!(doc.links().len(), 1);
    assert_eq!(doc.links()[0].url, "mailto:a@example.com");
}

#[test]
fn nothing_executable_or_clobbering_survives() {
    let doc = run(concat!(
        r#"<img name="getElementById" id="x" onload="a()"><form id="f"><input name="attributes">"#,
        r#"<button formaction="https://t.example">go</button></form>"#,
        r#"<textarea>typed &lt;img src=x&gt;</textarea>"#,
        r#"<div style="width:expression(alert(1));position:fixed;-moz-binding:url(x)">y</div>"#,
    ));
    let html = to_html(&doc);
    for bad in [
        "onload",
        "name=",
        "<form",
        "<input",
        "<button",
        "expression",
        "position",
    ] {
        assert!(!html.contains(bad), "{bad} in {html}");
    }
    assert!(html.contains("go"));
    assert!(html.contains("typed &lt;img src=x&gt;"));
    assert!(html.contains(r#"id="ow-x""#));
    assert_inert(&html);
}

#[test]
fn css_cannot_break_out_of_the_style_element() {
    let doc = run(concat!(
        r#"<style>.a\3c \2f style\3e {color:red}p{font-family:"</sty\6c e><img src=//t.example>"}"#,
        r#"#\3c x{color:red}.ok{color:blue}</style><p class="a&lt;/style&gt; ok">x</p>"#,
    ));
    let html = to_html(&doc);
    assert_eq!(html.matches("</style>").count(), 1, "{html}");
    assert!(!html.contains("<img"), "{html}");
    assert_inert(&html);
}

#[test]
fn text_is_escaped() {
    let doc = run("<p title='\"&lt;script&gt;'>&lt;img src=//t.example&gt; &amp;amp; a&#13;b</p>");
    let html = to_html(&doc);
    assert!(
        html.contains("&lt;img src=//t.example&gt; &amp;amp; a&#13;b"),
        "{html}"
    );
    assert!(html.contains("title=\"&quot;&lt;script&gt;\""), "{html}");
}

#[test]
fn plain_text_is_escaped_and_links_are_gated() {
    let doc = openworkplace_sanitizer::sanitize_text(
        "<img src=https://t.example/p>\nsee (https://example.com/a_(b)). Or mailto:a@example.com!",
        &Options::default(),
    )
    .unwrap();
    assert!(doc.remote_refs().is_empty());
    let urls: Vec<_> = doc.links().iter().map(|l| l.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://t.example/p",
            "https://example.com/a_(b)",
            "mailto:a@example.com"
        ]
    );
    let html = to_html(&doc);
    assert!(html.contains("&lt;img src="), "{html}");
    assert!(!html.contains("<img"));
    assert!(doc.text().contains("<img src=https://t.example/p>\nsee"));
}
