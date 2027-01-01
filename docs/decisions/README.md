# Decision records

Each significant decision gets a file named `ADR-NNN-title.md` with its status, date, context, decision, alternatives and consequences. Do not rewrite an accepted decision to change it. Add a new record and mark the old one as superseded.

| ADR | Decision | Status | Date |
|---|---|---|---|
| [001](ADR-001-foundation-slice.md) | One crate and a minimal runnable foundation | Accepted by GPT | 2026-12-30 |
| [002](ADR-002-sqlite-storage.md) | SQLite storage that fails closed | Accepted by GPT (Windows, schema only) | 2026-12-30 |
| [003](ADR-003-crash-recovery.md) | Recovery after a crash only on request | Accepted by GPT (Windows) | 2026-12-30 |
| [004](ADR-004-durability.md) | Durability and unattended restart | Assessed, decision deferred | 2026-12-30 |
| [005](ADR-005-first-admin.md) | First administrator through an offline command | Accepted by GPT for Windows development testing | 2026-12-30 |
| [006](ADR-006-password-blocklist.md) | Password blocklist | Optional operator file accepted by GPT for development; policy for sign-in open | 2026-12-30 |
| [007](ADR-007-sign-in.md) | Sign-in: local development milestone first | Design approved by GPT; reset and backend accepted; interface in review | 2026-12-30 |
| [008](ADR-008-configuration-and-setup.md) | Central configuration and resumable setup | Stages A and B accepted for Windows testing | 2026-12-30 |
| [009](ADR-009-first-local-job.md) | First local job and the conditions for durable jobs | Check backend accepted for Windows testing; durable jobs proposed | 2026-12-30 |
| [010](ADR-010-api-contract.md) | API contract generated from the route types | Accepted by GPT for the development draft; coverage and repeated validation open | 2026-12-30 |
| [011](ADR-011-first-write.md) | Options for the first reversible write | Reviewed by GPT: deferred; nothing implemented | 2026-12-30 |
| [012](ADR-012-indexers-read-only.md) | A read-only Indexers module | Reviewed by GPT: parser only approved; transport and keys open | 2026-12-31 |
| [013](ADR-013-indexer-transport.md) | Outbound transport and security for indexers | Transport accepted by GPT; the server uses it only for the development test search | 2026-12-31 |
| [014](ADR-014-development-search.md) | Manual search of a development test server | Accepted by GPT for Windows testing, test fixture only | 2026-12-31 |
| [015](ADR-015-sign-in-from-another-device.md) | Sign-in from another device | Proposal reviewed by GPT; needs the owner's proxy details and approval | 2026-12-31 |
| [016](ADR-016-first-start-on-a-new-volume.md) | First start in an empty folder | Reviewed by GPT | 2026-12-31 |
| [017](ADR-017-sign-in-on-a-home-network.md) | Sign-in on a home network | Approved by GPT with changes; owner asked for it | 2026-12-31 |

## Awaiting a decision

| Topic | Decided by | Needed before |
|---|---|---|
| Licence (AGPL-3.0-only proposed) | Owner | Publication |
| Keep the `ring` TLS provider, which rustls deprecates for lacking post-quantum key exchange | GPT | Any key-bearing or real request, and distribution |
| Private vulnerability reporting channel | Owner | Publication |
| Confirm the distroless glibc container base (tested on Debian, 31 December 2026) | GPT and Claude | Container acceptance |
