# Test plan

Covers the [first runnable slice](decisions/ADR-001-foundation-slice.md). Results and skipped checks are recorded in [STATUS.md](STATUS.md).

## Required behaviour

| Area | Checks |
|---|---|
| Liveness | Returns success, JSON and only the documented fields |
| API errors | An unknown path, the bare API root and an unsupported method return a JSON error, including when the client asks for HTML |
| Web interface | The root page and its assets load from the binary with correct types and cache headers |
| Fallback | A page route returns the interface; a missing asset returns 404 rather than HTML |
| Asset paths | Encoded and plain traversal attempts expose nothing |
| Valid configuration | An existing temporary directory works, including one with spaces or non-ASCII characters |
| Invalid configuration | An unset, missing, non-directory or unreadable path fails with a non-zero exit and clear message |
| No writes | The configuration directory's contents are identical before and after a run |
| Network | The default address is loopback; an invalid or occupied address fails clearly |
| Stalled clients | A reader that stops loses its slot and others are served; a slow steady reader and idle keep-alive are not cut off |
| Ports | Default is loopback 8967; an occupied explicit port fails without fallback; port 0 yields a reported working port; Docker and development files match |
| Database | Only `init` creates it; damaged, foreign, newer and unsupported files are rejected byte for byte; non-empty logs refused; inspection changes nothing; recovery saves originals first and fails closed; upgrade with restorable backup; failed backup and migration; second process refused |
| First administrator | Name and password rules at their limits; Argon2id cost and fresh salts; one account only; bounded and UTF-16 input; no password in any file; insert, full-database, commit and checkpoint failures; every crash point; upgrade backup and restore. Windows console: `python -I scripts/console_check.py <binary>` |
| Password blocklist file | Whole-line, case-sensitive NFC matching; line endings; byte, line and count limits; bad line after a match; absent, unreadable, linked and non-file; refusal before any account write; nothing from the file or password in messages |
| Password reset | Only the hash changes; old refused and new accepted; cancellation, wrong confirmation, listed password, no account, non-admin, extra account, older database, rollback-mode copy and running server change nothing; no terminal; failed, uncertain and uncheckpointed writes; damaged log restores the old password |
| Development sign-in | Opt-in values, address and port; either address taken; account, hash form and list at startup; `Host`, `Origin`, header, fetch metadata and content type; cookie attributes and malformed cookies; expiry, cap, sign-out, restart; backoff, one verification held until the session is issued, body limits; uniform failures including listed and unusable-list cases; no database write or secret in the log |
| Sign-in page | Each answer of the session routes, focus, no repeated submission, escaped text, nothing stored; `node scripts/browser_check.mjs <binary>` in installed browsers |
| Module catalog | IDs unique and unchanged; every module reported as planned and unavailable; `modules` runs without configuration or a database and writes nothing |
| Shutdown | An idle server exits cleanly, an in-flight request finishes and a stuck request cannot block exit indefinitely |
| Interface quality | Type checks pass; loading and failure states work; the page is usable by keyboard and has suitable labels |

Unreadable-directory and Unix signal tests need Linux. Record them as skipped on Windows rather than passed. Native Windows shutdown needs its own check.

## Commands

```text
pwsh -File scripts/check.ps1 -Scratch <directory outside OneDrive>
pwsh -File scripts/check.tests.ps1
python scripts/smoke.py <release binary>
python -B scripts/shutdown_check.py <release binary>   # Windows: stop during a database check
pwsh -File scripts/baseline.ps1 -Binary <release binary>
```

`check.ps1` copies the source to a new scratch directory, then runs `npm ci`, type check, lint, format check, web tests and the web build, followed by `cargo fmt`, `clippy`, tests and a release build, all locked.

## Container checks

These need Linux and Docker: see [Linux testing](LINUX_TESTING.md). `scripts/container_smoke.sh` runs them.

- Build from pinned base images and lockfiles.
- Run as non-root with a disposable configuration mount, no media mounts and a read-only root file system.
- Reach the page and liveness endpoint through the published port.
- Confirm that the image contains no Node, npm, Cargo or Rust compiler.
- Stop the container and confirm a clean exit before the forced-stop deadline.
- Confirm that a missing or unreadable configuration mount fails clearly.

They passed on 31 December 2026 on Debian with Docker 26.1.5. Rerun them when the Dockerfile, startup, storage or shutdown changes.

## Release baseline

Follow [PERFORMANCE.md](PERFORMANCE.md) and use the release build. Results so far are short runs with an almost empty database and cannot show that any target is met.

| Measure | Method |
|---|---|
| Startup | Time from process start to the first successful liveness response; at least 20 runs, with cold and warm runs reported separately |
| Idle CPU | 15-minute average after warm-up with no clients, as a share of one logical CPU and of the whole host |
| Memory | Resident memory after warm-up and peak during the run |
| Liveness latency | p50, p95 and p99 with stated concurrency and sample count |
| Size | Release binary, compressed web assets, and compressed and uncompressed image |

Record the date, source state, toolchain, build profile, operating system, CPU, memory, storage and configuration. Report medians and spread. Results from this PC do not predict performance on the owner's NAS, which must not be tested without permission.
