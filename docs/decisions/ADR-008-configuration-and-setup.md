# ADR-008: Central configuration and resumable setup

- Status: stages A and B accepted by GPT for Windows testing. Stages C and D are pending.
- Date: 2026-12-30

## Review decisions

- Strict JSON without comments, with actionable messages and an all-disabled example.
- **A `planned` module cannot be enabled**: listing one refuses the file. This replaces the proposal to record selections.

As built in stage A: only server start and `config check` read the file, so a mistake in it does not block `inspect`, `recover` or the account commands. Symbolic links are refused everywhere and a file with more than one hard link is refused on Unix, using the same check as the database files; **Windows does not detect hard links**. The file is looked at before it is opened, which does not defend against someone who can already write to the directory.

As built in stage B: the response is `source` (`defaults` or `file`) and, for each catalog module, `id`, `name`, `status`, `available` and `enabled`. It is assembled at start, so a request reads no file. The checklist of section 6 is shown as plain statements, not as tasks or progress; the account and sign-in statements follow from reaching the page at all, so the response does not repeat them.

## Context

Phase 1 asks for central configuration and resumable setup. The specification (sections 3 and 4) describes five setup steps, down to roots, providers and profiles. None of those has code behind it: all nine catalog modules are `planned`. Today the server reads three environment variables, and it makes no database write at request time (ADR-004, ADR-007). This record covers the smallest useful first part and keeps both limits.

## Decision (proposed)

### 1. Two kinds of setting, one source each

| Kind | Source | Contents |
|---|---|---|
| Process settings | Environment only, as today | `MEDIARR_CONFIG_DIR`, `MEDIARR_BIND`, `MEDIARR_DEV_SIGNIN` |
| Product settings | `settings.json` in the configuration directory | Which modules are selected |

No setting can come from both, so there is nothing to merge and precedence is only: built-in default, replaced by the file when it names the setting. No environment variable overrides a product setting. A future setting is assigned to one side when it is added.

### 2. Format

```json
{ "version": 1, "modules": { "enabled": [] } }
```

- `version` is required. `modules` and `modules.enabled` may be left out, meaning none enabled.
- At most 64 KiB, UTF-8 without a byte-order mark. JSON through `serde` and `serde_json`, both already direct dependencies.
- A list of catalog IDs, so that a repeated ID can be seen and refused.
- No secrets, paths, addresses or provider settings in version 1. Credentials will need their own design before any provider exists.

JSON rather than a database table for this part: it needs no migration, an operator can read, export and restore it, and the first stage needs no write by Mediarr. Libraries, root scopes and ownership are relational and still belong in SQLite, as ARCHITECTURE section 5 says; a later record decides whether module selection moves there with them.

### 3. Absent is not malformed

| Found | Result |
|---|---|
| No `settings.json` (the file system says "not found") | Defaults. Every module disabled. Reported as source `defaults` |
| A valid file | Its values. Source `file` |
| Anything else | The server does not start |

"Anything else": permission or I/O error; a link, directory or other non-regular file; on Unix, writable by group or others; empty, too large or not UTF-8; not JSON; trailing content; an unknown or repeated key; `null` or a wrong type; a missing or unsupported `version`; an unknown or repeated module ID.

There is no fallback to defaults and no partial load. The message gives the reason and, where it has one, line and column, and never repeats text from the file (so `serde_json` errors are mapped, not printed). The way out is to fix or remove the file; `config check` needs no running server.

If the file disappears, for instance with an unmounted directory, modules fall back to disabled. That is the safe direction, and the preview shows `defaults`.

### 4. Module selection and Shoko

- Every module is disabled by default.
- **Only an available module can be enabled.** None is yet, so the list must be empty.
- A later release that implements a module must not take enabling it as consent to write files or acquire media. Those need their own settings and an explicit confirmation, defaulting to off.
- Shoko observer-only is **not a setting**. Version 1 has no mode, path or write option for Shoko, so asking for one is an unknown key and refuses to start. `shoko` enabled would mean only that the provider is selected.
- Dependency rules are not invented here: the catalog records none. They arrive with the first module that really has one, together with the dependants display.

### 5. Read once, at start

The file is read before the listener opens, and the loaded values are held unchanged for the life of the process. A change needs a restart, and the interface says so. No reload, watch or write at run time.

