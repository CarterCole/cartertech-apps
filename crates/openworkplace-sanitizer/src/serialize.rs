//! The render tree written as HTML.
//!
//! The output holds no address a browser could load: remote and part images become
//! `data-ow-ref` and `data-ow-part` markers, background images are left out, and links are
//! `#ow-link-N` fragments into [`Document::links`]. It is safe by construction because only
//! the sanitizer can make a [`Document`].

use std::fmt::Write;

use crate::tree::{
    Attr, Combinator, Component, Compound, DeclValue, Declaration, Document, ImageSource, Node,
    NodeId, Pseudo, Rgba, Selector, StyleRule, Tag,
};

/// Writes the document as an HTML fragment: its style rules, then the root element.
#[must_use]
pub fn to_html(doc: &Document) -> String {
    write_html(doc, Links::Fragment)
}

/// [`to_html`] with links that cannot be followed: each is a `data-ow-link` marker. For a
/// frame, where even a `#fragment` address resolves against the embedding page and would
/// navigate there.
#[must_use]
pub fn to_html_inert(doc: &Document) -> String {
    write_html(doc, Links::Inert)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Links {
    Fragment,
    Inert,
}

fn write_html(doc: &Document, links: Links) -> String {
    enum Step {
        Open(NodeId),
        Close(Tag),
    }
    let mut out = String::new();
    if !doc.styles.is_empty() {
        out.push_str("<style>");
        for rule in &doc.styles {
            style_rule(&mut out, rule);
        }
        out.push_str("</style>");
    }
    let mut stack = vec![Step::Open(doc.root())];
    while let Some(step) = stack.pop() {
        match step {
            Step::Close(tag) => {
                out.push_str("</");
                out.push_str(tag.name());
                out.push('>');
            }
            Step::Open(id) => match doc.node(id) {
                Some(Node::Text(text)) => escape(&mut out, text, false),
                Some(Node::Element(el)) => {
                    out.push('<');
                    out.push_str(el.tag.name());
                    if id == doc.root() {
                        root_attributes(&mut out, &el.attrs);
                    } else {
                        for attr in &el.attrs {
                            match attr {
                                Attr::Link(n) if links == Links::Inert => {
                                    quoted(&mut out, "data-ow-link", &n.to_string());
                                }
                                _ => attribute(&mut out, attr),
                            }
                        }
                    }
                    out.push('>');
                    if el.tag.is_void() {
                        continue;
                    }
                    // A parser drops one newline right after `<pre>`.
                    if el.tag == Tag::Pre
                        && let Some(Node::Text(text)) =
                            el.children.first().and_then(|c| doc.node(*c))
                        && text.starts_with('\n')
                    {
                        out.push('\n');
                    }
                    stack.push(Step::Close(el.tag));
                    stack.extend(el.children.iter().rev().map(|c| Step::Open(*c)));
                }
                None => {}
            },
        }
    }
    out
}

/// Escapes text, or an attribute value in double quotes.
fn escape(out: &mut String, text: &str, in_attribute: bool) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if in_attribute => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            '\0' => {}
            _ => out.push(c),
        }
    }
}

fn quoted(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape(out, value, true);
    out.push('"');
}

/// The root also carries the class that style rules are scoped under.
fn root_attributes(out: &mut String, attrs: &[Attr]) {
    let mut classes = String::from("ow-root");
    for attr in attrs {
        if let Attr::Class(own) = attr {
            for class in own {
                classes.push(' ');
                classes.push_str(class.as_str());
            }
        }
    }
    quoted(out, "class", &classes);
    for attr in attrs {
        if !matches!(attr, Attr::Class(_)) {
            attribute(out, attr);
        }
    }
}

