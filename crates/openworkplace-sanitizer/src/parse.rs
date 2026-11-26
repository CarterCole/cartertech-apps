//! html5ever driving an arena, with bounds checked while parsing.

use std::borrow::Cow;
use std::cell::RefCell;

use html5ever::interface::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{
    Attribute, LocalName, Namespace, ParseOpts, QualName, local_name, ns, parse_document,
};

use crate::{Error, Limits};

/// Bytes fed to the parser between two bound checks.
const CHUNK: usize = 1024;
/// Attributes stored across the whole document, per allowed node.
const ATTRIBUTES_PER_NODE: usize = 4;

pub(crate) const DOCUMENT: usize = 0;

#[derive(Debug)]
pub(crate) enum Data {
    Document,
    Fragment,
    Element {
        name: QualName,
        attrs: Vec<Attribute>,
        template: Option<usize>,
        integration_point: bool,
    },
    Text(StrTendril),
    Ignored,
}

#[derive(Debug)]
pub(crate) struct DomNode {
    parent: Option<usize>,
    prev: Option<usize>,
    next: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
    depth: u32,
    pub(crate) data: Data,
}

#[derive(Debug, Default)]
pub(crate) struct Dom {
    nodes: Vec<DomNode>,
    max_depth: u32,
    attributes: usize,
}

impl Dom {
    pub(crate) fn node(&self, id: usize) -> Option<&DomNode> {
        self.nodes.get(id)
    }

    /// The children of `id`, in order.
    pub(crate) fn children(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        let first = self.node(id).and_then(|n| n.first);
        // Bounded by the node count, whatever the links say.
        std::iter::successors(first, |c| self.node(*c).and_then(|n| n.next)).take(self.nodes.len())
    }

    fn alloc(&mut self, data: Data) -> usize {
        self.nodes.push(DomNode {
            parent: None,
            prev: None,
            next: None,
            first: None,
            last: None,
            depth: 0,
            data,
        });
        self.nodes.len().saturating_sub(1)
    }

    fn set(&mut self, id: Option<usize>, change: impl FnOnce(&mut DomNode)) {
        if let Some(node) = id.and_then(|i| self.nodes.get_mut(i)) {
            change(node);
        }
    }

    fn detach(&mut self, id: usize) {
        let Some(node) = self.node(id) else { return };
        let (parent, prev, next) = (node.parent, node.prev, node.next);
        if parent.is_none() {
            return;
        }
        match prev {
            Some(_) => self.set(prev, |n| n.next = next),
            None => self.set(parent, |n| n.first = next),
        }
        match next {
            Some(_) => self.set(next, |n| n.prev = prev),
            None => self.set(parent, |n| n.last = prev),
        }
        self.set(Some(id), |n| {
            n.parent = None;
            n.prev = None;
            n.next = None;
        });
    }

    /// Links `child` into `parent` before `before`, or at the end.
    fn insert(&mut self, parent: usize, child: usize, before: Option<usize>) {
        if parent == child || before == Some(child) {
            return;
        }
        self.detach(child);
        let prev = match before {
            Some(b) => self.node(b).and_then(|n| n.prev),
            None => self.node(parent).and_then(|n| n.last),
        };
        let depth = self.node(parent).map_or(0, |n| n.depth).saturating_add(1);
        self.max_depth = self.max_depth.max(depth);
        self.set(Some(child), |n| {
            n.parent = Some(parent);
            n.prev = prev;
            n.next = before;
            n.depth = depth;
        });
        match prev {
            Some(_) => self.set(prev, |n| n.next = Some(child)),
            None => self.set(Some(parent), |n| n.first = Some(child)),
        }
        match before {
            Some(_) => self.set(before, |n| n.prev = Some(child)),
            None => self.set(Some(parent), |n| n.last = Some(child)),
        }
        // Template contents hang off their element, one level down.
        if let Some(Data::Element {
            template: Some(contents),
            ..
        }) = self.node(child).map(|n| &n.data)
        {
            let contents = *contents;
            self.set(Some(contents), |n| n.depth = depth.saturating_add(1));
        }
    }

