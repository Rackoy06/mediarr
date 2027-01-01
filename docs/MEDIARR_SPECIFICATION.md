# Mediarr — Master product specification

Status: proposed founding specification, v0.1 (30 December 2026)
Owner: Rackoy06 (project name and intended namespace; no repository or image has yet been published by this package)

> One application. All your media.
> Free and open source. Fast, modular, reliable, self-hosted and consumer-first.

## 1. Mission and non-negotiables

Mediarr is an original, unified self-hosted media-management platform. Its long-term aim is to provide at least the functionality users rely on from Radarr, Sonarr, Prowlarr, Bazarr, Recyclarr, Seerr, Lidarr and Readarr without running each as a separate service. Shoko integration fulfills the original Aniarr idea without a separate anime acquisition engine.

The goal is to make Mediarr a permanent practical solution, not to claim superiority before testing. Design all of this scope now; implement and release it in independently testable increments. A release must never imply parity with another product unless a tested feature matrix supports that claim.

* User choice first: every feature and media module is independently selectable wherever dependency relationships allow it; explain dependencies and alternatives rather than silently enabling them.
* Free forever: no premium modules, subscription, advertisements, library limits, donation-gated capabilities, mandatory cloud accounts or mandatory telemetry. Optional donations must confer no functional advantage. Third-party providers may have separate terms or costs; disclose these without requiring a paid Mediarr service.
* Self-hosted and private by default: local control, exportable configuration/data, no vendor lock-in.
* Safety and correctness before efficiency. No silent destructive operation, surprise download, unexpected library modification or security regression.
* Performance by design: support low-powered NAS hardware as a first-class target and efficiently scale up.
* Accessible, coherent original UI; do not reproduce another project's proprietary interface, artwork or branding. Familiar workflows and open standards are welcome.
* Support human contributors and AI agents equally. Keep docs and tests current as the implementation changes.
* Use only authorized media sources, legitimate credentials and permitted APIs; do not circumvent access controls, distribute protected content, or bundle credentials or media.

## 2. Scope and module taxonomy

All rows below belong to the target product, not a promise that they ship in the first release.

| Capability | Predecessor workflow | Required option |
|---|---|---|
| Movies | Radarr | Native movie management; anime film support |
| Television | Sonarr | Native series/episode management; anime/absolute numbering support |
| Shoko library provider | Original Aniarr concept | Observe Shoko, acquire missing media, never manage its files |
| Music | Lidarr | Artists, albums, editions/releases and tracks |
| Books | Readarr | Authors, works, editions, ebooks and audiobooks (distinct formats) |
| Indexers | Prowlarr | Native indexer management or external Prowlarr |
| Subtitles | Bazarr | Native subtitle workflows or external subtitle service |
| Quality synchronisation | Recyclarr | Versioned quality/custom-format imports, rules, preview and sync |
| Discovery and requests | Seerr | Integrated, restricted user portal or compatible external client |

Shared services: libraries, canonical identities, metadata/artwork, search and release parsing, profiles, decisions, download clients, import orchestration, persistent tasks, events, authentication, permissions, notification, backup, diagnostics and API. The media modules define media-specific matching and policy, rather than reimplementing services.

External services remain useful. Initial supported priorities are qBittorrent, Shoko and Plex; Prowlarr is an optional integration even when native indexers are implemented. Support Jellyfin and additional download/metadata services through defined provider contracts. Do not replace Plex, Shoko, qBittorrent or the VPN. Other modules (e.g. maintenance, extraction, additional notification integrations) can be proposed after the scoped features are reliable. Keep extension boundaries ready, but do not build speculative frameworks or arbitrary executable plug-ins.

## 3. First-run setup and modular operation

On first launch, bind to an explicitly configured interface, establish an administrator securely, and run a dismissible/resumable guided setup with validation:
1. Choose modules and library types; show dependants and required providers.
2. Configure root paths, download locations and library management modes.
3. Configure metadata, indexers and download clients; offer connection tests and path validation.
4. Define quality profiles, scheduling/resource profile, permissions and optional request portal.
5. Preview settings and confirm; explain any action that can write files or start acquisition.

