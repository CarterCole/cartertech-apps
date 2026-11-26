//! CSS: find every URL, and keep only declarations made of allowlisted, typed parts.

use cssparser::{Delimiter, ParseError, Parser, Token};

use crate::refs::RefKind;
use crate::tree::{
    Combinator, Component, Compound, FontName, Ident, Keyword, MediaClause, Number, Pseudo, Rgba,
    Selector, Tag,
};

/// Blocks nested deeper than this are not searched or kept.
const MAX_NESTING: u32 = 32;
const MAX_COMPONENTS: usize = 32;
const MAX_DECLARATIONS: usize = 256;
const MAX_SELECTORS: usize = 64;
const MAX_COMPOUNDS: usize = 16;
const MAX_RULES: usize = 4000;
const MAX_NAME: usize = 128;

type Nothing<'i> = Result<(), ParseError<()>>;

// ---- finding URLs ------------------------------------------------------------------------

/// Every URL a style sheet or declaration list names, with what it would load. Returns
/// whether all of it could be read.
pub(crate) fn urls(css: &str, found: &mut Vec<(String, RefKind)>) -> bool {
    let mut parser = Parser::new(css);
    let mut complete = true;
    scan(
        &mut parser,
        0,
        false,
        RefKind::Background,
        found,
        &mut complete,
    );
    complete
}

fn scan(
    parser: &mut Parser<'_>,
    depth: u32,
    strings_are_urls: bool,
    kind: RefKind,
    found: &mut Vec<(String, RefKind)>,
    complete: &mut bool,
) {
    let mut import = false;
    let mut font_face = false;
    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        let token = token.clone();
        let kind = if import { RefKind::Stylesheet } else { kind };
        let (inner_strings, inner_kind) = match &token {
            Token::AtKeyword(name) => {
                import = name.eq_ignore_ascii_case("import");
                font_face = name.eq_ignore_ascii_case("font-face");
                continue;
            }
            Token::Semicolon => {
                import = false;
                continue;
            }
            Token::UnquotedUrl(url) => {
                found.push((url.to_string(), kind));
                continue;
            }
            Token::QuotedString(text) => {
                if strings_are_urls || import {
                    found.push((text.to_string(), kind));
                }
                continue;
            }
            Token::Function(name) => (loads_strings(name), kind),
            Token::CurlyBracketBlock => {
                let inner = if font_face { RefKind::Font } else { kind };
                font_face = false;
                import = false;
                (false, inner)
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock => (strings_are_urls, kind),
            _ => continue,
        };
        if depth >= MAX_NESTING {
            *complete = false;
            continue;
        }
        // The nested result carries nothing: an unreadable block just yields no URL.
        let _: Nothing<'_> = parser.parse_nested_block(|block| {
            scan(block, depth + 1, inner_strings, inner_kind, found, complete);
            Ok(())
        });
    }
}

/// Whether a function treats a quoted string argument as a URL.
fn loads_strings(function: &str) -> bool {
    let name = function.to_ascii_lowercase();
    let name = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-moz-"))
        .unwrap_or(&name);
    matches!(name, "url" | "src" | "image" | "image-set" | "cross-fade")
}

// ---- declarations ------------------------------------------------------------------------

/// A declaration before its image, if any, has been resolved.
#[derive(Debug, Clone)]
pub(crate) enum Parsed {
    Plain {
        property: Keyword,
        value: Vec<Component>,
        important: bool,
    },
    Background {
        url: String,
        important: bool,
    },
}

#[rustfmt::skip]
const PROPERTIES: &[&str] = &[
    "background-color", "background-position", "background-repeat", "background-size",
    "border", "border-bottom", "border-bottom-color", "border-bottom-left-radius",
    "border-bottom-right-radius", "border-bottom-style", "border-bottom-width",
    "border-collapse", "border-color", "border-left", "border-left-color", "border-left-style",
    "border-left-width", "border-radius", "border-right", "border-right-color",
    "border-right-style", "border-right-width", "border-spacing", "border-style", "border-top",
    "border-top-color", "border-top-left-radius", "border-top-right-radius",
    "border-top-style", "border-top-width", "border-width", "box-sizing", "caption-side",
    "clear", "color", "direction", "display", "empty-cells", "float", "font", "font-family",
    "font-size", "font-style", "font-variant", "font-weight", "height", "letter-spacing",
    "line-height", "list-style", "list-style-position", "list-style-type", "margin",
    "margin-bottom", "margin-left", "margin-right", "margin-top", "max-height", "max-width",
    "min-height", "min-width", "opacity", "overflow", "overflow-wrap", "padding",
    "padding-bottom", "padding-left", "padding-right", "padding-top", "table-layout",
    "text-align", "text-decoration", "text-indent", "text-transform", "vertical-align",
    "visibility", "white-space", "width", "word-break", "word-spacing", "word-wrap",
];

