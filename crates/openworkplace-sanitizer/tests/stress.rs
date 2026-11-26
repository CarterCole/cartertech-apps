//! Largest hostile inputs: each must finish quickly.
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)
)]

use openworkplace_sanitizer::{Limits, Options, sanitize_html, sanitize_text, to_html};

/// `unit` repeated, with a running number in place of `#`, up to the input limit.
fn fill(prefix: &str, unit: &str) -> String {
    let max = Limits::default().max_input_bytes;
    let mut out = String::from(prefix);
    for i in 0.. {
        let next = unit.replace('#', &i.to_string());
        if out.len() + next.len() > max {
            break;
        }
        out.push_str(&next);
    }
    out
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "slow without optimisation: cargo test --release"
)]
fn largest_inputs_finish() {
    let long_host = "\u{e9}a".repeat(600);
    let long_base = format!("<base href=\"https://t.example/{}/\">", "b".repeat(900));
    let attrs: String = (0..1000).map(|i| format!(" a{i}")).collect();
    let cases = [
        fill("", "x"),
        fill("", "&"),
        fill("", "<"),
        fill("", "</"),
        fill("", "<a "),
        fill("", "<!--"),
        fill("", "<p>"),
        fill("", "</p>"),
        fill("", "<b>x"),
        fill("", "<b a=#>"),
        fill("", "<p><b a=#></p>"),
        fill("", "<a><div>"),
        fill("", "<b><i></b></i>"),
        fill("", "<a><table><a>"),
        fill("", "<table><b><tr></b>x"),
        fill("<table>", "x<td></td>"),
        fill("<table>", "<br>"),
        fill("", &format!("<div{attrs}></div>")),
        fill("", &format!("<b{attrs}></b>")),
        fill("", "<html a#>"),
        fill("", "<img src=//t.example/#>"),
        fill(&long_base, "<img src=#>"),
        fill("<img srcset=\"", "//t.example/# 1x,"),
        fill("", &format!("<img src=\"//{long_host}#.example/\">")),
        fill("<picture><source srcset=//t.example/a>", "<img>"),
        fill("<style>", ".a#{background:url(//t.example/#)}"),
        fill("", "<style>a{}</style>"),
        fill("<p style=\"", "color:red;"),
        fill("<p style=\"font-family:", "a "),
        fill("<style>", "a b c d e f g,"),
        fill("<style>", "@media screen{"),
    ];
    for (i, html) in cases.iter().enumerate() {
        let start = std::time::Instant::now();
        let result =
            sanitize_html(html, &Options::default()).map(|d| to_html(&d).len() + d.text().len());
        let took = start.elapsed();
        println!("{i}: {took:?} {result:?}");
        assert!(took.as_secs() < 20, "case {i} took {took:?}");
    }
    for text in [
        fill("", "http:"),
        fill("", "http://a.example/# "),
        fill("http://", ")"),
        fill("", "mailto:."),
    ] {
        let start = std::time::Instant::now();
        let _ = sanitize_text(&text, &Options::default());
        println!("text: {:?}", start.elapsed());
        assert!(start.elapsed().as_secs() < 20);
    }
}
