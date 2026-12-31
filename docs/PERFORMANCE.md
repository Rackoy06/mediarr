# Mediarr — Performance, diagnostics and engineering budgets

Status: proposed engineering targets. These are not benchmark results or promises. Record hardware, OS, enabled modules, data size, build/profile and measurement methodology before making comparisons.

## 1. Baseline and philosophy

Mediarr should minimize duplication and resource usage without losing correctness, security, resilience or code clarity. One Rust process and embedded frontend are means, not proof of efficiency. Keep low-end hardware first class: owner's current TrueNAS SCALE system (AMD A6-6400K, 2 cores/2 threads, 16 GB RAM, HDD media storage) is a valuable eventual reference, but never benchmark or stress its live media/configs without permission. Prefer isolated fixture data/test deployment. Also test modern amd64/arm64 and HDD vs SSD, where available.

Measure fresh core install (no integrations), movie/TV only, user's likely video stack (movies/TV, Shoko, indexers, subtitles, profile sync, requests), and all modules with synthetic medium/large libraries. Establish baseline from first runnable foundation, then adjust budgets openly with evidence.

## 2. Provisional budgets and definitions

| Metric | Initial target | Measurement conditions |
|---|---|---|
| Core idle CPU | Under 1% of one logical CPU average | Warm process, idle UI/no clients, 15-minute sample, no work due; report host-normalized too |
| Core idle memory | Under 100 MiB RSS | Released build, DB created, health/essential runtime active, no library or optional modules |
| Video configuration idle | Establish measured budget after baseline | Shoko/indexers/download adapters simulated or enabled with no due heavy work; show actual RSS and container stats |
| Core startup | Under 3 s to readiness | Warm/cold separately, small healthy DB, no external-provider blocking |
| Local cached API | p95 under 50 ms | Representative paginated read, warmed cache, specified concurrency/hardware, no network provider fetch |
| Growth | Bounded after warm-up | Task cycles, UI users, finite caches/retention, multiple-hour/-day soak |
| Docker image | Minimize runtime image; quantify compressed/uncompressed | No compiler, Node or redundant runtimes, compare same architecture |

Target pressure tests: 1k / 10k / 100k media entries plus representative episode/track/edition/file counts, with mixed and single-media types. Include imports/scans, profile scoring, search parsing, startup/migrations, API concurrency, request queue, provider outages, deduplication, scheduler load, throughput, latency percentiles (p50/p95/p99), disk I/O, CPU seconds, peak memory and recovery. Include disabled versus enabled component deltas. Record actual results even when targets fail; tune only with profiling. No hard arbitrary resource thresholds for every hardware.

## 3. Low-cost runtime strategies

* Use one centrally scheduled job system with bounded queues, worker permits and fair per-provider/library scheduling; avoid spawning one persistent loop per item.
* Shared HTTP clients with sensible pool/timeout limits, provider-specific rate limit and backoff. Coalesce identical requests and scheduled feed results where safe; separate cache by auth scope/locale/source. Negative-cache confirmed no-result briefly, not outages.
* Cache only bounded entries/bytes and expire evictable data; persistent metadata and artwork have disk limits and garbage collection that does not touch user files. Stream large data, batch writes, index real hot queries, page and project narrow DB results.
* Separate blocking filesystem/hash/inspection work from async executor; cap blocking workers. Incremental scans with reconciliation and missed-event fallback, not trusting mtimes alone. Where supported use file events with bounded queues, debounce bursts and fall back to periodic bounded scan.
* Prefer efficient parse/match algorithms, avoid needless clones/allocations and repeated serialization. Profile before tuning allocator, compiler flags, LTO or codegen. Benchmark size vs throughput and build times, keep debug tooling possible.
* Embedded static frontend, lazy route loading, virtualized lists, pagination, browser-side rendering, optimized artwork/cache and bounded SSE. No Node runtime in production.
* Avoid long locks/transactions and unbounded DB queues. Use short transactions, bounded pool, batch/coalesce. Limit heavy sync/scan and avoid piling work after restarts.
* Disabled modules have no jobs/polls/init except minimal manifest/config and shared requirements. Show disabled delta in testing.
* Prefer graceful cancellation/recovery over forced kill or dropping correctness. Respect provider constraints, path safety and data integrity even during pressure.

## 4. Resource profiles

Proposed defaults, adjustable and validated by benchmark:

| Profile | General background job permits | Indexer request permits | Native scan permits |
|---|---:|---:|---:|
| Low resource | 1 | 2 | 1 |
| Balanced | 3 | 5 | 2 |
| High throughput | 8 | 15 | 4 |

