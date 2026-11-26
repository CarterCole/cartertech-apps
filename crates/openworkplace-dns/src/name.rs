//! Customer domain names, and which names taken from DNS data may be looked up.

use std::fmt;

use serde::Serialize;

/// Names that never leave a private network, plus reserved test names.
const SPECIAL_USE: &[&str] = &[
    "alt",
    "arpa",
    "internal",
    "invalid",
    "local",
    "localdomain",
    "localhost",
    "onion",
    "test",
];

/// Why a name cannot be added as a domain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// Not a domain name at all.
    #[error(
        "'{0}' is not a domain name we can use. Enter the domain only, for example example.com, with no http:// and no path."
    )]
    Syntax(String),
    /// Invalid internationalised name.
    #[error("'{0}' uses characters domain names do not allow.")]
    Idn(String),
    /// A public suffix that many people register under.
    #[error(
        "'{0}' is a public suffix that many people register names under. Add the name you registered."
    )]
    PublicSuffix(String),
    /// A reserved name.
    #[error(
        "'{0}' is reserved for testing or private use and cannot receive mail from the internet."
    )]
    SpecialUse(String),
}

impl NameError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Syntax(_) => "name.syntax",
            Self::Idn(_) => "name.idn",
            Self::PublicSuffix(_) => "name.public_suffix",
            Self::SpecialUse(_) => "name.special_use",
        }
    }
}

/// A domain a customer may claim: A-labels, lower case, no final dot.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct DomainName(String);

impl DomainName {
    /// Normalises and vets what a user typed.
    pub fn parse(input: &str) -> Result<Self, NameError> {
        let trimmed = input.trim();
        let shown: String = trimmed
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let syntax = || NameError::Syntax(shown.clone());
        let bad = |c: char| c.is_whitespace() || c.is_control() || "/\\:@?#%*[]\"'".contains(c);
        if trimmed.is_empty() || trimmed.chars().any(bad) {
            return Err(syntax());
        }
        let ascii = idna::domain_to_ascii_strict(trimmed.strip_suffix('.').unwrap_or(trimmed));
        let ascii = match ascii {
            Ok(a) => a,
            Err(_) if trimmed.is_ascii() && !trimmed.to_ascii_lowercase().contains("xn--") => {
                return Err(syntax());
            }
            Err(_) => return Err(NameError::Idn(shown)),
        };
        if !labels_ok(&ascii, false) {
            return Err(syntax());
        }
        let last = ascii.rsplit('.').next().unwrap_or_default();
        if last.bytes().all(|b| b.is_ascii_digit()) {
            return Err(syntax());
        }
        if is_special_use(&ascii) {
            return Err(NameError::SpecialUse(ascii));
        }
        let icann_suffix = psl::suffix(ascii.as_bytes())
            .is_some_and(|s| s.typ() == Some(psl::Type::Icann) && s.as_bytes() == ascii.as_bytes());
        if icann_suffix {
            return Err(NameError::PublicSuffix(ascii));
        }
        if !ascii.contains('.') {
            return Err(syntax());
        }
        Ok(Self(ascii))
    }

    /// The name, without a final dot.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the name is itself a suffix in the private section of the Public Suffix List.
    pub fn is_private_suffix(&self) -> bool {
        psl::suffix(self.0.as_bytes()).is_some_and(|s| {
            s.typ() == Some(psl::Type::Private) && s.as_bytes() == self.0.as_bytes()
        })
    }
}

impl fmt::Display for DomainName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The registrable part of a name, or the name itself if it has none.
pub(crate) fn organisational_domain(name: &str) -> &str {
    psl::domain_str(name).unwrap_or(name)
}

fn is_special_use(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or_default();
    SPECIAL_USE.contains(&last)
}

fn labels_ok(name: &str, underscores: bool) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || (underscores && b == b'_'))
        })
}

/// Whether a name found in DNS data (a CNAME or MX target, an SPF include) may be looked
/// up. Refuses malformed names, bare labels, IP literals and private or reserved suffixes.
pub fn is_queryable_name(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    let numeric_end = name
        .rsplit('.')
        .next()
        .is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()));
    name.contains('.') && labels_ok(&name, true) && !numeric_end && !is_special_use(&name)
}
