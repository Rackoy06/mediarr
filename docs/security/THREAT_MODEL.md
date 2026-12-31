# Threat model

Initial draft. The first-slice controls are implemented; later areas are plans. Update this page when a slice adds a new input, stored secret, network connection or file operation.

## What needs protection

- Users' media and other files, including the Shoko library and its virtual file system (VFS)
- Credentials, sessions and service tokens
- Mediarr's database, configuration and backups
- Private library contents and request history
- The host and other services on the user's network

## Where untrusted data enters

- Browsers and API clients
- Metadata, indexer, download client and media server responses
- File names, paths, symlinks, archives and downloaded content
- Imported settings, profiles and backups
- Dependencies, build tools and container base images

## First slice

The first slice had no accounts, secrets, database, outbound requests or media access.

| Threat | Control | Evidence |
|---|---|---|
| The unauthenticated service is exposed to the network | Loopback by default; a warning is logged otherwise | Unit test of the default |
| Liveness or errors reveal details or echo secrets | Fixed response bodies; configuration errors never repeat submitted values | Unit and binary tests |
| A request escapes the embedded assets | Only compiled-in files are served, with no disk fallback | Traversal tests and smoke |
| A missing API route looks successful | JSON errors for all unmatched API routes | Unit tests and smoke |
| A wrong configuration path looks like a new install | Existing absolute directory required, never created or written | Unit, binary and smoke tests |
| Injected or framed web content | Restrictive content security policy, `nosniff`, no referrer | Unit test of headers |
| Slow or excessive requests exhaust resources | Connection cap, head timeout and size limit, write stall limit, capped write size, bounded shutdown | Server tests |
| A compromised container reaches the host | Non-root distroless image, no declared volumes or media mounts | Container smoke on Debian checks the user, no shell, no volume, and a read-only root with all capabilities dropped. The image is not scanned, and the hardened flags are the operator's to set |
| A hostile indexer reply exhausts resources or leaks a key | Size, count, depth and namespace bounds, no document types, no links returned, fixed error texts, echoed key dropped | Unit tests with synthetic replies; not fuzzed |
| An endpoint is used to reach other services, or a key is read on the way | Only a fixed loopback test search is wired in ([ADR-014](../decisions/ADR-014-development-search.md)); the transport behind it ([ADR-013](../decisions/ADR-013-indexer-transport.md)): disjoint public and local address lists, every answer checked, no redirect or proxy, verified TLS for any key, time, size and concurrency limits | Fake servers on loopback. No real network path; classical key exchange only |
| The test search is used by another page, or sends somewhere else | Off by default, three switches; session, Host, Origin and header checks; only the text is chosen; no links returned; bounded, one at a time | Route, restart and browser tests. A program on the chosen port sees the text |
| A dependency is compromised | Exact versions, lockfiles, pinned base images, audits | Manual audit |

**Residual risk:** anyone who can reach the port can use it. A client that keeps accepting small amounts of a response can hold a connection slot, because there is no total transfer deadline. Traffic is unencrypted, and the `Host` header is not checked. No sensitive feature may be added until authentication and these gaps are addressed.

The container listens on all of its own interfaces, so publish its port only to a trusted network, for example `127.0.0.1:8967:8967`.

## Database

| Threat | Control | Evidence |
|---|---|---|
| A damaged, foreign or newer database is overwritten | Checks run on a copy; startup stops with files unchanged | Byte-comparison tests |
| A damaged log is silently truncated | Startup refuses any non-empty log; recovery needs an explicit acknowledgement and saves the originals first | Byte-comparison tests with damaged logs |
| A missing mount looks like a new installation | Only `init` creates a database, and never over existing files or backups | Unit and binary tests |
| Two processes corrupt the data | Exclusive directory lock | Unit and binary tests |
| A failed upgrade loses data | Verified backup first, one transaction | Upgrade, failure and restore tests |
| Private data leaks through copies | Scratch and backup directories are owner-only on Unix | Unix tests passed on Linux for new database files; Windows inherits the parent's permissions |

**Residual risk:** the database and backups are not encrypted. Programs that ignore the lock can still change files. Anyone who can write to the configuration directory controls the database.

## Settings file

| Threat | Control | Evidence |
|---|---|---|
| A mistake or a later format is silently read as something else | Whole file refused: unknown or repeated key, wrong type or version, unavailable module | Unit and binary tests |
| The setup view leaks settings or lets them be changed | Session and canonical Host required, `GET` only, no path or file text in the response, built at start so requests read no file | Route tests; browser check |
| System details help an attacker or cost resources | Session and canonical Host required, `GET` only; three values from memory, no paths, host data or sampling | Route tests |
| A hostile or huge file exhausts memory or leaks into logs | 64 KiB limit, bounded nesting; messages repeat nothing from the file or a chosen path | Unit and binary tests |
| Another user changes settings through a link or open permissions | Symbolic links refused; on Unix also extra hard links and group- or world-writable files. Windows does not detect hard links | Symbolic link test on Windows; the Unix rules passed on Linux |

