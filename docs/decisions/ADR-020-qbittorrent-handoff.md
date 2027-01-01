# ADR-020: Handing a chosen release to qBittorrent

1 January 2027. The owner confirmed that Mediarr may add real torrents on an explicit Download
and confirm. Design criteria set by GPT.

## Decision

The administrator connects their own qBittorrent (address, user name, password and optionally
an existing category each for films, shows and anime; the title chosen decides which, and without one the release's Newznab categories do), saved in `qbittorrent.json`, readable by its owner only, after a sign-in
and a Web API version check. The session cookie is used for one action and not kept.

A search keeps each torrent's link on the server under a random id, usable only by the same
session, for 30 minutes, and void once either connection changes. Only a magnet link or the
configured Prowlarr's own `/{indexer}/download` route is used; a redirect is accepted only to a
magnet. The magnet or `.torrent` is rebuilt from its hash, name and trackers, or from its
trackers and untouched `info`, so that web seeds, peers and file addresses do not reach
qBittorrent. Version 2 and hybrid torrents, links in files and unsafe file names are refused.

One grab runs at a time, to its end even if the browser leaves; another is refused, not
queued, and the qBittorrent connection cannot be changed meanwhile. qBittorrent is asked for
the hash first, and the category is checked again. The intent is written to `downloads.json`
before the add; success is reported only once qBittorrent lists the torrent. Where a sent
torrent is not seen, the note stays, across restarts too, and that torrent is only looked for
from then on. A clear refusal removes the note. Notes never seen are never pushed out. Nothing
is retried. Mediarr changes, removes, pauses and
imports nothing, and does not touch qBittorrent's settings, paths or network.

## Not done

Usenet clients, version 2 torrents, progress or history in Mediarr, importing, and any
automatic download. A torrent that qBittorrent never received but that could not be told apart
from one it did must be added in qBittorrent by hand.

The image workflow sends a made-up torrent and magnet to a real qBittorrent on a network with no
way out, with a stand-in for Prowlarr, before the image is pushed anywhere.

Owner decision, 1 January 2027: no confirmation step; pressing Download sends the release, and it can be removed in qBittorrent.
