# Mediarr status

Last updated: 31 December 2026

For milestone history and hands-on test instructions, see [development progress](PROGRESS.md).

- **State:** the Rust binary serves a status page and health API. `mediarr init` initializes SQLite and `mediarr admin create` adds one administrator. An opt-in local development backend supports sign-in. Media handling and provider integrations are still pending. Nothing is released or published.
- **Last accepted:** GPT accepted Phase 0A planning and the Windows Phase 1A status-page milestone after independent source review, locked rebuild, 39 tests and release smoke. The corrected benchmark script also preserved caller settings on retest.
- **Latest review:** GPT accepted Windows slice 1A.1 after reviewing the write cap, timeout and build-cache fix. Stalled readers released their slots in the regression test.
- **Port change accepted:** GPT independently verified the locked build, configured and automatic native ports, and release smoke on 127.0.0.1:8967. Docker host mappings have been documented and still need runtime verification.
- **Phase 1B accepted for Windows testing:** GPT independently reviewed the storage changes and reproduced the locked gates, 54 Rust tests, 8 web tests, 9 script tests and release smoke. The smoke test confirmed that startup requires explicit initialization and restarts on the existing database.
- **Offline recovery accepted for Windows testing:** `mediarr inspect` reports on a private copy. Explicit offline `recover` saves the original database and log before applying it ([ADR-003](decisions/ADR-003-crash-recovery.md)).
- **Module catalog accepted:** `mediarr modules` reports all nine capabilities as planned and requires no config or database. GPT independently reproduced the locked Windows gates, 69 Rust tests, 8 web tests, 9 script tests and release smoke.
- **First-admin CLI accepted for Windows development testing:** GPT reproduced the locked gates, 91 Rust tests, 8 web tests, release smoke and all five console checks after review fixes. Unix runtime access checks and Windows ACL enforcement remain unverified.
- **Optional blocklist accepted for Windows development testing:** GPT independently reproduced the locked gates, 99 Rust tests, 8 web tests, 9 script tests, release smoke and 6 console checks. No list is bundled or downloaded ([ADR-006](decisions/ADR-006-password-blocklist.md)).
- **Sign-in design approved for local development** ([ADR-007](decisions/ADR-007-sign-in.md)).
- **Local sign-in backend accepted on Windows:** GPT independently reproduced the locked build, 134 Rust tests, 8 web tests and release smoke. One separate measurement test was run by Claude. Browser testing against the backend is pending.
- **Offline password reset accepted for Windows development testing:** GPT independently reproduced the locked build, 110 Rust tests, 8 web tests, release smoke and 7 console checks after the rollback-mode refusal fix.
- **Local sign-in ready for Windows development testing:** GPT independently reproduced the locked build, 134 Rust tests, 31 frontend tests, release smoke and headless end-to-end sign-in in Edge, Chrome and Firefox. The database bytes were unchanged. [Launch and test instructions](PROGRESS.md).
- **Purple palette accepted for Windows testing:** GPT reproduced the locked gates, 50 frontend tests and release smoke, and reviewed both themes in Edge captures. Earlier screenshots are preserved.
- **Read-only configuration accepted on Windows:** GPT independently reproduced 150 Rust tests, 50 frontend tests, the locked release build and release smoke. Invalid settings are refused before opening SQLite or listening. Unix-only permission and hard-link behavior still needs runtime verification.
- **Setup preview accepted for Windows testing:** GPT independently reproduced 153 Rust tests, 60 frontend tests, the locked release build, release smoke and end-to-end checks in Edge, Chrome and Firefox. The preview reflects the startup snapshot. [Configuration decision](decisions/ADR-008-configuration-and-setup.md)
- **System details accepted for Windows testing:** GPT independently reproduced 155 Rust tests, 78 frontend tests, release smoke and end-to-end checks in Edge, Chrome and Firefox. The signed-in view shows version, uptime and the SQLite schema observed at startup.
- **Windows baseline reviewed:** Claude measured 20 starts, 900 s idle and 2,000 liveness requests. Later starts had an 83 ms median, idle working set was 10.1 MiB, CPU was below timer resolution and liveness p95 was 0.30 ms. GPT reviewed the harness and reproduced a short run on a separately built binary. One machine, one full run ([BASELINE.md](BASELINE.md)).
- **Linux and container accepted** (GPT, on recorded evidence and source review) for Debian 13 with Docker 26.1.5 in an emulated machine ([Linux testing](LINUX_TESTING.md), with its limits).
- **Indexer parser accepted** after review, with two follow-ups made (declaration detection, documented date subset). Torznab replies, synthetic data only; nothing calls it ([ADR-012](decisions/ADR-012-indexers-read-only.md)).
- **Indexer transport accepted** for synthetic use ([ADR-013](decisions/ADR-013-indexer-transport.md)). Key-bearing and real requests stay blocked.
- **Local test-server search accepted by GPT for Windows testing** ([ADR-014](decisions/ADR-014-development-search.md), [how to try](PROGRESS.md)): source and Claude's recorded evidence reviewed, tests not repeated. Development only, off by default. Linux passed before the final session-check fix and was not rerun; the container image was not rebuilt with the search.
- **Repository and image** (owner decisions, 31 December 2026): commit and push tested changes to the private repository. The image is to become **public**, so friends can use it without a token; the repository stays private. The owner changes the package's visibility, which cannot be undone. Mediarr's own licence is undecided.
- **Ordinary compose setup** ([ADR-016](decisions/ADR-016-first-start-on-a-new-volume.md)): `PUID`/`PGID`, a config folder, no commands; third-party licence files are in the image. Reviewed by GPT. Published as the private package `mediarr-server`; `latest` moves only after a build passes. Full native Linux tests: 1 failure, the 10-second parser timing test on an emulated CPU; it passed alone.
- **Public image trial:** `mediarr-server:latest` downloads without signing in (`sha256:c5a8842f…`, the tested build). The owner opened the status page from it. Full Linux suite last run before the final fix: 1 parser timing failure; focused tests passed after it.
- **Home network sign-in** (owner asked for it, [ADR-017](decisions/ADR-017-sign-in-on-a-home-network.md)): opt-in `MEDIARR_SIGNIN=lan`, first visitor creates the account (owner removed the setup code, 1 January 2027). Published 1 January 2027 as `sha256:feac3203…`: GitHub's compose checks passed and public `latest` matches the tested digest; not yet run on TrueNAS. TrueNAS trial (1 January 2027): `feac3203…` refused to start because `mediarr.db` was open to others. The image now repairs the modes (ADR-017); GPT approved with corrections, applied. POSIX tests only, no TrueNAS access list tested; Published as `sha256:0c8099c9…`: four Linux repair tests and the compose checks passed and public `latest` matches; The owner then created the account and signed in on TrueNAS SCALE under Dockge (1 January 2027). Since then (1 January 2027), published as `sha256:5645b260…`: sign-in on by default in the container, and search through an external Prowlarr (ADR-018), both accepted by GPT; compose checks with a stand-in Prowlarr pass; not yet tried against the owner's. 1 January 2027: native Torznab/Newznab indexers replaced the connection in `1884e5b`, and the owner then asked for the Prowlarr connection back for now, with indexers inside Mediarr left for later. `1884e5b` is reverted; its code is kept in history. Owner connected their Prowlarr on TrueNAS (1 January 2027). Next, at their request: one search for films, shows and anime with TMDB titles (ADR-019, GPT approved the design), then a Download button that hands a release to their qBittorrent (GPT criteria: explicit owner confirmation before release). Title search: GPT approved promotion once TMDB's logo and a poster wait limit were in, both done. No live TMDB or browser run against it; the owner's test is the first. Owner confirmed (1 January 2027) that Mediarr may add real torrents on an explicit Download and confirm. Title search works on the owner's NAS. Download to qBittorrent (ADR-020) published 1 January 2027 as `sha256:c11b194f…` (`2069fc5`): it added a made-up torrent and magnet to a real qBittorrent 5.3.2 with no way out before the image was pushed, and public `latest` matches; Prowlarr was a stand-in, not yet tried against the owner's qBittorrent. Season search has its own button and the layout has a sidebar. At the owner's request (1 January 2027), published as `sha256:0dd0379d…` (`627950f`): a page per title with cast, rating and recommendations, releases in a sortable window, and a qBittorrent category each for films, TV and anime (checked against the real qBittorrent in the workflow). Owner wants Radarr/Sonarr's look and page-by-page behaviour as the model. Also published 1 January 2027 (`ad33e92`): one-press Download; "Remember me" with no server expiry at the owner's choice (ADR-017); and the library, first stage (ADR-021). Next: automatic download to a quality profile, off by default, after GPT's review of its scheduler; then matching files on disk (read-only), then household accounts. Nothing of these has been tried on the owner's NAS yet. Owner's next goal: Prowlarr's job built into Mediarr (native indexers first); AGPL-3.0 chosen and repository made public by the owner; each image links to its own source. Indexer definitions (1 January 2027): take Jackett's (GPL-2.0, downloaded at run time), not Prowlarr/Indexers, which declares no licence. Order: native Torznab/Newznab indexers, then the definition engine. qBittorrent stays external. GPT accepted the code removal with unit tests (229+26, 2 ignored), web tests (128) and clippy for the app crate; full Windows gates and the Linux VM run were skipped at the owner's request (Docker only). Earlier, GPT approved the design and asked for one log fix and more evidence, since supplied. Windows gates pass (240+ tests, 2 ignored; 130 web); Edge flow 20/20; Linux image, compose and upgrade checks pass. Native Linux: one failure, the parser timing test on the emulated CPU, which passed alone. Not run on TrueNAS. GPT accepted it for the trial; `mediarr-server:latest` is the tested build (`sha256:3232074d…`).
- **Automatic download** (1 January 2027, [ADR-022](decisions/ADR-022-automatic-download.md)): both switches off and off again after every restart; GPT held the first version for two gaps (a second release by hand, and re-arming after a restore), both fixed, plus changed-client and "I have it" checks; approved on condition that CI passes. Each restart or update needs it switched on again. Published as `sha256:dd0bd302…` (`73b9c94`): in the workflow a real qBittorrent got exactly one automatic add, and none after a restart. Not yet tried on the owner's NAS. Tests on Windows: app crate 269+26 (2 ignored), web 142, clippy clean; the new real-qBittorrent check has not run yet.
- **Next step:** the owner's trial of the sign-in. Then household accounts approved by the administrator (specification section 14), not yet designed.
- **Database check backend accepted for Windows testing:** one transient, read-only check on request ([ADR-009](decisions/ADR-009-first-local-job.md)), signed-in API only. Durable jobs not started.
- **Database check controls accepted for Windows testing** (GPT, on source and recorded evidence; cancel in a real browser, Linux and screen readers untested): start, cancel and result in the signed-in System section. Screenshots: `docs/screenshots/purple-check-*`.

