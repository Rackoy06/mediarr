# ADR-005: Creating the first administrator

- Status: accepted by GPT for Windows development testing. Not for release
- Date: 2026-12-30

## Decision

An offline command, `mediarr admin create`, run by whoever controls the configuration directory. There is no default account and **no HTTP setup path**: a server without an administrator serves only what it serves today. This answers the threat model's question about first-run takeover over the network.

Login, sessions, password change and reset, further users and roles are not part of this slice.

## The command

- Needs the instance lock, so the server must be stopped. It opens the database with the usual checks and upgrade backup, and refuses at once if any account exists.
- Prompts for a user name, then the password twice, without echo. No argument, environment variable, file or pipe supplies them. It refuses unless standard input and standard error are terminals.
- The password is never logged, printed, put in an error or given a `Debug` form. Buffers are wiped on a best-effort basis; this does not cover swap, core dumps or the terminal's own copies.
- User name: 3 to 32 characters from `a-z 0-9 . _ -`, stored in lower case.

Containers: `docker run --rm -it -v /path/to/config:/config mediarr:local admin create`, with the server container stopped. `-t` provides the terminal and `-i` keeps input open ([Docker reference](https://docs.docker.com/reference/cli/docker/container/run/)). `docker exec` into a running server fails on the lock. Container output goes to Docker's logs, so no-echo must be verified in a container. All of this is untested.

Consequence: unattended provisioning is impossible. A `--password-stdin` option could be added later if wanted. Git Bash on Windows may not count as a terminal; use PowerShell or Command Prompt.

## Password rules and storage

From [NIST SP 800-63B-4, password verifiers](https://pages.nist.gov/800-63-4/sp800-63b/authenticators/), for a password used as the only factor:

- At least 15 characters (required); accept at least 64 (recommended; proposed limit 256 code points).
- All printable characters, spaces and Unicode, each code point counting once; normalise to NFC before hashing.
- No composition rules, no periodic change, no truncation, no hints or security questions.
- Compare the whole password with a blocklist of common, expected or compromised values (required).

Hash with Argon2id. [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) gives a minimum of 19 MiB memory, 2 iterations, parallelism 1. [RFC 9106](https://www.rfc-editor.org/rfc/rfc9106.html) recommends much more: 64 MiB, 3 iterations and 4 lanes in its memory-constrained option. **Proposed:** set the OWASP minimum explicitly, a random 16-byte salt and a 32-byte result, stored as a PHC string so the cost can be raised later. Measure on low-end hardware before release and raise it if practical.

| Library | Use | Notes |
|---|---|---|
| [`argon2`](https://docs.rs/argon2/latest/argon2/) 0.6.0 | Hash; verification only in tests | MIT or Apache-2.0; salts from the operating system. Parsing stored hashes and limiting their cost must be reviewed before sign-in |
| [`crossterm`](https://docs.rs/crossterm/latest/crossterm/) 0.29.0 | Raw mode; key input on Unix | MIT |
| `crossterm_winapi` 0.9.1 | Key records on Windows | MIT; already used by `crossterm` |
| `unicode-normalization` 0.1.26 | NFC | MIT or Apache-2.0, and Unicode-3.0 |
| [`zeroize`](https://docs.rs/zeroize/latest/zeroize/) 1.9.2 | Wipe buffers | MIT or Apache-2.0 |

Two choices changed during implementation. `rpassword` was dropped because nothing in its documentation limits input length. `crossterm` 0.29.0 silently drops characters outside the Basic Multilingual Plane on Windows, which would have shortened passwords, so Windows key records are read and decoded by Mediarr.

**Decided by GPT for this development slice**

- The OWASP minimum cost, set explicitly. It must be measured on low-end hardware and tuned before a release.
- Only a small expected-values check: one repeated character, a repeating digit run, or nothing but the user name, "mediarr", "password", "admin", "administrator" and digits. **It is not a blocklist.** An optional operator file can add entries ([ADR-006](ADR-006-password-blocklist.md)). A licensable list of common and compromised passwords must be reviewed before sign-in is enabled. No NIST conformance is claimed.
- No pepper, no reset, no unattended provisioning.

## Storage and atomicity

Migration 2 adds a `users` table: stable ID, unique user name, password hash, role and creation time. It is applied with the existing verified backup. Earlier builds then refuse the database; there is no downgrade.

The command checks for an account before prompting, hashes outside any transaction, then in one immediate transaction checks again and inserts. It reports success only after the commit **and** a truncating checkpoint. Running it again after an unclear result is safe: it either creates the account or says one exists.

On Unix, files that can hold the hash (database, side files, backups, saved sets) must be owner-only. Before opening or upgrading, under the lock, the command therefore requires an owner-only directory, database and existing side files, and changes no permissions. On Windows they inherit the folder's permissions, which the documentation must say.

## Durability contract for this slice

This is the first application-data write, so [ADR-004](ADR-004-durability.md) needs an answer. **Keep the current behaviour:** write-ahead log, `synchronous=FULL`, startup refuses a non-empty log, recovery only through `mediarr recover`.

It stays workable because the only write is in an offline command and the server still writes nothing. A crash of the running server therefore leaves no log to judge.

| Interrupted | Next start | Operator |
|---|---|---|
| Before the commit | May refuse (log not empty) | `inspect`, `recover`, run `admin create` again |
| After the commit, before the checkpoint | Refuses | The same; the command reports that the account exists |
| Recovery loses the commit (damaged log) | Starts without an account | Run `admin create` again |
| After success | Normal | Nothing |

The command must say plainly when it committed but could not empty the log.

Alternatives, still open: moving to a rollback journal (ADR-004, deferred), or automatic recovery (rejected in ADR-003). **This answer expires with the first write made by the running server**, including sessions: from then on a crash can need an operator, so the policy must be decided before the login slice.

## Backups, restore and reset

- Backups made after this slice, and saved recovery sets, contain password hashes. Sets are never deleted automatically.
- Restoring a backup from before the account leaves no account; create one again. Restoring a later one brings back that time's password. The login slice must make sure a restore does not revive sessions.
- There was **no reset, force or delete** option in this slice; an offline reset was added by [ADR-007](ADR-007-sign-in.md). The rest of this point records the original decision. A forgotten password has no supported fix until an offline reset command is designed. Never advise deleting or editing the database. That is acceptable only while there is no login to lock anyone out of.
- Anyone who can write the configuration directory can replace the account. The command adds no protection against them.

## Scope and verification

In scope: migration 2, the command, the libraries and documentation. No route, page, session, token or login.

| Checked on Windows | How |
|---|---|
| Name and password rules, cost, salts, key and UTF-16 handling | Unit tests |
| One account; no password in any file; crash points, failures, upgrade and restore | Tests on temporary directories |
| Piped input and arguments refused | Binary test |
| No echo, Ctrl+C, restored console mode, over-long and unusual input | `scripts/console_check.py`, which types into a hidden console |
| Cost on the development PC | About 40 to 55 ms after the last answer; peak working set 27.4 MiB; three runs of the release build |

**Untested:** Linux (terminal input, permissions), Docker, a person typing or pasting in Windows Terminal or an input method editor, Ctrl+Break or closing the window during a prompt, and low-end hardware. A signal that ends the process during a prompt on Unix can leave the terminal without echo; `reset` restores it.

## Later: login and sessions

To be scoped separately: password verification endpoint, rate limiting, session storage and expiry, cookie flags, CSRF and `Host`/origin checks, TLS guidance, logout and revocation, the durability policy above, and offline password reset.
