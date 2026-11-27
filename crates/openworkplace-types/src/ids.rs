//! Identifiers (`docs/research/storage.md` section 7.1).
//!
//! The string forms are the JMAP ids: a type letter and lower-case base32, except
//! tenants and stored objects, which are 32 hex digits.

use std::fmt;
use std::str::FromStr;

use data_encoding::{BASE32_NOPAD, HEXLOWER};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Error, Result};

pub(crate) fn base32_lower(bytes: &[u8]) -> String {
    BASE32_NOPAD.encode(bytes).to_ascii_lowercase()
}

pub(crate) fn base32_lower_decode(s: &str) -> Option<Vec<u8>> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    BASE32_NOPAD.decode(s.to_ascii_uppercase().as_bytes()).ok()
}

fn prefixed<const N: usize>(s: &str, prefix: char) -> Option<[u8; N]> {
    let rest = s.strip_prefix(prefix)?;
    <[u8; N]>::try_from(base32_lower_decode(rest)?).ok()
}

macro_rules! string_serde {
    ($name:ident) => {
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                String::deserialize(d)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self)
            }
        }
    };
}

macro_rules! hex_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub [u8; 16]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&HEXLOWER.encode(&self.0))
            }
        }
        impl FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self> {
                HEXLOWER
                    .decode(s.as_bytes())
                    .ok()
                    .and_then(|b| <[u8; 16]>::try_from(b).ok())
                    .map($name)
                    .ok_or(Error::Invalid(stringify!($name)))
            }
        }
        string_serde!($name);
    };
}

hex_id!(
    /// A tenant's public id (a UUID).
    TenantId
);
hex_id!(
    /// The id of one sealed object: 16 random bytes, in the object's header.
    ObjectId
);

impl ObjectId {
    /// A fresh random object id.
    pub fn random() -> Result<Self> {
        let mut b = [0u8; 16];
        getrandom::getrandom(&mut b).map_err(|_| Error::Random)?;
        Ok(ObjectId(b))
    }
}

/// An account's public id (a UUID); `a` and 26 base32 characters.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccountId(pub [u8; 16]);

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a{}", base32_lower(&self.0))
    }
}
impl FromStr for AccountId {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        prefixed(s, 'a')
            .map(AccountId)
            .ok_or(Error::Invalid("AccountId"))
    }
}
string_serde!(AccountId);

/// An account together with its tenant: what a call on one account's data names. The
/// storage layer limits each such call to the tenant (`docs/design.md`, "Tenant
/// isolation").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccountScope {
    /// The tenant.
    pub tenant: TenantId,
    /// The account, which is the tenant's.
    pub account: AccountId,
}

macro_rules! number_id {
    ($(#[$doc:meta])* $name:ident, $int:ty, $prefix:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub $int);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}{}", $prefix, base32_lower(&self.0.to_be_bytes()))
            }
        }
        impl FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self> {
                prefixed(s, $prefix)
                    .map(|b| $name(<$int>::from_be_bytes(b)))
                    .ok_or(Error::Invalid(stringify!($name)))
            }
        }
        string_serde!($name);
    };
}

number_id!(
    /// A mailbox, unique in its account.
    MailboxId,
    i32,
    'f'
);
number_id!(
    /// An email, unique in its account: its receive time in microseconds since 1970,
    /// moved forward by a microsecond until free.
    EmailId,
    i64,
    'm'
);
number_id!(
    /// A thread: the id of the email that started it.
    ThreadId,
    i64,
    't'
);

number_id!(
    /// An outbound submission: 63 random bits, so no two submissions share one.
    SubmissionId,
    i64,
    's'
);
number_id!(
    /// A file or folder, unique in its account: 63 random bits its creator chooses, so
    /// that the sealed name can say which node it names.
    FileNodeId,
    i64,
    'n'
);
number_id!(
    /// A sending identity: the number of the delivery address's mailbox.
    IdentityId,
    i32,
    'i'
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_forms_have_the_designed_shapes_and_round_trip() {
        let a = AccountId([7; 16]);
        assert_eq!(a.to_string().len(), 27);
        assert_eq!(a.to_string().parse::<AccountId>().unwrap(), a);
        let m = EmailId(1_795_000_000_000_000);
        assert_eq!(m.to_string().len(), 14);
        assert_eq!(m.to_string().parse::<EmailId>().unwrap(), m);
        let f = MailboxId(1);
        assert_eq!(f.to_string().parse::<MailboxId>().unwrap(), f);
        let o = ObjectId([0xab; 16]);
        assert_eq!(o.to_string(), "ab".repeat(16));
        assert_eq!(serde_json::to_string(&o).unwrap(), format!("\"{o}\""));
        for bad in ["", "a", "m123", "aAAAA", &"z".repeat(27)] {
            assert!(bad.parse::<AccountId>().is_err(), "{bad}");
        }
        assert!(a.to_string().parse::<EmailId>().is_err());
        assert_ne!(ObjectId::random().unwrap(), ObjectId::random().unwrap());
    }
}
