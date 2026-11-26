//! From the parsed document to the render tree: only allowlisted things are copied.

use html5ever::{Attribute, ns};

use crate::css::{self, Parsed};
use crate::parse::{DOCUMENT, Data, Dom};
use crate::refs::{Collector, Looks, RefKind};
use crate::tree::{
    Attr, Component, DeclValue, Declaration, Document, Element, Keyword, MediaClause, Node, NodeId,
    StyleRule, Tag,
};
use crate::{Error, Options};

/// Attribute and text bytes read, as a multiple of the largest input. Only repetition made by
/// the parser (reconstructed formatting elements) can exceed it.
const EXPANSION: usize = 4;

struct Frame {
    id: usize,
    /// The element that receives output; `None` inside removed content.
    parent: Option<NodeId>,
    depth: u32,
    hidden: bool,
    /// The first candidate of a `<picture>`'s sources, for an `img` without its own.
    fallback: Option<std::rc::Rc<str>>,
}

struct Builder<'a> {
    dom: &'a Dom,
    options: &'a Options,
    collector: Collector<'a>,
    nodes: Vec<Node>,
    styles: Vec<StyleRule>,
    budget: usize,
    css_bytes: usize,
}

pub(crate) fn filter(dom: &Dom, options: &Options) -> Result<Document, Error> {
    let mut builder = Builder {
        dom,
        options,
        collector: Collector::new(options),
        nodes: vec![Node::Element(Element {
            tag: Tag::Div,
            attrs: Vec::new(),
            children: Vec::new(),
        })],
        styles: Vec::new(),
        budget: options.limits.max_input_bytes.saturating_mul(EXPANSION),
        css_bytes: 0,
    };
    builder.find_base();
    builder.walk()?;
    Ok(Document {
        nodes: builder.nodes,
        styles: builder.styles,
        refs: builder.collector.refs,
        parts: builder.collector.parts,
        links: builder.collector.links,
        report: builder.collector.report,
    })
}

fn attribute<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| &*a.name.local == name)
        .map(|a| &*a.value)
}

/// The URLs of a `srcset`: each is a run without spaces, followed by descriptors up to a comma.
fn srcset(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = value;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return out;
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let (url, tail) = rest.split_at_checked(end).unwrap_or((rest, ""));
        let trimmed = url.trim_end_matches(',');
        out.push(trimmed);
        rest = if trimmed.len() < url.len() {
            tail
        } else {
            tail.split_once(',').map_or("", |(_, after)| after)
        };
    }
}

/// The address in the `content` of a refresh: `5; url='x'`.
fn refresh_url(content: &str) -> Option<&str> {
    let rest = content.trim_start();
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ';' || c == ',');
    let rest = match rest.get(..3) {
        Some(word) if word.eq_ignore_ascii_case("url") => rest
            .get(3..)
            .and_then(|r| r.trim_start().strip_prefix('='))
            .map_or(rest, str::trim_start),
        _ => rest,
    };
    let url = match rest.chars().next() {
        Some(quote @ ('"' | '\'')) => rest.split(quote).nth(1).unwrap_or_default(),
        _ => rest,
    };
    (!url.is_empty()).then_some(url)
}

/// What a declared size and style say about whether an element can be seen.
fn looks(attrs: &[Attribute], style: &[Parsed], inherited_hidden: bool) -> Looks {
    let mut width = attribute(attrs, "width").and_then(pixels);
    let mut height = attribute(attrs, "height").and_then(pixels);
    let mut hidden = inherited_hidden || attribute(attrs, "hidden").is_some();
    for declaration in style {
        let Parsed::Plain {
            property, value, ..
        } = declaration
        else {
            continue;
        };
        let Some(first) = value.first() else { continue };
        let length = match first {
            Component::Number(n) if n.0 == 0.0 => Some(0.0),
            Component::Dimension(n, unit) if unit.0 == "px" || n.0 == 0.0 => Some(n.0),
            _ => None,
        };
        let word = match first {
            Component::Keyword(k) => k.0,
            _ => "",
        };
        match property.0 {
            "width" => width = length.or(width),
            "height" => height = length.or(height),
            "max-height" if length == Some(0.0) => hidden = true,
            "display" if word == "none" => hidden = true,
            "visibility" if word == "hidden" => hidden = true,
            "opacity" if matches!(first, Component::Number(n) if n.0 == 0.0) => hidden = true,
            _ => {}
        }
    }
    let zero = width == Some(0.0) || height == Some(0.0);
    let small = |side: Option<f32>| side.is_some_and(|s| s <= 2.0);
    Looks {
        tiny: zero || (small(width) && small(height)),
        hidden,
    }
}

