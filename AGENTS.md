# AGENTS.md — Mediarr

These are permanent project instructions for GPT/Codex, Claude Code, Cursor and other contributors. Read before modifying code. These instructions apply to the repository; more specific nested instructions may add constraints but may not remove consumer, security or file-safety guarantees. Human owner's explicit decisions govern project scope; never assume access or permission from a doc. Keep instructions current through reviewed changes.

## Purpose and sources of truth

Mediarr: original, free, open-source, self-hosted unified media management, written primarily in Rust; configurable built-in modules, embedded Svelte/TypeScript frontend, one runtime container. Consumers come first. Prioritize correctness, data ownership, security, reliability, accessibility and efficiency. Do not optimize away safety or readability. Do not invent capabilities or claim performance without evidence.

Use these sources. On a continuing task, start with `docs/STATUS.md` and read only the relevant sections, decisions, source and tests. Read the foundational documents in full when joining the project or when the scope calls for it.

- docs/MEDIARR_SPECIFICATION.md (product requirements)
- docs/ARCHITECTURE.md (design/boundaries)
- docs/PERFORMANCE.md (measurement and budgets)
- docs/ROADMAP.md (phased implementation/acceptance)
- docs/STATUS.md when created (current factual handoff), docs/decisions/ as relevant.
- Existing local AGENTS.md, CONTRIBUTING.md, SECURITY.md, integration contracts and tests when present.

If actual code disagrees with docs, identify the discrepancy and preserve existing work. Claude can resolve routine, reversible details within approved scope and record the decision. Escalate material tradeoffs for GPT review or owner approval as appropriate. Use repository documentation as persistent project memory.

## T3 collaboration roles

Owner decision, 1 January 2027: do not post progress logs to the development dashboard thread. GPT consultation carries on as below.

Owner decision, 1 January 2027: Mediarr is a Docker-only application. Do not spend effort on Windows support or Windows test steps. Keep checks proportionate to the change and favour features the owner can try.

- **Owner (Rackoy06)** sets product priorities and retains the approval authority below.
- **Claude Code** leads day-to-day development. It scopes related tasks, makes routine implementation decisions, runs tests and benchmarks, and owns status, documentation, screenshots and dashboard reporting.
- **GPT** reviews meaningful checkpoints independently and evaluates major architecture decisions and critical security, file-safety, persistence or performance changes. Review provides no substitute for owner authorisation.

### Development and review checkpoints

1. Claude reads the current status and inspects the worktree, protects existing edits and selects the next related work within the approved phase. Set acceptance criteria and run applicable focused checks as work progresses. Related routine tasks may proceed without a GPT brief or approval for each task.
2. Request GPT review before implementing a major architecture change or a change that materially affects authentication, permissions, filesystem ownership, migration, recovery or other critical guarantees. Also request review when a meaningful milestone is ready for acceptance, or when a material regression or unresolved tradeoff needs an independent decision. Follow the owner hard stops below.
3. Send one concise checkpoint packet with the goal, changed paths and relevant diff or source, actual commands, exit codes and counts, failure cases, measurements, skipped checks, and remaining risks. In a workspace without Git, cite the exact changed paths and identify the tested source or build. While review is pending, continue other approved work that does not depend on the decision or alter the evidence under review.
4. GPT checks the relevant changes and test evidence against the specification and acceptance criteria. Use focused independent verification where it can resolve uncertainty, cover a critical risk or investigate a failure. Reuse valid evidence for unchanged code and fixtures. Claude fixes findings and retests the affected scope. Keep implementation verification and independent acceptance distinct.
5. Claude records the outcome and next work in `docs/STATUS.md` and applicable decisions and ledger entries. At meaningful checkpoints, Claude updates [docs/PROGRESS.md](docs/PROGRESS.md) and follows its dashboard and screenshot workflow. Continue approved related development after reporting. Ask the owner only for an applicable hard stop, a substantive decision or a genuine blocker, and surface builds ready for hands-on testing.

Use existing T3 threads. Send checkpoint handoffs directly when supported, using completion notifications or a supported wait when a decision is needed. Avoid periodic polling, duplicate summaries and repeated whole-repo reads. If direct handoff is unavailable, record a concise local handoff and only involve the owner if it is needed for forwarding or a required decision. Never mark an independent review complete until it happened. Keep tool output focused and keep secrets and private media details out of prompts, fixtures and reports.

## Hard stop conditions (ask owner)

Irreversible filesystem changes or destructive migration; deleting/overwriting owner/user data; production server access, real downloads or enabling automatic production actions; changing approved permissions/security/ownership semantics; removing functional modules; adopting incompatible licence, copying upstream code/assets without rights or package publication; commits, pushes, release tags, container publishing, external account changes; significant architecture/scope pivot, BlooD migration, breaking public API or unsupported downgrade. Owner's current request may authorize a particular operation, never a broader one. Never interpret silence as authorization. Routine local implementation/tests/doc edits in authorized scope are fine. If blocked, explain what decision is needed and risk.

## Safety, privacy and acquisition

