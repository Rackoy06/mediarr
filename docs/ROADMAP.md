# Mediarr — Development roadmap and acceptance gates

Status: planning, v0.1. Everything in the master specification is in the target scope; this is the dependency-aware build sequence, not a calendar or promise. Each phase is decomposed into small independently reviewed vertical slices. No production media writes until the safety gates are passed and the owner explicitly authorizes deployment.

## Phase 0 — Foundation planning and contracts

* Both T3 agents read AGENTS.md and docs, inspect the actual worktree, identify any pre-existing files and protect them; record repository status.
* Confirm toolchain support, dependency licences, AGPL choice with owner, exact library provider APIs and representative sanitized fixtures. Draft threat model, dependency diagram, ADRs and first test plan. Prioritize verified Shoko and qBittorrent contracts; investigate metadata and indexer provider API/terms before implementing adapters. List unknowns with blockers; don't invent APIs.
* Establish README, CONTRIBUTING, SECURITY, CHANGELOG, docs/STATUS.md and ADR index; create feature parity ledger template.
* Gate: GPT reviews proposed architecture/scope; Claude reports build/test plan. Owner approval only for materially unresolved or risky decisions (licence/publication etc.). No pushing.

## Phase 1 — Runnable core and safe setup

First slice: tiny Rust workspace/app with health endpoint, embedded minimal Svelte assets, configuration path, test and multi-stage Docker build, no scanning/downloading. Then add central config, SQLite migration runner, module manifest, safe auth bootstrap, local admin login and feature-gated setup/navigation; basic jobs and health. Establish logging/redaction, test fixtures, core metrics and release/cgroup benchmark baseline.
 
Acceptance:
- Clean checkout builds frontend and locked Rust app; binary serves assets and health; nonexistent API route returns API error, not SPA HTML.
- Docker smoke starts non-root with disposable /config and no media mounts; no Node/compiler in runtime. Stop gracefully.
- SQLite runs fresh/repeated migrations and consistent backup/restore smoke on synthetic data; corrupt DB not overwritten.
- Module enable/disable persist through restart; no background tasks/polls for disabled capability; dependencies validated; request portal and routes protected.
- Secure admin creation, session/auth/authorization/error tests, simple accessible UI, diagnostics baseline. Document exact commands, test results/limitations.
- Core benchmark meets or transparently tracks provisional performance budgets.

## Phase 2 — Search and indexers

Common canonical media/search identity models, native standard-protocol indexers (permitted feeds and API adapters), Prowlarr adapter, UI config and connection tests, capabilities/categories/mapping, normalized search results, health/rate/backoff.
 
Acceptance: fake Torznab/Newznab or verified fixtures, unknown/bad data, timeout/429/retry, credentials redaction, SSRF threat tests, cancellation, dedup, low-resource bounds; native/external indexer selection, search no side effects. Verify real provider contract before marking supported. No live download needed.

## Phase 3 — Shared acquisition, quality, download client

Build deterministic release parser/matcher/profile engine and explainable results, qBittorrent adapter, durable job/reservation/submission/reconcile, mock download workflow and queue/history UI; preview/approval, configurable automatic search and download policies. Build native file-management security model before enabling any native import. Add test coverage for ambiguous HTTP response, restarts, duplicate jobs/pack coverage, cancelled requests, stale provider, namespace/category mapping and permission errors.

Acceptance: same simulated intent submitted once under concurrent execution, uncertain outcome reconciled rather than retried blindly; no uncontrolled loops, durable state across restarts, category isolation, explicit permission and ownership. Profiles parse tricky fixtures and unknown attributes. No live transfers by default.

## Phase 4 — Movie and TV management

Implement movie and TV discovery/matching/monitoring, calendars/wanted, movie editions, episode numbering/packs, per-library profiles, scans and safe native import on scratch fixtures. Metadata provider contracts and UI library views, bulk preview, manual overrides and optional upgrade handling.

