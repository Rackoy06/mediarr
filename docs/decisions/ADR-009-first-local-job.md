# ADR-009: First local job, and the conditions for durable jobs

- Status: backend of the first slice accepted by GPT for Windows testing. Durable jobs remain proposals.
- Date: 2026-12-30

## As built

This replaces sections 3 to 5 where they differ.

- One read-only connection (`READ_ONLY | NOFOLLOW`, `query_only`, `trusted_schema` off, 250 ms busy timeout) and one read transaction. SQLite takes its read locks and may write its own `-shm` index; tests show the database and log unchanged.
- Stopping uses SQLite's progress handler (the `rusqlite` `hooks` feature), which looks at a cancel flag and the deadline every 1,000 virtual machine steps. No interrupt is repeated and no timer runs.
- A read the operating system does not return from, or a busy wait, is not interrupted. The state is then `stopping`, the permit stays taken until the thread returns, and nothing is called timed out before that. A check that runs to its end after a stop was asked for reports what it found.
- The thread is not one of the runtime's. At shutdown the check is told to stop as soon as the signal arrives; after connections drain the server waits 5 seconds and otherwise leaves it to end with the process.
- Each check has a random 16-digit ID. `DELETE /api/v1/diagnostics/database-check/{id}` stops only that running check; otherwise `409 no_such_check`. A second start is `409 check_running`; the state is read with `GET`.
- Response: `id`, `state` (`not_run`, `running`, `stopping`, `finished`), `outcome`, `problem` (`damaged`, `foreign_key`, `unrecognised`) and `seconds`.
- The check's thread holds a share of the instance lock (the same lock, not a second one). If the server gives up waiting and closes, the directory stays locked until the thread returns or the process ends.
- Without the sign-in opt-in no check controller is made.
- `scripts/shutdown_check.py` (Windows) stops the real binary by signal during a check. A check blocked in a read is covered only by the test with controlled work.
- It does not test physical media, and some corruption cannot be detected.
- Interface: controls in the System section. It reads the state once when opened and starts nothing by itself. While a check is active it looks once a second, one request at a time, at most 60 times before asking the reader to refresh; a start or cancel waits for a look already on its way.

## Context

ROADMAP Phase 1 asks for "basic jobs and health". There is no jobs table, and the running server writes nothing to the database. [ADR-004](ADR-004-durability.md) requires an explicit durability and recovery policy before the first application-data write.

## Decision (proposed)

### 1. One transient job: a database check asked for by the administrator

The first slice has **no durable state** and is not called a durable job anywhere. That is acceptable because the check changes nothing, has no effect outside the process and can simply be asked for again; nothing depends on remembering it. After a restart the state is "not run since Mediarr started".

### 2. Read the live database read-only, not a copy

A second connection, opened for the job and closed after it, with `SQLITE_OPEN_READ_ONLY`, `query_only` and `trusted_schema=OFF`, runs `integrity_check`, `foreign_key_check` and the migration-history and schema comparison that start-up already makes (shared code).

A private copy was considered and is not proposed:

- Copying the live files with ordinary file reads is unsafe: on Unix, closing any descriptor of a database can drop the process's SQLite locks ([how to corrupt](https://sqlite.org/howtocorrupt.html)). Start-up copies only before it opens a connection.
- SQLite's backup API would need a further library feature, disk space and cleanup, and a `VACUUM INTO` copy rebuilds indexes, which can hide the fault being looked for.
- The check itself only reads, so a copy adds no protection.

Limits to show with the result: it says "no problems found", not "healthy"; pages may come from the operating system's cache, so media faults can be missed; some damage is undetectable (ADR-004).

### 3. Admission and cost

- One permit, no queue. A request while it runs gets `409` with the current state.
- Nothing exists until asked: no task, timer, connection or thread at start or when idle. Without the sign-in opt-in the routes do not exist.
- Runs on a blocking thread, with a 30 second deadline that exists only while it runs.

### 4. State and routes

