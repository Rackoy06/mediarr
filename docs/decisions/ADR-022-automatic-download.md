# ADR-022: Downloading without being asked

- Status: accepted by GPT, on condition that the isolated real-qBittorrent check passes
- Date: 1 January 2027

## Decision

The owner asked for a release to be downloaded when one meets the quality wanted. This is the
first thing Mediarr does to another program unprompted, so it is off twice over: one switch
for everything and one per title, both off. An administrator's request is the only way to
turn either on, and the title's page says first what switching it on will do.

**Rules** (one set for all titles): picture height among those ticked (1080p and 720p to
start), at most 15 GiB a film and 4 GiB an episode, at least 3 seeds. A release is taken
only when its name is read with certainty: the exact title and year, or title and one
`SxxEyy`, in the category of its kind. Cam, telesync, screener and similar copies are
refused before anything is ranked. Packs, several episodes in one, absolute or other anime
numbering and anything undated are left for a person. Best picture first, then most seeds.

**What is due.** A film after its release day. A show's episodes that air on or after the day
it was switched on, in its latest two seasons, the day after they air. Only what is wanted:
nothing had, marked as had, or already sent. Nothing is upgraded, removed or recategorised.

**How it sends.** One pass at a time, every 15 minutes: at most 10 searches, each unit at most
every 6 hours, at most 10 downloads in any 24 hours. A failed search ends the pass. Before a
send it takes the same hold as a download by hand, looks again at both switches, the rules
and whether the unit is still wanted, and reserves the unit in the database in one
transaction with the day's count. Switching off stops every send not yet past that point.

**Where it can be stopped.** The switches, rules and wanted state are read when the unit is
reserved, and once more (with "I have it") just before the torrent is handed to qBittorrent,
after signing in.
A send past that second look finishes.

**Never twice.** A reservation is given back only where nothing can have left Mediarr (no
release fetched, qBittorrent not reached or answering that it would not, or switched off
before it left). Anything else, including a crash midway, leaves the unit taken for good, and
it is never retried by itself. Downloads by hand are held to the same claim: while the linked
torrent is in qBittorrent, or was sent and never seen there, another release of that film,
season or episode is refused. One that was seen and has since been removed gives way.
Removing a title from the library keeps that link. A link made at a different qBittorrent
address is also kept and refuses another release, because that one cannot be asked.

**Restarts and restores.** Being switched on over every title is also held in memory only.
After any restart, which covers an update and a restored backup of any age, nothing is sent
until the administrator switches it on again; the page says why. A restored database cannot
remember what was sent after it was copied, so the page asks for a look in qBittorrent first.

## Limits

- Every update switches automatic downloading off until it is switched on again.
- After a restore, switching on again can send a different release of something sent since
  the copy. qBittorrent ignores the same torrent, but not a different release of it.
- A unit held by a send of unknown outcome cannot be downloaded again through Mediarr. Add
  it in qBittorrent directly if it never appears.
- Releases are judged by their names; files are not checked.

## Schema

Migration 4 adds `auto_state`, `auto_titles`, `auto_searches` and `auto_grabs`. The database
is backed up first; earlier versions cannot open it afterwards.