fn pixels(value: &str) -> Option<f32> {
    let value = value.trim();
    value.strip_suffix("px").unwrap_or(value).parse().ok()
}

/// A `width` or `height` attribute: a number of pixels or a percentage.
fn dimension(value: &str) -> Option<(crate::tree::Number, Keyword)> {
    let value = value.trim();
    let (digits, unit) = match value.strip_suffix('%') {
        Some(digits) => (digits, "%"),
        None => (value.strip_suffix("px").unwrap_or(value), "px"),
    };
    let parsed: f32 = digits.trim().parse().ok()?;
    if parsed < 0.0 {
        return None;
    }
    css::number(parsed).map(|n| (n, Keyword(unit)))
}

fn word(value: &str, allowed: &'static [&'static str]) -> Option<Keyword> {
    allowed
        .iter()
        .find(|a| a.eq_ignore_ascii_case(value.trim()))
        .map(|a| Keyword(a))
}

/// The element a kept HTML element becomes.
fn tag_for(name: &str) -> Option<Tag> {
    match name {
        "article" | "aside" | "footer" | "header" | "main" | "nav" | "section" => Some(Tag::Div),
        "big" => Some(Tag::Span),
        "listing" | "xmp" | "plaintext" => Some(Tag::Pre),
        _ => Tag::ALL.iter().copied().find(|t| t.name() == name),
    }
}

/// Elements removed with everything inside them. Other unknown elements are unwrapped.
fn removed_with_content(name: &str) -> bool {
    matches!(
        name,
        "applet"
            | "area"
            | "audio"
            | "base"
            | "bgsound"
            | "canvas"
            | "datalist"
            | "embed"
            | "fencedframe"
            | "frame"
            | "frameset"
            | "head"
            | "iframe"
            | "input"
            | "link"
            | "map"
            | "meta"
            | "noembed"
            | "noframes"
            | "object"
            | "optgroup"
            | "option"
            | "portal"
            | "script"
            | "select"
            | "source"
            | "style"
            | "template"
            | "title"
            | "track"
            | "video"
    )
}

