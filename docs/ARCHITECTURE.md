# Mediarr — Technical architecture

Status: founding design, v0.1. This is a blueprint, not an existing implementation. Validate dependencies and external API contracts during implementation. Product requirements live in MEDIARR_SPECIFICATION.md.

## 1. Decisions and constraints

| Decision | Rationale | Review trigger |
|---|---|---|
| Rust stable, pinned tested toolchain | Native binary, safety, mature tooling | Demonstrated better implementation or toolchain issue |
| Modular monolith | One process and shared resources, with explicit boundaries | Measured sustained demand that cannot be met in-process |
| Axum + Tokio (proposed) | Async HTTP and bounded concurrent I/O | Dependency, maintenance or measured performance problem |
| SQLite + SQLx (proposed) | Local transactional data, simple self-hosting and backup | Measured contention/scale evidence; no speculative DB service |
| Svelte + TypeScript + Vite | Responsive browser client; static build embeds in binary | Accessibility, maintenance or benchmark evidence |
| rust-embed or generated asset map | No secondary runtime/web server | Verified binary/image tradeoff |
| Multi-stage Docker image | Build tools absent in runtime; reproducible deployment | Runtime security or portability evidence |
| Provider interfaces and library ownership | Native and external integrations share orchestration without sharing unsafe mutation access | New provider needs well-defined contract |
| Optional modules and versioned API | User choice, integrations and future extensions | Compatible documented evolution |
| AGPL-3.0-only proposed | Preserve open-source networked modifications | Owner approval and upstream/dependency licence review |

Record accepted decisions individually in docs/decisions/ADR-NNN-title.md with context, alternatives, status, consequences and date. Do not treat proposed dependencies as fixed forever; defer version choices to verified documentation and lockfile. Minimize dependency count based on need, maintenance, licence, security and measured cost rather than arbitrary bans.

BlooD: exploratory future candidate, not an implementation dependency. Do not assume Rust-to-BlooD migration improves performance. Keep stable API/DB contracts, pure parsing/decision functions and narrow module boundaries. When compiler/ecosystem are mature and verifiable, prototype a small equivalent component on a separate branch with identical fixtures, profiling, safety/tooling checks and binary/RAM/CPU benchmarks; migrate only if evidence and owner approval justify it. Do not design speculative cross-language ABI or run a second runtime in production today.

## 2. Component model

Browser (Svelte static assets) -> Axum API / versioned REST and SSE -> application use cases -> media types and shared domain policies -> repositories and provider ports -> infrastructure adapters (SQLite, filesystem, HTTP integrations, download clients).
One process owns scheduler, DB connections, provider clients and job/event coordination. The composition root controls feature registration and lifecycle. External integrations are optional; avoid microservices, Redis, message brokers and external DBs until justified by evidence. Shared services are ordinary dependency-injected Rust components, not HTTP calls between local modules.

Suggested workspace (adapt naming and granularity when justified; crate per real boundary, not per file):
 
    Mediarr/
      AGENTS.md
      README.md
      CONTRIBUTING.md
      SECURITY.md
      CHANGELOG.md
      Cargo.toml
      Cargo.lock
      rust-toolchain.toml
      crates/
        mediarr-app/             # binary, config, dependency wiring, lifecycle
        mediarr-domain/          # pure identity, media, policies, state transitions
        mediarr-application/     # use cases, ownership, provider/repository ports
        mediarr-db/              # SQLite repositories and transaction semantics
        mediarr-api/             # HTTP routes, auth guards, DTOs, OpenAPI, assets
        mediarr-jobs/            # persistent jobs, queues and resource scheduling
        mediarr-media/           # movies, television, music, books, media strategies
        mediarr-indexers/        # indexer catalog, RSS/search and standard protocol adapters
        mediarr-downloads/       # download orchestration + client adapters
        mediarr-integrations/    # Shoko, Plex/Jellyfin, Prowlarr and metadata providers
        mediarr-library/         # native scanner/importer, files and safe ownership boundaries
        mediarr-requests/        # requests/discovery policies and user scopes
        mediarr-subtitles/       # optional subtitle search, policies and sidecars
        mediarr-profiles/        # quality predicates, profile sync, format rules
      frontend/
        src/
          app/                  # routing, shell and bootstrap
          features/             # independently registered feature routes
          components/           # shared accessible UI
          api/                  # API client / generated types
        tests/
        package.json
        package-lock.json       # example; one selected package manager/lockfile
      migrations/
      docs/
        MEDIARR_SPECIFICATION.md
        ARCHITECTURE.md
        PERFORMANCE.md
        ROADMAP.md
        T3_KICKOFF.md
        decisions/
        api/
        integrations/
        security/
      tests/
        fixtures/               # synthetic, no private media/credentials
        integration/
        e2e/
        benchmarks/
      .github/workflows/
      Dockerfile
      compose.example.yaml
      .dockerignore
      .gitignore