Acceptance: use synthetic filesystem and provider fixtures to cover scanner/identity, read-only shadow mode, explicit native owner, safe copy/hardlink/move, collisions, malicious paths/symlinks, mount disappearance, failed/partial writes and safe restart; no deletion of foreign/unowned originals; correct episode/pack/edition matching and no duplicate acquisitions. Backup/restore tests. Feature tests distinguish sample/preview from stable.

## Phase 5 — Shoko observer (the original Aniarr objective)

Real verified Shoko API adapter, read-only discovery, cross-type group/order/AniDB identity and file association, provider choice per library, anime release identity/dual-audio rules, await-import state and Shoko-managed request path. Build a unified anime view if enabled. No standalone Aniarr engine/container.

Acceptance: mock and verified sanitized contract fixtures for Shoko; unchanged final files when Mediarr runs; no Shoko writes, no VFS modification; a completed download disappearing from ingress is not missing; confirmation via Shoko identity; Shoko outage/stale snapshot pauses decisions; OVAs/films/specials/group numbering, queue/import reconciliation and restart prove dedup. Demonstrate read-only mounts and API-only mode where possible. Shadow-test user data only after separate permission; approved download test and handoff later.

## Phase 6 — Native subtitles

Language profiles, sidecar discovery, authorized providers, matching/ranking and preview, existing subtitle detection/import and history. Optional external integration with ownership boundaries.

Acceptance: mock provider, encoding/filename/forced/SDH matching, validation and permissions, idempotent import, no unknown file overwrite, Shoko observation-only tests, provider limit/backoff, native/external conflict prevention.

## Phase 7 — Quality profile synchronisation

Versioned definitions, source validation, preview/diff, custom-format rule validation, import/export, preserve local overrides and safe rollback/scheduled opt-in sync.

Acceptance: deterministic import/reimport, version/conflict, schema failures, no silent deletion/default resets, fixture/licence review, backup/restore and explicit opt-in, parity support documented accurately.

## Phase 8 — Discovery and requests

Household sign-up approved by the one administrator (specification section 14; it can be built ahead of the rest of this phase). Integrated request portal, local users/roles/scoped libraries, discovery provider, Plex availability adapter, approvals, duplicate request handling, acquisition linking, notifications. Keep normal UI simple and administrative controls separate. Optional tested adapters for external clients/Jellyfin/identity integrations.

Acceptance: requester cannot read hidden anime or admin settings through UI, API, search, artwork, aggregates, status or event streams; approval/scoped auto-approval, already-available behavior, requests -> authorized pipeline; stale external availability not false truth; duplicate requests coalesce without leaking other users' data; accessibility and mobile workflow; test token isolation/revocation.

## Phase 9 — Music management

Artist/album/edition/track identity, provider research, quality formats/lossless, discovery and monitoring, native release/track pack matching, safe import/tagging opt-in. Reuse existing acquisition, profiles, request and import primitives; add necessary domain-specific behavior.

Acceptance: compilations, multiple releases/discs, track coverage and ambiguous matches; no silent tagging or destructive edition collision; full permission/module-disable behavior; synthetic integration and UI workflow; verify provider support and labels.

## Phase 10 — Book management

Author/work/edition/format IDs, provider research, ebooks and audiobooks, series/edition monitoring, matching and safe native import; optional request eligibility. No DRM removal.

Acceptance: alternate editions/languages/formats and multi-file audiobooks, safe naming/path, explicit ambiguity, no duplicate for different legitimate copies, correct monitoring and search policy, module disable and bounded resource use.

## Phase 11 — Migration, integrations and parity

Non-destructive import/export and compatibility adapters: Radarr, Sonarr, Prowlarr, Bazarr, Recyclarr rules, Lidarr, Readarr, Seerr where verifiable. Dry-run report, supported mappings/conflicts, instance/version fixture matrix, credentials re-entry when needed. Backup/restore and upgrade documentation, admin diagnostics/export, compatibility API test harness. Do not claim complete compatibility with changing external APIs; mark exact versions/actions tested.

