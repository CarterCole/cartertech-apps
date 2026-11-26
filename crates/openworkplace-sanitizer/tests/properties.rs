//! Random and structured hostile input: no panic, nothing remote, stable serialization.
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)
)]

mod support;
#[path = "support/vectors.rs"]
mod vectors;

use openworkplace_sanitizer::{Options, sanitize_html, sanitize_text, to_html};
use proptest::prelude::*;
use support::assert_inert;

fn fragment() -> impl Strategy<Value = String> {
    let pieces: Vec<&'static str> = vec![
        "<",
        ">",
        "</",
        "/",
        "\"",
        "'",
        "=",
        " ",
        "\n",
        "\r",
        "\0",
        "&",
        "&lt;",
        "&#13;",
        ";",
        ":",
        "{",
        "}",
        "(",
        ")",
        "\\",
        "@",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "div",
        "p",
        "a",
        "b",
        "table",
        "tr",
        "td",
        "style",
        "script",
        "svg",
        "math",
        "mtext",
        "mglyph",
        "foreignObject",
        "annotation-xml",
        "template",
        "noscript",
        "textarea",
        "title",
        "plaintext",
        "xmp",
        "iframe",
        "select",
        "option",
        "form",
        "img",
        "pre",
        "frameset",
        "frame",
        "link",
        "meta",
        "base",
        "head",
        "body",
        "html",
        " src=",
        " href=",
        " style=",
        " class=",
        " id=",
        " title=",
        " background=",
        " srcset=",
        " encoding=text/html ",
        "url(",
        "image-set(",
        "@import ",
        "@media screen",
        "background-image:",
        "background:",
        "color:red",
        "font-family:",
        "//t.example/x",
        "https://t.example/",
        "cid:a",
        "javascript:",
        "data:image/gif;base64,R0lGOD",
        ".x",
        "#y",
        "\u{e9}",
        "\u{2028}",
        "\u{feff}",
    ];
    prop_oneof![
        8 => proptest::sample::select(pieces).prop_map(str::to_owned),
        1 => (0..vectors::VECTORS.len()).prop_map(|i| vectors::VECTORS[i].html.to_owned()),
        1 => "\\PC{0,8}",
    ]
}

fn soup() -> impl Strategy<Value = String> {
    proptest::collection::vec(fragment(), 0..60).prop_map(|v| v.concat())
}

/// Nested elements with attributes that carry addresses in many forms.
fn markup() -> impl Strategy<Value = String> {
    let names = proptest::sample::select(vec![
        "a", "area", "b", "base", "body", "button", "col", "div", "embed", "font", "form", "frame",
        "frameset", "head", "html", "iframe", "image", "img", "input", "link", "math", "meta",
        "mi", "noscript", "object", "ol", "p", "picture", "pre", "script", "select", "source",
        "style", "svg", "table", "td", "template", "textarea", "title", "tr", "use", "video",
    ]);
    let attribute = proptest::sample::select(vec![
        "action",
        "alt",
        "archive",
        "background",
        "bgcolor",
        "class",
        "codebase",
        "content",
        "data",
        "face",
        "formaction",
        "height",
        "href",
        "http-equiv",
        "id",
        "lang",
        "name",
        "onerror",
        "ping",
        "poster",
        "rel",
        "src",
        "srcdoc",
        "srcset",
        "style",
        "title",
        "values",
        "width",
        "xlink:href",
    ]);
    let value = proptest::sample::select(vec![
        "https://t.example/a",
        "//t.example/b",
        "http:\\\\t.example\\c",
        "0;url=//t.example/d",
        "background:url(//t.example/e)",
        "background-image:image-set('//t.example/f' 1x)",
        "javascript:alert(1)",
        "//t.example/g 1x, //t.example/h 2x",
        "refresh",
        "stylesheet",
        "cid:x",
        "1",
        "100%",
        "\"><img src=//t.example/i>",
        "</style><img src=//t.example/j>",
        "a b",
        "#f00",
        "font-family:'a';color:red;width:1px",
        "",
    ]);
    let attributes = proptest::collection::vec((attribute, value.clone()), 0..4);
    let leaf = prop_oneof![value.prop_map(str::to_owned), soup()];
    leaf.prop_recursive(5, 48, 4, move |inner| {
        (
            names.clone(),
            attributes.clone(),
            proptest::collection::vec(inner, 0..4),
            any::<bool>(),
        )
            .prop_map(|(name, attributes, children, close)| {
                let mut out = format!("<{name}");
                for (key, value) in attributes {
                    let value = value.replace('&', "&amp;").replace('"', "&quot;");
                    out.push_str(&format!(" {key}=\"{value}\""));
                }
                out.push('>');
                out.push_str(&children.concat());
                if close {
                    out.push_str(&format!("</{name}>"));
                }
                out
            })
    })
}

fn check(html: &str) {
    if let Ok(doc) = sanitize_html(html, &Options::default()) {
        let out = to_html(&doc);
        assert_inert(&out);
        let visible = format!("{:?}", doc.styles());
        assert!(!visible.contains("t.example"), "{visible}");
        // A second pass over our own output also stays inert and finds nothing remote.
        let again = sanitize_html(&out, &Options::default()).unwrap();
        assert!(
            again.remote_refs().is_empty(),
            "{out}: {:?}",
            again.remote_refs()
        );
        assert_inert(&to_html(&again));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1024, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn tag_soup(html in soup()) {
        check(&html);
    }

    #[test]
    fn arbitrary_text(html in "\\PC{0,400}") {
        check(&html);
    }

    #[test]
    fn mutated_vectors(i in 0..vectors::VECTORS.len(), at in any::<prop::sample::Index>(), insert in fragment()) {
        let v = vectors::VECTORS[i].html;
        let mut pos = at.index(v.len() + 1);
        while !v.is_char_boundary(pos) {
            pos -= 1;
        }
        let (a, b) = v.split_at(pos);
        check(&format!("{a}{insert}{b}"));
        check(a);
        check(b);
    }

    #[test]
    fn structured_markup(html in markup()) {
        check(&html);
    }

    #[test]
    fn hostile_css(css in soup()) {
        check(&format!("<style>{css}</style><p style=\"{}\">x</p>", css.replace('"', "'")));
    }

    #[test]
    fn plain_text(text in soup()) {
        let doc = sanitize_text(&text, &Options::default()).unwrap();
        prop_assert!(doc.remote_refs().is_empty());
        assert_inert(&to_html(&doc));
    }
}
