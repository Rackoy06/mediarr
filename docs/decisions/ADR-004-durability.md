# ADR-004: Durability before application data

- Status: assessed by GPT; decision deferred and journal behavior unchanged
- Date: 2026-12-30

## Question

Can Mediarr restart by itself after a crash once it stores application data? [ADR-003](ADR-003-crash-recovery.md) says not with a write-ahead log: damage in the log can silently remove acknowledged commits.

## Review outcome

Keep the current explicit recovery behavior. The assessment shows that an integrity check can pass after SQLite replays a damaged rollback journal and leaves a mixture of committed and uncommitted rows. A journal mode change alone does not establish a safe automatic recovery policy. Revisit this choice before the first application-data write, with an explicit policy for preserving originals and handling uncertain recovery. Read-only Phase 1 work can proceed independently.

## Recommendation

Use SQLite's rollback journal: `journal_mode=TRUNCATE` with `synchronous=FULL`, one writing connection, and let SQLite's own playback recover at startup.

The reason is where acknowledged data lives. With a rollback journal, a commit is written and synced into `mediarr.db` before it is acknowledged, and the journal matters only while a write is in progress. With a write-ahead log, acknowledged commits depend on the log until a checkpoint.

This does **not** make corruption detectable. A damaged rollback journal fails too, as the fixtures below show.

## Comparison

| | Rollback journal (`TRUNCATE`, `FULL`) | Write-ahead log (`FULL`) |
|---|---|---|
| Acknowledged commit | In `mediarr.db` | In the log until a checkpoint |
| Exposed to side-file damage | Only during a write | From the first commit to the checkpoint |
| Effect of that damage | A partly undone transaction, or altered pages | Every later commit disappears; the rest is consistent |
| Detected by SQLite | No | No |
| Readers during a write | Blocked | Not blocked |
| Syncs per commit | Several (journal, database, journal again) | One |
| File system | Local; no shared memory needed | Local, with shared memory |
| Copying `mediarr.db` alone | Safe only with no non-empty journal | Safe only with an empty log |

Speed was not measured. With one connection, blocked readers do not matter; a later need for concurrent reads reopens this.

### Why not `DELETE`, the default

`DELETE` commits by removing the journal, which is durable only once the directory is synced. `synchronous=EXTRA` does that on Unix. The bundled Windows code has no directory sync. `TRUNCATE` commits by emptying the file and, at `FULL`, syncs it; SQLite's source says this is to stop the journal coming back after a power cut and rolling back the last commit. One setting then covers both systems.

The mode is per connection and not stored in the file, so every connection must set it and read it back.

## Fixtures

Bundled SQLite 3.55.0 on Windows, temporary files. 200 rows are all rewritten in one transaction; "old" rows have the committed value. The database and journal are copied mid-transaction, then changed.

| Case | `integrity_check` | Result |
|---|---|---|
| Intact journal | ok | Correct: 200 old |
| Journal removed | ok | **Mixed:** 1 old, 199 uncommitted |
| Journal header zeroed | ok | **Mixed:** 1 old, 199 uncommitted |
| Journal cut in half | ok | **Mixed:** 101 old, 99 uncommitted |
| Bad byte that the page checksum samples | ok | **Mixed:** 100 old, 100 uncommitted |
| Bad byte that it does not sample | ok | **Silently altered row** |
| Earlier journal put back after its commit | ok | **Acknowledged commit rolled back** |
| WAL: first of three acknowledged commits damaged | ok | **All three gone** |
| 30 process kills, `TRUNCATE` | ok | No acknowledged commit lost, nothing mixed |
| 30 process kills, WAL | ok | No acknowledged commit lost, nothing mixed |

The source agrees: playback stops without an error at a bad checksum or header, and the checksum adds only one byte in every 200. A zeroed header cannot be refused, because SQLite writes it that way until the first sync.

## When automatic restart is acceptable

It rests on an assumption that no check can verify: **the storage keeps what it synced, and nothing else touches the files.** A kill, an application crash, or a power cut on storage that honours this is recovered correctly. Media faults, lying caches and interference may go unnoticed, in either mode and in `mediarr.db` itself.

Restart automatically only when all of these hold:

1. The database header says rollback mode, and there is no `-wal` or `-shm` file.
2. The lock is held; the database and any journal are regular, unlinked files.
3. The existing checks pass on a private copy of database and journal together (SQLite plays the journal back on the copy).
4. Mediarr never uses `ATTACH`, so no journal depends on a second database.
5. The documentation states that the directory is on a local disk.

Otherwise fail closed, as now: failed checks, a journal without a database, links, read-only files, or a write-ahead log (handled by `mediarr recover`).

No copy of the journal is saved. It would grow without bound under a restart loop and could not show what was wrong. This is a choice to confirm.

Independently of journal mode, before jobs act on external systems: record the intent before the action, and reconcile at startup instead of assuming the database matches the outside world. A restored backup needs the same.

## Alternatives

- **WAL with refusal (today):** safest against silent loss of the log's contents, but any crash during use stops the server. Unworkable for unattended use.
- **WAL with automatic recovery:** same assumption as the recommendation, but more acknowledged data at stake when it fails.
- **WAL, checkpointing after every commit:** more work than a rollback journal, and a crash still leaves a log to judge.

## Follow-up slice

1. `init` creates a rollback-mode database. An existing WAL database with an empty log is converted after a verified backup.
2. Startup accepts an empty journal, and a non-empty one that passes on the copied pair. `inspect` reports both.
3. Every connection sets and verifies `TRUNCATE` and `FULL`.
4. Keep `recover` for a log left by an earlier build.
5. Tests: the fixtures above as regressions (including the failures, so the limit stays visible), repeated kills, conversion, byte preservation on every refusal.
6. Documentation: a crash no longer needs a command; state the storage assumption where users will see it.

Builds from before this change refuse a journal file, even an empty one, so they cannot open the directory afterwards. Nothing has been released.

## Not tested

- **Power loss.** Process kills leave the operating system's cache intact.
- **Linux**, including the directory sync when a journal is created.
- **Windows directory entries:** nothing flushes them. A power cut during the very first write after a journal is created is the case that depends on NTFS.
- Network and container file systems, full disks, and commit speed.

## Sources

SQLite on [write-ahead logging](https://sqlite.org/wal.html), [atomic commit and hot journals](https://sqlite.org/atomiccommit.html), [ways to corrupt a database](https://sqlite.org/howtocorrupt.html) and [network file systems](https://sqlite.org/useovernet.html). The `synchronous` and `journal_mode` behaviour comes from the bundled `sqlite3.c` (`pager_end_transaction`, `sqlite3PagerSetFlags`, `writeJournalHdr`); the [pragma page](https://sqlite.org/pragma.html) could not be fetched directly and was only seen through search excerpts.

## Review triggers

- A need for reads during writes.
- Evidence of damage from a real installation, which would justify page checksums or periodic backups sooner.
