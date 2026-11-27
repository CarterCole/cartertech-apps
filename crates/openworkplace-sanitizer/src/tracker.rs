//! Tracking pixel signals and a small list of well known tracker URL shapes.
//!
//! The list is written for this project from the senders' publicly documented URL forms
//! (summarised in `docs/research/tracking.md` section 6.2). No third party list file is
//! included. It is a hint for the reader: nothing remote loads whether it matches or not.

use url::Url;

/// What a known tracker URL records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerKind {
    /// That a message was opened.
    Open,
    /// That a link was followed.
    Click,
}

/// A match in the tracker list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tracker {
    /// The service.
    pub vendor: &'static str,
    /// What it records.
    pub kind: TrackerKind,
}

/// Why a reference looks like a tracking pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Signal {
    /// The URL has the shape of a known open tracker.
    Vendor,
    /// Declared no larger than 2 by 2, or zero in one direction.
    TinySize,
    /// Hidden by its own style or an ancestor's.
    Hidden,
    /// The URL carries the recipient's address.
    Recipient,
    /// A tracking-like path with a long opaque token.
    PathToken,
}

impl Signal {
    /// A short stable name for people and logs.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Vendor => "known-tracker",
            Signal::TinySize => "tiny-size",
            Signal::Hidden => "hidden",
            Signal::Recipient => "carries-recipient",
            Signal::PathToken => "path-token",
        }
    }
}

enum Host {
    Any,
    /// This name or any name under it.
    Domain(&'static str),
    /// A name starting with this.
    Starts(&'static str),
}

use Host::{Any, Domain, Starts};
use TrackerKind::{Click, Open};

/// Vendor, kind, host, text the path must contain, text the query must contain. The first
/// match wins.
#[rustfmt::skip]
const LIST: &[(&str, TrackerKind, Host, &str, &str)] = &[
    ("Amazon SES", Open, Domain("awstrack.me"), "/I0/", ""),
    ("Amazon SES", Click, Domain("awstrack.me"), "/L0/", ""),
    ("Amazon SES", Click, Any, "/CL0/http", ""),
    ("SendGrid", Open, Any, "/wf/open", "upn="),
    ("SendGrid", Click, Any, "/ls/click", "upn="),
    ("Mailgun", Open, Starts("email."), "/o/eJ", ""),
    ("Mailgun", Click, Starts("email."), "/c/eJ", ""),
    ("Mailchimp", Open, Domain("list-manage.com"), "/track/open.php", ""),
    ("Mailchimp", Click, Domain("list-manage.com"), "/track/click", ""),
    ("Mailchimp", Open, Domain("mailchimp.com"), "/mctx/opens", ""),
    ("HubSpot", Open, Any, "/e2t/o/", ""),
    ("HubSpot", Click, Any, "/e2t/c/", ""),
    ("HubSpot", Open, Starts("t.hubspotemail"), "", ""),
    ("HubSpot", Open, Starts("t.sidekickopen"), "", ""),
    ("HubSpot", Click, Domain("hubspotlinks.com"), "", ""),
    ("Salesforce Marketing Cloud", Open, Domain("pixel.inbox.exacttarget.com"), "", ""),
    ("Salesforce Marketing Cloud", Open, Domain("exacttarget.com"), "/open.aspx", ""),
    ("Klaviyo", Open, Domain("trk.klaviyomail.com"), "", ""),
    ("Klaviyo", Open, Starts("ctrk.klclick"), "/o/", ""),
    ("Klaviyo", Click, Starts("ctrk.klclick"), "", ""),
    ("Brevo", Open, Domain("sendibtd.com"), "", ""),
    ("Brevo", Open, Domain("sendibw.com"), "/track/", ""),
    ("Postmark", Click, Domain("click.pstmrk.it"), "", ""),
    ("Postmark", Open, Domain("pstmrk.it"), "/open", ""),
    ("Constant Contact", Open, Domain("rs6.net"), "/on.jsp", ""),
    ("Constant Contact", Click, Domain("rs6.net"), "/tn.jsp", ""),
    ("Mailjet", Open, Any, "/oo/", "e.gif"),
    ("Mailjet", Click, Domain("mjt.lu"), "/lnk/", ""),
    ("Customer.io", Open, Domain("track.customer.io"), "/e/o", ""),
    ("Customer.io", Click, Domain("track.customer.io"), "/e/c/", ""),
    ("Customer.io", Open, Domain("customeriomail.com"), "/e/o", ""),
    ("Zoho Campaigns", Click, Domain("maillist-manage.com"), "/clicks/", ""),
    ("Substack", Open, Domain("substack.com"), "/o/", ""),
    ("Substack", Click, Domain("substack.com"), "/redirect/", ""),
    ("Superhuman", Open, Domain("r.superhuman.com"), "", ""),
    ("Mailtrack", Open, Domain("mailtrack.io"), "/trace", ""),
    ("Mailtrack", Open, Domain("mltrk.io"), "/pixel", ""),
    ("Yesware", Open, Domain("t.yesware.com"), "", ""),
    ("Mixmax", Open, Domain("track.mixmax.com"), "", ""),
    ("Streak", Open, Domain("mailfoogae.appspot.com"), "", ""),
    ("Litmus", Open, Domain("emltrk.com"), "", ""),
];

/// The list entry `url` matches, if any.
pub(crate) fn lookup(url: &Url) -> Option<Tracker> {
    let host = url.host_str()?.trim_end_matches('.');
    let path = url.path();
    // Mailjet names its pixel file at the end of the path.
    let tail = url.query().unwrap_or_default();
    LIST.iter()
        .find(|(_, _, pattern, in_path, in_query)| {
            let host_matches = match pattern {
                Any => true,
                Domain(d) => host
                    .strip_suffix(d)
                    .is_some_and(|rest| rest.is_empty() || rest.ends_with('.')),
                Starts(s) => host.starts_with(s),
            };
            host_matches
                && path.contains(in_path)
                && (tail.contains(in_query) || path.ends_with(in_query))
        })
        .map(|&(vendor, kind, ..)| Tracker { vendor, kind })
}

/// Whether the URL contains `recipient`, plainly, percent encoded or in base64.
pub(crate) fn carries_recipient(url: &str, recipient: &str) -> bool {
    if !recipient.contains('@') {
        return false;
    }
    let lower_url = url.to_ascii_lowercase();
    let lower = recipient.to_ascii_lowercase();
    lower_url.contains(&lower)
        || lower_url.contains(&lower.replace('@', "%40"))
        || url.contains(&base64(lower.as_bytes()))
        || url.contains(&base64(recipient.as_bytes()))
}

/// Whether the path names tracking and the URL holds a long opaque token.
pub(crate) fn path_token(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    let tracking = ["/o/", "/open", "/track", "/pixel", "/beacon"]
        .iter()
        .any(|word| path.contains(word));
    tracking
        && url
            .path()
            .split(['/', '.'])
            .chain(url.query().unwrap_or_default().split(['&', '=']))
            .any(|piece| {
                piece.len() >= 20
                    && piece.bytes().any(|b| b.is_ascii_digit())
                    && piece
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
}

/// Base64 without padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    let mut bits = 0u32;
    let mut held = 0u32;
    let mut push = |index: u32| {
        if let Some(&c) = ALPHABET.get((index & 63) as usize) {
            out.push(char::from(c));
        }
    };
    for &byte in bytes {
        bits = (bits << 8) | u32::from(byte);
        held += 8;
        while held >= 6 {
            held -= 6;
            push(bits >> held);
        }
        bits &= (1 << held) - 1;
    }
    if held > 0 {
        push(bits << (6 - held));
    }
    out
}