This expresses boundaries, not a requirement to create 13 empty crates. Start with a small domain/application/app/API/DB structure as needed, split modules when they contain substantive independent behavior; review dependency graph and keep it acyclic. Application ports and domain types may be shared across media implementations. Avoid giant common crate, generic everything-store, implementation leaking into UI, deeply nested abstraction and premature plugin runtime. Use module-level AGENTS.md for additional constraints only; root instructions remain authoritative.

## 3. Module lifecycle and dependency model

Define a manifest for built-in feature capabilities: stable ID, required capabilities, optional integrations, UI routes, endpoints, owned job types, required permissions and lifecycle hooks. Persist enabled state in configuration/database. Resolve dependencies before activation, return a preview and reject incompatible combinations. Dependency direction: media modules use shared searching/acquisition and the configured provider; indexers can be native or external, so enabling a media module does not force the native indexer module. Auth/config/DB/core health are always present; other shared services initialize only for consumers.

Use one composition root, explicit startup registration and controlled shutdown. At runtime enforce feature guard and authorization both when scheduling and executing jobs. Resume a disabled job only after enable + revalidation; retain durable data. Decide whether a restart is necessary for a given setting, show users rather than promise hot loading. Compile-time Cargo features may support reduced developer/distribution builds later; the default runtime image ships all stable built-in modules with runtime choice. Disabled modules are not magically absent from binary size; measure actual resource savings. No arbitrary untrusted runtime plugins.

## 4. Domain and provider contracts

Define stable domain IDs, not provider IDs as primary keys. Provider-linked identity stores provider namespace, external ID, type, edition/version/numbering, aliases and evidence. Represent observed vs authoritative state explicitly. For all integration ports, document capabilities, supported operations, inputs, pagination/rate limits, typed errors, idempotency expectations, version compatibility and tests. Do not obscure provider-specific constraints behind lowest-common-denominator abstractions.

Conceptual Rust port design (names intentionally illustrative, not final API):
 
    MediaIdentityResolver: resolve candidates; map aliases; reconcile uncertainty
    MetadataProvider: capabilities, discover/search, details, external IDs
    LibraryObserver: discover snapshot/delta; get item/file-association status
    NativeFileManager: plan mutation; validate ownership; apply durable operation
    IndexerProvider: capabilities, search/feed, health
    DownloadClient: list/get queue, submit, reconcile, supported controls
    ReleaseParser: normalize advertised attributes with unknowns and provenance
    MediaMatcher: match coverage/edition against eligible targets
    ProfileEvaluator: deterministic qualify/score/explain with hard constraints
    SubtitleProvider: find/fetch authorized subtitle candidates
    ProfileSource: fetch/validate versioned profile definitions
    PlaybackAvailabilityProvider: read availability and optional read-only activity
    NotificationSink: deliver configured redacted events
    JobRepository / UnitOfWork: atomic durable progress and recovery

LibraryObserver does not return a mutation capability. Shoko adapter implements LibraryObserver (and relevant metadata mapping), not NativeFileManager. Use typed ownership scope in addition to API checks, so native mutation paths cannot accidentally act on Shoko or ambiguous roots. Never expose a generic file manager to arbitrary modules. Give application services only the least privilege capabilities they need. Use typed errors to distinguish offline, timeout, auth, bad response, rate limit, uncertain outcome, no result and unsupported operations; treat unknown as unknown. Provider limits and backoffs centralized. Keep transport models in adapters; domain remains independent of HTTP/SQL frameworks.

## 5. Persistence and transactional consistency

One shared SQLite DB under /config. Keep configuration, jobs, identities and acquisition/import history durable. Store large artwork/files/caches outside DB with bounded retention; reference by ID/hash rather than arbitrary externally supplied path. Store secret values with restricted access, preferably an explicit secret file or secure credential mechanism as appropriate; document threat model and backup handling; never claim encrypting with a key stored beside the DB protects compromised host.

