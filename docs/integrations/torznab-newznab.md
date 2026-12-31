# Torznab and Newznab

Contract notes for a read-only client. **Nothing here has been tried against a real service.** The parser ([ADR-012](../decisions/ADR-012-indexers-read-only.md)) is tested only with replies written for its tests. Only Torznab's namespace is read; Newznab compatibility is deferred.

## Sources, checked 31 December 2026

| Source | What it is | Standing |
|---|---|---|
| [Torznab specification 1.3](https://torznab.github.io/spec-1.3-draft/torznab/Specification-v1.3.html) | Community specification, marked draft, © 2017-2018 Taloth Saldono; no licence stated | Primary source here |
| [Newznab Web API 0.5](https://raw.githubusercontent.com/nZEDb/nZEDb/dev/docs/newznab_api_specification.txt), 2015-10-24 | A copy kept in the nZEDb project, naming newznab among its authors | Secondary. `newznab.com/documentation` returned 404, so no publisher copy was found |

Read for interface facts only. No text, example or schema is copied into Mediarr; fixtures are written from scratch.

## Operations a first slice would use

| Call | Purpose | Notes from the sources |
|---|---|---|
| `GET /api?t=caps` | Test a connection; learn limits, search modes and categories | XML `<caps>` with `limits max/default`, `searching`, `categories`. A key is not always needed |
| `GET /api?t=search&q=&cat=&offset=&limit=&extended=1&apikey=` | Manual text search | RSS 2.0 with `torznab:attr` or `newznab:attr` elements. `cat` is a comma-separated list, matched as "any"; unknown categories are ignored |

Not used: `get`, `details`, `register`, `user`, cart and comment calls, `tvsearch`, `movie` and other typed searches.

## Facts that shape the design

- The key travels **in the query string**, so it appears in any URL that is logged, and in clear over `http`.
- Download links, `enclosure` URLs and magnet links may carry the key or a personal passkey.
- Attributes such as `category` can repeat. Only `size` and `category` are required; seeders and the rest may be absent.
- Errors are XML: `<error code="…" description="…"/>`. The copy lists 100–102 (account), 200–203 (request), 300 (no item) and 900 (unknown).

## Unknown

- HTTP status used with an error body.
- How a rate or daily limit is reported; neither source defines a code or a header.
- Character encodings, namespaces and date formats seen in practice, and how far services differ from these documents.
- Terms of each indexer. The operator must be authorised to use what they configure.