#[rustfmt::skip]
const KEYWORDS: &[&str] = &[
    "all", "anywhere", "auto", "baseline", "block", "bold", "bolder", "border-box", "both",
    "bottom", "break-all", "break-word", "capitalize", "center", "circle", "clip", "collapse",
    "contain", "content-box", "cover", "currentcolor", "cursive", "dashed", "decimal",
    "decimal-leading-zero", "disc", "dotted", "double", "fantasy", "fixed", "flex", "groove",
    "hidden", "hide", "inherit", "initial", "inline", "inline-block", "inline-table", "inset",
    "inside", "italic", "justify", "keep-all", "large", "larger", "left", "lighter",
    "line-through", "list-item", "lower-alpha", "lower-latin", "lower-roman", "lowercase",
    "ltr", "medium", "middle", "monospace", "no-repeat", "none", "normal", "nowrap", "oblique",
    "outset", "outside", "overline", "pre", "pre-line", "pre-wrap", "repeat", "repeat-x",
    "repeat-y", "ridge", "right", "rtl", "sans-serif", "scroll", "separate", "serif", "show",
    "small", "small-caps", "smaller", "solid", "square", "sub", "super", "system-ui", "table",
    "table-caption", "table-cell", "table-column", "table-column-group",
    "table-footer-group", "table-header-group", "table-row", "table-row-group",
    "text-bottom", "text-top", "thick", "thin", "top", "transparent", "underline", "unset",
    "upper-alpha", "upper-latin", "upper-roman", "uppercase", "visible", "x-large",
    "x-small", "xx-large", "xx-small",
];

#[rustfmt::skip]
const UNITS: &[&str] = &["%", "px", "pt", "pc", "in", "cm", "mm", "em", "rem", "ex", "ch", "vw", "vh"];

#[rustfmt::skip]
const COLORS: &[(&str, u32)] = &[
    ("aqua", 0x00ffff), ("beige", 0xf5f5dc), ("black", 0x000000), ("blue", 0x0000ff),
    ("brown", 0xa52a2a), ("coral", 0xff7f50), ("crimson", 0xdc143c), ("cyan", 0x00ffff),
    ("darkblue", 0x00008b), ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9), ("darkred", 0x8b0000), ("dimgray", 0x696969), ("fuchsia", 0xff00ff),
    ("gold", 0xffd700), ("gray", 0x808080), ("green", 0x008000), ("grey", 0x808080),
    ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa),
    ("lightblue", 0xadd8e6), ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3), ("lime", 0x00ff00), ("magenta", 0xff00ff), ("maroon", 0x800000),
    ("navy", 0x000080), ("olive", 0x808000), ("orange", 0xffa500), ("pink", 0xffc0cb),
    ("purple", 0x800080), ("red", 0xff0000), ("salmon", 0xfa8072), ("silver", 0xc0c0c0),
    ("tan", 0xd2b48c), ("teal", 0x008080), ("tomato", 0xff6347), ("violet", 0xee82ee),
    ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00),
];

fn from_table(table: &'static [&'static str], word: &str) -> Option<Keyword> {
    table
        .iter()
        .find(|k| k.eq_ignore_ascii_case(word))
        .map(|k| Keyword(k))
}

pub(crate) fn number(value: f32) -> Option<Number> {
    value
        .is_finite()
        .then(|| Number(value.clamp(-100_000.0, 100_000.0)))
}

