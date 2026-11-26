//! A delivery address, normalized for comparison.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// `local@domain` in the form the server compares: lower case, a dot-atom local part
/// and an ASCII host name (internationalized domains as A-labels).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EmailAddress {
    address: String,
    at: usize,
}

fn atext(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&c)
}

/// Whether `d` is an ASCII host name of dot-separated labels.
pub fn is_domain(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 253
        && d.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

impl EmailAddress {
    /// Normalize `local` and `domain`.
    pub fn new(local: &str, domain: &str) -> Result<Self> {
        let bad = || Error::Invalid("email address");
        let dot_atom = !local.is_empty()
            && local.len() <= 64
            && local
                .split('.')
                .all(|a| !a.is_empty() && a.bytes().all(atext));
        if !dot_atom || !is_domain(domain) {
            return Err(bad());
        }
        let address = format!("{local}@{domain}").to_ascii_lowercase();
        if address.len() > 254 {
            return Err(bad());
        }
        Ok(EmailAddress {
            at: local.len(),
            address,
        })
    }

    /// The whole address.
    pub fn as_str(&self) -> &str {
        &self.address
    }

    /// The part before `@`.
    pub fn local(&self) -> &str {
        self.address.get(..self.at).unwrap_or_default()
    }

    /// The part after `@`.
    pub fn domain(&self) -> &str {
        self.address.get(self.at + 1..).unwrap_or_default()
    }
}

impl FromStr for EmailAddress {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let (local, domain) = s.rsplit_once('@').ok_or(Error::Invalid("email address"))?;
        Self::new(local, domain)
    }
}

impl TryFrom<String> for EmailAddress {
    type Error = Error;
    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<EmailAddress> for String {
    fn from(a: EmailAddress) -> String {
        a.address
    }
}

impl fmt::Display for EmailAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_and_refuses_what_is_not_an_address() {
        let a: EmailAddress = "Sales+EU@Example.COM".parse().unwrap();
        assert_eq!(a.as_str(), "sales+eu@example.com");
        assert_eq!((a.local(), a.domain()), ("sales+eu", "example.com"));
        for bad in [
            "",
            "a",
            "@example.com",
            "a@",
            "a b@example.com",
            "a..b@example.com",
            "a@b@example.com",
            "a@-x.example",
            "a@[127.0.0.1]",
            "é@example.com",
            "a\r\n@example.com",
        ] {
            assert!(bad.parse::<EmailAddress>().is_err(), "{bad:?}");
        }
    }
}
