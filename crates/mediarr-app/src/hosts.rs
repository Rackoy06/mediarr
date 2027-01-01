//! Which `Host` and `Origin` values the sign-in for a home network answers to (ADR-017).
//!
//! This guards a browser against another page reaching Mediarr through a name of its own
//! (DNS rebinding). It says nothing about where a connection comes from: any program can
//! send any `Host`.

use std::net::{Ipv4Addr, Ipv6Addr};

/// A host and the port it names, parsed strictly: only the one way a browser writes it.
#[derive(Debug, PartialEq, Eq)]
pub struct Authority<'a> {
    pub host: &'a str,
    /// The port of plain HTTP when none is written.
    pub port: u16,
}

/// `host`, `host:port` or `[address]:port`. `None` for anything else.
pub fn authority(text: &str) -> Option<Authority<'_>> {
    let (host, rest) = if text.starts_with('[') {
        let end = text.find(']')? + 1;
        text.split_at(end)
    } else {
        text.split_at(text.find(':').unwrap_or(text.len()))
    };
    let port = match rest {
        "" => 80,
        _ => port(rest.strip_prefix(':')?)?,
    };
    (!host.is_empty()).then_some(Authority { host, port })
}

fn port(text: &str) -> Option<u16> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits || text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// The names a browser may use: addresses of private networks, `localhost` and the
/// operator's own.
#[derive(Debug, Default, Clone)]
pub struct Allowed {
    names: Vec<String>,
}

impl Allowed {
    /// `names` are exact, comma separated. `None` if one is not a host name.
    pub fn new(names: &str) -> Option<Self> {
        let names = names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| {
                let name = name.to_ascii_lowercase();
                is_name(&name).then_some(name)
            })
            .collect::<Option<_>>()?;
        Some(Self { names })
    }

    pub fn permits(&self, host: &str) -> bool {
        if let Some(inner) = host.strip_prefix('[') {
            return inner.strip_suffix(']').is_some_and(private_v6);
        }
        private_v4(host) || host == "localhost" || self.names.iter().any(|name| name == host)
    }
}

/// Dot-separated labels, whose last is not a number, so that it cannot be an address.
fn is_name(name: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    };
    name.len() <= 253
        && name.split('.').all(label)
        && name
            .rsplit('.')
            .next()
            .is_some_and(|last| !last.bytes().all(|byte| byte.is_ascii_digit()))
}

fn private_v4(text: &str) -> bool {
    let Ok(address) = text.parse::<Ipv4Addr>() else {
        return false;
    };
    let [first, second, ..] = address.octets();
    // 100.64.0.0/10 is shared address space, which Tailscale uses.
    let shared = first == 100 && (64..128).contains(&second);
    address.to_string() == text
        && (address.is_private() || address.is_loopback() || address.is_link_local() || shared)
}

fn private_v6(text: &str) -> bool {
    let Ok(address) = text.parse::<Ipv6Addr>() else {
        return false;
    };
    address.to_string() == text
        && (address.is_loopback() || address.is_unique_local() || address.is_unicast_link_local())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_localhost_and_listed_names_are_answered() {
        let allowed = Allowed::new(" Tower.lan , nas,").unwrap();
        for text in [
            "192.168.1.10:8967",
            "10.0.0.2",
            "172.16.0.1:80",
            "172.31.255.254:8967",
            "127.0.0.1:8967",
            "169.254.3.4",
            "100.64.0.1:8967",
            "100.127.255.255",
            "[::1]:8967",
            "[fd00::1]",
            "[fe80::1]:8967",
            "localhost",
            "localhost:8967",
            "tower.lan:8967",
            "nas",
        ] {
            let found = authority(text).unwrap_or_else(|| panic!("{text}"));
            assert!(allowed.permits(found.host), "{text}");
        }
    }

    #[test]
    fn other_names_and_addresses_are_not() {
        let allowed = Allowed::new("tower.lan").unwrap();
        for text in [
            "",
            ":8967",
            "example.com",
            "tower",
            "tower.lan.",
            "Tower.lan",
            "a.tower.lan",
            "localhost.",
            "mediarr.localhost",
            "nas.local",
            "8.8.8.8",
            "100.63.0.1",
            "100.128.0.1",
            "172.32.0.1",
            "0.0.0.0",
            "192.168.001.010",
            "192.168.1.10.",
            "192.168.257",
            "3232235786",
            "0xc0.168.1.1",
            "[::]",
            "[2001:db8::1]",
            "[::ffff:192.168.1.1]",
            "[FD00::1]",
            "[fd00:0::1]",
            "[fe80::1%25eth0]",
            "[192.168.1.1]",
            "::1",
            "[::1",
            "[::1]x",
            "192.168.1.10:",
            "192.168.1.10:0",
            "192.168.1.10:08967",
            "192.168.1.10:65536",
            "192.168.1.10:+80",
            "192.168.1.10:80:80",
            "user@192.168.1.10",
            "192.168.1.10/",
            "192.168.1.10, 10.0.0.1",
            " 192.168.1.10",
        ] {
            let permitted = authority(text).is_some_and(|found| allowed.permits(found.host));
            assert!(!permitted, "{text}");
        }
    }

    #[test]
    fn listed_names_must_be_names() {
        for names in [
            "a b",
            "-a",
            "a-",
            "a..b",
            "http://a",
            "a:80",
            "*.lan",
            "192.168.1.1",
            "a.1",
        ] {
            assert!(Allowed::new(names).is_none(), "{names}");
        }
    }
}
