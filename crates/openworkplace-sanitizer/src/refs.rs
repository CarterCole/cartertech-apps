//! Resolving URLs the way a browser would, and listing what was removed.

use std::collections::BTreeMap;

use url::Url;

use crate::tracker::{self, Signal, Tracker, TrackerKind};
use crate::tree::{DataImage, ImageSource, Keyword};
use crate::{Options, Report};

/// What a removed reference would have loaded or contacted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefKind {
    /// An image.
    Image,
    /// A CSS or `background` attribute image.
    Background,
    /// A style sheet.
    Stylesheet,
    /// A font.
    Font,
    /// Audio, video or captions.
    Media,
    /// A frame.
    Frame,
    /// A plugin object.
    Object,
    /// A script or speculation rules.
    Script,
    /// `<link>`: prefetch, prerender, preconnect, DNS lookup, icon and the like.
    LinkHint,
    /// `<meta http-equiv=refresh>`.
    Refresh,
    /// Where a form would send its fields.
    FormAction,
    /// A request sent on a click or for attribution.
    Ping,
    /// A reference from SVG or MathML.
    Svg,
    /// Anything else.
    Other,
}

impl RefKind {
    /// A short stable name for people and logs.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RefKind::Image => "image",
            RefKind::Background => "background",
            RefKind::Stylesheet => "stylesheet",
            RefKind::Font => "font",
            RefKind::Media => "media",
            RefKind::Frame => "frame",
            RefKind::Object => "object",
            RefKind::Script => "script",
            RefKind::LinkHint => "link-hint",
            RefKind::Refresh => "refresh",
            RefKind::FormAction => "form-action",
            RefKind::Ping => "ping",
            RefKind::Svg => "svg",
            RefKind::Other => "other",
        }
    }
}

/// A remote reference that was removed from the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRef {
    /// The absolute URL, normalised as a browser would.
    pub url: String,
    /// What it was for.
    pub kind: RefKind,
    /// Whether it looks like it only exists to report that the message was read.
    pub tracking_pixel: bool,
    /// The known tracker its URL matches.
    pub tracker: Option<Tracker>,
    /// Why it looks like a tracking pixel.
    pub signals: Vec<Signal>,
}

/// A hyperlink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRef {
    /// An absolute `http`, `https` or `mailto` URL.
    pub url: String,
    /// The known tracker its URL matches.
    pub tracker: Option<Tracker>,
}

/// A reference to another part of the same message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartRef {
    /// The `Content-ID`, without angle brackets.
    pub content_id: String,
}

/// What the document says about an element that refers to something.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Looks {
    pub(crate) tiny: bool,
    pub(crate) hidden: bool,
}

/// Longer URLs are not listed.
const MAX_URL: usize = 16 * 1024;
/// Longer URLs that need host name encoding (quadratic in their length) are not parsed.
const MAX_ENCODED_URL: usize = 2 * 1024;
/// A longer `<base href>` is ignored, since every relative URL would repeat it.
const MAX_BASE: usize = 1024;
/// Parse results are remembered for raw URLs longer than this, or needing encoding.
const CACHE_FROM: usize = 64;
/// Stands for "this message", so that relative URLs are recognisably local (RFC 2557).
const LOCAL_HOST: &str = "thismessage.invalid";

pub(crate) struct Collector<'a> {
    options: &'a Options,
    base: Option<Url>,
    cache: BTreeMap<String, Option<Url>>,
    /// `None` for a reference that was counted as omitted.
    seen: BTreeMap<(String, RefKind), Option<usize>>,
    seen_links: BTreeMap<String, usize>,
    seen_parts: BTreeMap<String, usize>,
    pub(crate) refs: Vec<RemoteRef>,
    pub(crate) links: Vec<LinkRef>,
    pub(crate) parts: Vec<PartRef>,
    pub(crate) report: Report,
}

impl<'a> Collector<'a> {
    pub(crate) fn new(options: &'a Options) -> Self {
        Self {
            options,
            base: Url::parse(&format!("https://{LOCAL_HOST}/")).ok(),
            cache: BTreeMap::new(),
            seen: BTreeMap::new(),
            seen_links: BTreeMap::new(),
            seen_parts: BTreeMap::new(),
            refs: Vec::new(),
            links: Vec::new(),
            parts: Vec::new(),
            report: Report::default(),
        }
    }

    /// Takes a `<base href>`. Returns whether it was an absolute web address and so applies.
    pub(crate) fn set_base(&mut self, href: &str) -> bool {
        match self.resolve(href) {
            Some(url)
                if matches!(url.scheme(), "http" | "https")
                    && !is_local(&url)
                    && url.as_str().len() <= MAX_BASE =>
            {
                self.base = Some(url);
                self.cache.clear();
                true
            }
            _ => false,
        }
    }

    fn resolve(&mut self, raw: &str) -> Option<Url> {
        let encoded = || !raw.is_ascii() || raw.contains('%') || raw.contains("xn--");
        if let Some(known) = self.cache.get(raw) {
            return known.clone();
        }
        if raw.len() > MAX_URL || (raw.len() > MAX_ENCODED_URL && encoded()) {
            self.report.refs_omitted = self.report.refs_omitted.saturating_add(1);
            self.cache.insert(raw.to_owned(), None);
            return None;
        }
        let url = Url::options().base_url(self.base.as_ref()).parse(raw).ok();
        if raw.len() > CACHE_FROM || encoded() {
            self.cache.insert(raw.to_owned(), url.clone());
        }
        url
    }

