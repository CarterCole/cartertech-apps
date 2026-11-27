//! OpenWorkplace: untrusted mail to a render tree that cannot make a request or run code.
//!
//! This is the sanitizer of `docs/research/tracking.md` (requirement R4). [`sanitize_html`]
//! parses once with html5ever (scripting disabled, as a mail client), keeps only what is on an
//! allowlist, reads CSS with `cssparser`, and returns a [`Document`]:
//!
//! - a tree whose elements come from a closed [`Tag`] table and whose attributes and CSS are
//!   typed values, none of which can hold a URL;
//! - the list of every [`RemoteRef`] that was removed, with tracking pixel signals;
//! - the hyperlinks ([`LinkRef`]) and same-message parts ([`PartRef`]) the tree points at by
//!   index.
//!
//! Only this crate can build a `Document`, so a renderer may trust it. [`to_html`] writes it
//! out as HTML with no URL in it other than `data:` raster images. Nothing here touches the
//! network, the clock or threads.
//!
//! ```
//! use openworkplace_sanitizer::{Options, sanitize_html, to_html};
//!
//! let doc = sanitize_html(
//!     r#"<p>Hi</p><img src="https://t.example/o.gif" width="1" height="1">"#,
//!     &Options::default(),
//! )?;
//! assert!(doc.remote_refs()[0].tracking_pixel);
//! assert!(!to_html(&doc).contains("t.example"));
//! # Ok::<(), openworkplace_sanitizer::Error>(())
//! ```

mod css;
mod error;
mod filter;
pub mod message;
mod parse;
mod plain;
mod refs;
mod serialize;
mod tracker;
mod tree;

pub use error::Error;
pub use refs::{LinkRef, PartRef, RefKind, RemoteRef};
pub use serialize::{to_html, to_html_inert};
pub use tracker::{Signal, Tracker, TrackerKind};
pub use tree::{
    Attr, Combinator, Component, Compound, DataImage, DeclValue, Declaration, Document, Element,
    FontName, Ident, ImageSource, Keyword, MediaClause, Node, NodeId, Number, Pseudo, Report, Rgba,
    Selector, StyleRule, Tag,
};

/// Upper bounds on hostile input. Exceeding one is an [`Error`] unless noted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Input size in bytes.
    pub max_input_bytes: usize,
    /// Element nesting depth.
    pub max_depth: u32,
    /// Parsed nodes, and separately nodes in the result.
    pub max_nodes: usize,
    /// Attributes in one tag.
    pub max_attributes: usize,
    /// Listed remote references; the rest are counted in [`Report::refs_omitted`].
    pub max_refs: usize,
    /// Listed links; the rest stay as text and are counted in [`Report::links_omitted`].
    pub max_links: usize,
    /// CSS bytes turned into style rules; beyond it rules are dropped
    /// ([`Report::css_truncated`]) while their references are still listed.
    pub max_css_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 2 * 1024 * 1024,
            max_depth: 256,
            max_nodes: 100_000,
            max_attributes: 1024,
            max_refs: 2000,
            max_links: 5000,
            max_css_bytes: 512 * 1024,
        }
    }
}

/// Settings for one message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Bounds on the input and the result.
    pub limits: Limits,
    /// The address the message was delivered to. A reference that carries it is marked
    /// [`Signal::Recipient`].
    pub recipient: Option<String>,
}

/// Sanitizes an HTML message body, already decoded to UTF-8.
///
/// # Errors
///
/// When the input exceeds a bound in [`Limits`]. The caller should then show the
/// `text/plain` part.
pub fn sanitize_html(html: &str, options: &Options) -> Result<Document, Error> {
    let dom = parse::parse(html, &options.limits)?;
    filter::filter(&dom, options)
}

/// Turns a plain text message body into a render tree, with its links listed.
///
/// # Errors
///
/// [`Error::InputTooLarge`] when the text exceeds [`Limits::max_input_bytes`].
pub fn sanitize_text(text: &str, options: &Options) -> Result<Document, Error> {
    plain::text_document(text, options)
}
