//! `mediarr healthcheck`: lets a container without a shell or HTTP client check itself.

use std::{
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(3);

/// Asks the server configured at `bind` for its liveness.
pub fn run(bind: SocketAddr) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&local_target(bind), TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(
        b"GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )?;
    let mut status = [0; 12];
    stream.read_exact(&mut status)?;
    if &status == b"HTTP/1.1 200" {
        Ok(())
    } else {
        Err(io::Error::other(
            "the server did not report that it is healthy",
        ))
    }
}

/// A wildcard listen address is not a destination, so use loopback instead.
fn local_target(bind: SocketAddr) -> SocketAddr {
    let ip = match bind.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, bind.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_addresses_become_loopback() {
        for (bind, expected) in [
            ("0.0.0.0:8967", "127.0.0.1:8967"),
            ("[::]:8967", "[::1]:8967"),
            ("192.0.2.5:80", "192.0.2.5:80"),
        ] {
            assert_eq!(
                local_target(bind.parse().unwrap()),
                expected.parse().unwrap()
            );
        }
    }
}