```
not_run -> running -> no_problems | problems_found | cancelled | timed_out | could_not_check
```

| Route | Effect |
|---|---|
| `GET /api/v1/diagnostics/database-check` | State, and seconds since it started or finished |
| `POST` | Start; `202` |
| `DELETE` | Ask a running check to stop; `202` |

Same session, Host and cross-site rules as ADR-007, `no-store`. Responses and logs carry the category only, never SQLite's messages or paths. The view polls once a second only while a check runs and is open. Signing out or expiry does not cancel it: there is one administrator.

### 5. Cancellation, shutdown, failure

- Cancel sets a flag, checked between statements, and interrupts the running statement; the interrupt is repeated until the work returns, since one sent between statements is lost. Confirm the library's interrupt handle at implementation.
- Shutdown does the same and waits within the existing drain limit.
- A kill needs no reconciliation: nothing was written and no file was made.
- A panic or an unexpected error is `could_not_check`, and frees the permit.
- `problems_found` changes nothing and does not stop the server. The view says to stop Mediarr, run `mediarr inspect` and restore a backup if it agrees. Once writes exist, this result must also switch them off until restart.

## Acceptance tests

Temporary directories only.

1. No check, connection or thread before the first `POST`; routes absent without opt-in.
2. No session, expired session, wrong Host, wrong Origin and missing custom header are refused and start nothing.
3. A good database gives `no_problems`; database and log bytes are unchanged.
4. Damaged fixtures (integrity, foreign key, edited schema or history) give `problems_found`, unchanged bytes, no SQLite text in the response or log.
5. A second `POST` during a held check gets `409`; exactly one runs.
6. `DELETE`, the deadline and shutdown each end a held check, free the permit and leave the server answering.
7. A failure or panic inside the check frees the permit.
8. A restart shows `not_run`.
9. Interface: each state, refresh and sign-out races, keyboard use; browser check.

No new dependency, migration or database write.

## Durable jobs: not yet, and on these conditions

The second slice is the first request-time write. It does not start until each item is decided or built.

1. **Journal policy.** Implement ADR-004's follow-up (rollback journal, `TRUNCATE`, `FULL`, checks on a copied pair at start) and accept its storage assumption. Keeping WAL with refusal instead means any crash in use needs `mediarr recover`. Its undetectable cases are a change to safety semantics; whether the owner must confirm is for review.
2. **One writer**, short transactions on a blocking thread, no `ATTACH`, nothing external inside a transaction.
3. **Migration** adding a `jobs` table (kind, state, request key, times, outcome category), after a verified backup, with bounded history.
4. **Acknowledge only after commit succeeds.** An error before commit, including a full disk, is "not recorded". An error from commit itself is **uncertain**: say so, never retry inside the server, and refuse further writes until restart.
5. **Corrupt, not-a-database or I/O errors** switch writes off until restart. Nothing is repaired or recreated.
6. **A unique request key** from the client, so that asking again after an uncertain answer finds the first request.
7. **At start, before listening**, rows left `running` or `queued` become `interrupted` in one transaction. Nothing reruns by itself. If that write fails, the server does not start.
8. **A restored backup or recovered log** can forget or revive requests. State is a record of intent, not proof of what happened.
9. Tests with injected commit failure, full database, process kills at each step and restore.

**External effects stay gated.** No job that touches files, a provider or a download client may be added under this record. It needs intent recorded before the action, reconciliation against the other system before any retry, its own decision record and, where AGENTS.md says so, the owner's permission.

## Alternatives

| Option | Why not |
|---|---|
| Wait for durable state before any job | Admission, cancellation and observation would arrive together with the riskiest change |
| General scheduler and queue now | One manual task needs neither |
| Durable first job | Needs the journal decision before anything can be shown |
| Check at intervals | Idle work and no need shown |

## Questions for review

1. Is the read-only live connection acceptable in place of a private copy?
2. Should the journal change (item 1 above) be its own slice next, after this one?
