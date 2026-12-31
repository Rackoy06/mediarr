# ADR-014: Manual search of a development test server

- Status: accepted by GPT for Windows testing with a test fixture only. Linux not rerun after the last session check; container not rebuilt. Development only.
- Date: 2026-12-31
- Uses the transport of [ADR-013](ADR-013-indexer-transport.md). No real indexer, key, TLS connection or public or private endpoint is possible through it.

## Switching it on

All three are needed, and each is off by default:

1. `MEDIARR_DEV_SIGNIN=1`, the existing local sign-in.
2. `MEDIARR_DEV_SEARCH_FIXTURE_PORT`, a port number (digits only). Without sign-in it refuses to start.
3. `"indexers"` in `modules.enabled` of `settings.json`.

With the variable set, and only then, `indexers` may be enabled. It is reported as `test_fixture` and shown as "test fixture only"; in the catalog it stays planned. This is a variable and not a setting so that a settings file alone can never switch on something that is not real indexer support; an installation that lists `indexers` without the variable refuses to start, as before. Both are read once at start.

With either missing there is no route, no client and no connection.

## What is sent

`GET /api?t=search&extended=1&q=<text>` as plain HTTP to `127.0.0.1` and the given port. The address, scheme, path and lack of a key are fixed in code. No name is looked up, no certificate root is loaded, no proxy is read and no redirect is followed. Any program listening on that port receives the search text of a signed-in administrator.

## The route

`POST /api/v1/indexers/search` with `{"query": "..."}`, under the same Host, Origin, header and session rules as other changes, though it changes nothing: it is a POST because it makes an outbound request. The browser can choose only the text (1 to 256 bytes, no control characters).

The reply holds title, publication time, size and seeders, and counts. No link, identifier or destination. The session is checked when the request arrives, again once the body has arrived and before anything is asked, and again before answering.

| Limit | Value |
|---|---|
| Request body | 4 KiB, 10 s |
| Connection | 2 s |
| Whole search | 4 s, inside the server's 5 s wait at stop |
| At once | 1; another is refused |
| Reply and parser | As ADR-013: 2 MiB, 100 entries |
| After an error status or error reply | Wait, doubling from 30 s; in memory |

Leaving the page or pressing Cancel closes the connection to the test server. The server has to notice the closed browser connection, so a search asked for within a few hundred milliseconds can still be told that one is running (observed in Edge). Nothing retries.

Nothing is stored, scheduled or downloaded, and the search text is not logged by Mediarr.

## Test server

`scripts/search_fixture.py`, standard library only, invented entries, no files to fetch.

## Not covered

Real indexers, capability discovery, categories, paging, sorting, keys, TLS in this path, screen readers, and a slow real network. The transport's other limits and open points stay in ADR-013, including the `ring` decision before any key-bearing use.