These are distinct nested/shared resource budgets, not permission to multiply each task by each limit. Global and per-provider constraints apply together; reserve bounded capacity for health and interactive actions, define scheduling priority/fairness. Start conservative based on cgroup CPU/memory limits rather than host core count alone. Expose explicit caps for parallel searches, ingest/hash/scan, API concurrency, DB connections, cache, metadata/artwork jobs, polling intervals, timeouts, histories and log rotation. Label defaults tentative.

Optional adaptive mode responds to observed app/container CPU, memory pressure, queue depth and disk availability/I/O (when trustworthy). Defer/slow low-priority artwork, scans and noncritical refresh first, maintain correctness/health/reconciliation and avoid starvation, use hysteresis and cooldown. Optional read-only Plex activity can defer intensive work without ever manipulating playback. Do not schedule based on unknowable host metrics or assume access to Docker socket/privileged host metrics. User can override adaptive decisions, see reason and resume urgent work.

## 5. System & Performance dashboard

Admin-only, lightweight, with live snapshot and optional limited history:
* App process CPU (scope/unit clearly labeled), RSS/current and peak, container cgroup usage/limits where readable, available disk/free space and I/O when support exists. Distinguish process, container, and host measurements; label unavailable data rather than estimate as exact.
* App version, uptime, enabled modules, DB size/schema, last backup/integrity check, disk mount/provider health.
* Task counts by queued/running/deferred/failed, duration, next schedule, last error, throughput and reasons for resource throttling. Per-module instrumentation attributes wall time/job counts/activity; CPU/RSS is process-level unless actually profiled. Do not invent precise per-module memory/CPU breakdown.
* API latency histograms and failure rates by bounded route groups, provider latency/429/error counts, cache size/hit/miss, DB contention and slow-query aggregates with redaction.
* Trend charts and diagnostic export (no tokens, cookies, credentials, request bodies, external URLs with secrets, private titles/paths unless explicitly included in preview). Redacted export is the default; admin chooses sensitivity.
* Admin controls for profile/limits, sampling, retention, disable detailed collection. Proposed default 30s low-overhead sample, 24h bounded raw history and coarser configurable retention; measure overhead and cap disk. Low-cardinality labels only; never label metrics by title, URI, raw user ID or full path. Use bounded histograms/sampling; telemetry never transmitted automatically.

**Implemented so far:** for a signed-in administrator, `GET /api/v1/system` gives the build version, whole seconds since the process started (monotonic clock, so time a computer was suspended may not count) and the database schema version read at start. All are held in memory: a request reads no file, database or operating system counter, and nothing is sampled, kept or sent. Everything else in this section is not built.

## 6. Repeatable tests

Maintain documented benchmark commands and fixture generator with fixed seed and counts; no real media or secrets, simulate provider delay/errors/429/unknown outcomes. Use release builds and fixed toolchain/lockfiles. Benchmark fresh vs warmed cache separately; record exact commit, build and enabled modules, CPU/cgroup limits, OS/architecture, RAM/allocator, storage and fixture seed. Include sample count, median and dispersion. Avoid comparing different workloads or absolute CPU denominators.

Rust microbenchmarks (Criterion or appropriate harness): release parsing, scoring, matching/pack coverage, scheduler queue and core state transitions. Macrobenchmarks: setup/startup, API and DB query plans, scan/import fixtures and jobs, mixed concurrency, large library startup/reconciliation. Long-run: memory plateau, cancellation/deactivation, outage/recovery, logs/history/cache growth and DB size. Frontend: initial bundle/chunks, time to usable home/library page, scroll and request responsiveness on low-end browser. Image sizes compressed/uncompressed plus runtime contents. Test workload repeatability and observer effect.

## 7. Regression policy and release evidence

CI formatting/lint/unit/contract/e2e and deterministic performance checks. Cheap smoke budgets on regular PRs; run noisier benchmarks on dedicated or comparable runner, report deltas vs accepted baseline. Initially warn/re-run for >10% sustained regression in comparable latency/CPU/memory/size metrics; set metric-specific thresholds only after observing variance. Block a confirmed material regression unless owner approves a documented correctness/security/feature tradeoff or budget revision; never game tests by changing work. Separate security/correctness failures (always block) from performance noise.

Before any release label, publish benchmark matrix with dates, versions, configs, hardware and limitations. Compare against predecessor tools only with equivalent libraries, features and workload, same platform and definitions; do not compare a disabled core to five fully active services. Report median and peaks, failures and reproducibility notes. Include power/resource and reliability evidence when available. No claim of being fastest until proven; a low footprint that corrupts or loses data is failure.

BlooD evaluation later follows this same methodology with fixtures, feature equivalence, security/correctness, toolchain/maintenance, integration and deployment checks; preserve Rust if measured improvements do not justify migration.
