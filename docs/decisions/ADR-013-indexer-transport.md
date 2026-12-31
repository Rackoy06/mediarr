# ADR-013: Outbound transport and security for indexers

- Status: GPT approved the design with changes. The isolated transport is implemented and tested against fake servers, awaiting review. The running server uses it only for the development test search ([ADR-014](ADR-014-development-search.md)): no key file, real endpoint or TLS connection.
- Date: 2026-12-31
- Follows [ADR-012](ADR-012-indexers-read-only.md). Code: `crates/mediarr-app/src/outbound.rs`, `outbound/address.rs`.

## What is being trusted

The operator names each endpoint. That grants `GET` requests to that scheme, host, port and path. Nothing from a reply can add or change a destination. The indexer is not trusted: everything it sends is hostile input.

## Address policy

Each endpoint is `public` or `local`, and the two never overlap. Blocks come from the IANA [IPv4](https://www.iana.org/assignments/iana-ipv4-special-registry/) and [IPv6](https://www.iana.org/assignments/iana-ipv6-special-registry/) Special-Purpose Address Registries, fetched on 31 December 2026.

| Profile | Allowed |
|---|---|
| `local` | `127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `::1`, `fc00::/7` except `fd00:ec2::254` and `fd20:ce::254` |
| `public`, IPv4 | Everything outside `0/8`, `10/8`, `100.64/10`, `127/8`, `169.254/16`, `172.16/12`, `192.0.0/24`, `192.0.2/24`, `192.31.196/24`, `192.52.193/24`, `192.88.99/24`, `192.168/16`, `192.175.48/24`, `198.18/15`, `198.51.100/24`, `203.0.113/24`, `224/4`, `240/4` and `168.63.129.16` |
| `public`, IPv6 | Inside `2000::/3`, outside `2001::/23` (includes Teredo), `2001:db8::/32`, `2002::/16` (6to4), `2620:4f:8000::/48` and `3fff::/20` |

IPv4-mapped addresses are judged as IPv4. NAT64 (`64:ff9b::/96`, `64:ff9b:1::/48`), 6to4 and Teredo are refused by both. Some refused blocks are globally reachable in the registry; an indexer has no reason to be in them.

Limits:

- A NAT64, proxy or VPN route under an ordinary-looking prefix cannot be recognised. The check is about the address, not the path the network gives it.
- `100.64.0.0/10` is refused in both, so an indexer reached over Tailscale or carrier NAT does not work. Allowing it needs a reason and a decision.
- A `local` endpoint may be any private host and port, including other services on the same machine. That is the operator's choice.
- The IANA tables change. Nothing checks them automatically.

## Resolving and connecting

- The URL is `http` or `https` with a host, optional port and a plain path: no user name, password, query or fragment, no `..` and no percent escapes.
- One lookup per request, no cache of Mediarr's own, at most 16 answers. **Every** answer must be allowed or the request is refused.
- The connection goes to a checked address. `Host` and the TLS name stay as configured. No second lookup, redirect, proxy, pool or retry.
- The system resolver cannot be interrupted. A lookup that outlives its deadline keeps its permits until it returns.

## TLS

- `rustls` 0.23.49 with TLS 1.2 and 1.3 and the `ring` provider. The certificate is verified against the configured name or address. There is no option to skip verification and no private certificate authority.
- Roots are what `rustls-native-certs` 0.8.5 finds (read from its source):
  - **If `SSL_CERT_FILE` or `SSL_CERT_DIR` is set, only those are used**, instead of the system store. Whoever sets Mediarr's environment chooses what it trusts. The runtime image sets `SSL_CERT_FILE` to its own bundle.
  - Otherwise: on Windows the current user's `ROOT` store (time-valid, server authentication); on Linux the distribution's usual certificate file and directory.
  - Unreadable or unparsable certificates are left out without a report. With none left, every `https` request fails as a TLS error. Activation should say so at start.
  - On Windows the library panics if the system cannot describe a certificate in the store. Loading is blocking, so it must happen off the async threads.
- Wrong name, expired or untrusted certificates all give one fixed TLS error, before any request byte is sent.
- The server's only constructor uses those roots. Tests use a private one to trust a generated authority.
- `http` is accepted only for a `local` endpoint **without a key**, so a key never crosses a network readable. This is narrower than ADR-012. Tests reach loopback over TLS by injecting a throwaway authority through code that exists only in test builds.

**Kept for this slice only:** rustls 0.23.48 marked its `ring` provider deprecated, "no support for post-quantum algorithms". The approval did not know this. Connections are still verified and encrypted, but traffic recorded now could be read by a future quantum computer, key included. The alternative, `aws-lc-rs`, brings a larger C library and more licence terms. The deprecation is suppressed at the two uses, with that reason. GPT allowed it for this synthetic slice; it approves neither real key-bearing requests nor distribution. The activation decision must compare maintained providers, their licences and notices, and build size.

## HTTP

`hyper`'s HTTP/1.1 client, one connection per request. `GET` with `Host`, `User-Agent: Mediarr`, `Accept`, `Accept-Encoding: identity`, `Connection: close`, and nothing else.

`3xx`, `401`/`403`, `429` and a non-identity `Content-Encoding` are errors. Another non-`200` reply is read, within the same limits, only for an error number. At most 64 response headers, whose decoded names and values total at most 32,768 bytes, counted before the body is read. Before that, hyper bounds the head on the wire with a read buffer of about 64 KiB, which it may overshoot by one read. A declared or actual body over 2 MiB is refused. No decompression code exists.

## Time, work and concurrency

| Limit | Value |
|---|---|
| Lookup, connection and TLS | 5 s |
| Everything from start to parsed result | 20 s |
| Requests at once | 1 per endpoint, 4 per client; more are refused, not queued |
| Wait after `429`, `401`/`403`, an error status or error reply | Doubles from 30 s to 15 min, or `Retry-After` if longer (at most 1 h); in memory; success clears it |

Parsing runs off the async threads on a bounded input. The caller gets a timeout at the deadline, but the parser cannot be interrupted: it keeps its permits until it returns, and runtime shutdown waits for it. A timeout starts no wait, even if the reply had an error status. Dropping a request closes its socket. Network failures and timeouts start no wait.

## The key and what is written down

- Held zeroized, in a type that cannot be printed. Added percent-encoded as the request is built. Copies inside HTTP and TLS libraries are **not** wiped.
- Errors are a fixed set holding at most a status or error number. The transport writes no log, and `rustls`'s logging feature is off.
- A release title or category name containing the key, as written or percent-encoded, ignoring case, is dropped. This catches an echo, not a disguise, and the indexer already knows the key.
- How a key is read from disk is **not designed or implemented here** beyond ADR-012's open point; it needs its own slice.

## Dependencies and licences

| New in the build | Version | Licence |
|---|---|---|
| `rustls`, `tokio-rustls`, `rustls-native-certs`, `rustls-pki-types` | 0.23.49, 0.26.6, 0.8.5, 1.16.0 | MIT or Apache-2.0 (some also ISC) |
| `ring` | 0.17.14 | Apache-2.0 AND ISC |
| `rustls-webpki`, `untrusted` | 0.103.17, 0.9.0 | ISC |
| `subtle` | 2.6.1 | BSD-3-Clause |
| `openssl-probe`, `want`, `try-lock`, platform certificate bindings | | MIT or Apache-2.0 |
| `rcgen` (tests only) | 0.14.12 | MIT or Apache-2.0 |

`deny.toml` allows ISC only for `ring` 0.17.14, `rustls-webpki` 0.103.17 and `untrusted` 0.9.0. A version change fails the check until reviewed. Their notices must ship with any distribution, which does not happen yet; the project licence is still undecided.

## Tests

Loopback fake servers, made-up names and keys, certificates generated in the test. Covered: the address table in both profiles; endpoint refusals; mixed, excessive, empty and changing lookups; wrong name, expired, unknown-authority and self-signed certificates and no roots; a server without TLS; redirect; refusal, limit and error statuses; compressed, oversized, chunked-oversized, truncated, slow and malformed replies; header limits, including one byte over; a parser that outlasts the deadline or its caller; busy limits; cancellation; a lookup that does not finish; backoff; key echo; and a TRACE-level capture searched for the key, query, host and reply text.

Not covered: TLS below 1.2 (rustls does not offer it), proxy variables (no code reads them), IPv6 sockets, a real resolver or indexer, shutdown in mid-request (there is no caller yet), and running with a module off (there is no module).
