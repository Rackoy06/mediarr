# Changelog

Notable changes are recorded here. No version has been released, and the versioning scheme is not yet decided.

## Unreleased

### Added

- Automatic downloading, off until switched on both under Releases and on a title's own page: wanted films once released, and new episodes, within your size, picture and seed rules, at most 10 a day. It switches off whenever Mediarr restarts. A second release of something already in qBittorrent is now refused ([ADR-022](docs/decisions/ADR-022-automatic-download.md)). Upgrading backs the database up first; older versions cannot open it afterwards.
- One search for films, shows and anime, with posters, seasons and episodes, and releases from your Prowlarr when you ask ([ADR-019](docs/decisions/ADR-019-title-search.md)). Needs your own TMDB token. Nothing is downloaded.
- The signed-in pages are split into Titles, Releases and System.
- A page for each film and show: wide picture, TMDB rating, description, cast and recommendations.
- Releases open in a window over the page, with size, seeds, peers, age and picture quality, sortable.
- A separate qBittorrent category for films, TV and anime. An earlier single category carries over to all three.
- "Remember me" keeps a browser signed in across restarts and updates until you sign out; "Sign out everywhere" ends every sign-in.
- A Library page: what is downloaded, downloading or still wanted, with "I already have this" for films, seasons and episodes ([ADR-021](docs/decisions/ADR-021-library.md)). Upgrading backs the database up first; older versions cannot open it afterwards.
- A button to search for a whole season.
- A new layout with a sidebar, and this week's trending titles before a search.
- A Download button that sends a torrent to your qBittorrent ([ADR-020](docs/decisions/ADR-020-qbittorrent-handoff.md)). Usenet releases are not offered.
- The home network sign-in closes its folder and database to other users itself instead of refusing to start.
- Saving the Prowlarr connection works where a NAS widens the permissions of new files.
- Search through your own Prowlarr: connect it once with its address and API key ([ADR-018](docs/decisions/ADR-018-prowlarr-search.md)). Nothing is downloaded.
- Sign-in for a home network, on by default in the container (`MEDIARR_SIGNIN=off` disables it): the first person to open Mediarr creates the administrator account, then signs in. Plain HTTP ([ADR-017](docs/decisions/ADR-017-sign-in-on-a-home-network.md)).
- First runnable foundation: a Rust server with `GET /api/v1/health`, JSON API errors, an embedded Svelte status page, configuration directory validation, bounded connections and graceful shutdown.
- Response writes that stall for 30 seconds end the connection, and writes are capped at 64 KiB.
- Default port 8967, with optional automatic assignment through `MEDIARR_BIND` port 0 or Docker.
- SQLite storage with `mediarr init`, checked migrations, verified upgrade backups and fail-closed startup. A new installation must now run `init` once.
- `mediarr inspect` and `mediarr recover --accept-possible-data-loss` for a write-ahead log left by a crash. Recovery saves the original files first.
- `mediarr admin create`, which creates one administrator from a terminal and stores an Argon2id hash. Nobody can sign in yet. The database moves to schema version 2 after a verified backup, and earlier builds cannot open it.
- `admin create` also refuses passwords listed in an optional `password-blocklist.txt` in the configuration directory. No list is included.
- `mediarr admin reset-password` replaces the administrator's password from a terminal with the server stopped.
- Server side of an opt-in sign-in for local development (`MEDIARR_DEV_SIGNIN=1`): sessions in memory and one protected route, the module catalog. Includes a sign-in form, a signed-in view with the module list, and sign-out.
- A `modules` command listing the nine planned capabilities with stable IDs. None is available yet.
- A `healthcheck` command and a multi-stage `Dockerfile`, checked on Debian by `scripts/container_smoke.sh`. No image is published publicly.
- The container image sets itself up: it takes `PUID` and `PGID`, and makes the database when `/config` is an empty mounted folder. It no longer needs `init` or a folder prepared by hand, and it now starts as root to switch to that user. Existing files never change owner. Third-party licence files are included in the image.
- Locked check, smoke and baseline scripts, and a dependency licence policy.
- Optional `settings.json`, read and strictly validated at start, and `mediarr config check [FILE]`. No module can be enabled yet.
- A bounded parser for Torznab capability and search replies, tested on synthetic data. Nothing uses it yet: there is no indexer connection, setting or page.
- A transport for indexer requests, with an address policy and verified TLS.
- A development-only manual search of a made-up test server on the same computer (`scripts/search_fixture.py`), off unless switched on and its module enabled. No real indexer is supported.
- A draft [HTTP API description](docs/API.md): an OpenAPI 3.1 file generated from the route types and held to the server by tests. Not yet validated.
- An on-demand, read-only database check for the signed-in administrator, with start, cancel and result controls.
- System details for the signed-in administrator (version, running time, database schema) from `GET /api/v1/system`.
- A read-only setup view for the signed-in administrator, from `GET /api/v1/setup`.
- Purple light and dark palette, following the system preference, with a matching icon.
- Phase 0 project documents: README, contributor and security guides, decision records, threat model, dependency plan, integration unknowns, test plan and parity ledger.