- **API contract accepted as a development draft:** GPT accepted generation from the route types, after a fix that keeps tests read-only: the file is written only by a separate ignored test run by name ([ADR-010](decisions/ADR-010-api-contract.md), [API](API.md)). Contract tests were rerun alone, including a deliberately drifted copy, which failed and was left as it was; the full gates were not repeated. It then passed `openapi-spec-validator` 0.9.0 (manual run, not part of the gates). **Still open:** fuller drift coverage and repeated validation, before any generated client or release.
- **First write:** `config apply` deferred until something real can change ([ADR-011](decisions/ADR-011-first-write.md)).

## Phase 1 gates

From [ROADMAP.md](ROADMAP.md), as of 31 December 2026. "Met" means on Windows unless the row says otherwise.

| Gate | State |
|---|---|
| Locked build, assets and health served, unknown API routes return API errors | Met, from a fresh copy of the source (there is no Git checkout) |
| Docker smoke as non-root with no media mounts | Met on Linux (Debian, Docker 26.1.5, emulated) |
| Migrations, backup and restore, damaged database left alone | Met with synthetic data |
| Module enable and disable persist; dependencies validated; request portal protected | **Not met** for real modules. Enable and disable across restarts is shown only with the development test fixture; no portal exists |
| Administrator, sessions, simple accessible interface, diagnostics, documented results | Met for local development sign-in; screen readers untested |
| Core benchmark against provisional budgets | Idle CPU, idle memory and startup within budget on the development PC; API and image unmeasured |