fn rgb(value: u32) -> Rgba {
    let [_, r, g, b] = value.to_be_bytes();
    Rgba { r, g, b, a: 255 }
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, without the `#`.
fn hex_color(hex: &str) -> Option<Rgba> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let long: String = match hex.len() {
        3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => hex.to_owned(),
        _ => return None,
    };
    let value = u32::from_str_radix(&long, 16).ok()?;
    if long.len() == 6 {
        Some(rgb(value))
    } else {
        let [r, g, b, a] = value.to_be_bytes();
        Some(Rgba { r, g, b, a })
    }
}

/// A colour in a presentational attribute: a name or hex, with or without `#`.
pub(crate) fn attribute_color(value: &str) -> Option<Rgba> {
    let value = value.trim();
    COLORS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(value))
        .map(|&(_, v)| rgb(v))
        .or_else(|| hex_color(value.strip_prefix('#').unwrap_or(value)))
}

/// The arguments of `rgb()` or `rgba()`.
fn rgb_function(parser: &mut Parser<'_>) -> Option<Rgba> {
    let mut channels = Vec::with_capacity(4);
    while let Ok(token) = parser.next() {
        let alpha = channels.len() == 3;
        let value = match token {
            Token::Number { value, .. } if alpha => *value * 255.0,
            Token::Number { value, .. } => *value,
            Token::Percentage { unit_value, .. } => *unit_value * 255.0,
            Token::Comma | Token::Delim('/') => continue,
            _ => return None,
        };
        if channels.len() == 4 || !value.is_finite() {
            return None;
        }
        // The cast saturates at the ends of the range.
        channels.push(value.round() as u8);
    }
    match *channels.as_slice() {
        [r, g, b] => Some(Rgba { r, g, b, a: 255 }),
        [r, g, b, a] => Some(Rgba { r, g, b, a }),
        _ => None,
    }
}

/// A font family name made of safe characters.
pub(crate) fn font_name(name: &str) -> Option<FontName> {
    let name = name.trim();
    let safe = !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    safe.then(|| FontName(name.to_owned()))
}

struct Value {
    components: Vec<Component>,
    /// The first `url()`.
    url: Option<String>,
    important: bool,
    /// Something in the value is not allowed.
    rejected: bool,
}

/// Reads a whole value. `fonts` allows font family names.
fn value(parser: &mut Parser<'_>, fonts: bool) -> Value {
    let mut out = Value {
        components: Vec::new(),
        url: None,
        important: false,
        rejected: false,
    };
    let mut words: Vec<String> = Vec::new();
    let flush = |words: &mut Vec<String>, out: &mut Value| {
        if !words.is_empty() {
            match font_name(&words.join(" ")) {
                Some(font) => out.components.push(Component::Font(font)),
                None => out.rejected = true,
            }
            words.clear();
        }
    };
    while let Ok(token) = parser.next() {
        let token = token.clone();
        if out.important || out.components.len() >= MAX_COMPONENTS || words.len() >= MAX_COMPONENTS
        {
            out.rejected = true;
            continue;
        }
        if let Token::Ident(word) = &token {
            if let Some(keyword) = from_table(KEYWORDS, word) {
                flush(&mut words, &mut out);
                out.components.push(Component::Keyword(keyword));
            } else if let Some(&(_, color)) = COLORS
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(word))
            {
                flush(&mut words, &mut out);
                out.components.push(Component::Color(rgb(color)));
            } else if fonts {
                words.push(word.to_string());
            } else {
                out.rejected = true;
            }
            continue;
        }
        flush(&mut words, &mut out);
        let component = match token {
            Token::Number { value, .. } => number(value).map(Component::Number),
            Token::Percentage { unit_value, .. } => {
                number(unit_value * 100.0).map(|n| Component::Dimension(n, Keyword("%")))
            }
            Token::Dimension {
                value, ref unit, ..
            } => from_table(UNITS, unit)
                .and_then(|u| number(value).map(|n| Component::Dimension(n, u))),
            Token::Hash(ref hex) | Token::IDHash(ref hex) => hex_color(hex).map(Component::Color),
            Token::Comma => Some(Component::Comma),
            Token::Delim('/') => Some(Component::Slash),
            Token::Delim('!') => {
                if parser.expect_ident_matching("important").is_ok() {
                    out.important = true;
                    continue;
                }
                None
            }
            Token::QuotedString(ref text) if fonts => font_name(text).map(Component::Font),
            Token::UnquotedUrl(ref url) => {
                out.url.get_or_insert_with(|| url.to_string());
                continue;
            }
            Token::Function(ref name) if name.eq_ignore_ascii_case("url") => {
                let url: Result<String, ParseError<()>> = parser.parse_nested_block(|block| {
                    let url = block.expect_string()?.to_string();
                    block.expect_exhausted()?;
                    Ok(url)
                });
                match url {
                    Ok(url) => {
                        out.url.get_or_insert(url);
                        continue;
                    }
                    Err(_) => None,
                }
            }
            Token::Function(ref name)
                if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") =>
            {
                let color: Result<Rgba, ParseError<()>> = parser.parse_nested_block(|block| {
                    rgb_function(block).ok_or_else(|| ParseError::custom(()))
                });
                color.ok().map(Component::Color)
            }
            _ => None,
        };
        match component {
            Some(component) => out.components.push(component),
            None => out.rejected = true,
        }
    }
    flush(&mut words, &mut out);
    out
}