A module can be enabled or disabled after installation. Disabled modules must not start background workers, polling, external requests or scans; hide irrelevant navigation and reject inappropriate API operations. Shared prerequisites may run only for enabled dependants. Disabling pauses/drains its jobs safely, preserves configuration and records, and never deletes library files or data. Active downloads are not silently cancelled. UI/API identify disabled status and explain dependent modules. Handle interrupted reconfiguration and restart deterministically. Module settings must be exportable; allow rollback.

A user should be able to run movies alone or every module. A user may keep external Prowlarr, Bazarr or request software; never let two services mutate the same library scope without clear ownership and explicit coordination.

## 4. Libraries and identity

Support multiple independent libraries with stable internal IDs, media types, owners, root/path mappings, provider, quality/profile settings, indexer policies, download category, monitoring rules, permissions, naming and import policy. Defaults should be inheritable with clearly visible overrides. Multiple libraries may appear in a unified browse/filter/search view; access checks apply to every result, count and artwork. Validate overlapping roots and conflicting ownership, including nested folders, mount mappings and symlinks; avoid conflating multiple copies with missing media.

Maintain internal identities alongside provider-specific IDs and aliases (e.g. TMDB, TVDB, AniDB via Shoko, music/book identifiers). Distinguish work, edition/release, season/episode/track and physical copy. Do not rely on title alone. Keep source provenance, numbering scheme and mappings; surface uncertain matches for approval. Never overwrite provider identity based on a fuzzy match. Keep metadata/source licensing and rate limits in mind.

Monitor at library and appropriate item/subitem granularity (movie, show, season, episode, album, track, edition). User can change monitoring, quality cutoff and upgrade policies. Clearly distinguish monitored, missing, unreleased, downloading, imported/available, excluded, unmonitored, ambiguous, unavailable/stale data and errors. Unknown is not missing.

## 5. Native movie management (Radarr-class target)

* Discover, search, manually add and monitor films using configured metadata providers. Support alternate titles, editions and optional filters; show artwork, release dates, summaries and status with provenance.
* Scan existing libraries, preview matching, map files to works and editions, support multiple copies and explicit manual correction. Incremental rescans when possible.
* Calendar and availability controls: controllable release/availability dates, wanted list, missing and cutoff-unmet views, release search.
* Automatic scheduled and manual interactive search; show candidates, measured attributes, decision scores and clear rejection reasons. Allow explicit overrides with audit trail and safety checks.
* Profile-based upgrades, configurable naming, import/rename and storage handling under strict native ownership; preserve files until verified replacement, follow seeding policy.
* Track queue and history; manual import, rescan, retry, reconcile and safe failure handling. Never assume availability solely from download status.
* Bulk editing, pagination, library export; supported existing library migration.

## 6. Native television management (Sonarr-class target)

* Discover and manage series, seasons, episodes, specials, daily/dated shows and anime; maintain numbering aliases (aired/DVD/absolute/date where provider data supports them). Show release/air calendar and availability.
* Monitor whole series, future seasons, individual episodes and exclusions; allow per-series policies and quality settings.
* Search missing/cutoff-unmet episodes and evaluate single-episode, multi-episode, season/series packs; validate pack coverage, ranges, episode aliases and sample detection. Avoid redownloading episodes already present or in progress.
* Native library scanning, matching, importing, renaming, optional hardlink/copy/move, upgrade and reconciliation follow common safety rules.
* Support anime natively for users who do not use Shoko; do not force all animation into any particular library or numbering scheme.

## 7. Shoko-managed libraries (Aniarr functionality without a separate media engine)

A movie or television library may use an external-management provider instead of Mediarr's native manager. Shoko is the first such provider; it is authoritative for anime organization and file availability.

