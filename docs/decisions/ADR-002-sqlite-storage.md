# ADR-002: SQLite storage that fails closed

- Status: accepted by GPT for the Windows schema-only milestone; recovery of a refused log is covered by ADR-003
- Date: 2026-12-30

## Context

The [architecture](../ARCHITECTURE.md) proposes SQLite with SQLx. The first storage slice needs explicit initialisation, checked migrations, a verified backup before upgrades, and rejection of anything unexpected without changing it. There are no runtime queries yet.

## Decision

- **Library:** `rusqlite` with its bundled SQLite (3.55.0), default features off. SQLite before 3.51.3 had a [WAL corruption bug](https://sqlite.org/wal.html), so the bundled version matters.
- **Initialisation:** only `mediarr init` creates a database, built privately and then hard-linked into place, which fails rather than replace a file. Backups are published the same way.
- **Logs:** a non-empty write-ahead log is refused. SQLite silently ignores damaged entries, so integrity checks on a copy could pass while data was lost. An upgrade checkpoints the log so normal crashes leave it empty.
- **Checks on a copy:** opening SQLite can recover and remove a write-ahead log, so the original is opened only after a copy passes.
- **History:** one table, `schema_migrations`, stores each migration's version, name and exact SQL. The history and resulting tables must match the built-in migrations. Line endings are normalised.
- **Upgrades:** all pending migrations run in one transaction, after a `VACUUM INTO` backup of the checked copy has itself been checked. Every start that upgrades makes a new backup; none are reused or pruned.
- **Exclusive access:** a file lock from the standard library. Other programs writing the files are unsupported.
- **Location:** migrations live in the application crate, and storage is one module. Split it into a crate when repositories arrive.

User instructions are in [DATABASE.md](../DATABASE.md).

## Alternatives

- **SQLx:** deferred. It brings an asynchronous stack and more dependencies for work that happens before the server starts.
- **Validate the original read-only:** rejected, because reading a write-ahead-log database can still create or change side files.
- **SQLite backup API:** not used; `VACUUM INTO` also gives a consistent snapshot with less code.
- **Reuse a backup on retry:** rejected for now, since proving equivalence adds risk and only saves disk space.

## Consequences

- Every start copies and checks the whole database. This is cheap while it is small and will not be later.
- Repeated failed upgrades fill the disk with backups.
- A crash during a write needs [explicit recovery](ADR-003-crash-recovery.md).
- The file system must support hard links.
- Building now needs a C compiler. Cross-compiling needs one for the target.

## Review triggers

- Runtime queries: decide between `rusqlite` on a dedicated thread and SQLx.
- A database large enough to slow startup: decide what can be checked without a full copy.