/// One `name: value`, appended to `out` if allowed.
fn declaration(parser: &mut Parser<'_>, out: &mut Vec<Parsed>) {
    let Ok(name) = parser.expect_ident().map(|n| n.to_ascii_lowercase()) else {
        return;
    };
    if parser.expect_colon().is_err() {
        return;
    }
    let fonts = name == "font" || name == "font-family";
    let value = value(parser, fonts);
    let important = value.important;
    let mut plain = |property: &'static str, components: Vec<Component>| {
        out.push(Parsed::Plain {
            property: Keyword(property),
            value: components,
            important,
        });
    };
    match name.as_str() {
        // The shorthand is split: the colour is kept and the image goes to the list.
        "background" | "background-image" => {
            if name == "background" {
                let color = value.components.iter().find(|c| {
                    matches!(c, Component::Color(_))
                        || matches!(c, Component::Keyword(k) if k.0 == "transparent" || k.0 == "none")
                });
                match color {
                    Some(Component::Color(c)) => {
                        plain("background-color", vec![Component::Color(*c)]);
                    }
                    Some(_) => plain(
                        "background-color",
                        vec![Component::Keyword(Keyword("transparent"))],
                    ),
                    None => {}
                }
            }
            if let Some(url) = value.url {
                // Beside other functions the declaration is not trusted to be an image.
                if name == "background" || (!value.rejected && value.components.is_empty()) {
                    out.push(Parsed::Background { url, important });
                }
            }
        }
        _ => {
            if let Some(property) = from_table(PROPERTIES, &name)
                && !value.rejected
                && value.url.is_none()
                && !value.components.is_empty()
            {
                plain(property.0, value.components);
            }
        }
    }
}

/// A declaration list: a `style` attribute or the body of a rule.
fn declaration_list(parser: &mut Parser<'_>, out: &mut Vec<Parsed>) {
    while !parser.is_exhausted() {
        let _: Nothing<'_> = parser.parse_until_before(Delimiter::Semicolon, |one| {
            if out.len() < MAX_DECLARATIONS {
                declaration(one, out);
            }
            while one.next().is_ok() {}
            Ok(())
        });
        // The semicolon.
        if parser.next().is_err() {
            break;
        }
    }
}

pub(crate) fn declarations(css: &str) -> Vec<Parsed> {
    let mut parser = Parser::new(css);
    let mut out = Vec::new();
    declaration_list(&mut parser, &mut out);
    out
}

// ---- style sheets ------------------------------------------------------------------------

/// A class or id from the sender, prefixed.
pub(crate) fn scoped_ident(name: &str) -> Option<Ident> {
    safe_name(name).then(|| Ident(format!("ow-{name}")))
}

pub(crate) fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
}

/// A selector list. Selectors using anything beyond element, class, id, structural
/// pseudo-classes and the two combinators are left out.
fn selectors(parser: &mut Parser<'_>) -> Vec<Selector> {
    let mut out = Vec::new();
    while !parser.is_exhausted() && out.len() < MAX_SELECTORS {
        let _: Nothing<'_> = parser.parse_until_before(Delimiter::Comma, |one| {
            out.extend(selector(one));
            while one.next().is_ok() {}
            Ok(())
        });
        if parser.next().is_err() {
            break;
        }
    }
    out
}

