//! OpenWorkplace DNS: what a customer publishes, and whether they have.
//!
//! * [`generate`] turns a [`DomainClaim`] and the operator's [`ProviderConfig`] into the
//!   exact expected records; [`zone_file`] exports them.
//! * [`OwnershipToken`] proves control of a domain.
//! * [`check_domain`] is the setup check, a pure function over a [`Resolver`].
//! * `HickoryResolver` (feature `hickory`, on by default) asks real DNS and refuses
//!   internal names and addresses.
//!
//! The design is `docs/research/dns.md`. With default features off the crate builds for
//! the browser.

mod address;
mod check;
mod config;
mod dkim;
#[cfg(all(feature = "hickory", not(target_arch = "wasm32")))]
mod hickory;
mod name;
mod records;
mod resolver;
mod spf;
mod token;
mod zonefile;

pub use address::{AddressFilter, IpNetwork};
pub use check::{
    Capabilities, CheckInput, CheckReport, CheckResult, DeliveryMode, Fix, FixAction, Health,
    MAX_LOOKUPS, Status, StsMode, check_domain,
};
pub use config::{ConfigError, MxHost, ProviderConfig, PublicationMode};
pub use dkim::{DkimAlgorithm, DkimPublicKey, DkimSlot, KeyError};
#[cfg(all(feature = "hickory", not(target_arch = "wasm32")))]
pub use hickory::{HickoryError, HickoryResolver};
pub use name::{DomainName, NameError, is_queryable_name};
pub use records::{
    DomainClaim, ExpectedData, ExpectedRecord, OWNERSHIP_LABEL, Purpose, RecordSet, Tier, generate,
};
pub use resolver::{
    Answer, FetchError, LookupError, PolicyResponse, Record, RecordData, RecordType, Resolver,
};
pub use spf::merge_spf;
pub use token::{DomainKey, OwnershipToken, ProofMatch, TokenError};
pub use zonefile::zone_file;