* Read Shoko's series, groups, films, OVAs, specials, episode ordering, AniDB/shoko identifiers, file associations and availability through verified API contracts. Preserve groups and group members even if a group spans movie and series media types; expose a unified anime view without forcing metadata remapping or duplicating acquisition.
* Explicitly separate ingestion/discovery from monitoring. Existing Shoko items can be discovered automatically and optionally monitored according to user rules; discovery by itself never starts a download. New requests for anime not yet known to Shoko require a verified identity and a safe acquisition workflow; never create unverified mappings or require Shoko writes.
* In default observer mode, all Shoko library access is logically read-only and media mounts are read-only (or absent if API-only suffices). Mediarr may submit authorized downloads to a designated ingress path/category via the download client. Only Shoko imports, hashes, moves, renames, replaces and deletes final anime library media. No automatic Shoko write calls, no watched-state synchronization, no modification of the Shoko database, no VFS action.
* Use Shoko's data to determine missing media; do not treat files disappearing from the download path as missing. Persistent acquisition records survive restarts and downloads leaving the ingress directory. Match confirmed Shoko import to the intended media identities before marking it available. A stale/unreachable Shoko provider pauses automatic acquisition that depends on its state, not requeues everything.
* Handle dual-audio, anime release groups, absolute numbering, multi-episode batches, OVAs/films and ambiguity. Default to the user's library profile, not a hardcoded dual-audio requirement for everyone. Provide dual-audio required/preferred profiles; distinguish advertised from verified audio and avoid pretending release titles prove track contents.
* Suggested lifecycle: observed → eligible/missing → reserved → submitted → downloading → awaiting Shoko → verified available. Errors, ambiguous mapping, import timeout and externally removed files transition to review/reconciliation; controlled retries with deduplication and backoff, never blind resubmission.
* Shoko-managed upgrades are off by default; allow only a separately designed, tested and explicitly enabled acquisition workflow that does not remove or modify existing library files. Native file imports, deletions and subtitle writes must be technically denied in observer scopes.
* For external requests, retain requester and mapping status; don't expose anime to unauthorized users.
* For Rackoy06's deployment: Shoko already controls /mnt/Data/media/anime and its Plex Relay VFS; keep those read-only/not mounted for Mediarr, use existing Shoko download category 'shoko' and verify actual ingress path. Never rescan or recreate VFS as part of Mediarr onboarding.

## 8. Music management (Lidarr-class target)

Artists, discographies, works/albums vs release editions, tracks, multi-disc sets, compilations, release types, metadata tags, formats, codecs, bitrate/lossless, and edition-specific external IDs. Provide discovery, monitoring, missing releases, manual automatic searches, profile scoring, download history and native import, rename, tagging (explicit opt-in with safe backups), cover artwork and upgrades. Do not assume every release with the same album title is interchangeable; support user edition preference. Integrate suitable permitted metadata providers after API/licensing verification. Music functionality manages only files from authorized sources; no embedded music generation or remote playback requirement.

## 9. Book management (Readarr-class target)

Authors, works, series, editions, language, ISBN where available, ebook and audiobook formats, multi-file audiobooks and chapter groupings. Monitor by work or edition, support format/edition-specific profiles, matching, interactive/automatic search, acquisition and native import/rename. Preserve original editions and metadata when uncertain. Safe optional metadata updates; handle multiple format copies without incorrectly counting them as duplicates. Provider selection is an explicit investigation item; avoid dependency on unavailable/deprecated services. No DRM removal.

## 10. Indexers (Prowlarr-class target)

Implement a shared provider contract and native indexer manager with external Prowlarr adapter as an alternative/compatibility path. Support legitimate authorized sources: standard API protocols such as Torznab/Newznab where verified, RSS/feed ingestion, per-indexer capabilities, categories, priorities, query limits, tags, timeout, proxy configuration, rate limits, test connection and status. Start with well-defined standard protocols, then add provider-specific adapters after review. No CAPTCHA or access-control bypass features. Respect service terms, site authorization and network controls.

