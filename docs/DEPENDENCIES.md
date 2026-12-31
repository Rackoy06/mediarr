# Dependencies

Exact versions are pinned in the manifests and both lockfiles.

## First slice

Arrows mean "depends on" or "is built from". Everything in the first box is one Rust crate.

```mermaid
flowchart LR
    subgraph app[mediarr application crate]
        main[Startup and shutdown] --> config[Configuration validation]
        main --> http[HTTP module]
        http --> assets[Embedded assets]
    end
    assets --> dist[Compiled Svelte files]
    dist --> src[Svelte and TypeScript source]
```

Configuration code does not depend on HTTP code. The HTTP module receives only the state it needs.

## Later direction

```mermaid
flowchart LR
    app[App] --> api[API]
    app --> adapters[Database and provider adapters]
    api --> application[Application use cases and ports]
    adapters --> application
    application --> domain[Domain]
```

The domain has no HTTP, SQL or provider dependencies. These parts become crates only when they contain real behaviour.

## In use

| Dependency | Purpose |
|---|---|
| axum, hyper, hyper-util, tokio | Routing, connection handling and async runtime |
| serde | JSON responses |
| rusqlite, libsqlite3-sys (bundled SQLite 3.55.0) | Database |
| argon2 0.6.0 | Argon2id password hashing |
| crossterm 0.29.0, crossterm_winapi 0.9.1 (Windows) | Terminal input without echo |
| unicode-normalization, zeroize | Password normalisation and buffer wiping |
| getrandom, ctutils | Session tokens and their constant-time comparison |
| serde_json | Sign-in request bodies, and tests |
| roxmltree 0.21.3 | Reads indexer XML; not yet used by the server ([ADR-012](decisions/ADR-012-indexers-read-only.md)) |
| tokio-rustls, rustls (`ring`), rustls-native-certs | TLS for indexer requests; linked in, with no TLS connection possible from the server yet ([ADR-013](decisions/ADR-013-indexer-transport.md)) |
| http-body-util | Reads replies to outbound requests, and tests |
| rcgen 0.14.12 | Throwaway certificates in tests only |
| rust-embed | Embeds the web interface, in debug builds too |
| tracing, tracing-subscriber | Logs |
| futures-core, tempfile, tower | Rust tests only |
| utoipa 6.0.0 | Derives the OpenAPI document, in test builds only ([ADR-010](decisions/ADR-010-api-contract.md)) |
| svelte | Web interface; its runtime ships in the page |
| vite, TypeScript, svelte-check, ESLint, Prettier, Vitest, Testing Library, happy-dom | Build and checks only |

TypeScript is held at 6.0 because `typescript-eslint` does not yet accept 7. Node must be 22.18 or later, which ESLint's cache dependencies require; `frontend/.npmrc` makes npm enforce it.

Toolchain and base images: Rust 1.101.0 (`rust-toolchain.toml`), and digest-pinned `node:22-trixie-slim`, `rust:1.101.0-slim-trixie` and `distroless/cc-debian13:nonroot`. Digests need deliberate updates to receive security fixes.

## Audit on 31 December 2026

The indexer transport added `tokio-rustls`, `rustls`, `rustls-native-certs`, `rustls-pki-types`, `rustls-webpki`, `ring`, `untrusted`, `subtle` and platform certificate bindings, `hyper`'s client feature, and `rcgen` for tests. `cargo deny` and `npm audit` passed after allowing ISC for exactly `ring` 0.17.14, `rustls-webpki` 0.103.17 and `untrusted` 0.9.0 (`deny.toml`). `ring` includes C and assembly; an advisory check does not audit them. License notices are still not shipped.

## Audit on 30 December 2026

- `cargo deny` 0.22.3 (policy in `deny.toml`): no advisories; licences, bans and sources passed. Rust dependencies are MIT, Apache-2.0 or both, except `matchit` (MIT and BSD-3-Clause) and `unicode-ident` (also Unicode-3.0). Duplicate versions of `syn` and `windows-link` are warnings only.
- `npm audit`: no vulnerabilities across 218 locked packages. Most are MIT or Apache-2.0; others are BSD, ISC, BlueOak-1.0.0 and MPL-2.0 (`lightningcss`, used by the build only).

Phase 1B added `rusqlite` and `libsqlite3-sys` 0.41.0 (both MIT; SQLite itself is public domain), with `fallible-iterator`, `fallible-streaming-iterator`, `bitflags` and `smallvec`, and `cc` to compile SQLite (MIT or Apache-2.0). `cargo deny` and `npm audit` passed again with no policy change. An advisory check covers the Rust wrapper, not necessarily the bundled C code, so watch SQLite's own releases.

The `rusqlite` `hooks` feature is also enabled in the server, for the progress handler that stops a database check (ADR-009). It enables `rusqlite`'s `wal` feature and adds no crate; `Cargo.lock` is unchanged.

The API contract added `utoipa` 6.0.0 and `utoipa-gen`, with `indexmap`, `hashbrown` and `equivalent`, as development dependencies (MIT or Apache-2.0). `cargo deny` and `npm audit` passed with no policy change.

The first-administrator slice added `argon2`, `crossterm`, `unicode-normalization` and `zeroize`, with their dependencies. `cargo deny` and `npm audit` passed with no policy change. `rpassword` was not used: its documentation shows no way to limit input length. `crossterm` 0.29.0 loses characters outside the Basic Multilingual Plane on Windows (its parser treats each key release as a new half of a pair), so Windows input is read through `crossterm_winapi` instead. Check again before upgrading.

The pinned images were built into a working 33.3 MB image on 31 December 2026 ([Linux testing](LINUX_TESTING.md)).

**Gaps:** third-party notices are not yet shipped with anything distributed; container images are unscanned and unlisted (no SBOM); audits are manual, with no CI; and the project licence is undecided, so overall compatibility is not confirmed.

## Checks before adding a dependency

- Confirm it is needed and maintained, using its official documentation.
- Pin the version and use locked builds.
- Run both audits and record any new licence, including anything shipped in the container.
