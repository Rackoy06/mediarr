# Feature parity ledger

Tracks what works compared with the tools people use today. It starts from the summary in the [roadmap](ROADMAP.md#feature-parity-ledger-initial). **Nothing is implemented.**

## Status values

- **Planned:** in scope, with no accepted implementation
- **Partial:** some listed workflows are accepted, and the limitations are recorded
- **Supported:** the listed workflow is accepted, with test evidence for the stated reference version
- **Unsupported:** deliberately unavailable, with the reason recorded

Only the reviewer may accept a move to Partial or Supported, and the row must link to test evidence. "Owner reviewed" records the owner's own check and may lag behind.

## Ledger

Split a row into individual workflows when its phase starts. Reference versions are chosen then too.

| Capability | Reference | Version | Phase | Status | Evidence | Limitations and migration notes | Owner reviewed |
|---|---|---|---:|---|---|---|---|
| Core setup, permissions, modules and health | None | N/A | 1 | Planned | None | None recorded | No |
| Indexers | Prowlarr | Not chosen | 2 | Planned | None | Contracts unverified | No |
| Downloads and quality decisions | Radarr and Sonarr | Not chosen | 3 | Planned | None | qBittorrent contract unverified | No |
| Movies | Radarr | Not chosen | 4 | Planned | None | Metadata provider not chosen | No |
| Television | Sonarr | Not chosen | 4 | Planned | None | Metadata provider not chosen | No |
| Shoko libraries | Original Aniarr concept | N/A | 5 | Planned | None | Shoko contract unverified; observer only | No |
| Subtitles | Bazarr | Not chosen | 6 | Planned | None | Providers not chosen | No |
| Quality profile sync | Recyclarr | Not chosen | 7 | Planned | None | Definition licences unverified | No |
| Discovery and requests | Seerr | Not chosen | 8 | Planned | None | Plex and Jellyfin contracts unverified | No |
| Music | Lidarr | Not chosen | 9 | Planned | None | Metadata provider not chosen | No |
| Books | Readarr | Not chosen | 10 | Planned | None | Metadata provider not chosen | No |
| Migration and API compatibility | All of the above | Not chosen | 11 | Planned | None | Export formats unverified | No |
| Release reliability and performance | None | N/A | 12 | Planned | None | Targets unmeasured | No |