* Normalize results while preserving original identity, source, release attributes and details such as size, language, age, available seed/peer information when supplied, URLs and capabilities; do not fabricate unknown fields.
* Deduplicate repeated releases and concurrent searches; maintain provenance. Separate search discovery from actual download; retries don't fan out without limits.
* Search by media type, exact/alias identifiers and category; map indexer categories to supported media types; avoid confusing movie and TV anime.
* Scheduled feed checks, manual interactive search, automated wanted search, health status, bounded concurrency/cache and per-provider backoff. User-visible errors and last success. No endless polling.
* Indexer credentials are masked, permission-controlled and excluded from logs/diagnostic exports. Network requests must be safe (SSRF protections, intentional local/private destinations only for configured integrations).

## 11. Downloads and imports

One download manager with provider adapters. Prioritize qBittorrent, with additional torrent and Usenet clients planned after verified contracts. Support test connection, category/label/path configuration, queue, progress, history, pause/resume/cancel only when authorized, retention/seeding policy, errors and retry. Confirm category/path mappings across containers; support distinct local and client paths. Do not alter other applications' queues or categories by default. Respect existing gluetun/VPN routing; do not expose or reroute downloads. Never embed VPN or downloader in Mediarr by default.

Implement durable idempotency/reservation for each acquisition target and provider release, including pack coverage, and reconcile uncertain submission outcomes before retry. An HTTP timeout does not prove submission failed. Check existing queue and library before submit. Reconcile download records after restart, avoid repeated acquisition on stale state and require bounded manual/automatic retry policy.

For native-managed libraries, validate file type, destination, ownership, path mapping and collision before import. Support copy, same-filesystem hardlink (only where appropriate), move when user explicitly configures it. Prefer non-destructive verified copy/hardlink workflow; no source removal while seeding or until retention policy and safe verification allow it. Use temp names and atomic rename where feasible; handle cross-device copies, no space, partial copy, disconnects, duplicate destinations, crash recovery and reconciliation. Confirm successful destination before any eligible removal. Never traverse or write through malicious symlinks, import arbitrary archive paths, or modify files linked outside owned boundaries. Record provenance and actions; avoid deleting existing user files merely because path or inode resembles a managed file. Bulk operations preview impact. Trash/quarantine/restore when possible; irreversible deletion requires separate explicit authorization.

## 12. Quality profiles and release decisions

One deterministic scoring framework with media-specific extensions. Profile settings include ranked quality/format tiers, cutoff/upgrade thresholds, size range and duration-aware limits where suitable, source, resolution, codec, audio/language/subtitle preferences, release groups, edition/format, custom-format predicates, score thresholds, unwanted attributes and indexer priorities. Availability, policy and matching constraints are hard gates, scoring is separate. Explain why each candidate qualifies/rejects, show raw parsed attributes and unknowns, and keep stable tie-breakers. Interactive override must be authorized and cannot bypass path, identity or security boundaries.

Validate parser against realistic sanitized fixtures and tricky anime/music/book names. Treat release name as a claim, not proof. Optionally inspect locally available file metadata using bounded trusted tooling after download; preserve uncertainty and handle policy violations safely. Never assume video codec or audio tracks solely from labels.

Recyclarr-class sync: versioned, validated profile/custom-format manifests, explicit source, preview diff, import/export, conflict/override policy and rollback. Scheduled sync only opted in; never wipe custom settings silently. Verify licenses and permitted sources for any third-party definition packs, do not bundle protected data without permission. Keep integration/export paths for existing tools only where actually tested.

Suggested Rackoy06 example (not defaults): 1080p HEVC preferred/required as chosen; dual audio required for anime; series ~1.4 GB/episode and movies ~2.5 GB target caps, with configurable size definitions and tolerance/cutoff. Preserve user controls and explain pack-level calculations.

## 13. Subtitles (Bazarr-class target)

Optional language profiles per library or item, subtitle discovery, missing status, release/episode/edition matching and authorized provider adapters. Support manual and scheduled search, scoring (language, forced/SDH, sync, release match), safe sidecar naming and non-destructive import. Validate charset/size/content; avoid overwriting user subtitles without explicit permission. Provide existing-sidecar detection, history, provider limits, failures and rescan. Never burn in, transcode or modify media by default. For Shoko-managed paths, default read-only observation and report missing subtitles; do not write sidecars unless a future explicitly authorized provider-owned workflow can guarantee read-only policy is not violated. Allow external Bazarr compatibility only within its owned scope; prevent conflicts.