Logical entity model (proposed; implement migrations incrementally):
* module_settings, libraries, library_root_scopes, provider_configs, rate_limit_state
* media_items, media_relations, media_parts (episodes/tracks/etc), identities, aliases, external_mappings, editions, library_memberships/monitoring
* observed_files and file_associations (source and authority, path only where necessary), availability_snapshots
* quality_profiles, format_rules, profile_versions, assignments
* indexer_definitions, release_candidates (bounded/optional), decisions
* acquisition_intents, coverage_reservations, download_submissions, download_items, import_operations, operation_events
* jobs, job_leases/attempts, event_outbox
* users, roles/scopes, sessions/API_token_hashes, requests, request_targets, approvals, audit_events
* subtitle_items/requests, sync_state, provider_health, bounded metrics samples
* schema migrations managed by one runner.

Use foreign keys, uniqueness for provider namespace/identity and ownership-appropriate relationships, indexes matching measured query plans, durable timestamps in UTC, standardized IDs, typed state constraints, and pagination with stable tie-breakers. Separate status from timestamps/observations. Avoid redundant large JSON blobs and generic EAV where relational constraints matter. JSON allowed for provider-specific settings/evidence with schema version and validation. Sensitive settings separated from ordinary exports.

SQLite single-writer behavior must be planned: small bounded connection pool, short transactions, serialize/coalesce heavy writes, busy handling, batched updates and no network calls inside transaction. Evaluate WAL on local filesystem and document unsupported/network filesystem behavior. Test disk-full, crash, lock contention, corrupt DB and migrations. Consistent online backup API or explicitly quiesced backup; retain WAL-associated state correctly. Never rewrite schema history or silently downgrade. Test restoration and migrations from supported versions.

## 6. Acquisition and job orchestration

All media share the same acquisition pipeline:
1. Resolve authorized monitored target and authoritative current state.
2. Reserve target/coverage with unique idempotency key; recheck queue/cutoff/availability under transaction.
3. Search configured providers using bounded concurrency and validated media queries.
4. Parse, match and score; record policy evidence. Review uncertain identity/coverage.
5. Persist intent to submit and chosen provider/release/coverage. Submit outside transaction.
6. Reconcile client response and external client queue; uncertain response -> pending reconciliation, not blind retry.
7. Poll or consume client events within budget. Confirm reported completion and expected output.
8. Native mode: durable planned import, validate scope and staging, verify bytes/size (hash if needed), safe final placement, persist association. External mode: await authoritative provider observation.
9. Mark verified availability only after expected target/coverage is established. Release reservations at correct terminal points; schedule governed retries for failures.
10. Notify and update UI through outbox/durable events; retries/duplicate events are idempotent.

No single SQL transaction can atomically include external HTTP and filesystem effects. Model durable intent + observed result, use reconciliation on crash or unknown outcome, and test interruptions at each boundary. Prefer at-least-once task delivery with idempotent effects and explicit manual review for inherently ambiguous external operations; don't promise exactly-once. Include per-library conflict locks, expiry/recovery of job leases, cancellation tokens, fair backpressure, configurable retry/backoff, timeouts and stale-data health controls. Unique active reservations prevent overlapping pack/episode searches. Graceful shutdown stops new tasks, drains or safely persists ongoing work, then closes resources.

Job types include metadata refresh, provider health, feeds, wanted search, download reconciliation, native scan/import, Shoko observation, subtitle sync, profile sync, request fulfillment, backup and maintenance. Schedule only enabled capabilities. Use priority classes and fair per-library limits, avoid starvation; no busy loops. Jobs not required for correctness (e.g. artwork refresh) yield first under load. Progress durable but rate-limit writes/streaming updates.

## 7. Filesystem and ownership safety (critical)

Trust only explicitly configured canonical native roots; prefer a narrow writable mount per native library and separate readonly external-managed paths. A verified record of Mediarr-owned content plus a current live path/file identity and policy is necessary for destructive cleanup; ownership by extension, location, symlink target or link count alone is not sufficient. Preserve unknown user content. Resolve and validate directories and symlink handling for each operation, guard against traversal and time-of-check/time-of-use swaps, use secure directory-relative operations where available. Never cross allowed roots implicitly; deny Shoko/VFS scopes at all layers. Record mutation intent, verify collision-free destination and result, and keep recovery plan. Test on same/different filesystems, hardlinks/symlinks, existing paths, crashes, partial imports and unavailable mounts. Do not treat unmounted root as empty library; quarantine suspicious missing changes.

