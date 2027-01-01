//! Which addresses an indexer endpoint may resolve to (ADR-013).
//!
//! The two profiles are disjoint: `Local` never reaches a public address and `Public`
//! never reaches anything else. Blocks are taken from the IANA IPv4 and IPv6
//! Special-Purpose Address Registries as fetched on 31 December 2026:
//! <https://www.iana.org/assignments/iana-ipv4-special-registry/> and
//! <https://www.iana.org/assignments/iana-ipv6-special-registry/>. Blocks the registries
//! call globally reachable are refused too where an indexer has no reason to live there.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Where the operator says an endpoint is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Public,
    /// Loopback, RFC 1918 or IPv6 unique-local.
    Local,
    /// Another machine or container near by: RFC 1918, shared address space (which
    /// Tailscale uses) or IPv6 unique-local. Never this one.
    Private,
    /// [`Network::Private`] or [`Network::Public`].
    Reachable,
}

const fn v4(a: u8, b: u8, c: u8, d: u8, prefix: u32) -> (u32, u32) {
    (u32::from_be_bytes([a, b, c, d]), prefix)
}

/// Never public. Multicast is not in the registry; `240/4` holds limited broadcast.
const NOT_PUBLIC_V4: [(u32, u32); 18] = [
    v4(0, 0, 0, 0, 8),
    v4(10, 0, 0, 0, 8),
    v4(100, 64, 0, 0, 10),
    v4(127, 0, 0, 0, 8),
    v4(169, 254, 0, 0, 16),
    v4(172, 16, 0, 0, 12),
    v4(192, 0, 0, 0, 24),
    v4(192, 0, 2, 0, 24),
    v4(192, 31, 196, 0, 24),
    v4(192, 52, 193, 0, 24),
    v4(192, 88, 99, 0, 24),
    v4(192, 168, 0, 0, 16),
    v4(192, 175, 48, 0, 24),
    v4(198, 18, 0, 0, 15),
    v4(198, 51, 100, 0, 24),
    v4(203, 0, 113, 0, 24),
    v4(224, 0, 0, 0, 4),
    v4(240, 0, 0, 0, 4),
];

const LOCAL_V4: [(u32, u32); 4] = [
    v4(10, 0, 0, 0, 8),
    v4(127, 0, 0, 0, 8),
    v4(172, 16, 0, 0, 12),
    v4(192, 168, 0, 0, 16),
];

const PRIVATE_V4: [(u32, u32); 4] = [
    v4(10, 0, 0, 0, 8),
    v4(100, 64, 0, 0, 10),
    v4(172, 16, 0, 0, 12),
    v4(192, 168, 0, 0, 16),
];

/// A metadata service inside shared address space.
const METADATA_V4: Ipv4Addr = Ipv4Addr::new(100, 100, 100, 200);

/// A cloud platform address that looks public.
const PLATFORM_V4: Ipv4Addr = Ipv4Addr::new(168, 63, 129, 16);

/// Refused inside global unicast (`2000::/3`): IETF protocol assignments (which hold
/// Teredo), documentation, 6to4 and AS112. NAT64 lies outside `2000::/3` altogether.
const NOT_PUBLIC_V6: [(u16, u16, u16, u32); 5] = [
    (0x2001, 0, 0, 23),
    (0x2001, 0x0db8, 0, 32),
    (0x2002, 0, 0, 16),
    (0x2620, 0x004f, 0x8000, 48),
    (0x3fff, 0, 0, 20),
];

/// Metadata services that sit inside unique-local space.
const METADATA_V6: [Ipv6Addr; 2] = [
    Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254),
    Ipv6Addr::new(0xfd20, 0x00ce, 0, 0, 0, 0, 0, 0x0254),
];

fn in_v4(address: Ipv4Addr, blocks: &[(u32, u32)]) -> bool {
    let bits = u32::from(address);
    blocks
        .iter()
        .any(|&(base, prefix)| bits >> (32 - prefix) == base >> (32 - prefix))
}

fn in_v6(address: Ipv6Addr, (a, b, c, prefix): (u16, u16, u16, u32)) -> bool {
    let base = u128::from(Ipv6Addr::new(a, b, c, 0, 0, 0, 0, 0));
    u128::from(address) >> (128 - prefix) == base >> (128 - prefix)
}

/// An IPv4-mapped address is judged as the IPv4 address it stands for.
pub fn allowed(address: IpAddr, network: Network) -> bool {
    if network == Network::Reachable {
        return allowed(address, Network::Private) || allowed(address, Network::Public);
    }
    match address.to_canonical() {
        IpAddr::V4(address) => match network {
            Network::Public => !in_v4(address, &NOT_PUBLIC_V4) && address != PLATFORM_V4,
            Network::Local => in_v4(address, &LOCAL_V4),
            Network::Private => in_v4(address, &PRIVATE_V4) && address != METADATA_V4,
            Network::Reachable => false,
        },
        IpAddr::V6(address) => match network {
            Network::Public => {
                in_v6(address, (0x2000, 0, 0, 3))
                    && !NOT_PUBLIC_V6.iter().any(|&block| in_v6(address, block))
            }
            Network::Local => {
                address == Ipv6Addr::LOCALHOST
                    || (in_v6(address, (0xfc00, 0, 0, 7)) && !METADATA_V6.contains(&address))
            }
            Network::Private => {
                in_v6(address, (0xfc00, 0, 0, 7)) && !METADATA_V6.contains(&address)
            }
            Network::Reachable => false,
        },
    }
}
