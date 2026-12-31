# Performance baseline

Measurements of release builds on the development PC, newest first. They describe one Windows desktop that was not reserved for testing. They say nothing about a NAS, Docker, Linux, memory in a container, a cold boot or cached API reads.

## Current: 30 December 2026, after system details

### What was run

```powershell
pwsh -NoProfile -File scripts/baseline.ps1 -Binary <binary> -Starts 20 -IdleSeconds 900 -Requests 2000
```

| Item | Value |
|---|---|
| Version | `mediarr 0.0.0` |
| Source | Uncommitted (no Git repository). SHA-256 of the sorted per-file SHA-256 list of `crates/`, `frontend/src`, `frontend/public`, `frontend/index.html`, the lockfiles, `Cargo.toml` and `rust-toolchain.toml`: `c4e81474423907c91a6d55c5111f3c3f8f7e9ba3b7e625d8f7ae9c7232023571`. The files compared equal to the copy the binary was built from |
| Binary | SHA-256 `f8fafcc8c981047c8907965dd8453f2d64601fd4d962dbc08066d3cfb7cb50b8`, 3,880,960 bytes |
| Build | Locked release profile, Rust 1.101.0, `x86_64-pc-windows-msvc` |
| Machine | Intel Core i5-10400F (6 cores, 12 threads), 32 GB RAM, Windows 11 Home build 26300, "High performance" power plan, up 10.8 hours |
| Conditions | Defender real-time protection reported off; other security software not checked. Other programs were running. Host CPU load, read once each, was 32% before and 63% after |
| Data | A new database from `init` in a temporary directory: schema 2, no account, no `settings.json` |
| Server | Loopback, automatic port, sign-in off, no `MEDIARR_*` variables inherited. The temporary directory was removed |

### Results

| Measure | Samples | Result |
|---|---|---|
| Startup to first healthy response, first run | 1 | 155 ms |
| Startup, later runs | 19 | median 83 ms, range 76-110 ms |
| Idle CPU, 900 s after 5 s warm-up, no clients | 1 run | No CPU time registered by the process timer (reported 0%) |
| Idle working set / private memory, read at the end of the idle period | 1 | 10.1 MiB / 4.2 MiB |
| Peak working set, including the requests below | 1 | 10.1 MiB |
| `GET /api/v1/health`, sequential, one client, after the idle period | 2,000 | p50 0.22 ms, p95 0.30 ms, p99 0.44 ms |
| Release binary | | 3,880,960 bytes |

### How far to trust it

- This is one run on one machine; no spread between runs is known, and small differences mean nothing.
- Startup is timed by the script from process creation to a health response, after waiting for the log line. It includes that client's request. The first run also includes warm-up of the script's own HTTP client, and it is not a cold start: `init` had just run the same file.
- "0%" means less than the timer can show (steps of about 16 ms, so under roughly 0.002% of one CPU over 900 s), not that nothing ran.
- Memory is the Windows working set read at points in time, not Linux RSS or a container figure.
- Liveness does no work. It is not the representative cached, paginated read in the API budget, which does not exist yet. There was no concurrency.
- Against the [provisional budgets](PERFORMANCE.md), on this PC only: idle CPU (under 1% of one CPU), idle memory (under 100 MiB) and startup (under 3 s) were within target. The API and image budgets were not measured.

### Compared with the earlier run with a database

Only roughly comparable: same machine and script, but 5 starts, a 30 s idle sample and 500 requests, and much less code.

| Measure | Earlier | Now |
|---|---|---|
| Startup, later runs, median | 92 ms (4 runs) | 83 ms (19 runs) |
| Idle working set / private / peak | 9.8 / 4.1 / 9.9 MiB | 10.1 / 4.2 / 10.1 MiB |
| Liveness p50 / p95 / p99 | 0.19 / 0.30 / 0.62 ms | 0.22 / 0.30 / 0.44 ms |
| Release binary | 3,266,560 bytes | 3,880,960 bytes (+614,400; the parts were not measured separately) |

No change in speed is claimed from these differences.

**Not measured:** sign-in switched on (including password checking), concurrent load, cold start after reboot, Linux, containers or image size, a NAS, long soak, and web asset sizes for the current build.

## Earlier: first slice

A short run of the [first slice](decisions/ADR-001-foundation-slice.md) on the development PC, taken before the write stall limit was added and not repeated. It is not evidence that any [performance budget](PERFORMANCE.md) is met: there is no database, the idle sample is far shorter than 15 minutes, and this is not the low-end target hardware.

- **Date:** 30 December 2026. Source is uncommitted, because there is no Git repository.
- **Machine:** Intel Core i5-10400F (6 cores, 12 threads), 32 GB RAM, Windows 11 Home build 26300.
- **Build:** release profile, Rust 1.101.0, `x86_64-pc-windows-msvc`, default settings.
- **Command:** `pwsh -NoProfile -File scripts/baseline.ps1 -Binary <binary> -IdleSeconds 30`
- **Configuration:** empty temporary directory, loopback address, no clients during the idle sample.

| Measure | Result |
|---|---|
| Startup to first healthy response, first run | 110 ms |
| Startup, 19 later runs | median 55 ms, range 52–71 ms |
| Idle CPU, 30 s sample after 5 s warm-up | 0% (below the resolution of the process timer) |
| Idle working set / private memory | 8.5 MiB / 4 MiB |
| Peak working set, including 2,000 requests | 8.5 MiB |
| Liveness latency, 2,000 sequential requests on one connection | p50 0.22 ms, p95 0.32 ms, p99 0.5 ms |
| Release binary | 1,441,280 bytes |
| Web assets (gzip -9) | script 34,412 B (13,617), style 1,448 B (649), page 581 B (350), icon 248 B (202) |

The first run is not a controlled cold start: the file may already have been cached. Liveness is not the representative paginated read that the API budget describes.

**Not measured:** 15-minute idle sample, concurrent load, cold start after reboot, Linux, container memory or image size, and soak behaviour.

## Earlier: after adding the database

A second short run on the same machine and date, with an almost empty database (`-Starts 5 -IdleSeconds 30 -Requests 500`).

| Measure | Result |
|---|---|
| Startup, first run / 4 later runs | 159 ms / median 92 ms, range 91–105 ms |
| Idle CPU, 30 s | 0% |
| Idle working set / private memory / peak | 9.8 / 4.1 / 9.9 MiB |
| Liveness latency, 500 sequential requests | p50 0.19 ms, p95 0.3 ms, p99 0.62 ms |
| Release binary | 3,266,560 bytes (bundled SQLite) |
