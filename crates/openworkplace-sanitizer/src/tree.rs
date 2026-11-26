//! The typed render tree.
//!
//! No type here can hold a URL. Strings that reach CSS or names ([`Ident`], [`FontName`],
//! [`Keyword`]) have private fields and are checked when the sanitizer makes them. The only
//! free text is [`Node::Text`], [`Attr::Title`] and [`Attr::Alt`], which a renderer shows and
//! never interprets.

use crate::refs::{LinkRef, PartRef, RemoteRef};

macro_rules! tags {
    ($($variant:ident $name:literal),* $(,)?) => {
        /// Every element a render tree can hold. Nothing else exists.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[allow(missing_docs)]
        pub enum Tag { $($variant),* }

        impl Tag {
            /// The whole table.
            pub const ALL: &'static [Tag] = &[$(Tag::$variant),*];

            /// The HTML element name.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Tag::$variant => $name),* }
            }
        }
    };
}

tags!(
    A "a", Abbr "abbr", Address "address", B "b", Bdi "bdi", Bdo "bdo", Blockquote "blockquote",
    Br "br", Caption "caption", Center "center", Cite "cite", Code "code", Col "col",
    Colgroup "colgroup", Dd "dd", Del "del", Dfn "dfn", Div "div", Dl "dl", Dt "dt", Em "em",
    Figcaption "figcaption", Figure "figure", Font "font", H1 "h1", H2 "h2", H3 "h3", H4 "h4",
    H5 "h5", H6 "h6", Hr "hr", I "i", Img "img", Ins "ins", Kbd "kbd", Li "li", Mark "mark",
    Ol "ol", P "p", Pre "pre", Q "q", S "s", Samp "samp", Small "small", Span "span",
    Strike "strike", Strong "strong", Sub "sub", Sup "sup", Table "table", Tbody "tbody",
    Td "td", Tfoot "tfoot", Th "th", Thead "thead", Time "time", Tr "tr", Tt "tt", U "u",
    Ul "ul", Var "var", Wbr "wbr",
);

impl Tag {
    /// Whether the element has no content and no end tag.
    #[must_use]
    pub fn is_void(self) -> bool {
        matches!(self, Tag::Br | Tag::Col | Tag::Hr | Tag::Img | Tag::Wbr)
    }
}

/// A word from a fixed table in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyword(pub(crate) &'static str);

impl Keyword {
    /// The word.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// A class, id or language name: letters, digits, `-` and `_` only. Classes and ids carry
/// the `ow-` prefix so that sender names cannot collide with the application's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident(pub(crate) String);

impl Ident {
    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A font family name: letters, digits, spaces, `-` and `_` only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontName(pub(crate) String);

impl FontName {
    /// The name, without quotes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A finite number of bounded size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number(pub(crate) f32);

impl Number {
    /// The value.
    #[must_use]
    pub fn get(self) -> f32 {
        self.0
    }
}

/// A colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Opacity; 255 is opaque.
    pub a: u8,
}

/// One piece of a CSS value.
#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    /// An allowlisted word.
    Keyword(Keyword),
    /// A bare number.
    Number(Number),
    /// A number with an allowlisted unit (`%` included).
    Dimension(Number, Keyword),
    /// A colour.
    Color(Rgba),
    /// A font family.
    Font(FontName),
    /// `,`
    Comma,
    /// `/`
    Slash,
}

/// A `data:` raster image carried inside the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataImage {
    pub(crate) media_type: Keyword,
    pub(crate) base64: String,
}

impl DataImage {
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    #[must_use]
    pub fn media_type(&self) -> &'static str {
        self.media_type.0
    }

    /// The bytes, base64 encoded. Only the signature at the start has been checked.
    #[must_use]
    pub fn base64(&self) -> &str {
        &self.base64
    }
}

/// Where an image's bytes come from. A renderer decides what to show; the tree never says
/// where to fetch from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    /// Index into [`Document::remote_refs`]. Not loaded until approved.
    Remote(u32),
    /// Index into [`Document::parts`].
    Part(u32),
    /// Bytes inside the message.
    Data(DataImage),
}

/// The value of a CSS declaration.
#[derive(Debug, Clone, PartialEq)]
pub enum DeclValue {
    /// Typed components, in order.
    Components(Vec<Component>),
    /// A background image. [`crate::to_html`] leaves these out.
    Image(ImageSource),
}

/// One allowlisted CSS property and its value.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub(crate) property: Keyword,
    pub(crate) value: DeclValue,
    pub(crate) important: bool,
}

impl Declaration {
    /// The property name.
    #[must_use]
    pub fn property(&self) -> &'static str {
        self.property.0
    }

    /// The value.
    #[must_use]
    pub fn value(&self) -> &DeclValue {
        &self.value
    }

    /// Whether it was marked `!important`.
    #[must_use]
    pub fn important(&self) -> bool {
        self.important
    }
}

/// An element attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum Attr {
    /// Text direction.
    Dir(Keyword),
    /// Language tag.
    Lang(Ident),
    /// Tooltip text.
    Title(String),
    /// Image description.
    Alt(String),
    /// Class names.
    Class(Vec<Ident>),
    /// Element id.
    Id(Ident),
    /// Width in pixels (unit `px`) or percent.
    Width(Number, Keyword),
    /// Height in pixels (unit `px`) or percent.
    Height(Number, Keyword),
    /// Horizontal alignment.
    Align(Keyword),
    /// Vertical alignment.
    VAlign(Keyword),
    /// Columns spanned.
    ColSpan(u16),
    /// Rows spanned.
    RowSpan(u16),
    /// Table cell padding.
    CellPadding(u16),
    /// Table cell spacing.
    CellSpacing(u16),
    /// Table border width.
    Border(u16),
    /// Background colour.
    BgColor(Rgba),
    /// Text colour of `font`.
    Color(Rgba),
    /// Fonts of `font`.
    Face(Vec<FontName>),
    /// Size of `font`: 1 to 7, or relative.
    Size(Keyword),
    /// First number of an ordered list.
    Start(i32),
    /// List marker type.
    ListType(Keyword),
    /// Inline style.
    Style(Vec<Declaration>),
    /// Index into [`Document::links`].
    Link(u32),
    /// The image of an `img`.
    Image(ImageSource),
}