Also in the phase description and still open: durable jobs.

## Verified on the development PC (Windows)

`scripts/check.ps1` passed from a fresh scratch copy with Rust 1.101.0 and Node 22.24.0. The console check and the Linux target type check were not repeated for the test search:

| Check | Result |
|---|---|
| `npm ci`, type check, lint, format check, production build | Exit 0; no type errors or warnings |
| Web tests | 119 passed |
| `cargo fmt --check`, `clippy -D warnings`, locked release build | Exit 0 |
| Rust tests | 238 passed (213 unit, 6 port, 6 settings, 4 sign-in, 9 startup), 1 measurement and 1 maintenance test ignored |
| Console check (`scripts/console_check.py`) | 7 passed |
| Browser check (`scripts/browser_check.mjs`) | Passed in headless Edge, Chrome and Firefox |
| Script tests (`scripts/check.tests.ps1`) | 9 passed |
| Release smoke (`scripts/smoke.py`) | Passed, including the default address 127.0.0.1:8967; idle stop 0.01 s, stop with an unfinished request 5.03 s |
| Linux target type check (`clippy --target x86_64-unknown-linux-gnu`) | Exit 0 for Rust code with SQLite's C build skipped; nothing linked or ran |
| `cargo deny check`, `npm audit` | No advisories or vulnerabilities; licence policy passed |