impl Builder<'_> {
    fn find_base(&mut self) {
        let dom = self.dom;
        let mut stack = vec![DOCUMENT];
        while let Some(id) = stack.pop() {
            if let Some(Data::Element { name, attrs, .. }) = dom.node(id).map(|n| &n.data)
                && name.ns == ns!(html)
                && &*name.local == "base"
                && let Some(href) = attribute(attrs, "href")
                && self.collector.set_base(href)
            {
                return;
            }
            let before = stack.len();
            stack.extend(dom.children(id));
            if let Some(added) = stack.get_mut(before..) {
                added.reverse();
            }
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), Error> {
        self.budget = self
            .budget
            .checked_sub(bytes)
            .ok_or(Error::OutputTooLarge)?;
        Ok(())
    }

    fn push(&mut self, parent: NodeId, node: Node) -> Result<NodeId, Error> {
        if self.nodes.len() >= self.options.limits.max_nodes {
            return Err(Error::TooManyNodes);
        }
        let id = NodeId(self.nodes.len());
        self.nodes.push(node);
        if let Some(Node::Element(el)) = self.nodes.get_mut(parent.0) {
            el.children.push(id);
        }
        Ok(id)
    }

    fn walk(&mut self) -> Result<(), Error> {
        let dom = self.dom;
        let root = NodeId(0);
        let mut stack = vec![Frame {
            id: DOCUMENT,
            parent: Some(root),
            depth: 0,
            hidden: false,
            fallback: None,
        }];
        while let Some(frame) = stack.pop() {
            if frame.depth > self.options.limits.max_depth {
                return Err(Error::TooDeep);
            }
            let Some(node) = dom.node(frame.id) else {
                continue;
            };
            let mut parent = frame.parent;
            let mut hidden = frame.hidden;
            let mut fallback = frame.fallback.clone();
            match &node.data {
                Data::Text(text) => {
                    if let Some(parent) = parent {
                        self.charge(text.len())?;
                        let text: String = text.chars().filter(|&c| c != '\0').collect();
                        if !text.is_empty() {
                            self.push(parent, Node::Text(text))?;
                        }
                    }
                    continue;
                }
                Data::Element { name, attrs, .. } => {
                    self.charge(attrs.iter().map(|a| a.value.len() + 16).sum())?;
                    let html = name.ns == ns!(html);
                    let local = &*name.local;
                    let style = attribute(attrs, "style")
                        .map(css::declarations)
                        .unwrap_or_default();
                    let looks = looks(attrs, &style, hidden);
                    hidden = looks.hidden;

                    if local == "img" {
                        self.charge(fallback.as_deref().map_or(0, str::len))?;
                    }

                    self.record(frame.id, html, local, attrs, looks, fallback.is_some())?;

                    if html && local == "picture" {
                        fallback = dom
                            .children(frame.id)
                            .filter_map(|c| match dom.node(c).map(|n| &n.data) {
                                Some(Data::Element { name, attrs, .. })
                                    if &*name.local == "source" =>
                                {
                                    attribute(attrs, "srcset")
                                        .and_then(|s| srcset(s).first().copied())
                                }
                                _ => None,
                            })
                            .next()
                            .map(std::rc::Rc::from);
                    }

                    if !html || removed_with_content(local) {
                        // The head is where it should be; its removal is not news.
                        if parent.is_some() && local != "head" {
                            let count = &mut self.collector.report.dropped_elements;
                            *count = count.saturating_add(1);
                        }
                        parent = None;
                    } else if let Some(into) = parent {
                        if local == "html" || local == "body" {
                            let own = self.attributes(Tag::Div, attrs, &style, looks, None);
                            self.merge_into_root(own);
                        } else if let Some(tag) = tag_for(local) {
                            let own =
                                self.attributes(tag, attrs, &style, looks, fallback.as_deref());
                            parent = Some(self.push(
                                into,
                                Node::Element(Element {
                                    tag,
                                    attrs: own,
                                    children: Vec::new(),
                                }),
                            )?);
                        }
                    }
                }
                Data::Document | Data::Fragment => {}
                Data::Ignored => continue,
            }
            let before = stack.len();
            stack.extend(dom.children(frame.id).map(|id| Frame {
                id,
                parent,
                depth: frame.depth + 1,
                hidden,
                fallback: fallback.clone(),
            }));
            if let Some(added) = stack.get_mut(before..) {
                added.reverse();
            }
        }
        Ok(())
    }

    fn merge_into_root(&mut self, new: Vec<Attr>) {
        if let Some(Node::Element(root)) = self.nodes.first_mut() {
            for attr in new {
                let kind = std::mem::discriminant(&attr);
                match root
                    .attrs
                    .iter_mut()
                    .find(|a| std::mem::discriminant(*a) == kind)
                {
                    Some(Attr::Style(existing)) => {
                        if let Attr::Style(more) = attr {
                            existing.extend(more);
                        }
                    }
                    Some(_) => {}
                    None => root.attrs.push(attr),
                }
            }
        }
    }

    /// Lists every remote reference an element holds, whether or not the element is kept.
    fn record(
        &mut self,
        id: usize,
        html: bool,
        local: &str,
        attrs: &[Attribute],
        looks: Looks,
        in_picture: bool,
    ) -> Result<(), Error> {
        let svg = |kind| if html { kind } else { RefKind::Svg };
        for attr in attrs {
            let value = &*attr.value;
            let name = &*attr.name.local;
            let kind = match name {
                "src" => Some(match local {
                    "img" | "image" | "input" => RefKind::Image,
                    "iframe" | "frame" => RefKind::Frame,
                    "script" => RefKind::Script,
                    "source" if in_picture => RefKind::Image,
                    "video" | "audio" | "source" | "track" | "bgsound" => RefKind::Media,
                    "embed" => RefKind::Object,
                    _ => RefKind::Other,
                }),
                "lowsrc" | "dynsrc" | "poster" => Some(RefKind::Image),
                "background" => Some(RefKind::Background),
                "data" | "codebase" | "archive" => Some(RefKind::Object),
                "action" | "formaction" => Some(RefKind::FormAction),
                "manifest" => Some(RefKind::Other),
                "href" if local == "link" => {
                    let stylesheet = attribute(attrs, "rel").is_some_and(|rel| {
                        rel.split_ascii_whitespace()
                            .any(|r| r.eq_ignore_ascii_case("stylesheet"))
                    });
                    Some(if stylesheet {
                        RefKind::Stylesheet
                    } else {
                        RefKind::LinkHint
                    })
                }
                // Links a reader may follow are not references that load.
                "href" if !html && local != "a" => Some(RefKind::Svg),
                _ => None,
            };
            if let Some(kind) = kind {
                self.collector.remote(value, svg(kind), looks);
            }
            match name {
                "srcset" | "imagesrcset" => {
                    let kind = match local {
                        "link" => RefKind::LinkHint,
                        "source" if !in_picture => RefKind::Media,
                        _ => RefKind::Image,
                    };
                    for url in srcset(value) {
                        self.collector.remote(url, svg(kind), looks);
                    }
                }
                "ping" | "attributionsrc" => {
                    for url in value.split_ascii_whitespace() {
                        self.collector.remote(url, RefKind::Ping, looks);
                    }
                }
                "content"
                    if local == "meta"
                        && attribute(attrs, "http-equiv")
                            .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh")) =>
                {
                    if let Some(url) = refresh_url(value) {
                        self.collector.remote(url, RefKind::Refresh, looks);
                    }
                }
                "style" => self.record_css(value, html, looks),
                // SVG animation can write an address or a url() into another attribute.
                "values" | "to" | "from" | "by" if !html => {
                    let target = attribute(attrs, "attributeName").unwrap_or_default();
                    if target.ends_with("href") {
                        for url in value.split(';') {
                            self.collector.remote(url, RefKind::Svg, looks);
                        }
                    } else {
                        self.record_css(value, html, looks);
                    }
                }
                // SVG presentation attributes such as fill="url(...)".
                _ if !html && value.contains('(') => self.record_css(value, html, looks),
                _ => {}
            }
        }
        if local == "style" || local == "script" {
            let dom = self.dom;
            let mut text = String::new();
            for child in dom.children(id) {
                if let Some(Data::Text(part)) = dom.node(child).map(|n| &n.data) {
                    self.charge(part.len())?;
                    text.push_str(part);
                }
            }
            if local == "style" {
                self.record_css(&text, html, looks);
                if html {
                    self.add_rules(&text, attribute(attrs, "media"));
                }
            } else if attribute(attrs, "type")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("speculationrules"))
            {
                // JSON; any string in it that is an address is one the browser could load.
                for piece in text.split('"').filter(|p| p.contains("//")) {
                    self.collector.remote(piece, RefKind::Script, looks);
                }
            }
        }
        Ok(())
    }

    fn record_css(&mut self, text: &str, html: bool, looks: Looks) {
        let mut found = Vec::new();
        if !css::urls(text, &mut found) {
            self.collector.report.css_truncated = true;
        }
        for (url, kind) in found {
            let kind = if html { kind } else { RefKind::Svg };
            // `image` lists remote addresses and leaves carried ones alone.
            self.collector.image(&url, kind, looks);
        }
    }

    fn add_rules(&mut self, text: &str, media_attribute: Option<&str>) {
        let media: Vec<MediaClause> = match media_attribute.map(str::trim) {
            None | Some("") => Vec::new(),
            Some(m) if m.eq_ignore_ascii_case("all") || m.eq_ignore_ascii_case("screen") => {
                Vec::new()
            }
            Some(m) => match css::media_query(m) {
                Some(media) => media,
                None => return,
            },
        };
        self.css_bytes = self.css_bytes.saturating_add(text.len());
        if self.css_bytes > self.options.limits.max_css_bytes {
            self.collector.report.css_truncated = true;
            return;
        }
        for rule in css::stylesheet(text, &media) {
            // Images are never conditional: which one loads would describe the reader.
            let images = rule.media.is_empty();
            let declarations = self.resolve(rule.declarations, Looks::default(), images);
            if !declarations.is_empty() {
                self.styles.push(StyleRule {
                    media: rule.media,
                    selectors: rule.selectors,
                    declarations,
                });
            }
        }
    }

    fn resolve(&mut self, parsed: Vec<Parsed>, looks: Looks, images: bool) -> Vec<Declaration> {
        parsed
            .into_iter()
            .filter_map(|declaration| match declaration {
                Parsed::Plain {
                    property,
                    value,
                    important,
                } => Some(Declaration {
                    property,
                    value: DeclValue::Components(value),
                    important,
                }),
                Parsed::Background { url, important } => {
                    let source = self.collector.image(&url, RefKind::Background, looks)?;
                    images.then_some(Declaration {
                        property: Keyword("background-image"),
                        value: DeclValue::Image(source),
                        important,
                    })
                }
            })
            .collect()
    }

    /// The allowlisted attributes of a kept element.
    fn attributes(
        &mut self,
        tag: Tag,
        attrs: &[Attribute],
        style: &[Parsed],
        looks: Looks,
        fallback: Option<&str>,
    ) -> Vec<Attr> {
        let mut out = Vec::new();
        let mut declarations = self.resolve(style.to_vec(), looks, true);
        for attr in attrs {
            // Namespaced attributes mean nothing on HTML elements.
            if attr.name.ns != ns!() {
                continue;
            }
            let value = &*attr.value;
            let table = matches!(
                tag,
                Tag::Table | Tag::Tbody | Tag::Thead | Tag::Tfoot | Tag::Tr | Tag::Td | Tag::Th
            );
            let kept = match &*attr.name.local {
                "dir" => word(value, &["ltr", "rtl", "auto"]).map(Attr::Dir),
                "lang" => (value.len() <= 35 && css::safe_name(value))
                    .then(|| Attr::Lang(crate::tree::Ident(value.to_owned()))),
                "title" => Some(Attr::Title(clean(value))),
                "alt" if tag == Tag::Img => Some(Attr::Alt(clean(value))),
                "class" => {
                    let classes: Vec<_> = value
                        .split_ascii_whitespace()
                        .filter_map(css::scoped_ident)
                        .take(64)
                        .collect();
                    (!classes.is_empty()).then_some(Attr::Class(classes))
                }
                "id" => css::scoped_ident(value).map(Attr::Id),
                "width" => dimension(value).map(|(n, u)| Attr::Width(n, u)),
                "height" => dimension(value).map(|(n, u)| Attr::Height(n, u)),
                "align" => word(
                    value,
                    &[
                        "left", "right", "center", "justify", "top", "middle", "bottom",
                    ],
                )
                .map(Attr::Align),
                "valign" => word(value, &["top", "middle", "bottom", "baseline"]).map(Attr::VAlign),
                "colspan" if table => value
                    .trim()
                    .parse()
                    .ok()
                    .map(|n: u16| Attr::ColSpan(n.clamp(1, 1000))),
                "rowspan" if table => value
                    .trim()
                    .parse()
                    .ok()
                    .map(|n: u16| Attr::RowSpan(n.min(1000))),
                "cellpadding" if table => value.trim().parse().ok().map(Attr::CellPadding),
                "cellspacing" if table => value.trim().parse().ok().map(Attr::CellSpacing),
                "border" if table || tag == Tag::Img => value.trim().parse().ok().map(Attr::Border),
                "bgcolor" => css::attribute_color(value).map(Attr::BgColor),
                "color" if tag == Tag::Font => css::attribute_color(value).map(Attr::Color),
                "face" if tag == Tag::Font => {
                    let fonts: Vec<_> = value
                        .split(',')
                        .filter_map(css::font_name)
                        .take(16)
                        .collect();
                    (!fonts.is_empty()).then_some(Attr::Face(fonts))
                }
                "size" if tag == Tag::Font => word(
                    value,
                    &[
                        "1", "2", "3", "4", "5", "6", "7", "+1", "+2", "+3", "+4", "-1", "-2",
                        "-3", "-4",
                    ],
                )
                .map(Attr::Size),
                "start" if tag == Tag::Ol => value.trim().parse().ok().map(Attr::Start),
                "type" if tag == Tag::Ol => ["1", "a", "A", "i", "I"]
                    .into_iter()
                    .find(|t| *t == value)
                    .map(|t| Attr::ListType(Keyword(t))),
                "type" if tag == Tag::Ul => {
                    word(value, &["disc", "circle", "square"]).map(Attr::ListType)
                }
                "background" => {
                    if let Some(source) = self.collector.image(value, RefKind::Background, looks) {
                        declarations.push(Declaration {
                            property: Keyword("background-image"),
                            value: DeclValue::Image(source),
                            important: false,
                        });
                    }
                    None
                }
                "href" if tag == Tag::A => self.collector.link(value).map(Attr::Link),
                _ => None,
            };
            out.extend(kept);
        }
        if tag == Tag::Img {
            // The same choice whatever the screen: `src`, else the first candidate.
            let source = attribute(attrs, "src")
                .filter(|s| !s.trim().is_empty())
                .or_else(|| attribute(attrs, "srcset").and_then(|s| srcset(s).first().copied()))
                .or(fallback);
            if let Some(source) = source
                && let Some(image) = self.collector.image(source, RefKind::Image, looks)
            {
                out.push(Attr::Image(image));
            }
        }
        if !declarations.is_empty() {
            out.push(Attr::Style(declarations));
        }
        out
    }
}

fn clean(value: &str) -> String {
    value.chars().filter(|&c| c != '\0').collect()
}
