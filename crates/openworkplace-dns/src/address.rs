//! Which addresses a service may contact on a user's say-so.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// A CIDR block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpNetwork {
    address: IpAddr,
    prefix: u8,
}

impl IpNetwork {
    /// Reads `address/prefix`.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = text.split_once('/')?;
        let address: IpAddr = address.parse().ok()?;
        let prefix: u8 = prefix.parse().ok()?;
        let width = if address.is_ipv4() { 32 } else { 128 };
        (prefix <= width).then_some(Self { address, prefix })
    }

    /// Whether the address is inside the block.
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.address, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => same_prefix(
                u128::from(u32::from(net)),
                u128::from(u32::from(ip)),
                32,
                self.prefix,
            ),
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                same_prefix(u128::from(net), u128::from(ip), 128, self.prefix)
            }
            _ => false,
        }
    }
}

fn same_prefix(a: u128, b: u128, width: u8, prefix: u8) -> bool {
    let shift = u32::from(width - prefix);
    (a ^ b).checked_shr(shift).unwrap_or(0) == 0
}

const fn v4(a: u8, b: u8, c: u8, prefix: u8) -> IpNetwork {
    IpNetwork {
        address: IpAddr::V4(Ipv4Addr::new(a, b, c, 0)),
        prefix,
    }
}

const fn v6(a: u16, b: u16, c: u16, prefix: u8) -> IpNetwork {
    IpNetwork {
        address: IpAddr::V6(Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0)),
        prefix,
    }
}

/// hickory's recommended server filters plus the gaps listed in dns.md section 10.6.
const RESERVED: &[IpNetwork] = &[
    v4(0, 0, 0, 8),
    v4(10, 0, 0, 8),
    v4(100, 64, 0, 10),
    v4(127, 0, 0, 8),
    v4(169, 254, 0, 16),
    v4(172, 16, 0, 12),
    v4(192, 0, 0, 24),
    v4(192, 0, 2, 24),
    v4(192, 88, 99, 24),
    v4(192, 168, 0, 16),
    v4(198, 18, 0, 15),
    v4(198, 51, 100, 24),
    v4(203, 0, 113, 24),
    v4(224, 0, 0, 4),
    v4(240, 0, 0, 4),
    // Unspecified, loopback, IPv4-compatible and IPv4-mapped.
    v6(0, 0, 0, 80),
    v6(0x64, 0xff9b, 0, 96),
    v6(0x64, 0xff9b, 1, 48),
    v6(0x100, 0, 0, 64),
    v6(0x2001, 0, 0, 23),
    v6(0x2001, 0x0db8, 0, 32),
    v6(0x2002, 0, 0, 16),
    v6(0x3fff, 0, 0, 20),
    v6(0x5f00, 0, 0, 16),
    v6(0xfc00, 0, 0, 7),
    v6(0xfe80, 0, 0, 10),
    v6(0xfec0, 0, 0, 10),
    v6(0xff00, 0, 0, 8),
];

/// Refuses private, reserved and the operator's own addresses.
#[derive(Debug, Clone, Default)]
pub struct AddressFilter {
    operator: Vec<IpNetwork>,
}

impl AddressFilter {
    /// `operator` lists the service's own networks, which are public addresses that a
    /// user must still not steer requests into.
    pub fn new(operator: Vec<IpNetwork>) -> Self {
        Self { operator }
    }

    /// Whether the address may be contacted.
    pub fn allows(&self, ip: IpAddr) -> bool {
        !RESERVED
            .iter()
            .chain(&self.operator)
            .any(|net| net.contains(ip))
    }
}
