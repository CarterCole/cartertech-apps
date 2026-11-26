//! Shared test helpers: an independent re-parse of serialized output.

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ParseOpts, parse_document};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

const TAGS: &[&str] = &[
    "html",
    "head",
    "body",
    "style",
    "a",
    "abbr",
    "address",
    "b",
    "bdi",
    "bdo",
    "blockquote",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "samp",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
    "wbr",
];

const ATTRS: &[&str] = &[
    "align",
    "alt",
    "bgcolor",
    "border",
    "cellpadding",
    "cellspacing",
    "class",
    "color",
    "colspan",
    "data-ow-part",
    "data-ow-ref",
    "dir",
    "face",
    "height",
    "href",
    "id",
    "lang",
    "rowspan",
    "size",
    "src",
    "start",
    "style",
    "title",
    "type",
    "valign",
    "width",
];

/// Panics unless `html`, parsed as a browser would (with scripting on or off), holds only
/// allowlisted elements and attributes and nothing that could name a remote resource.
pub fn assert_inert(html: &str) {
    for scripting_enabled in [false, true] {
        let opts = ParseOpts {
            tree_builder: TreeBuilderOpts {
                scripting_enabled,
                ..Default::default()
            },
            ..Default::default()
        };
        let dom = parse_document(RcDom::default(), opts).one(html);
        let mut stack: Vec<Handle> = vec![dom.document.clone()];
        while let Some(node) = stack.pop() {
            if let NodeData::Element { name, attrs, .. } = &node.data {
                let tag = &*name.local;
                assert_eq!(
                    &*name.ns, "http://www.w3.org/1999/xhtml",
                    "foreign element {tag}"
                );
                assert!(TAGS.contains(&tag), "element <{tag}> in {html}");
                for attr in attrs.borrow().iter() {
                    check_attr(tag, &attr.name.local, &attr.value, html);
                }
                if tag == "style" {
                    for child in node.children.borrow().iter() {
                        if let NodeData::Text { contents } = &child.data {
                            check_css(&contents.borrow(), html);
                        }
                    }
                }
            }
            stack.extend(node.children.borrow().iter().cloned());
        }
    }
}

fn check_attr(tag: &str, name: &str, value: &str, html: &str) {
    assert!(
        ATTRS.contains(&name),
        "attribute {name} on <{tag}> in {html}"
    );
    match name {
        "href" => {
            assert_eq!(tag, "a");
            assert!(value.starts_with("#ow-link-"), "href {value}");
        }
        "src" => {
            assert_eq!(tag, "img");
            assert!(value.starts_with("data:image/"), "src {value}");
            assert!(!value.starts_with("data:image/svg"), "src {value}");
        }
        "style" => check_css(value, html),
        // Free text: shown to the reader, never dereferenced.
        "title" | "alt" => {}
        _ => assert!(
            !value.contains("//") && !value.contains(':'),
            "{name}={value}"
        ),
    }
}

/// Serialized CSS comes from typed values, so none of these can appear at all.
fn check_css(css: &str, html: &str) {
    let lower = css.to_ascii_lowercase();
    for bad in [
        "url(",
        "@import",
        "@font-face",
        "image-set",
        "cross-fade",
        "image(",
        "src(",
        "var(",
        "expression",
        "//",
        "\\",
        "<",
        "http",
    ] {
        assert!(!lower.contains(bad), "CSS contains {bad}: {css}\nin {html}");
    }
}