- External Shoko libraries always observer by default, logically and operationally read-only. No Shoko DB writes, VFS changes, file moves/renames/deletions, sidecar writes, or watched sync. Library observation from authoritative provider; native manager is the only path permitted to mutate owned native scopes. Require independently verified live ownership before cleanup. Unknown ownership means preserve. Disappearing downloads are not evidence of missing anime.
- Restrict writable roots with validated canonical paths, robust traversal/symlink/race defenses, narrow compose mounts. Preserve user files on ambiguity, mount disappearance or collision. Dry run and explicit user confirmation for high-impact actions. Never run tests/commands on production media. No recursive deletion, force resets or destructive cleanup as a default; do not run rm -rf on user project/roots. Read-only tests and temporary fixtures by default, clean only known disposable paths.
- Authorized sources only; no circumvention or credential leakage. Do not ship user media, credentials, private snapshots, logs or tokens. Do not access live provider accounts without owner permission. Network tests use local mocks/sanitized fixtures; verify official documented APIs before using real integrations. No unauthorized scrapers/access bypass. Do not bypass gluetun/VPN or reconfigure downloader unexpectedly.
- Least privilege: no default anonymous admin, granular application permissions, authorized routes/events, secure auth/session/tokens, SSRF/path/CSRF defenses, redaction, configured outbound endpoints. No privileged Docker, Docker socket or broad writable host mount. Optional MCP disabled by default if later implemented.
- Transactional schema migrations, verified pre-upgrade backup/restore, durable intent and reconciliation. Don't destroy DB on corruption or discard unknown outcomes. Do not assume retries are safe; deduplicate and reconcile first.

## Coding and architecture

- Rust stable; choose maintained reviewed dependencies, pinned versions/lockfiles, no unnecessary async runtimes/agents/processes. Keep crate dependency graph acyclic, domain pure, application orchestration ports, adapters and DB isolated, frontend via API. Respect module lifecycle and disabled behavior. Avoid abstraction for predicted future features; build stable boundaries for actual behavior.
- Prefer idiomatic types/enums, explicit state/ownership/errors, clear names and focused functions. Document capability/contract, invariants and non-obvious reasoning; avoid comments restating code. No panics/unwrap/expect on production request, filesystem or network data; narrowly justify invariant-only usage. Avoid unsafe Rust unless owner-reviewed necessity, audited and tested. Bound recursion/allocations/queues and validate untrusted inputs.
- Use async safely; no blocking work on async executor; timeouts, cancellation/backoff, bounded worker pools, rate limits, short DB transactions. No duplicated scheduler/cache/database per media module. No speculative rewrite or unnecessary dependency. Pin/build locked and reproducibly.
- Svelte/TypeScript strict types, accessible original design; share components without overgeneralizing. Do not duplicate business logic in frontend. Respect modules/permissions server-side, not just navigation; error/loading/empty/stale states, pagination and virtualization.
- Database migrations additive/forward where feasible; never edit applied migration history, never assume reverse migration safe. For schema changes add migration and restoration tests, update schema docs, account for performance and old-data compatibility.
- API versioning, generated OpenAPI, stable DTOs and consistent errors; compatibility adapters separately verified; no hidden API/undocumented privileged routes. Workflows must be explainable, auditable and reversible where possible.
- Do not inject mandatory telemetry, paywalls, forced cloud login, AI dependency at runtime, ads or artificial tier restrictions. All stable modules freely configurable.
- Proposed licence AGPL-3.0-only pending explicit approval and dependency review. Use original code and permitted interfaces; preserve attribution/obligations, do not copy upstream design/assets/identifiers blindly; no claim of affiliation. Flag incompatibilities.

## Performance rules

Follow docs/PERFORMANCE.md. Measure baseline and regressions in release mode with same fixtures/config/hardware. Monitor idle/active CPU, RSS, API latency, jobs, DB, disk/cache/log growth, footprint. Disabled modules must not initialize or schedule work beyond necessary shared prerequisites. Prefer bounded caches, batching, request dedup, incremental scan, paginated/virtualized frontend and adaptive scheduler with safe limits. Avoid unnecessary logging or metric cardinality. No absolute "fastest" claims or exact per-module CPU/RAM unless measured. Document results, uncertainty and skipped benchmarks; request review for material regressions. BlooD is future experiment only, not dependency.

## Testing and quality gates

Once corresponding project files exist, run relevant checks from repo root and document actual commands. Proposed standards (adapt commands to verified repository scripts, don't invent results):
- cargo fmt --all -- --check
- cargo clippy --workspace --all-targets --locked -- -D warnings (all supported feature configurations as appropriate)
- cargo test --workspace --locked
- cargo build --release --locked
- Frontend lockfile install, typecheck/lint/test/build via documented package scripts.
- Integration/contract fixtures including stale, provider outage, duplicate jobs, auth/scopes, symlinks/traversal, permission denied, interrupted imports/crash, DB migration and restore. E2E UI/API and Docker smoke with temporary DB/mounts. Add regression test for each fixed bug where practical.
- Validate OpenAPI/generated clients, dependency audit/license checks, image build/scan, benchmark smoke and appropriate full benchmark.
- No skipping tests to pass CI, suppressing findings globally, hiding failures or writing tests that assert only mocks without exercising behavior. If commands missing/unavailable, identify actual limitation, do not fabricate logs. Avoid unnecessarily rerunning expensive full suite in every tiny edit; do final relevant full gate before acceptance.
- Ship tests/docs alongside source; ensure no test targets actual host media.

## Repository discipline

Inspect git status and diff before coding and review. Protect uncommitted user/other agent work; no reset --hard, clean -fd, force push or rewriting history. Work on focused slice, coordinated branches/worktrees only when actual T3 tooling supports them and authorized. Do not commit or push without owner permission; do not publish releases/images. Never embed secrets; maintain ignore rules and sanitize fixtures. Update docs/STATUS.md (short factual snapshot: last accepted objective, remaining task, observed test results, known risks, next step), ADRs on significant decisions, ROADMAP ledger, README/API and CHANGELOG where applicable. Explain changes, limitations and deviations plainly. Use benchmark evidence, not conjecture, to justify decisions.