## 14. Discovery and requests (Seerr-class target)

Two coordinated experiences within one application: administrator UI and simple request portal for family users. Discovery/search, popular/upcoming picks where configured providers permit, title pages, artwork, availability, requests for eligible movies/TV/other supported types, request tracking, notifications and library linking.

* Local accounts with safe authentication and role/scoped library permissions; optionally Plex/Jellyfin authentication after verification of integration contracts. Administrator, operator, requester and read-only capabilities; roles can be customized later. Deny by default; restrict hidden libraries and anime at server/API level.
* Household accounts (owner decision, 2026-12-31): one administrator account with access to the whole application. A person in the household can ask for an account from the sign-in page; it can do nothing until the administrator accepts it, and the administrator can deny it. An accepted account can only discover and request. The administrator can see every account, request and status. Self-registration must be an option the administrator can turn off, with pending requests bounded and rate limited, since it is reachable without signing in.
* Request policies: who may request by media type/library, approval or auto-approval, quotas/cooldowns, handling duplicate/pending requests and already available titles. No paid slots; quotas are optional user-configured anti-abuse controls.
* Requests translate to monitored targets and acquisition jobs through the same decision engine; never bypass profile, authorization or safety policy. Approval can be manual. Notify on meaningful transition (approved, denied, available, issue).
* Sync availability via Plex/Jellyfin adapters where configured, using Shoko/provider data for actual management status. Media server remains playback authority. Do not conflate availability or watch history with acquisition; no watch sync to Shoko.
* Support external request clients and documented compatibility surfaces where feasible, with fixture/contract tests and explicit unsupported operations. No blanket promise of complete *Arr API compatibility.
* Provide admin audit history, request cancellation/rejection and safe identity merging. Expose only scoped history and status to normal users.

## 15. UI and usability

Original responsive Svelte + TypeScript interface. Navigation dynamically reflects enabled modules and permissions. Main views: Dashboard, Libraries, individual enabled media, Wanted, Calendar, Activity/Queue/History, Requests (portal and approvals), Indexers, Profiles, Subtitles, Settings, System/Performance and Backups/Diagnostics. Do not clutter users with disabled feature settings; show accessible help, action consequences, empty/loading/stale/failure states and connection status. Provide keyboard navigation, obvious focus, contrast, readable forms, useful labels, screen-reader semantics and usable mobile layout; target WCAG 2.2 AA and validate. Use paginated/virtualized lists, cached thumbnails and browser-side presentation, not repeated whole-library transfers. Support dark/light/system themes and locale/timezone-aware dates, sizes and audio/language labels.

## 16. API and automation

Versioned, documented REST API and generated OpenAPI. The UI consumes the application API instead of private ad hoc paths. Consistent error envelope, pagination, filtering, authorization and request IDs. Scoped revocable service tokens for integrations. Read model endpoints and asynchronous job/status APIs; explicit authorization, idempotency and audit for mutating operations. Event streams (SSE preferred initially) for UI status updates with reconnect and bounded buffers. Optional future MCP interface for AI assistants; disabled by default, same authorization as REST, least privilege read-only first, explicit confirmations for destructive actions, never arbitrary shell execution or unrestricted file access.

## 17. Reliability, backups and migration

