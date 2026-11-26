//! Hostile sizes and shapes return errors or a bounded result.
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)
)]

mod support;

use openworkplace_sanitizer::{Error, Limits, Options, sanitize_html, sanitize_text, to_html};

fn run(html: &str) -> Result<String, Error> {
    sanitize_html(html, &Options::default()).map(|d| to_html(&d))
}

#[test]
fn input_size() {
    let big = "a".repeat(Limits::default().max_input_bytes + 1);
    assert_eq!(run(&big), Err(Error::InputTooLarge));
    assert_eq!(
        sanitize_text(&big, &Options::default()).map(|_| ()),
        Err(Error::InputTooLarge)
    );
    assert_eq!(Error::InputTooLarge.code(), "input_too_large");
}

#[test]
fn depth() {
    assert!(run(&"<div>".repeat(100)).is_ok());
    for tag in ["<div>", "<span>", "<b>", "<table><tr><td>", "<ul><li>"] {
        assert_eq!(
            run(&tag.repeat(100_000 / tag.len() * 4)),
            Err(Error::TooDeep),
            "{tag}"
        );
    }
    assert_eq!(run(&"<svg>".repeat(50_000)), Err(Error::TooDeep));
    assert_eq!(run(&"<template>".repeat(20_000)), Err(Error::TooDeep));
}

#[test]
fn nodes() {
    assert_eq!(run(&"<br>".repeat(150_000)), Err(Error::TooManyNodes));
    assert_eq!(run(&"<!---->".repeat(150_000)), Err(Error::TooManyNodes));
}

#[test]
fn attributes_per_tag() {
    let attrs: String = (0..100_000).map(|i| format!(" a{i}")).collect();
    assert_eq!(run(&format!("<div{attrs}>")), Err(Error::TooManyAttributes));
    // A quoted ">" does not end the tag, and neither does text that looks like a raw element.
    let quoted: String = (0..5_000).map(|i| format!(" a{i}=\">\"")).collect();
    assert_eq!(
        run(&format!("<div{quoted}>")),
        Err(Error::TooManyAttributes)
    );
    assert_eq!(
        run(&format!("<style><a x=\"</style><div{attrs}>")),
        Err(Error::TooManyAttributes)
    );
}

#[test]
fn repeated_body_attributes_are_bounded() {
    let tags: String = (0..60_000).map(|i| format!("<body a{i}=1>")).collect();
    assert!(run(&tags).is_ok());
}

#[test]
fn amplification_by_reconstructed_formatting_elements() {
    let html = format!(
        "<p><b title=\"{}\"></p>{}",
        "t".repeat(500_000),
        "<p>x</p>".repeat(20_000)
    );
    assert_eq!(run(&html), Err(Error::OutputTooLarge));
    let many: String = (0..200).map(|i| format!("<b id={i}>")).collect();
    let result = run(&format!("<p>{many}</p>{}", "<p>x</p>".repeat(20_000)));
    assert_eq!(result, Err(Error::TooManyNodes));
}

#[test]
fn reference_flood_is_capped_and_counted() {
    let html: String = (0..5_000)
        .map(|i| format!("<img src=//t.example/{i}>"))
        .collect();
    let doc = sanitize_html(&html, &Options::default()).unwrap();
    assert_eq!(doc.remote_refs().len(), Limits::default().max_refs);
    assert_eq!(
        doc.report().refs_omitted,
        5_000 - Limits::default().max_refs as u32
    );
    support::assert_inert(&to_html(&doc));
}

#[test]
fn css_bombs() {
    for css in [
        "a{".repeat(100_000),
        "(".repeat(200_000),
        "a{b:".to_string() + &"f(".repeat(100_000),
        "@media screen{".repeat(30_000),
        "a,".repeat(100_000) + "a{color:red}",
        "a ".repeat(100_000) + "{color:red}",
        "p{color:red}".repeat(30_000),
        "p{width:1e999999px;height:-1e999999px;margin:NaN}".to_string(),
    ] {
        let a = run(&format!("<style>{css}</style><p>x</p>")).unwrap();
        support::assert_inert(&a);
        let b = run(&format!("<p style=\"{css}\">x</p>")).unwrap();
        support::assert_inert(&b);
    }
}

#[test]
fn odd_documents() {
    for html in [
        "",
        "\0\0\0",
        "<",
        "</",
        "<!",
        "<!--",
        "<![CDATA[",
        "<plaintext><img src=//t.example>",
        "<frameset></frameset><img src=//t.example>",
        "</p></br></body></html>",
        "<a><table><a></table><p><a></a></a>",
        "<pre>\n\nx</pre>",
    ] {
        support::assert_inert(&run(html).unwrap());
    }
}
