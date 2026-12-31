# ADR-012: A read-only Indexers module

- Status: reviewed by GPT. Only the parser is approved and implemented; transport, keys, settings, routes and page are not.
- Date: 2026-12-31
- Contract notes: [Torznab and Newznab](../integrations/torznab-newznab.md)

## Review decisions (31 December 2026)

- **Torznab first.** Newznab waits for better provenance and verified behaviour.
- A synthetic, local-development milestone is worthwhile. It supports no claim about a real service or production use.
- Versioned settings with separate owner-only key files are a plausible later design. Credentials and the new settings version wait for the transport and security review, with the SSRF, DNS, TLS, proxy, redirect and key rules below still open.
- Approved now: a pure parser and typed results for `t=caps` and `t=search`, on original synthetic fixtures.

## As built: the parser

`torznab.rs` takes bytes and returns typed values or one of seven fixed errors. Nothing calls it.

| Bound | Value |
|---|---|
| Reply | 2 MiB, UTF-8, no other declared encoding |
| `=` characters / `xmlns` occurrences, counted before parsing | 10,000 / 512 |
| Nodes / depth | 20,000 / 16 |
| Results returned | 100, then `truncated` |
| Extension attributes per item / item categories | 128 / 32 |
| Catalog categories | 200 |
| Title / category name | 512 / 100 characters |

The two counts exist because of costs inside the parser: its duplicate-attribute check is quadratic per element, and each element declaring a namespace copies the inherited ones. At the first cap the dearest case took 0.2 s in a release build. A legitimate reply with more would be refused.

Titles and category names lose control and direction-changing characters, and are dropped if they contain `://`, `magnet:` or `apikey=`. That is **display hygiene, not secret redaction**: a key written another way inside a title would pass. The handling of a configured key is undecided and must be settled before a client that holds one is connected ([ADR-013](ADR-013-indexer-transport.md)).

Dates are a subset of RFC 822 and 2822: `[Day, ]D Mon YYYY HH:MM[:SS]` with a numeric zone or `GMT`, `UT`, `UTC`, `Z`, years 1970 to 9999. Anything else is unknown.

Parser: [`roxmltree`](https://docs.rs/roxmltree/0.21.3) 0.21.3 (MIT or Apache-2.0; only `memchr`, already present), default features reduced to `std`. It refuses document types unless asked, has no external resolution unless given a resolver, and forbids unsafe code. This version (11 December 2026) fixes several denial-of-service costs listed in its changelog, so do not go below it. `cargo deny` passed with no policy change. **Not fuzzed.**

## Scope of the first usable slice

A signed-in administrator can test a configured indexer and run a manual text search, and see the results. Nothing is downloaded, saved, scheduled or sent to a download client. No feed polling, automatic search, Prowlarr adapter, indexer editing in the browser or result history.

**Honest limit:** the only sign-in is the development one, on this computer's loopback address. So the module could be used only there, and not in a container, until remote sign-in is designed.

## Proposals

### Enabling

`indexers` becomes the first available module, still off by default and switched on in `settings.json` (restart to apply, as in [ADR-008](ADR-008-configuration-and-setup.md)). While off: its routes are `404`, no client is built, no key file is read, no name is looked up and nothing runs.

### Configuration and keys

No database write ([ADR-004](ADR-004-durability.md) is untouched). Settings version 2 adds a list of at most 16 entries: `id`, `name`, `protocol`, `url`, optional `api_key_file`. Version 1 files stay valid.

The key is never in `settings.json`, which is meant to be exportable. It is a separate file in the configuration directory, owner-only on Unix (Windows permissions are not checked), a plain name with no path, read once at start and held zeroized. It is not encrypted: whoever can read the directory can read it.

### Outbound requests

- Destinations come only from the operator's file, never from a request or a reply.
- `http` or `https`; no user name, password, query or fragment in the URL.
- Private and loopback addresses are allowed, because a local service is normal and the operator named it. Link-local (including cloud metadata addresses), multicast and unspecified addresses are refused.
- The name is resolved once per request, every address checked, and the connection made to a checked address.
- Redirects are not followed. Proxy environment variables are ignored.
- `http` works, with a plain warning that the key is readable on the network.
- Connect within 5 s, finish within 20 s, at most 4 MiB, no compressed replies, one request per indexer and four in total.
- No automatic retry. After `429` or an error reply, wait (the longer of `Retry-After` and a growing delay, held in memory) before asking that indexer again.
- A search abandoned by the browser is cancelled.

### What leaves the server

Logs and errors name the indexer by `id` and a fixed reason: never a URL, key, query, reply text or header. To the browser go title, size, categories, publication date, seeders and leechers, each absent when not given. **No link, magnet, `guid` URL or `enclosure` is returned in this slice**, since they can carry keys. Titles are shown as text.

Parsing bounds the item count (100), attributes per item, field lengths and depth, and refuses any document type declaration. Results are deduplicated within one indexer by `guid`; there is no merging between indexers.

### Routes

| Route | Purpose |
|---|---|
| `GET /api/v1/indexers` | `id`, name, protocol and last outcome. No URL or key |
| `POST /api/v1/indexers/{id}/test` | Ask for capabilities |
| `POST /api/v1/search` | One query over chosen indexers, partial failures reported per indexer |

The two that cause outbound requests are `POST`, so the existing same-origin checks stop another page from triggering them.

### Code and dependencies

A module inside `mediarr-app` with the parser as pure functions; a separate crate when a second consumer needs it. An HTTP client with TLS is a new production dependency. The candidate is `hyper-util`'s client with `rustls`. **Their versions, features, licences (the current policy allows only Apache-2.0, BSD-3-Clause, MIT and Unicode-3.0), root certificates, build needs and size cost are not yet checked**; that check comes before any is added.

## Order of work, if accepted

1. Parser and synthetic fixtures. No network code.
2. Dependency review, then the client against a fake server on loopback: redirects, refused addresses, slow, oversized, truncated, error and `429` replies, and a search for the key in every log and response.
3. Settings version 2, key files, routes, disabled-behaviour tests.
4. The page.

Passing this proves behaviour against made-up data only. No indexer is called supported until checked against it with the operator's permission.

## Fixtures to write

Capabilities (full, minimal, contradictory limits); results (none, one, repeated attributes, missing size or seeders, both namespaces, huge numbers, over 100 items, hostile titles); each error code; not XML; a document type declaration; cut off; wrong encoding.

## Decisions wanted

1. File configuration with key files now, or wait for stored configuration and editing?
2. Is a module usable only under the development sign-in worth shipping at this stage?
3. Torznab and Newznab together, given the weaker Newznab source, or Torznab first?