## Database check

| Threat | Control | Evidence |
|---|---|---|
| The check changes or locks out the database | Separate read-only, `query_only` connection through SQLite, never a file copy | Byte comparisons of database and log |
| Repeated or forged requests exhaust the server or stop another run | Session, Host and cross-site rules; one at a time, no queue; cancel needs the current random ID | Route and concurrency tests |
| A stuck check blocks shutdown or reports a false result | Own thread, bounded wait at shutdown; finished only when it returns; its share of the instance lock stays until then | Tests with work that ignores the request; signal during a real check on Windows; a real blocked read is **untested** |
| Results reveal stored data | Fixed categories; SQLite messages are neither returned nor logged | Code review |

## First administrator

| Threat | Control | Evidence |
|---|---|---|
| Someone on the network claims a new installation | Only an offline command creates the account; there is no route | Route tests unchanged |
| The password leaks through arguments, logs, the screen or files | Typed at a terminal without echo; only an Argon2id hash is stored; buffers wiped on a best-effort basis | Tests scan every file; Windows console check. Swap and core dumps are not covered |
| Input is silently shortened | Bounded entry that is refused, not cut; broken UTF-16 refused | Unit tests and Windows console check |
| A failed write is reported as success | Success only after commit and an emptied log | Failure and crash-copy tests |
| Other users read the hash | Unix: open directory refused, new files owner-only | Passed on Linux; Windows permissions are not checked |
| A reset is misused or misreported | Terminal only, instance lock, owner-only check, typed confirmation, one administrator, checkpointed or reported as uncertain. Anyone who can write the directory can reset; restoring an old copy restores the old password | Fault, refusal and Windows console tests |
| Weak passwords | 15-character minimum and a small expected-values check | **Incomplete:** coverage is only what an operator puts in the blocklist file. Development sign-in requires one; remote sign-in needs a coverage decision |

## Development sign-in (opt-in)

| Threat | Control | Evidence |
|---|---|---|
| Reached from another machine | Off by default; loopback addresses only | Binary tests |
| Another listener takes the other loopback family | Both taken before serving, or no start | Conflict tests on both |
| DNS rebinding or an alias | Exact `Host` on every account route | Route tests |
| Another page signs in or out | Exact `Origin`, custom header, `Sec-Fetch-Site`, JSON type, no CORS | Route tests; headless Edge, Chrome and Firefox against the real binary |
| Guessing and overload | One verification at a time, backoff, stop after 100 failures, 4 KiB and 10 s body limits, only the accepted hash form | Unit and route tests. A restart clears the count; another local user can lock the owner out |
| Account discovery | One answer for wrong, unknown, disallowed and listed; one list pass and one hash for each; an unusable list answers alike | Route tests; timing equality not measured statistically |
| Forged, planted or old session | 256-bit random tokens in memory, constant-time comparison, new at sign-in, idle and total expiry, ended by restart | Route and clock tests |
| **Stolen cookie** | **None beyond expiry and restart.** Cookies ignore ports, and `Origin` checks do not stop a program replaying one | Accepted for development |
| Secrets in logs | Names, passwords, bodies and tokens are never logged | Binary test |
| The page keeps or exposes credentials | No script access to the cookie, no browser storage, field emptied on sending, no native form submission, server text escaped | Web tests and browser check. Browser memory and extensions are not covered |
| A request changes the database | The account is read once; no request reaches SQLite | Database bytes and empty log unchanged |

## Later slices

| Area | Main threats | Required before release of that area |
|---|---|---|
| Accounts | First-admin takeover, session theft, CSRF, missing permission checks | Secure setup, modern password hashing, deny-by-default checks on every route and event |
| Providers | SSRF, redirects to private services, leaked credentials, hostile responses | Explicitly configured destinations, redirect checks, size and time limits, redaction |
| Downloads | Duplicate submission, changes to another application's queue | Durable reservations, reconciliation, category isolation |
| Native imports | Traversal, symlink swaps, overwritten files, missing mounts | Canonical owned roots, race-resistant operations, collision and mount checks |
| Shoko | Any write to its library, database or VFS | Observer interface without mutation methods, plus read-only or absent mounts |
| Requests | Hidden titles exposed through search, counts, artwork or events | Library checks on every result and aggregate |
| Backups | Leaked secrets, or an empty database replacing a corrupt one | Separate secret handling, integrity checks, read-only recovery |

## Open questions

- Where should provider credentials be stored? A key kept beside the database does not protect a compromised host.
- How should Mediarr support TLS and trusted reverse proxies?
- Which directory-relative file operations are available on each supported platform?
- What private vulnerability reporting channel will the owner use?
