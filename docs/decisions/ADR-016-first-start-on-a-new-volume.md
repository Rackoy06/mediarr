# ADR-016: making the database on the first start of a container

Status: accepted after independent review for a private, disposable status-page trial with Dockge
(31 December 2026). Not accepted for real data or a public image.

## Why

A first installation needed a folder, an ownership change and a separate `init` command.
The owner asked for it to work like an ordinary container. ADR-002 and ADR-008 forbid the
server from making a database just because it finds none, because a wrong or missing mount
would then look like a fresh installation and hide the loss.

## Decision

The compose file may pass the argument `--initialize-new-volume`. Nothing else makes a
server start create a database: there is no environment variable, and the image's own
command is unchanged.

The image holds `/config` (owner 65532, mode 0700) with a marker file,
`.mediarr-new-volume` (mode 0600). Docker copies both into a named volume that is empty when
it is mounted, and not into a bind mount. The image still declares no `VOLUME`.

What the program can check is a **mounted directory holding the image's marker**. It cannot
tell a named volume from a bind mount that was given a copy of the marker.

With the argument, before the database is opened:

1. The configuration directory must be `/config`, listed in `/proc/self/mountinfo` as a
   mount point whose filesystem is not `tmpfs`, `ramfs` or `overlay`.
2. Without the marker, an existing database is opened as usual, and a missing one is
   refused.
3. With the marker, the directory must belong to the user running Mediarr and be closed to
   others, and hold the marker, unchanged, and at most an empty lock file besides.
4. Under the instance lock, the same checks are repeated, including that the marker is
   still there. It is removed and the directory synced, and only then is the database made
   as `init` makes it.

A refusal by the first checks writes nothing, not even the lock file. A failure after the lock is
taken can leave the lock file or unfinished files behind. A start that is interrupted after step 4 removes the marker
leaves neither marker nor database, so every later start refuses. Nothing is retried or
reset; for a disposable trial the remedy is to remove the volume.

## `init` and other directories

Everywhere except the image's `/config`, `init` and startup are as before: a file named
like the marker is the user's own and is neither read nor removed.

In `/config`, when something has the marker's name:

- `init` and every start refuse if nothing is mounted. This keeps `docker run IMAGE init`
  from writing into the container now that the image has `/config`.
- `init` uses up the marker, under the lock and before the database, so it cannot later
  vouch for a database that was lost. A file that is not the image's marker is refused and
  kept, and so is the marker when `init` refuses because a database or backup exists.

## What it cannot detect

- A volume that was removed, renamed or misspelled. Docker makes a new, filled one.
- A volume emptied of every file. Docker fills it again.
- An anonymous volume (`-v /config` with no name), which is new for each new container.

Compose files must therefore give the volume an explicit `name`. `docker compose down`
keeps it; `down -v` and `volume rm` destroy it and the next start begins again.

## Not chosen

- Making a database whenever the directory is empty: an empty or wrong bind mount would
  pass.
- An image default environment variable: every `docker run` would have the behaviour.
- A shell script entry point: the image has no shell, and the checks belong beside the
  lock they rely on.

Ordinary bind mounts, including a TrueNAS dataset path, keep the explicit `init` step.

## The crash gap in `init`

The database is published by a hard link and the temporary name removed afterwards. A crash
between the two leaves a file with two names, which every start refuses. This predates the
new argument and stays fail-closed; [preservation and recovery](../DATABASE.md#a-database-with-two-names)
are manual.