Dry-run plans and explicit confirmation for bulk/destructive operations with human-readable affected paths; tokens scoped to validated action/expiry and revalidated at execution. Default no irreversible delete. Never remove original content merely because a download is available; native upgrades require verified replacement and configured retention policy. Download cancellation/removal permission distinct from deleting data. Logs redacted and retain action audit without disclosing sensitive fields to normal users.

## 8. HTTP/API and UI delivery

Routes versioned under /api/v1; internal naming freely chosen but freeze documented stable endpoints once released. Consistent structured error codes/messages, request correlation, cursor or offset pagination with explicit limits, resource-level authorization, idempotency key for relevant mutations, async 202+job ID for lengthy actions, schema-validated inputs. Examples of surfaces: health/readiness, capabilities, libraries, media, wanted/search/candidates, profiles, acquisitions/queue/history, requests, providers, jobs, metrics, exports. Public liveness returns only minimal data; readiness/admin details authenticated as appropriate. Generate OpenAPI from actual route DTOs, check drift in CI. External adapter compatibility separate namespace/translation layer and contract tests, not internal data model mimicry.

Browser receives built assets from same origin, with safe cache-control (hashed assets immutable, index revalidated), appropriate CSP, no path traversal, SPA fallback restricted to non-API routes. Do not accidentally return HTML success for missing API endpoints. Separate admin and requester route trees, feature-aware permissions and loading/error/retry states. Lazy route chunks, virtual list, progressive image loading, pagination and bounded UI subscription. SSE or equivalent server push uses auth, heartbeat/reconnect and event coalescing, bounded client backlog; polling fallback low-frequency.

## 9. Deployment and development

Multi-stage Docker build: pinned frontend build stage (frozen lockfile), pinned Rust build stage (release locked dependencies and embedded dist), minimal runtime stage with only binary and required TLS CA/timezone/libs where verified. Support non-root configurable volume permissions, graceful SIGTERM, healthcheck, read-only root FS where feasible and writable /config + explicitly allowed mounts. No Node, Cargo, rustc or build toolchain in final runtime. Evaluate musl vs glibc via portability, dependencies, DNS/TLS behavior and benchmark, not dogma. Use reproducible build inputs, image scanning/SBOM and multiarch tests when supported.

Proposed compose example for planning; DO NOT deploy until ownership and paths verified:

    services:
      mediarr:
        image: ghcr.io/rackoy06/mediarr:<version>
        container_name: mediarr
        ports:
          - "127.0.0.1:8967:8967"  # or "127.0.0.1::8967" for an automatic host port
        environment:
          TZ: Europe/London
        volumes:
          - ./configs/mediarr:/config
          - /mnt/Data/media/movies:/media/movies
          - /mnt/Data/media/tv:/media/tv
          - /mnt/Data/media/downloads:/downloads
        restart: unless-stopped

8967 is the default configurable port (chosen by the owner), check conflicts. See the [README](../README.md#docker) for looking up an automatic port; both mappings have been run on Debian. Image not published. This is an illustrative mount layout, not approved production permissions: prefer narrower download scopes and least privilege, disable or remove unused mounts, mount read-only for shadow tests, never bind the Shoko anime library writable or its VFS. Shoko can be API-only. Existing stack's qBittorrent path mapping and gluetun network remain unchanged; configure explicit allowed integration URLs and paths through setup. No host network/privileged/socket mount. No production secrets in compose or repo.

Development: documented repeatable bootstrap scripts/commands, native dev API with separate Vite dev server only during development, mock integration servers, ephemeral test directories/DBs and synthetic metadata. CI runs rustfmt check, clippy, locked tests, frontend type/lint/test/build, API drift, migration, Docker build smoke; dependency audit/deny and license policy, SBOM and benchmark policy. Do not run untrusted tests against host media or user's production services.

## 10. Documentation map and verification

* Product authority: MEDIARR_SPECIFICATION.md
* Technical architecture and decisions: this file plus decisions/
* Benchmarks/metrics/targets: PERFORMANCE.md
* Sequence, acceptance and parity: ROADMAP.md
* Agent rules: root AGENTS.md
* T3 start: T3_KICKOFF.md
* As implemented: README, API reference/generated schema, integration contracts, DB schema/ERD, migration/backups, security model, troubleshooting and changelog. Generate schemas and reference from source wherever useful.

Keep a short current-state/handoff document with last accepted slice, active task, tests, known limitations and next steps, not a giant transcript. Design first; implement small vertical slices and verify external APIs using official docs/sanitized contract fixtures. Require threat model, path safety tests, observed performance baseline and migration tests before production use. Do not claim actual compatibility, security or throughput until measured.