/// A position in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeId(pub(crate) usize);

/// An element of the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub(crate) tag: Tag,
    pub(crate) attrs: Vec<Attr>,
    pub(crate) children: Vec<NodeId>,
}

impl Element {
    /// The element name.
    #[must_use]
    pub fn tag(&self) -> Tag {
        self.tag
    }

    /// The attributes.
    #[must_use]
    pub fn attrs(&self) -> &[Attr] {
        &self.attrs
    }

    /// The children, in order.
    #[must_use]
    pub fn children(&self) -> &[NodeId] {
        &self.children
    }
}

/// A node of the tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// An element.
    Element(Element),
    /// Text, to be shown as it is.
    Text(String),
}

/// A pseudo-class that depends only on the document's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pseudo {
    /// `:first-child`
    FirstChild,
    /// `:last-child`
    LastChild,
    /// `:nth-child(an+b)`
    NthChild(i32, i32),
}

/// Selector conditions on one element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compound {
    /// The message root (the sender wrote `html`, `body` or `:root`).
    pub root: bool,
    /// Element name.
    pub tag: Option<Tag>,
    /// Required classes.
    pub classes: Vec<Ident>,
    /// Required id.
    pub id: Option<Ident>,
    /// Structural conditions.
    pub pseudo: Vec<Pseudo>,
}

/// How a compound selector relates to the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// Whitespace.
    Descendant,
    /// `>`
    Child,
}

/// A selector, always to be applied under the message root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    /// The leftmost compound.
    pub first: Compound,
    /// The rest, left to right.
    pub rest: Vec<(Combinator, Compound)>,
}

/// One alternative of a media query.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaClause {
    /// `screen` or `all`.
    pub media: Option<Keyword>,
    /// `(name: value)` conditions, all of which must hold.
    pub features: Vec<(Keyword, Component)>,
}

/// A rule from a `<style>` element.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRule {
    /// Alternatives of the enclosing media query; empty when there is none.
    pub media: Vec<MediaClause>,
    /// The rule applies to elements matching any of these.
    pub selectors: Vec<Selector>,
    /// What it sets. Never holds an image inside a media query.
    pub declarations: Vec<Declaration>,
}

/// What the sanitizer left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    /// Elements removed together with their content.
    pub dropped_elements: u32,
    /// References not listed because of [`crate::Limits::max_refs`] or an absurd length.
    pub refs_omitted: u32,
    /// Links left as plain text because of [`crate::Limits::max_links`].
    pub links_omitted: u32,
    /// Some CSS was too large or too deeply nested to read in full.
    pub css_truncated: bool,
}

/// A sanitized message. Only this crate can make one.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub(crate) nodes: Vec<Node>,
    pub(crate) styles: Vec<StyleRule>,
    pub(crate) refs: Vec<RemoteRef>,
    pub(crate) parts: Vec<PartRef>,
    pub(crate) links: Vec<LinkRef>,
    pub(crate) report: Report,
}

impl Document {
    /// The root, a `div` standing for the message body.
    #[must_use]
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// The node at `id`. `None` only for an id from another document.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0)
    }

    /// Every node, in no promised order.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter()
    }

    /// Rules from the message's `<style>` elements.
    #[must_use]
    pub fn styles(&self) -> &[StyleRule] {
        &self.styles
    }

    /// Every remote reference that was removed.
    #[must_use]
    pub fn remote_refs(&self) -> &[RemoteRef] {
        &self.refs
    }

    /// References to other parts of the same message.
    #[must_use]
    pub fn parts(&self) -> &[PartRef] {
        &self.parts
    }

    /// Hyperlinks, to be opened only through a gate that shows the destination.
    #[must_use]
    pub fn links(&self) -> &[LinkRef] {
        &self.links
    }

    /// What was left out.
    #[must_use]
    pub fn report(&self) -> Report {
        self.report
    }

    /// The text of the message, for previews and search. Blocks end with a newline.
    #[must_use]
    pub fn text(&self) -> String {
        enum Step {
            Enter(NodeId),
            Break,
        }
        let mut out = String::new();
        let mut stack = vec![Step::Enter(self.root())];
        while let Some(step) = stack.pop() {
            match step {
                Step::Break => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                Step::Enter(id) => match self.node(id) {
                    Some(Node::Text(text)) => out.push_str(text),
                    Some(Node::Element(el)) => {
                        use Tag::{Blockquote, Br, Caption, Dd, Div, Dt, H1, H2, H3, H4, H5, H6};
                        use Tag::{Li, P, Pre, Table, Td, Th, Tr};
                        match el.tag {
                            Br => out.push('\n'),
                            Td | Th => {
                                if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                                    out.push(' ');
                                }
                            }
                            Blockquote | Caption | Dd | Div | Dt | H1 | H2 | H3 | H4 | H5 | H6
                            | Li | P | Pre | Table | Tr => {
                                stack.push(Step::Break);
                            }
                            _ => {}
                        }
                        stack.extend(el.children.iter().rev().map(|c| Step::Enter(*c)));
                    }
                    None => {}
                },
            }
        }
        out
    }
}
