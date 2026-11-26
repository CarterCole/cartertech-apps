//! RFC 1035 master-file export.

use std::fmt::Write as _;

use crate::records::{ExpectedData, ExpectedRecord};

/// Splits a TXT value into quoted, escaped character-strings of at most 255 octets.
pub(crate) fn quoted_strings(value: &str) -> String {
    let mut parts = Vec::new();
    for chunk in value.as_bytes().chunks(255) {
        let mut part = String::from("\"");
        for &byte in chunk {
            match byte {
                b'"' | b'\\' => {
                    part.push('\\');
                    part.push(char::from(byte));
                }
                0x20..=0x7e => part.push(char::from(byte)),
                _ => {
                    // Writing to a String cannot fail.
                    let _ = write!(part, "\\{byte:03}");
                }
            }
        }
        part.push('"');
        parts.push(part);
    }
    if parts.is_empty() {
        return "\"\"".to_string();
    }
    parts.join(" ")
}

/// A zone-file fragment for `origin`. `records` must be hosts relative to it, as
/// [`crate::generate`] returns them.
pub fn zone_file(origin: &str, records: &[ExpectedRecord]) -> String {
    let origin = origin.strip_suffix('.').unwrap_or(origin);
    let ttl = records.first().map_or(3600, |r| r.ttl);
    let mut out = format!("$ORIGIN {origin}.\n$TTL {ttl}\n");
    for record in records {
        let value = match &record.data {
            ExpectedData::Txt(v) => {
                if v.starts_with("v=spf1") {
                    out.push_str("; SPF: merge into your existing record if you have one\n");
                }
                quoted_strings(v)
            }
            other => other.presentation(),
        };
        let own_ttl = if record.ttl == ttl {
            String::new()
        } else {
            format!("{} ", record.ttl)
        };
        let kind = record.data.record_type().as_str();
        // Writing to a String cannot fail.
        let _ = writeln!(out, "{:<27} {own_ttl}IN {kind:<5} {value}", record.host);
    }
    out
}
