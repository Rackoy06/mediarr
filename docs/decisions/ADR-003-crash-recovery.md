# ADR-003: Recovering after a crash

- Status: accepted for Windows testing following independent review
- Date: 2026-12-30

## Problem

[ADR-002](ADR-002-sqlite-storage.md) refuses any non-empty write-ahead log. That is safe, but offered no supported way back after a crash during a write.

## What SQLite guarantees

- Recovery reads the log in order. ["The scan stops at the end of the file or at the first invalid checksum"](https://sqlite.org/walformat.html), and only frames up to the last valid commit are used. An interrupted write and damage in the middle of the log are treated the same way, without an error.
- With `synchronous=FULL` the log is [synced on every commit](https://sqlite.org/wal.html). With `NORMAL`, recent commits can be rolled back by a power cut. Mediarr sets `FULL`.
- This depends on the disk honouring syncs and on a write not damaging neighbouring bytes ([atomic commit assumptions](https://sqlite.org/atomiccommit.html)).
- Separating, deleting or mismatching a database and its log [can corrupt it](https://sqlite.org/howtocorrupt.html).
- SQLite's [`.recover` tool](https://sqlite.org/recovery.html) is for damaged databases, and its results "will always be suspect". It is not a startup mechanism.

## Observed behaviour

Throwaway databases, Python's SQLite 3.45.3, used to inform the decision. The key cases are repeated as tests against the bundled 3.55.0. "Physical" is the number of frames the file holds; "applied" is what SQLite reports after recovery.

| Case | Physical | Applied | `integrity_check` | Commits visible |
|---|---|---|---|---|
| Three commits, copied as after a crash | 3 | 3 | ok | 3 of 3 |
| Last frame cut short | 2 | 2 | ok | 2 of 3 |
| One bit flipped in the last frame | 3 | 2 | ok | 2 of 3 |
| One bit flipped in the first commit | 3 | 0 | ok | **0 of 3** |
| One bit flipped in the log header | 3 | 0 | ok | **0 of 3** |
| Random bytes appended | 4 | 3 | ok | 3 of 3 |
| Large uncommitted transaction | 47 | 1 | ok | the 1 committed |
| Healthy log reused after a checkpoint | 14 | 1 | ok | 6 of 6 |

A writing process was also killed 20 times; no commit it had acknowledged was lost. A clean close removed the log.

So:

- `integrity_check` does not show that commits are missing.
- Unused frames at the end are normal, in healthy logs too. Their presence is not evidence of damage.
- Damage to the last commit looks exactly like a write that never finished. No check of these files can separate them.

## Decision

GPT rejected automatic recovery at startup: after mid-log damage, Mediarr would serve an older state with only a log line and a saved copy to show for it. That is not acceptable, least of all once jobs act on external systems.

- Startup keeps refusing any non-empty log, and the message points to `mediarr inspect`.
- `mediarr inspect` takes the lock, checks a private copy of database and log, and reports the result and how many frames SQLite would use, without claiming anything about loss.
- `mediarr recover --accept-possible-data-loss` checks the pair, saves a compared copy of both originals under `recovery/`, then has SQLite checkpoint the original under the lock. Any failure before that last step leaves the originals unchanged.
- The original is recovered in place rather than replaced by the checked copy. SQLite's own checkpoint can be repeated after an interruption, so no separate scheme for swapping files is needed.
- Every attempt saves a new set. Nothing is deduplicated, limited or deleted automatically.

User instructions are in [DATABASE.md](../DATABASE.md#a-log-that-still-holds-data).

## Alternatives

- **Recover automatically, keeping the originals:** the first proposal here, rejected for the reason above.
- **Recover automatically, keeping nothing:** rejected for the same reason, and it destroys the evidence.
- **Manual `sqlite3` steps only:** no safer, and easy to get wrong.
- **Own log parser that spots some mid-log damage:** duplicates SQLite's recovery rules and still cannot see damage to the last commit.

## Consequences

- A crash during a write leaves the server down until someone runs a command. A restart policy will not fix it.
- Acknowledging the risk does not tell the owner what, if anything, was lost.
- Saved sets use disk space until removed by hand.

## Limits of the tests

The tests use the bundled SQLite on temporary directories. Crash states are copies taken while a connection is open; damage is made by editing bytes; an interrupted checkpoint is imitated by writing half of the result. None of this imitates a power cut.

## Review triggers

- **Before application data:** decide separately whether any automatic restart is acceptable, under an explicit policy for durability and corruption, including what jobs with external effects must reconcile first.
- A database large enough that copying it is slow.
