# HTTP API

The draft contract is [openapi.json](../crates/mediarr-app/openapi.json) (OpenAPI 3.1). It has passed an OpenAPI 3.1 validator by hand, last on 31 December 2026 with the test search; do not generate clients from it yet ([limits](decisions/ADR-010-api-contract.md)). This page is a summary. Nothing is released, so anything here may still change.

## Rules

- `GET /api/v1/health` is the only route in a default start. It reports that the process is running and nothing else.
- All other routes exist only with `MEDIARR_DEV_SIGNIN=1`, for development on the same computer ([ADR-007](decisions/ADR-007-sign-in.md)). Without it they are `404`.
- Those routes require `Host: mediarr.localhost:<port>`. Every request that changes something also requires the matching `Origin` and `X-Mediarr-Request: 1`. There is no CORS.
- The session is a cookie set by signing in. It ends on sign-out, after 30 minutes unused, after 12 hours, and when the server stops.
- Errors are `{"error":{"code":"…","message":"…"}}`. Use the code; messages may be reworded.

## Routes

| Route | Methods | Session | Purpose |
|---|---|---|---|
| `/api/v1/health` | GET | No | Liveness |
| `/api/v1/session` | POST | No | Sign in |
| `/api/v1/session` | GET, DELETE | Yes | Signed-in account, sign out |
| `/api/v1/modules` | GET | Yes | Planned module catalog |
| `/api/v1/setup` | GET | Yes | Settings as read at start |
| `/api/v1/system` | GET | Yes | Version, running time, schema version |
| `/api/v1/diagnostics/database-check` | GET, POST | Yes | State of, or start, the database check |
| `/api/v1/diagnostics/database-check/{id}` | DELETE | Yes | Ask that check to stop |

No route writes to the database, the settings or any file of yours. Signing in creates a session in memory only.

## Keeping it true

The document is generated from the route types, in test builds only ([ADR-010](decisions/ADR-010-api-contract.md)). `cargo test` fails if the committed file is out of date, if the source gains a path it lacks, if a documented path accepts different methods, or if a live reply does not match its documented shape. Ordinary tests never change the file. To update it, **work in a disposable copy of the source, not the project folder**: run `cargo test -p mediarr-app regenerate_openapi_document -- --ignored`, review the difference and copy the file back. It refuses a target that is a link or not a file, and replaces the file instead of writing into it, so another hard link to it is not changed.

## Development test search

`POST /api/v1/indexers/search` exists only when a development test server is switched on and the `indexers` module is enabled ([ADR-014](decisions/ADR-014-development-search.md)); otherwise it is 404. It takes `{"query": "..."}` and answers with titles, dates, sizes (bytes as text) and seeder counts, never links. Errors: `search_busy` (409), `search_waiting` (429, with `Retry-After`), `search_unreachable` and `search_failed` (502), `search_timed_out` (504). Module status `test_fixture` marks the stand-in in `/api/v1/modules` and `/api/v1/setup`.
