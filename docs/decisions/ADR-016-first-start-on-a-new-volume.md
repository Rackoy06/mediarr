# ADR-016: the container's first start and user

Status: accepted by the owner and, for this design, by GPT (31 December 2026); the finished
change awaits review. It replaces the earlier marker-file rule, which worked only with a new
named volume and was used for one private build.

## Why

The owner wants Mediarr to be set up like the other containers in their stack: one compose
block with `PUID`, `PGID` and a `./configs/mediarr` folder, no commands to type, no registry
token. ADR-002 and ADR-008 forbid making a database just because none is found, since a wrong
or missing mount would look like a new installation. The owner has accepted that risk for an
**empty** mounted folder in the container.

## Making the database

The image's default argument is `--initialize-new-volume`; any command given to the container
replaces it. With it, and in the same way with `init` in the image, a database is made only when:

- the configuration directory is `/config`, a mount point that is not `tmpfs`, `ramfs` or
  `overlay`;
- it holds nothing at all;
- and this start is the one that creates the lock file, and finds nothing else while holding it.

A lock file left behind is never a first start, so a database lost later is refused and not
made again. With a database present the ordinary checks open it. Anything else is refused and left as it
is. No database is made while running as root. A native installation is unaffected: nothing here
applies without the image's `/etc/mediarr-container` file, which no container setting can
override.

## User

The image starts as root and, before any command that reads configuration or the database,
runs itself again as `PUID`:`PGID` (65532 when unset; 0 is refused). The new process checks
that all its user and group IDs are those, that it has no other groups and no capabilities,
and stops otherwise. The image has no setuid or setgid file.

As root it changes one thing: a new, **empty** `/config` still owned by root gets that owner
and mode 0700. It is opened once without following links, locked, and inspected and changed
only through that handle. An empty folder of another user is refused and left alone, and so
is one whose mode cannot be set. It never changes the owner of a file. An existing database
under another user is refused with the IDs to use. Changing them is a deliberate offline step
([how](../DATABASE.md#changing-puid-or-pgid)).

Started with `user:`, the container changes no ownership, and a `PUID` or `PGID` that
differs from it is refused. With capabilities dropped, a root start needs `CHOWN`, `SETUID`
and `SETGID`.

## What it cannot detect

A wrong, renamed or emptied folder is a new installation. Docker creates a missing host
folder, so a mistyped path starts a fresh Mediarr without an error.

## Limits

- Of two containers started on one empty folder with different IDs, the first takes it and the
  other is refused.
- A first start that is interrupted after creating the lock file is refused from then on. Look
  for a database that should be there before doing anything; for a new installation, use a new,
  empty folder. Do not delete `mediarr.lock` to get past the refusal without that check.
- The database is published by a hard link and the temporary name removed afterwards. A crash
  between the two leaves a file with two names, which every start refuses
  ([recovery](../DATABASE.md#a-database-with-two-names)).
