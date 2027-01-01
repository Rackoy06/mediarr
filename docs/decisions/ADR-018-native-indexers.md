# ADR-018: indexers inside Mediarr

Status: accepted. The owner wants Prowlarr's job done by Mediarr itself, not a connection to
Prowlarr (1 January 2027). GPT approved this first slice. A short-lived Prowlarr connection,
published the same day, was removed at the owner's request. Its `prowlarr.json` is left for the
owner to delete.

## What is built

The signed-in administrator adds an indexer by name, Torznab or Newznab address and API key.
It is kept only if it answers a capabilities request (`t=caps`). It can be tested, switched
off and removed. Editing one is still to be built; until then remove and add it. A search asks every indexer that
is on, four at a time, and shows what each found beside which of them failed. Only title,
indexer, size, seeders and age reach the browser. Nothing is grabbed or downloaded, and
nothing is polled.

## Boundaries

- A key is never returned or logged, and goes only to its own indexer's address. It travels
  in the query (`apikey=`), as the protocol requires.
- The list is `indexers.json` in the configuration directory, mode 0600, replaced whole. Keys
  are not encrypted there, and the file is not part of database backups.
- Plain `http` reaches private addresses only; `https` also reaches public ones. This
  computer, link-local, metadata and multicast addresses are refused. Each request resolves,
  checks and dials the address it checked, and follows no redirect, proxy or link.
- Connections are direct: no proxy or VPN routing is provided or carried over.
- A list that cannot be read, or holds an invalid, repeated or excess entry, is left as it is
  and refuses changes.
- At most 20 indexers, 100 results from each and 200 shown, 2 MiB a reply, 20 seconds a
  request and 45 seconds a search.

## Next

Indexers without such an address need a definition engine. The plan is to read Jackett's
definitions (GPL-2.0), downloaded by the installation at run time. Prowlarr/Indexers declares
no licence and is not used.