    /// Lists `raw` if it is remote. Returns its index.
    pub(crate) fn remote(&mut self, raw: &str, kind: RefKind, looks: Looks) -> Option<u32> {
        // An empty reference means the document itself.
        if raw.trim_matches(|c: char| c <= ' ').is_empty() {
            return None;
        }
        let url = self.resolve(raw)?;
        let remote = matches!(
            url.scheme(),
            "http" | "https" | "ftp" | "ws" | "wss" | "file"
        );
        if !remote || is_local(&url) {
            return None;
        }
        let text = String::from(url.clone());
        let key = (text.clone(), kind);
        let index = if let Some(&index) = self.seen.get(&key) {
            index?
        } else {
            if self.refs.len() >= self.options.limits.max_refs {
                self.report.refs_omitted = self.report.refs_omitted.saturating_add(1);
                // Remembered, within reason, so that a repeat is not counted twice.
                if self.seen.len() < self.options.limits.max_refs.saturating_mul(8) {
                    self.seen.insert(key, None);
                }
                return None;
            }
            let tracker = tracker::lookup(&url);
            let mut signals = Vec::new();
            if tracker.is_some_and(|t| t.kind == TrackerKind::Open) {
                signals.push(Signal::Vendor);
            }
            if self
                .options
                .recipient
                .as_deref()
                .is_some_and(|r| tracker::carries_recipient(&text, r))
            {
                signals.push(Signal::Recipient);
            }
            if matches!(kind, RefKind::Image | RefKind::Background) && tracker::path_token(&url) {
                signals.push(Signal::PathToken);
            }
            self.refs.push(RemoteRef {
                url: text,
                kind,
                tracking_pixel: !signals.is_empty(),
                tracker,
                signals,
            });
            let index = self.refs.len().saturating_sub(1);
            self.seen.insert(key, Some(index));
            index
        };
        if let Some(found) = self.refs.get_mut(index) {
            for (holds, signal) in [
                (looks.tiny, Signal::TinySize),
                (looks.hidden, Signal::Hidden),
            ] {
                if holds && !found.signals.contains(&signal) {
                    found.signals.push(signal);
                    found.tracking_pixel = true;
                }
            }
        }
        u32::try_from(index).ok()
    }

    /// Where an image comes from: carried in the message, another part, or remote.
    pub(crate) fn image(&mut self, raw: &str, kind: RefKind, looks: Looks) -> Option<ImageSource> {
        let trimmed = raw.trim_matches(|c: char| c <= ' ');
        if let Some((scheme, rest)) = trimmed.split_once(':') {
            if scheme.eq_ignore_ascii_case("data") {
                return data_image(rest).map(ImageSource::Data);
            }
            if scheme.eq_ignore_ascii_case("cid") {
                return self.part(rest).map(ImageSource::Part);
            }
        }
        self.remote(raw, kind, looks).map(ImageSource::Remote)
    }

    fn part(&mut self, content_id: &str) -> Option<u32> {
        if content_id.is_empty() || content_id.len() > 998 {
            return None;
        }
        let index = if let Some(&index) = self.seen_parts.get(content_id) {
            index
        } else {
            if self.parts.len() >= self.options.limits.max_refs {
                return None;
            }
            self.parts.push(PartRef {
                content_id: content_id.to_owned(),
            });
            let index = self.parts.len().saturating_sub(1);
            self.seen_parts.insert(content_id.to_owned(), index);
            index
        };
        u32::try_from(index).ok()
    }

    /// Lists a hyperlink if its scheme is allowed. Returns its index.
    pub(crate) fn link(&mut self, raw: &str) -> Option<u32> {
        if raw.trim_start_matches(|c: char| c <= ' ').starts_with('#') {
            return None;
        }
        let url = self.resolve(raw)?;
        if !matches!(url.scheme(), "http" | "https" | "mailto") || is_local(&url) {
            return None;
        }
        let text = String::from(url.clone());
        let index = if let Some(&index) = self.seen_links.get(&text) {
            index
        } else {
            if self.links.len() >= self.options.limits.max_links {
                self.report.links_omitted = self.report.links_omitted.saturating_add(1);
                return None;
            }
            self.links.push(LinkRef {
                url: text.clone(),
                tracker: tracker::lookup(&url),
            });
            let index = self.links.len().saturating_sub(1);
            self.seen_links.insert(text, index);
            index
        };
        u32::try_from(index).ok()
    }
}

fn is_local(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|h| h.trim_end_matches('.') == LOCAL_HOST)
}

/// Accepts base64 raster images whose first bytes match their declared type.
fn data_image(rest: &str) -> Option<DataImage> {
    const TYPES: [(&str, &str); 4] = [
        ("image/png", "iVBORw0KGgo"),
        ("image/jpeg", "/9j/"),
        ("image/gif", "R0lGOD"),
        ("image/webp", "UklGR"),
    ];
    let (head, body) = rest.split_once(',')?;
    let (media_type, encoding) = head.split_once(';')?;
    if !encoding.trim().eq_ignore_ascii_case("base64") {
        return None;
    }
    let (media_type, signature) = TYPES
        .into_iter()
        .find(|(t, _)| media_type.trim().eq_ignore_ascii_case(t))?;
    let base64: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let valid = base64
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    (valid && base64.starts_with(signature)).then_some(DataImage {
        media_type: Keyword(media_type),
        base64,
    })
}
