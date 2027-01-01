# ADR-018: search through the owner's Prowlarr

Status: accepted, design and change. The owner chose it (1 January 2027); GPT approved the design with the
boundaries below. It lifts, for the owner's own Prowlarr only, the earlier block on real
provider keys.

## What is built

The signed-in administrator enters Prowlarr's address and API key. Mediarr asks
`/api/v1/system/status` and saves both only if Prowlarr answers. A search asks
`/api/v1/search?type=search&limit=100` with the key in `X-Api-Key`. The browser gets title,
indexer, size, seeders and age. No link from a reply is passed on, and nothing is grabbed or
downloaded. Connecting Prowlarr is what switches search on; no module setting is needed.

## Boundaries

- The key is never returned or logged. It is required every time the connection is saved, so a
  saved key is never sent to a new address.
- It is kept in `prowlarr.json` in the configuration directory, mode 0600, replaced whole. It
  is not encrypted there, and not part of database backups.
- Plain `http` reaches private addresses only: RFC 1918, 100.64.0.0/10 and IPv6 unique-local.
  `https` also reaches public ones. This computer, link-local, metadata and multicast
  addresses are refused. Every request resolves, checks and dials the address it checked, and
  follows no redirect or proxy.
- One request at a time, 45 seconds at most, 8 MiB of reply and 200 results shown.

## Limits

- Over a home network the key crosses in clear text twice: browser to Mediarr when saved, and
  Mediarr to an `http` Prowlarr on every request.
- Tested against a stand-in server, following
  [Prowlarr's API description](https://github.com/Prowlarr/Prowlarr/blob/develop/src/Prowlarr.Api.V1/openapi.json).