Audits were rerun after adding the database library. GPT independently reproduced the locked Windows gates, 65 Rust tests, 8 web tests, 9 script tests and release smoke for offline recovery. [Baseline figures](BASELINE.md) are preliminary.

## Not verified

- **Container:** only Debian's Docker 26.1.5 on x86-64, emulated. No Docker 28, Desktop, rootless, compose, ARM, NAS, image scan or SBOM.
- **Linux:** one distribution in a virtual machine; no real hardware, network file system, power loss or `SIGINT`.
- **Interface:** the running status page was captured in T3’s browser. Screen-reader behavior and contrast measurements remain unverified.
- **Windows shutdown:** Ctrl+Break is tested; Ctrl+C, console close and system shutdown are not.
- **Performance:** one 15-minute idle sample on the development PC; nothing for low-end hardware, containers, load or soak.

## Environment

| Item | State |
|---|---|
| Development PC | Windows 11 Home, build 26300; project folder is under OneDrive |
| Repository | Private GitHub repository `Rackoy06/mediarr`, branch `main`; Git data is kept in `%LOCALAPPDATA%\MediarrGit`, outside OneDrive |
| Rust | 1.101.0, isolated under `%LOCALAPPDATA%\MediarrBuild-8344d1ed89934430bad02b22f844c61c`, not on the system path |
| Node | System 22.14.0 is too old; a checksum-verified 22.24.0 sits in the same isolated folder |
| Docker and WSL | Not installed on Windows; Linux and Docker run in a QEMU machine under `%LOCALAPPDATA%\MediarrLinux` |

## Waiting for the owner

1. Whether to build sign-in from another device ([ADR-015](decisions/ADR-015-sign-in-from-another-device.md)), after review.
2. Final licence. AGPL-3.0-only is proposed, and this blocks publication.
3. A private vulnerability reporting channel. This also blocks publication.

## Known gaps and risks

- A crash during a database write leaves the server down until `mediarr recover` is run, and nothing can show whether commits were lost.
- Windows hard links are not detected.
- Every start copies and checks the whole database, and failed upgrades accumulate backups. See [database limits](DATABASE.md).
- There is no sign-in by default, and the development sign-in does not protect the status page or a stolen cookie. Keep the server on loopback or a trusted network.
- Without an operator file the password check is only a few built-in rules; full-size file check time is unmeasured, and the account command in Docker has been run only by hand.
- A response write that makes no progress for 30 seconds is cut off. A client that keeps accepting small amounts can still hold one of the 256 slots, because there is no total transfer deadline.
- The stall tests pass on Windows and on Linux in the virtual machine; real network buffering may delay when a stall is first seen.
- Third-party licence notices are not yet shipped with the binary, page or image. This blocks distribution.
- Base image digests were read from the registries but the images were not inspected or scanned.
- [Shoko, qBittorrent and other provider contracts](integrations/README.md) are unverified, with no fixtures.

No production media, Shoko data, existing service configuration or live download queue has been accessed.
