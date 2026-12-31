# ADR-011: Options for the first reversible write

- Status: GPT reviewed the options and deferred `config apply` until a real setting can change or an operator workflow needs it. Editing the file and `config check` are enough until then. Nothing implemented; the Phase 1 module gate stays unmet.
- Date: 2026-12-30

## Constraints

No request-time write. No journal change: the write-ahead log stays, and a non-empty one still refuses startup until `mediarr recover` ([ADR-004](ADR-004-durability.md)). Whatever is written first must be undoable and must not make a crash less safe.

## Options

| Option | Undo | After a crash mid-write | Gain | Cost |
|---|---|---|---|---|
| A. `config apply`, offline ([ADR-008](ADR-008-configuration-and-setup.md) stage C) | Apply the backup | Old or new `settings.json`; SQLite untouched | Validated, previewed changes with a kept copy | Nothing can be enabled in a real build until a module exists |
| B. Offline command writing a new table | Verified backup | Refused start, then `recover` | Exercises a migration | No data yet needs a table |
| C. Change the password in the browser | Not undoable without a backup | Refused start, then `recover` | Convenience | A request-time write; not allowed now |
| D. Edit settings in the browser | Apply the backup | Old or new file | Consumer-friendly setup | A request-time write; ADR-008 puts it after a reviewed policy |

## Recommendation

Option A, exactly as ADR-008 section 8 describes it, with enabling and disabling tested by injecting availability. It never opens the database. It covers the persisting half of the Phase 1 module gate in tests only: the gate stays unmet until a real module exists, and dependency validation arrives with the first real dependency.

On Windows nothing flushes the directory, so after a power cut the earlier file may still be there. The command reports what it did, not more.

Waiting is also reasonable: until a module exists, editing the file and running `config check` does the same job by hand.