### 6. Setup progress is derived

No wizard state is stored. A checklist is computed from facts: an administrator exists; sign-in is on; a settings file was loaded; which modules are selected. "Resume" is therefore automatic and an interrupted setup cannot leave half a state. Dismissing the guide needs a stored preference and is left out.

Only step 1 of the specification is covered. Roots, providers, profiles and the portal are shown as not yet available, not as incomplete tasks.

### 7. Boundaries

- One new route, `GET /api/v1/setup`: the loaded settings, their source and the checklist. Session required, under the same Host and cookie rules as ADR-007; 404 when sign-in is off. **No route changes settings.**
- Nothing about setup or selection is readable without a session.
- A candidate file is previewed offline with `config check`, not uploaded.
- `GET /api/v1/modules` keeps its current fields.

### 8. Stages

| Stage | What ships | Writes by Mediarr |
|---|---|---|
| A | Loader, `mediarr config check [file]`, hand-written `settings.json` | None |
| B | Signed-in setup preview page and the route above | None |
| C | `mediarr config apply <file>`, offline | `settings.json`, its backup |
| D | Editing in the browser | Not before a reviewed durability and restart policy |

A and B are proposed for implementation now. C is described so A does not block it, and is reviewed separately:

1. Take the instance lock (the server must be stopped). Never open or upgrade the database.
2. Validate the candidate and the current file with the same loader. A current file that does not load is not overwritten.
3. Show the modules to be enabled and disabled; require typed confirmation.
4. Copy the current file to `backups/` under a new name, flush it, then write a temporary file beside the target, flush and rename it over.
5. Report an uncertain outcome as uncertain. Windows offers no directory flush, as in ADR-004.

Rollback is applying a backup. Export is the file itself. Backups are never deleted automatically. In stages A and B the file and its backups are wholly the operator's.

### Compatibility

A binary that does not know `version` refuses to start. A newer binary keeps reading older versions and rewrites only through `config apply`. A binary from before this feature ignores the file. The name is exactly `settings.json`; on case-sensitive file systems another spelling is ignored and reads as absent, which the preview shows.

## Acceptance tests for A and B

Temporary directories only; no media, network provider or real account.

1. No file: starts, every module disabled, source `defaults`, **no `settings.json` created**.
2. Minimal file and empty list load; every planned module is refused by name. Accepting enabled IDs is tested with availability injected.
3. One test per refusal in section 3: non-zero exit, listener never opened, file bytes and modification time unchanged.
4. A marker string placed in an unknown key, a module ID and a bad value appears in no output or log.
5. Exactly 64 KiB is accepted; one byte more is refused without being read into memory whole.
6. Unix: links and group- or world-writable files refused (run only on a Unix system; reported as not verified until then). Windows: a directory in the file's place is refused; link test where the account may create links.
7. A Shoko `mode` or `path` key is refused.
8. `config check`: same verdicts as start-up, works on a candidate elsewhere, changes nothing, takes no lock, does not open the database.
9. Changing the file while running does not change the response; restarting does.
10. Route: 404 with sign-in off; 401 without or with an expired session; wrong Host refused; other methods refused.
11. No task, outbound connection or file beyond today's appears.
12. Every existing start, offline command and test still passes with no file present.
13. Interface: loading, empty (defaults), loaded, error and signed-out states; text says a restart is needed; keyboard use; browser check in Edge, Chrome and Firefox.

## Dependencies

No new crate, package or migration. Stage A needs nothing else. Stage B needs the existing opt-in sign-in, so without sign-in the settings can be checked only from the command line.

## Alternatives

| Option | Why not now |
|---|---|
| Database table first | Needs a migration and a writing command before anything is usable |
| TOML or YAML | A new dependency |
| Environment variable per module | Not exportable or previewable as one document; grows badly |
| File with environment overrides | Two sources for one value, and a preview that can disagree with the file |
| Ignore bad keys and continue | A misspelt key would silently change behaviour |
| Browser setup that writes | Request-time writes are not yet allowed |

## Consequences

A typing mistake stops the server, including sign-in and health; under a restart policy that is a restart loop until the file is fixed. Until stage C, setup means editing a file and restarting, which is not yet consumer-friendly.