fn selector(parser: &mut Parser<'_>) -> Option<Selector> {
    let mut done: Vec<(Combinator, Compound)> = Vec::new();
    let mut current = Compound::default();
    let mut combinator = Combinator::Descendant;
    // Whether `current` has any condition, and whether whitespace followed it.
    let mut started = false;
    let mut space = false;
    while let Ok(token) = parser.next_including_whitespace() {
        let token = token.clone();
        match token {
            Token::WhiteSpace(_) => {
                space = started;
                continue;
            }
            Token::Delim('>') => {
                if !started {
                    return None;
                }
                done.push((combinator, std::mem::take(&mut current)));
                combinator = Combinator::Child;
                started = false;
                space = false;
                continue;
            }
            _ => {}
        }
        if space {
            done.push((combinator, std::mem::take(&mut current)));
            combinator = Combinator::Descendant;
            started = false;
            space = false;
        }
        if done.len() >= MAX_COMPOUNDS || current.classes.len() + current.pseudo.len() > 8 {
            return None;
        }
        match token {
            Token::Ident(name) if !started => {
                if name.eq_ignore_ascii_case("html") || name.eq_ignore_ascii_case("body") {
                    current.root = true;
                } else {
                    current.tag = Some(
                        *Tag::ALL
                            .iter()
                            .find(|t| t.name().eq_ignore_ascii_case(&name))?,
                    );
                }
            }
            Token::Delim('*') if !started => {}
            Token::Delim('.') => match parser.next_including_whitespace() {
                Ok(Token::Ident(name)) => current.classes.push(scoped_ident(name)?),
                _ => return None,
            },
            Token::IDHash(name) if current.id.is_none() => current.id = Some(scoped_ident(&name)?),
            Token::Colon => match parser.next_including_whitespace().ok()?.clone() {
                Token::Ident(name) => match name.to_ascii_lowercase().as_str() {
                    "first-child" => current.pseudo.push(Pseudo::FirstChild),
                    "last-child" => current.pseudo.push(Pseudo::LastChild),
                    "root" if current.tag.is_none() => current.root = true,
                    _ => return None,
                },
                Token::Function(name) if name.eq_ignore_ascii_case("nth-child") => {
                    let nth: Result<(i32, i32), ParseError<()>> =
                        parser.parse_nested_block(|block| {
                            let nth = cssparser::parse_nth(block)?;
                            block.expect_exhausted()?;
                            Ok(nth)
                        });
                    let (a, b) = nth.ok()?;
                    current.pseudo.push(Pseudo::NthChild(a, b));
                }
                _ => return None,
            },
            _ => return None,
        }
        started = true;
    }
    if !started {
        return None;
    }
    done.push((combinator, current));
    let mut compounds = done.into_iter();
    let (_, mut first) = compounds.next()?;
    let mut rest: Vec<(Combinator, Compound)> = compounds.collect();
    // `html body` names the root twice; nothing lies between.
    while first.root && rest.first().is_some_and(|(_, c)| c.root) {
        first = rest.remove(0).1;
    }
    // The root has no ancestor inside the message.
    if rest.iter().any(|(_, c)| c.root) {
        return None;
    }
    Some(Selector { first, rest })
}

/// A media query made of `screen` or `all` and simple features. `None` if any part of it is
/// something else, `print` included.
pub(crate) fn media_query(css: &str) -> Option<Vec<MediaClause>> {
    let mut parser = Parser::new(css);
    media_list(&mut parser)
}

fn media_list(parser: &mut Parser<'_>) -> Option<Vec<MediaClause>> {
    let mut clauses = Vec::new();
    let mut understood = true;
    while !parser.is_exhausted() {
        let _: Nothing<'_> = parser.parse_until_before(Delimiter::Comma, |one| {
            match media_clause(one) {
                Some(clause) if clauses.len() < MAX_SELECTORS => clauses.push(clause),
                _ => understood = false,
            }
            while one.next().is_ok() {}
            Ok(())
        });
        if parser.next().is_err() {
            break;
        }
    }
    (understood && !clauses.is_empty()).then_some(clauses)
}

#[rustfmt::skip]
const FEATURES: &[&str] = &[
    "max-width", "min-width", "max-device-width", "min-device-width", "max-height",
    "min-height", "orientation", "prefers-color-scheme",
];

