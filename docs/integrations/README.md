# Integration contracts

**No external contract has been verified against a service.** [Torznab and Newznab](torznab-newznab.md) has notes from documents only, and synthetic fixtures for a parser. Do not write an adapter from memory or from this page. Endpoint names, fields and version support must come from official documentation or an approved, sanitised capture.

## Discovery references

Starting points for later research. They have not been verified against a running service, and nothing has been tested with either.

- Shoko: [using the API with Swagger](https://docs.shokoanime.com/api/use-the-api-with-swagger)
- qBittorrent: [WebUI API for qBittorrent 5.0](https://github.com/qbittorrent/qBittorrent/wiki/WebUI-API-%28qBittorrent-5.0%29)

## Shoko

Shoko is an observer-only integration. Mediarr must not write to its database, files, virtual file system or watched state.

Unknown:

- Supported server and API versions, and where the official schema is published
- Authentication method, and whether a read-only credential is available
- How to list series, groups, films, OVAs, specials and episodes, including paging
- Which identifiers are stable, and how AniDB links are represented
- How file associations, availability and multi-episode files are reported
- How to confirm that an import finished, and how to detect stale data
- Whether any read endpoint has side effects, such as starting a scan or refresh
- Whether change events exist, and how missed events are recovered

## qBittorrent

Mediarr must stay within its configured category and leave other applications' torrents alone.

Unknown:

- Supported application and Web API versions, and differences between them
- Authentication, session expiry and CSRF or host-header requirements
- What a successful, rejected or duplicate submission returns
- How to find a submission again after a timeout, for each supported torrent type and hash version
- Which states mean complete, seeding, stalled, missing files or error
- How categories, save paths and temporary paths interact
- How pausing, removing a torrent and deleting its data are kept separate
- How incremental queue updates recover after a missed response

## Other services

| Service | Must be checked first | Needed in |
|---|---|---|
| [Torznab and Newznab](torznab-newznab.md) | Real-world variations, limit reporting, a publisher's Newznab copy | Phase 2 |
| Prowlarr | API version, search behaviour, credentials and limits | Phase 2 |
| Movie and TV metadata | Provider choice, terms, attribution, caching, artwork rights and limits | Phase 4 |
| Subtitle providers | Terms, authentication, limits and permitted use | Phase 6 |
| Quality definitions | Source, format and redistribution licence | Phase 7 |
| Plex and Jellyfin | Authentication, availability and activity contracts | Phase 8 |
| Music metadata | Provider choice, terms and edition model | Phase 9 |
| Book metadata | Provider availability, terms and edition model | Phase 10 |

## Verifying a contract

Before writing an adapter, add a page for that service containing:

1. Links to the official sources, the date checked and exact versions covered
2. Authentication, paging, limits, errors and side effects of every operation used
3. Behaviour for timeouts, stale data and uncertain outcomes
4. Terms, attribution and data licence
5. Remaining unknowns and unsupported operations

## Fixtures

- Prefer synthetic fixtures based on the official schema, and label them as synthetic.
- Captures from a real service need owner permission. Remove credentials, hostnames, paths, user details and private titles before saving them.
- Record each fixture's source, service version and date.
- Include malformed, partial, empty, unauthorised, rate-limited, stale and timed-out responses.
- A passing synthetic fixture does not prove compatibility with the real service.