    fn insert_child(&mut self, parent: usize, child: NodeOrText<usize>, before: Option<usize>) {
        match child {
            NodeOrText::AppendNode(id) => self.insert(parent, id, before),
            NodeOrText::AppendText(text) => {
                let prev = match before {
                    Some(b) => self.node(b).and_then(|n| n.prev),
                    None => self.node(parent).and_then(|n| n.last),
                };
                if let Some(DomNode {
                    data: Data::Text(existing),
                    ..
                }) = prev.and_then(|p| self.nodes.get_mut(p))
                {
                    existing.push_tendril(&text);
                    return;
                }
                let id = self.alloc(Data::Text(text));
                self.insert(parent, id, before);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Name(QualName);

impl ElemName for Name {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

struct Sink {
    dom: RefCell<Dom>,
    limits: Limits,
}

impl Sink {
    fn check(&self) -> Result<(), Error> {
        let dom = self.dom.borrow();
        // The document, html and body levels are not the sender's nesting.
        if dom.max_depth > self.limits.max_depth {
            Err(Error::TooDeep)
        } else if dom.nodes.len() > self.limits.max_nodes {
            Err(Error::TooManyNodes)
        } else if dom.attributes > self.limits.max_nodes.saturating_mul(ATTRIBUTES_PER_NODE) {
            Err(Error::TooManyAttributes)
        } else {
            Ok(())
        }
    }

    /// Whether a bound is already exceeded, so that nothing more needs to be kept.
    fn full(&self) -> bool {
        self.check().is_err()
    }
}

impl TreeSink for Sink {
    type Handle = usize;
    type Output = Dom;
    type ElemName<'a> = Name;

    fn finish(self) -> Dom {
        self.dom.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> usize {
        DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a usize) -> Name {
        match self.dom.borrow().node(*target).map(|n| &n.data) {
            Some(Data::Element { name, .. }) => Name(name.clone()),
            // The tree builder only asks about elements.
            _ => Name(QualName::new(None, ns!(), local_name!(""))),
        }
    }

    fn create_element(
        &self,
        name: QualName,
        mut attrs: Vec<Attribute>,
        flags: ElementFlags,
    ) -> usize {
        if self.full() {
            attrs = Vec::new();
        }
        let mut dom = self.dom.borrow_mut();
        let template = flags.template.then(|| dom.alloc(Data::Fragment));
        dom.attributes = dom.attributes.saturating_add(attrs.len());
        dom.alloc(Data::Element {
            name,
            attrs,
            template,
            integration_point: flags.mathml_annotation_xml_integration_point,
        })
    }

    fn create_comment(&self, _text: StrTendril) -> usize {
        self.dom.borrow_mut().alloc(Data::Ignored)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> usize {
        self.dom.borrow_mut().alloc(Data::Ignored)
    }

    fn append(&self, parent: &usize, child: NodeOrText<usize>) {
        self.dom.borrow_mut().insert_child(*parent, child, None);
    }

    fn append_based_on_parent_node(
        &self,
        element: &usize,
        prev_element: &usize,
        child: NodeOrText<usize>,
    ) {
        let has_parent = self
            .dom
            .borrow()
            .node(*element)
            .is_some_and(|n| n.parent.is_some());
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        _name: StrTendril,
        _public: StrTendril,
        _system: StrTendril,
    ) {
    }

    fn get_template_contents(&self, target: &usize) -> usize {
        match self.dom.borrow().node(*target).map(|n| &n.data) {
            Some(Data::Element {
                template: Some(contents),
                ..
            }) => *contents,
            _ => *target,
        }
    }

    fn same_node(&self, x: &usize, y: &usize) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &usize, new_node: NodeOrText<usize>) {
        let mut dom = self.dom.borrow_mut();
        if let Some(parent) = dom.node(*sibling).and_then(|n| n.parent) {
            dom.insert_child(parent, new_node, Some(*sibling));
        }
    }

    fn add_attrs_if_missing(&self, target: &usize, new: Vec<Attribute>) {
        let max = self.limits.max_attributes;
        let mut dom = self.dom.borrow_mut();
        if let Some(DomNode {
            data: Data::Element { attrs, .. },
            ..
        }) = dom.nodes.get_mut(*target)
        {
            for attr in new {
                if attrs.len() < max && !attrs.iter().any(|a| a.name == attr.name) {
                    attrs.push(attr);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &usize) {
        self.dom.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &usize, new_parent: &usize) {
        let mut dom = self.dom.borrow_mut();
        let children: Vec<usize> = dom.children(*node).collect();
        for child in children {
            dom.insert(*new_parent, child, None);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &usize) -> bool {
        matches!(
            self.dom.borrow().node(*handle).map(|n| &n.data),
            Some(Data::Element {
                integration_point: true,
                ..
            })
        )
    }
}

/// Parses `html` as a mail client would: with scripting disabled.
pub(crate) fn parse(html: &str, limits: &Limits) -> Result<Dom, Error> {
    if html.len() > limits.max_input_bytes {
        return Err(Error::InputTooLarge);
    }
    check_attribute_counts(html, limits.max_attributes)?;
    let mut dom = Dom::default();
    dom.alloc(Data::Document);
    let sink = Sink {
        dom: RefCell::new(dom),
        limits: *limits,
    };
    let opts = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    let mut parser = parse_document(sink, opts);
    let mut rest = html;
    while !rest.is_empty() {
        let mut end = rest.len().min(CHUNK);
        while !rest.is_char_boundary(end) {
            end = end.saturating_add(1);
        }
        let (chunk, tail) = rest.split_at_checked(end).unwrap_or((rest, ""));
        parser.process(StrTendril::from_slice(chunk));
        parser.tokenizer.sink.sink.check()?;
        rest = tail;
    }
    let dom = parser.finish();
    if dom.max_depth > limits.max_depth {
        return Err(Error::TooDeep);
    }
    if dom.nodes.len() > limits.max_nodes {
        return Err(Error::TooManyNodes);
    }
    Ok(dom)
}

/// States of the tokenizer inside a tag.
#[derive(Clone, Copy)]
enum S {
    TagName,
    BeforeName,
    AttrName,
    AfterName,
    BeforeValue,
    Double,
    Single,
    Unquoted,
    AfterQuoted,
    SelfClosing,
}

const STATES: usize = 10;

/// The tokenizer compares each new attribute with all earlier ones in the same tag, so a tag
/// with very many attributes costs quadratic time inside html5ever. This rejects such input
/// first. It does not know where tags really start, so it follows a possible tag from every
/// `<` followed by a letter, keeping for each state the largest attribute count of any of
/// them. That bounds the count of every real tag from above.
fn check_attribute_counts(html: &str, max: usize) -> Result<(), Error> {
    let mut live: [Option<usize>; STATES] = [None; STATES];
    let mut before = [0u8; 2];
    for &byte in html.as_bytes() {
        let mut next: [Option<usize>; STATES] = [None; STATES];
        let states = [
            S::TagName,
            S::BeforeName,
            S::AttrName,
            S::AfterName,
            S::BeforeValue,
            S::Double,
            S::Single,
            S::Unquoted,
            S::AfterQuoted,
            S::SelfClosing,
        ];
        for (state, count) in states.into_iter().zip(live) {
            let Some(count) = count else { continue };
            if let Some((to, added)) = step(state, byte) {
                let count = count.saturating_add(usize::from(added));
                if count > max {
                    return Err(Error::TooManyAttributes);
                }
                if let Some(slot) = next.get_mut(to as usize) {
                    *slot = (*slot).max(Some(count));
                }
            }
        }
        let [two_back, one_back] = before;
        if byte.is_ascii_alphabetic()
            && (one_back == b'<' || (two_back == b'<' && one_back == b'/'))
            && let Some(slot) = next.get_mut(S::TagName as usize)
        {
            *slot = (*slot).max(Some(0));
        }
        before = [one_back, byte];
        live = next;
    }
    Ok(())
}

/// The state after `byte`, and whether an attribute started; `None` when the tag ended.
fn step(state: S, byte: u8) -> Option<(S, bool)> {
    let space = matches!(byte, b'\t' | b'\n' | 0x0c | b'\r' | b' ');
    let stay = |s| Some((s, false));
    match state {
        S::Double if byte == b'"' => stay(S::AfterQuoted),
        S::Single if byte == b'\'' => stay(S::AfterQuoted),
        S::Double | S::Single => stay(state),
        _ if byte == b'>' => None,
        S::TagName | S::AfterQuoted | S::Unquoted if space => stay(S::BeforeName),
        S::TagName if byte == b'/' => stay(S::SelfClosing),
        S::TagName | S::Unquoted => stay(state),
        S::AfterQuoted if byte == b'/' => stay(S::SelfClosing),
        S::BeforeName if space => stay(state),
        S::BeforeName if byte == b'/' => stay(S::SelfClosing),
        // Anything else starts a name; after a quoted value or a stray slash it does too.
        S::BeforeName | S::AfterQuoted | S::SelfClosing => {
            if space {
                stay(S::BeforeName)
            } else if byte == b'/' {
                stay(S::SelfClosing)
            } else {
                Some((S::AttrName, true))
            }
        }
        S::AttrName | S::AfterName if space => stay(S::AfterName),
        S::AttrName | S::AfterName if byte == b'/' => stay(S::SelfClosing),
        S::AttrName | S::AfterName if byte == b'=' => stay(S::BeforeValue),
        S::AttrName => stay(state),
        S::AfterName => Some((S::AttrName, true)),
        S::BeforeValue if space => stay(state),
        S::BeforeValue if byte == b'"' => stay(S::Double),
        S::BeforeValue if byte == b'\'' => stay(S::Single),
        S::BeforeValue => stay(S::Unquoted),
    }
}