fn attribute(out: &mut String, attr: &Attr) {
    match attr {
        Attr::Dir(v) => quoted(out, "dir", v.as_str()),
        Attr::Lang(v) => quoted(out, "lang", v.as_str()),
        Attr::Title(v) => quoted(out, "title", v),
        Attr::Alt(v) => quoted(out, "alt", v),
        Attr::Class(v) => {
            let classes: Vec<_> = v.iter().map(|c| c.as_str()).collect();
            quoted(out, "class", &classes.join(" "));
        }
        Attr::Id(v) => quoted(out, "id", v.as_str()),
        Attr::Width(n, unit) | Attr::Height(n, unit) => {
            let name = if matches!(attr, Attr::Width(..)) {
                "width"
            } else {
                "height"
            };
            let percent = if unit.as_str() == "%" { "%" } else { "" };
            quoted(out, name, &format!("{}{percent}", n.get()));
        }
        Attr::Align(v) => quoted(out, "align", v.as_str()),
        Attr::VAlign(v) => quoted(out, "valign", v.as_str()),
        Attr::ColSpan(v) => quoted(out, "colspan", &v.to_string()),
        Attr::RowSpan(v) => quoted(out, "rowspan", &v.to_string()),
        Attr::CellPadding(v) => quoted(out, "cellpadding", &v.to_string()),
        Attr::CellSpacing(v) => quoted(out, "cellspacing", &v.to_string()),
        Attr::Border(v) => quoted(out, "border", &v.to_string()),
        Attr::BgColor(v) | Attr::Color(v) => {
            let name = if matches!(attr, Attr::BgColor(_)) {
                "bgcolor"
            } else {
                "color"
            };
            let mut value = String::new();
            color(&mut value, *v);
            quoted(out, name, &value);
        }
        Attr::Face(v) => {
            let fonts: Vec<_> = v.iter().map(|f| f.as_str()).collect();
            quoted(out, "face", &fonts.join(","));
        }
        Attr::Size(v) => quoted(out, "size", v.as_str()),
        Attr::Start(v) => quoted(out, "start", &v.to_string()),
        Attr::ListType(v) => quoted(out, "type", v.as_str()),
        Attr::Style(v) => {
            let mut value = String::new();
            declarations(&mut value, v);
            if !value.is_empty() {
                quoted(out, "style", &value);
            }
        }
        Attr::Link(n) => quoted(out, "href", &format!("#ow-link-{n}")),
        Attr::Image(ImageSource::Remote(n)) => quoted(out, "data-ow-ref", &n.to_string()),
        Attr::Image(ImageSource::Part(n)) => quoted(out, "data-ow-part", &n.to_string()),
        Attr::Image(ImageSource::Data(image)) => quoted(
            out,
            "src",
            &format!("data:{};base64,{}", image.media_type(), image.base64()),
        ),
    }
}

fn color(out: &mut String, c: Rgba) {
    // Writing to a String cannot fail.
    let _ = write!(out, "#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
    if c.a != 255 {
        let _ = write!(out, "{:02x}", c.a);
    }
}

fn component(out: &mut String, value: &Component) {
    match value {
        Component::Keyword(k) => out.push_str(k.as_str()),
        Component::Number(n) => {
            let _ = write!(out, "{}", n.get());
        }
        Component::Dimension(n, unit) => {
            let _ = write!(out, "{}{}", n.get(), unit.as_str());
        }
        Component::Color(c) => color(out, *c),
        Component::Font(f) => {
            let _ = write!(out, "'{}'", f.as_str());
        }
        Component::Comma => out.push(','),
        Component::Slash => out.push('/'),
    }
}

fn declarations(out: &mut String, list: &[Declaration]) {
    let mut first = true;
    for declaration in list {
        let DeclValue::Components(values) = &declaration.value else {
            continue;
        };
        if !first {
            out.push(';');
        }
        first = false;
        out.push_str(declaration.property());
        out.push(':');
        let mut previous: Option<&Component> = None;
        for value in values {
            let separator = |c: &Component| matches!(c, Component::Comma | Component::Slash);
            if previous.is_some_and(|p| !separator(p)) && !separator(value) {
                out.push(' ');
            }
            // Two slashes in a row would read as the start of an address.
            if matches!(value, Component::Slash) && matches!(previous, Some(Component::Slash)) {
                out.push(' ');
            }
            component(out, value);
            previous = Some(value);
        }
        if declaration.important {
            out.push_str("!important");
        }
    }
}

fn compound(out: &mut String, c: &Compound) {
    let start = out.len();
    if let Some(tag) = c.tag {
        out.push_str(tag.name());
    }
    for class in &c.classes {
        out.push('.');
        out.push_str(class.as_str());
    }
    if let Some(id) = &c.id {
        out.push('#');
        out.push_str(id.as_str());
    }
    for pseudo in &c.pseudo {
        match pseudo {
            Pseudo::FirstChild => out.push_str(":first-child"),
            Pseudo::LastChild => out.push_str(":last-child"),
            Pseudo::NthChild(a, b) => {
                let _ = write!(out, ":nth-child({a}n{b:+})");
            }
        }
    }
    if out.len() == start && !c.root {
        out.push('*');
    }
}

fn selector(out: &mut String, s: &Selector) {
    out.push_str(".ow-root");
    if !s.first.root {
        out.push(' ');
    }
    compound(out, &s.first);
    for (combinator, next) in &s.rest {
        out.push(match combinator {
            Combinator::Descendant => ' ',
            Combinator::Child => '>',
        });
        compound(out, next);
    }
}

fn style_rule(out: &mut String, rule: &StyleRule) {
    let mut body = String::new();
    declarations(&mut body, &rule.declarations);
    if body.is_empty() {
        return;
    }
    if !rule.media.is_empty() {
        out.push_str("@media ");
        for (i, clause) in rule.media.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            if let Some(media) = clause.media {
                out.push_str(media.as_str());
            }
            for (j, (name, value)) in clause.features.iter().enumerate() {
                if j > 0 || clause.media.is_some() {
                    out.push_str(" and ");
                }
                out.push('(');
                out.push_str(name.as_str());
                out.push(':');
                component(out, value);
                out.push(')');
            }
        }
        out.push('{');
    }
    for (i, s) in rule.selectors.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        selector(out, s);
    }
    out.push('{');
    out.push_str(&body);
    out.push('}');
    if !rule.media.is_empty() {
        out.push('}');
    }
}
