# ADR-001: One crate and a minimal runnable foundation

- Status: accepted by GPT (architectural lead); implemented, awaiting review
- Date: 2026-12-30

## Context

[ARCHITECTURE.md](../ARCHITECTURE.md) suggests a workspace of 14 crates but says not to create empty ones. The [roadmap](../ROADMAP.md) asks for a small runnable program before any database, authentication or media feature. Mediarr has no code yet.

## Decision

Start with one application crate. HTTP code lives in its own internal module so it can become a crate later. Split out a crate when it has substantive independent behaviour.

The first slice contains:

- **Interface:** a Svelte and TypeScript page, compiled and embedded in the Rust binary.
- **Liveness:** one versioned endpoint under `/api/v1` that returns minimal data.
- **API errors:** unknown API routes and unsupported methods return JSON errors, never the web page.
- **Configuration directory:** the user must name an existing directory. Startup fails with a clear error if it is missing or unusable. Mediarr does not create it. [ADR-002](ADR-002-sqlite-storage.md) later added the database inside it.
- **Network:** native runs listen on loopback port 8967 by default (changed from 8787 by the owner). An occupied address is an error, with no fallback. Port 0 in `MEDIARR_BIND`, or an omitted Docker host port, is the opt-in for automatic assignment, so the operating system or Docker allocates the port without any scan by Mediarr.
- **Container address:** The container needs an explicit wider bind address to be reachable through its published port.
- **Shutdown:** Mediarr stops accepting connections and finishes in-flight requests within a time limit.
- **Container:** a multi-stage build whose final image runs as a non-root user and contains no Node or compiler.

The slice excludes the database, authentication, modules, jobs, media scanning, provider calls and downloads.

### Build location

The working folder is under OneDrive, where syncing could lock files or upload build output. `scripts/check.ps1` therefore copies the source into a new directory under a scratch location outside OneDrive on every run and builds there. This keeps Cargo output and `node_modules` out of the synced folder. The script deletes nothing and rejects links and reparse points. The working folder remains the source of truth, and lockfiles are copied back only with `-UpdateLocks`.

### Connection handling

The server drives Hyper directly instead of using `axum::serve`, which offers no header timeout, connection cap or shutdown deadline. Limits are 256 connections, 15 seconds to receive a request head, 32 KiB of head buffer, 30 seconds for a response write without progress and 5 seconds to drain on shutdown. The server speaks HTTP/1.1 only and expects any TLS to be added in front of it.

Each socket write is capped at 64 KiB. On Windows, a single send of any size is otherwise accepted into kernel memory (observed with 32 MiB), so a stalled reader never causes a pending write. The stall limit restarts whenever bytes are accepted and does not apply while nothing is being written, so idle keep-alive connections are unaffected.

## Alternatives

- **Create all 14 crates now:** rejected because it fixes boundaries before any behaviour exists.
- **Start with separate app and API crates:** deferred because an internal module gives enough separation for one endpoint.
- **Move only Cargo output with `CARGO_TARGET_DIR`:** rejected because `node_modules` would stay under OneDrive.
- **Create a missing configuration directory:** rejected because a mistyped path or missing mount would look like a new installation.

## Consequences

- One crate does not enforce internal boundaries at compile time, so reviews must check them.
- Path validation alone does not prove that the directory is writable; opening the database now does.
- Each run installs `node_modules` again, and old run directories accumulate until removed by hand.
- The connection loop is our code to maintain and test.
- Moving a module into its own crate later will cause some code movement.