Persistent job state, leases/recovery, bounded retries, clear errors, offline provider state, reconciliation and graceful shutdown. Never depend on transient queue memory for correctness. SQLite transactional migrations, tested schema upgrades and consistent backups (not an uncoordinated live DB file copy). Automatic configurable rolling DB/config backups; export/restore drills, checksums, integrity checks and pre-update backup. Read-only recovery mode if corruption is detected; never silently initialize an empty database over a broken one. Document rollback constraints (restore compatible backup, don't assume reverse migrations). Separate secrets from ordinary exports; secure secret-inclusive backups explicitly. Warn that backups on the same disk are not disaster recovery.

Migration tools: non-destructive discovery/dry-run and import of supported libraries, monitored items, IDs, quality profiles/custom formats, root/path mappings, clients, indexers, notification/user/request data where supported. Preserve original app and data; support official APIs or explicitly supported exports, not direct mutations of upstream DBs. Label unsupported/unmapped properties; never guess credentials or password hashes. Require user confirmation of plans; validate imported settings and disable automatic actions until cutover. Avoid simultaneous writes or duplicate download submission. Test migration against sanitized fixtures and export reports. Publish feature and migration compatibility matrix with exact supported versions.

## 18. Security and privacy

Secure first-admin setup (no default credentials), modern password hashing, session management, CSRF defenses when cookies are used, secure cookies/TLS guidance, rate limits, permission checks per endpoint/library/item, audit trail, secrets redaction, no exposure of diagnostics to requester roles. Protect local/network providers from unauthorized redirects/SSRF; allow explicitly configured private service endpoints without granting arbitrary URL fetching. Validate all external data, file names, paths, archives, artwork and metadata. Prevent command injection; never shell interpolate user input. Non-root container, least privilege, no Docker socket, no privileged mode, narrowly scoped mounts, no unrestricted host access. Backups and diagnostics are admin-only. No default anonymous access or mandatory outbound telemetry. Provide privacy/retention settings and security issue reporting process. No target unsupported by threat modeling is exposed as stable.

## 19. Performance and diagnostics

Performance is a release criterion, not an advertising claim. See PERFORMANCE.md for measurable budgets and methodology. One native backend, embedded frontend, shared bounded caches, shared DB, scheduler and network clients; avoid duplicating background tasks. Disabled code must be inactive. Low-resource mode, balanced mode, high-throughput mode, manual caps, adaptive scheduling, bounded worker queues, incremental scans, batched DB operations, paginated queries and virtualized views. Prioritize interactive requests; pause/defer safe tasks under load, not security checks/recovery. No actual host usage promises until measured.

Admin System page: health, uptime/build/version, app/container CPU and RSS (label units and scope), peak memory, process/container limits, disk I/O and free space when available, API latency and errors, provider health, task queue, scheduler and DB diagnostics, optional historical plots, cache sizes/hits, module-attributed work metrics (clearly measured or estimated), exports with redaction. Avoid expensive instrumentation; configurable interval/retention, disable detailed metrics, no unbounded labels/history. Optional read-only Plex activity signal to defer nonurgent heavy work; fail safe when unavailable.

## 20. Distribution and maintenance

Single Docker runtime image built with multi-stage build; compile Svelte assets and embed in Rust, no Node runtime or separate Nginx needed. Local single executable option if supported/tested. Support Linux amd64 initially, arm64 after validated build/tests and architecture support; publish pinned version tags plus documented latest policy. Intended names: Rackoy06/Mediarr, ghcr.io/rackoy06/mediarr, executable/container mediarr. Namespace/port/publishing are proposed, no claim of registration. Use /config writable persistent state, granular library/download mounts; provide safe example compose and migration guide. No automatic updates that bypass backup or owner approval.

Proposed licence: AGPL-3.0-only, pending owner confirmation and dependency/upstream licence compatibility review; comply with attribution and obligations. Prefer original implementation and permitted APIs; do not copy incompatible upstream code/assets or imply official affiliation. Public README, contributors guide, changelog, release notes, vulnerability reporting, issue templates, roadmap and transparent limitations. Establish versioning and supported upgrade path. CI enforces tests, formatting, lint, dependency policy and performance review.

## 21. Success and change control

Measure functionality against an explicit parity/compatibility matrix, correctness, install/setup UX, idle/active performance, long-run stability, migration/rollback, file integrity and security on representative low/high-end installations. A feature is complete when code, API/UI, docs, tests, failure/permission cases and migration behavior are present, not when a demo works once.

The owner approves material scope changes, unsafe/destructive behavior, public releases, license changes and large architecture pivots. Document choices in ADRs, keep roadmap updated, and defer details with stated assumptions rather than inventing third-party contracts. See ARCHITECTURE.md, PERFORMANCE.md, ROADMAP.md and root AGENTS.md.
