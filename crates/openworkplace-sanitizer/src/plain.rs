//! Plain text mail: one preformatted block with its links listed.

use crate::refs::Collector;
use crate::tree::{
    Attr, Component, DeclValue, Declaration, Document, Element, Keyword, Node, NodeId, Tag,
};
use crate::{Error, Options};

/// The next link at or after `from`: where it starts and ends.
fn next_link(text: &str, from: usize) -> Option<(usize, usize)> {
    let mut search = from;
    loop {
        let colon = search + text.get(search..)?.find(':')?;
        search = colon + 1;
        let start = ["https", "http", "mailto"].into_iter().find_map(|scheme| {
            let start = colon.checked_sub(scheme.len())?;
            let word = text.get(start..colon)?;
            let boundary = !text
                .get(..start)?
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
            (start >= from && boundary && word.eq_ignore_ascii_case(scheme)).then_some(start)
        });
        let Some(start) = start else { continue };
        let tail = text.get(start..)?;
        let end = tail
            .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(tail.len());
        let end = start + trimmed_length(tail.get(..end)?);
        if end > colon + 1 {
            return Some((start, end));
        }
        search = search.max(end);
    }
}

/// The length of a link without the punctuation of the sentence around it.
fn trimmed_length(link: &str) -> usize {
    let count = |c| link.matches(c).count();
    // Closing brackets stay while they match an opening one inside the link.
    let mut round = count(')').saturating_sub(count('('));
    let mut square = count(']').saturating_sub(count('['));
    let mut length = link.len();
    for c in link.chars().rev() {
        let strip = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '}' => true,
            ')' if round > 0 => {
                round -= 1;
                true
            }
            ']' if square > 0 => {
                square -= 1;
                true
            }
            _ => false,
        };
        if !strip {
            break;
        }
        length -= c.len_utf8();
    }
    length
}

pub(crate) fn text_document(text: &str, options: &Options) -> Result<Document, Error> {
    if text.len() > options.limits.max_input_bytes {
        return Err(Error::InputTooLarge);
    }
    let text: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|&c| c != '\0')
        .collect();
    let mut collector = Collector::new(options);
    let mut nodes = vec![Node::Element(Element {
        tag: Tag::Div,
        attrs: vec![Attr::Style(vec![Declaration {
            property: Keyword("white-space"),
            value: DeclValue::Components(vec![Component::Keyword(Keyword("pre-wrap"))]),
            important: false,
        }])],
        children: Vec::new(),
    })];
    let mut top = Vec::new();
    let mut written = 0;
    let mut from = 0;
    while let Some((start, end)) = next_link(&text, from) {
        from = end;
        // Leave room for this link, the text before it and the text after the last one.
        if nodes.len().saturating_add(4) > options.limits.max_nodes {
            break;
        }
        let Some(link_text) = text.get(start..end) else {
            break;
        };
        let Some(link) = collector.link(link_text) else {
            continue;
        };
        if let Some(before) = text.get(written..start).filter(|t| !t.is_empty()) {
            top.push(NodeId(nodes.len()));
            nodes.push(Node::Text(before.to_owned()));
        }
        let anchor = NodeId(nodes.len());
        top.push(anchor);
        nodes.push(Node::Element(Element {
            tag: Tag::A,
            attrs: vec![Attr::Link(link)],
            children: vec![NodeId(anchor.0 + 1)],
        }));
        nodes.push(Node::Text(link_text.to_owned()));
        written = end;
    }
    if let Some(rest) = text.get(written..).filter(|t| !t.is_empty()) {
        top.push(NodeId(nodes.len()));
        nodes.push(Node::Text(rest.to_owned()));
    }
    if let Some(Node::Element(root)) = nodes.first_mut() {
        root.children = top;
    }
    Ok(Document {
        nodes,
        styles: Vec::new(),
        refs: collector.refs,
        parts: collector.parts,
        links: collector.links,
        report: collector.report,
    })
}
