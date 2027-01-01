# ADR-021: The library

1 January 2027. The owner asked for what they already have to be shown as available, and for
downloaded and still-wanted titles to be told apart. GPT approved this first stage.

## Decision

Migration 3 adds `library_titles` and `library_units` (a film, a season or an episode), keyed
by kind and TMDB number. An existing database is backed up in `backups/` before the upgrade;
an older Mediarr cannot then open it.

A title gets there by being added, marked "I already have this", or downloaded from its page.
Adding one searches for nothing and downloads nothing. A download notes the torrent's hash and
the qBittorrent address against that unit.

qBittorrent is only read. A listed torrent shows its progress; once seen complete, that is
written down. Where qBittorrent cannot be reached or no longer lists an unfinished one, it
shows as "Sent, not seen": never as missing, and nothing is fetched again. "Have" (the owner's
word) and "downloaded" (qBittorrent's) are stored apart, and neither means files were checked.

## Later

- Automatic downloading to a quality profile, off by default: its own review first.
- Matching files already on disk from a read-only mount: its own file-safety review first.