fn media_clause(parser: &mut Parser<'_>) -> Option<MediaClause> {
    let mut clause = MediaClause {
        media: None,
        features: Vec::new(),
    };
    while let Ok(token) = parser.next() {
        match token.clone() {
            Token::Ident(word) => match word.to_ascii_lowercase().as_str() {
                "only" | "and" => {}
                "screen" => clause.media = Some(Keyword("screen")),
                "all" => clause.media = Some(Keyword("all")),
                _ => return None,
            },
            Token::ParenthesisBlock if clause.features.len() < 8 => {
                let feature: Result<(Keyword, Component), ParseError<()>> = parser
                    .parse_nested_block(|block| {
                        let name = from_table(FEATURES, block.expect_ident()?)
                            .ok_or_else(|| ParseError::custom(()))?;
                        block.expect_colon()?;
                        let value = match block.next()?.clone() {
                            Token::Dimension {
                                value, ref unit, ..
                            } => from_table(UNITS, unit)
                                .zip(number(value))
                                .map(|(u, n)| Component::Dimension(n, u)),
                            Token::Ident(word) => ["light", "dark", "portrait", "landscape"]
                                .into_iter()
                                .find(|k| k.eq_ignore_ascii_case(&word))
                                .map(|k| Component::Keyword(Keyword(k))),
                            _ => None,
                        };
                        block.expect_exhausted()?;
                        value
                            .map(|v| (name, v))
                            .ok_or_else(|| ParseError::custom(()))
                    });
                clause.features.push(feature.ok()?);
            }
            _ => return None,
        }
    }
    (clause.media.is_some() || !clause.features.is_empty()).then_some(clause)
}

/// A rule before its images are resolved.
pub(crate) struct ParsedRule {
    pub(crate) media: Vec<MediaClause>,
    pub(crate) selectors: Vec<Selector>,
    pub(crate) declarations: Vec<Parsed>,
}

/// Style rules and `@media` blocks. Every other at-rule is skipped.
pub(crate) fn stylesheet(css: &str, media: &[MediaClause]) -> Vec<ParsedRule> {
    let mut parser = Parser::new(css);
    let mut out = Vec::new();
    rules(&mut parser, media, &mut out);
    out
}

fn rules(parser: &mut Parser<'_>, media: &[MediaClause], out: &mut Vec<ParsedRule>) {
    while out.len() < MAX_RULES {
        parser.skip_whitespace();
        let start = parser.state();
        let Ok(token) = parser.next() else { break };
        match token.clone() {
            // Old mail wraps style sheets in HTML comment markers.
            Token::CDO | Token::CDC | Token::Semicolon => {}
            Token::AtKeyword(name) => {
                let mut query = None;
                let _: Nothing<'_> = parser.parse_until_before(
                    Delimiter::CurlyBracketBlock | Delimiter::Semicolon,
                    |prelude| {
                        query = media_list(prelude);
                        while prelude.next().is_ok() {}
                        Ok(())
                    },
                );
                let block = matches!(parser.next(), Ok(Token::CurlyBracketBlock));
                // Nested media queries are not combined; they are skipped.
                if block
                    && name.eq_ignore_ascii_case("media")
                    && media.is_empty()
                    && let Some(query) = query
                {
                    let _: Nothing<'_> = parser.parse_nested_block(|inner| {
                        rules(inner, &query, out);
                        Ok(())
                    });
                }
            }
            _ => {
                parser.reset(&start);
                let mut found = Vec::new();
                let _: Nothing<'_> =
                    parser.parse_until_before(Delimiter::CurlyBracketBlock, |prelude| {
                        found = selectors(prelude);
                        while prelude.next().is_ok() {}
                        Ok(())
                    });
                if !matches!(parser.next(), Ok(Token::CurlyBracketBlock)) {
                    break;
                }
                let mut body = Vec::new();
                let _: Nothing<'_> = parser.parse_nested_block(|block| {
                    declaration_list(block, &mut body);
                    Ok(())
                });
                if !found.is_empty() && !body.is_empty() {
                    out.push(ParsedRule {
                        media: media.to_vec(),
                        selectors: found,
                        declarations: body,
                    });
                }
            }
        }
    }
}