Acceptance: migrate sanitized exports without modifying source; detect unsupported settings; no automatic acquisition until cutover approved; no simultaneous writers for same scope, reversible cutover plan and verification. Document existing apps users must retain if features absent.

## Phase 12 — Production hardening and distribution

Hardening runs alongside all phases; this final gate includes cross-module soak, crash/power-loss simulation, security review, migration/backups, low-end target benchmarking, runtime image validation, accessibility, docs, dependency and licence review. Build amd64 image, arm64 where tests available. Public beta before stable claims; owner controls launch/publishing. No version rollout until release checks pass. Add issue templates, changelog, security reporting, upgrade/rollback and contributor guide. Future optional MCP and BlooD evaluation after stable core, not requirement for v1.

## Feature parity ledger (initial)

Maintain a machine-readable ledger or Markdown table per row with reference version, workflow, supported/partial/planned/unsupported, test evidence path, limitations/migration notes and owner-reviewed status. Initial statuses below are all planned by design, not implemented.

| Capability | Initial evidence target | Phase | Status |
|---|---|---:|---|
| Core setup, permissions, modules, health | e2e setup + auth + container smoke | 1 | Planned |
| Native / external indexers | search contract + rate/health fixtures | 2 | Planned |
| Download/quality orchestration | qBittorrent mock + scoring + retry/dedup tests | 3 | Planned |
| Movies | discovery/monitor/search/import/upgrade | 4 | Planned |
| TV | episodes/packs/numbering/monitor/import | 4 | Planned |
| Shoko | observe/missing/acquire/reconcile/no mutation | 5 | Planned |
| Subtitles | matching/language/sidecar/ownership | 6 | Planned |
| Profiles | sync preview/version/rollback | 7 | Planned |
| Requests | portal/approval/permissions/acquisition | 8 | Planned |
| Music | artist/album/track/editions/import | 9 | Planned |
| Books | author/work/edition/format/import | 10 | Planned |
| Migration & API interoperability | supported version/operation contract matrix | 11 | Planned |
| Release reliability & performance | reproducible benchmarks, security and restore | 12 | Planned |

## Per-slice definition of done

- One clear user outcome and scoped change; no unrelated refactor or duplicate service.
- Relevant unit, integration/contract and failure/authorization/path safety tests; frontend tests if UI changed; CI clean where available.
- Documentation, API schema, ADR, migrations, status/ledger updated as applicable.
- Resource bounds and performance impact considered, benchmark for substantial runtime changes; record evidence and limits.
- GPT independently inspects code/diff and test results, asks Claude for revisions if needed, then confirms acceptance or blockers; no self-certification by implementing agent alone.
- Report actual commands, exit status/counts, failures, skipped tests, risks, next task. No invented results.
- No commits/pushes/releases/live deployment or destructive action without owner authorization.

## Safe rollout for the owner's existing TrueNAS stack

1. Build on development machine; isolate fixture DB/files and mock services.
2. Deploy only after owner approval to a separate config and port with no library writes, no automatic acquisition and read-only credentials/mounts where possible. Keep Radarr, Sonarr, Prowlarr, Bazarr, Recyclarr, Seerr, Shoko, Plex and qBittorrent working.
3. Observe existing library and compare status/identity, specifically anime groups and pending Shoko imports. Export and back up config/database. Review mismatch report.
4. Test a small explicitly authorized workload and separate download category/ingress as appropriate; preserve qBittorrent/Gluetun routing and active downloads. Never launch simultaneous automated acquisition for same target scope.
5. Switch ownership one library/module at a time with backups, documented old service pause, cutover, validation and rollback. Prefer retain existing apps until feature parity/reliability for user's workflow confirmed. Keep Shoko final anime ownership at all times.
6. Evaluate resource usage on low-end server under measured workload and Plex playback, tune conservatively. Roll back before risking files; do not delete working configuration or media.
