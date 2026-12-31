# Database

Mediarr keeps its data in SQLite in the configuration directory. It currently holds the schema history and, once created, one administrator account. See [ADR-002](decisions/ADR-002-sqlite-storage.md) for the reasons behind this design.

## Files

| Path | Purpose |
|---|---|
| `mediarr.db` | The database |
| `mediarr.db-wal`, `mediarr.db-shm` | SQLite's write-ahead log and its index. The `-wal` file is part of the database: keep it with `mediarr.db`. |
| `mediarr.lock` | Held while Mediarr runs, so only one process uses the directory. It stays behind afterwards. |
| `backups/` | Copies made before upgrades |
| `recovery/` | Original files saved by `mediarr recover` |
| `.inspect-*` | Temporary copies used during startup. A crash can leave one behind; delete it only while Mediarr is stopped. |

Use a local disk. Network file systems are unsupported because SQLite's write-ahead log does not work on them.

### Requirements

- **Trusted directory:** only Mediarr's user should be able to write to it. Do not change these files with other programs while Mediarr runs. The checks are not proof against something that changes files during startup.
- **Hard links:** the file system must support them, because `init` and backups use them to avoid replacing an existing file. `backups/` must be on the same file system as the directory, not a separate mount. Where this is not met, `init` or the upgrade fails.
- **No links:** the database, its side files, the lock, `backups` and `recovery` must not be symbolic links. On Linux and other Unix systems, extra hard links to the database files or lock are refused too. Windows hard links are not detected.

## Creating it

```text
mediarr init
```

`init` never replaces anything. It refuses if a database file or a backup is already present. Ordinary startup never creates a database, so a mistyped path or missing mount produces an error instead of an empty installation.

## The administrator account

```text
mediarr admin create
mediarr admin reset-password
```

Run it at a terminal with the server stopped. It asks for a user name and, twice, a password, without showing the password. Nothing can be piped in or given as an argument. `create` makes the only account and refuses if one exists. Signing in works only with the [opt-in for development](../README.md#sign-in-for-development). The design and its limits are in [ADR-005](decisions/ADR-005-first-admin.md).

- **Password:** at least 15 characters; spaces and any printable characters are allowed. Only a few obvious passwords are refused, so choose one you use nowhere else.
- **Your own blocklist (optional):** put a file called `password-blocklist.txt` in the configuration directory and the command also refuses any password on it. Without the file, only the built-in rules apply. Neither meets the NIST blocklist requirement ([ADR-006](decisions/ADR-006-password-blocklist.md)).
  - One whole password per line, UTF-8 without a byte-order mark. Matching is exact and case-sensitive after Unicode NFC normalisation.
  - At most 16 MiB, 500,000 lines and 1,024 bytes per line. No empty lines, control characters or comments.
  - Use only common or expected passwords you are authorised to use. Never list real credentials.
  - On Unix, run `chmod 600` on it. A present file that is a link, unreadable, too large or badly formed stops account creation.
  - On Windows, Notepad and some shells add a byte-order mark or save as UTF-16; save as "UTF-8", not "UTF-8 with BOM".
- **Private directory:** on Linux and other Unix systems the command refuses unless only the owner can reach the configuration directory, `mediarr.db` and any `mediarr.db-wal` or `mediarr.db-shm`. It checks before opening or upgrading anything, and changes no permissions. New database files, backups and saved sets are created that way, but a database made by an earlier build usually is not. To fix it, stop Mediarr, check the paths, and run as the owner:

  ```sh
  chmod 700 /path/to/config
  chmod 600 /path/to/config/mediarr.db
  chmod 600 /path/to/config/mediarr.db-wal /path/to/config/mediarr.db-shm   # only those that exist
  ```

  Older backups and saved sets keep their permissions; they hold no password hash, and the private directory covers them. On Windows, access comes from the folder's inherited permissions, which Mediarr does not check.
- **If it says the account may not be saved,** run `mediarr inspect` before anything else, then run the command again once the database is clean. It will say if the account is already there.
- **Forgotten password:** stop Mediarr and run `mediarr admin reset-password` at a terminal. It names the one administrator, asks you to type that name, then the new password twice, with the same rules and blocklist file as above. Only the stored hash changes. It refuses, changing nothing, if there is no account, more than one, one that is not an administrator, a database that has to be prepared first (from an older version, or a restored copy not yet started), or a running server. In that case start Mediarr once, stop it and run the command again. There is no reset over the network. Do not delete or edit the database.
  - Anyone who can write the configuration directory can do this.
  - **Old passwords come back** if you restore a backup or saved set from before the reset, or if a recovery loses the change. Reset again. Old copies keep the old hash.
  - If it reports that the password may or may not have changed, run `mediarr inspect` first, then reset again.
- **Copies:** backups and recovery sets made after this contain the password hash. Restoring a backup brings back the accounts, or lack of one, from that time.

## What happens at startup

1. Lock the directory.
2. Check the files present. Only a database on its own, or beside an empty log, is accepted.
3. Copy the database to a private directory and check the copy: SQLite integrity, that Mediarr created it, its migration history and its tables.
4. If an upgrade is needed, write a backup from that checked copy and check the backup.
5. Only then open the original and apply the upgrade in one transaction.

This needs free space for at least one extra copy of the database, and three during an upgrade. Startup time grows with database size.

## When startup is refused

Mediarr exits without changing the database, its log or its index. **Do not delete the `-wal` file**, and do not run `init` elsewhere over the same data. Stop Mediarr and copy the whole directory somewhere safe before trying anything.

| Message | Meaning and next step |
|---|---|
| Another Mediarr process | Stop the other process |
| There is no `mediarr.db` | Check the path and mounts. Run `init` only for a new installation. |
| `mediarr.db-wal` still holds data | See [A log that still holds data](#a-log-that-still-holds-data) |
| Unsupported database files | A rollback journal, a link, or a log without its database. Something other than Mediarr has been at work; recover a copy with the `sqlite3` tool or restore a backup. |
| Not a database this version recognises | Wrong file, or it was altered. Restore a backup. |
| Appears damaged | Restore a backup, or try recovery on a copy |
| Newer than this version supports | Run the newer Mediarr. There is no downgrade. |
| Read-only | Fix ownership and permissions |
| Could not make a verified backup | Check free space and permissions; nothing was upgraded |

There is no automatic repair, restore or read-only server mode yet. The specification still requires read-only recovery in a later release.

## Changing PUID or PGID

In a container Mediarr never changes the owner of existing files. With a database present and
another user asked for, it refuses and names the IDs that own it. To move to other IDs:

1. Stop the container.
2. Check that the configuration folder holds only Mediarr's files: `mediarr.db` and its
   `-wal` and `-shm` files, `mediarr.lock`, `settings.json`, `password-blocklist.txt`,
   `backups/` and `recovery/`.
3. Copy the folder somewhere safe.
4. Change the owner, without following links, for example to 568:

```sh
sudo chown -R -P 568:568 /path/to/configs/mediarr
```

For a named volume, `docker volume inspect -f '{{.Mountpoint}}' NAME` gives the folder. The
earlier trial image used 65532.

## A database with two names

`init` builds the database in a temporary folder, links it into place as `mediarr.db`, and
then removes the temporary name. A crash or power cut between those two steps leaves one
file with two names, and every start refuses it as "a link or not a regular file". Nothing
is removed automatically.

With Mediarr stopped, copy the whole configuration directory somewhere safe first. Then,
inside the directory:

```sh
find . -samefile mediarr.db
```

Only if this lists exactly `./mediarr.db` and one `./.inspect-…/mediarr.db` is it this case.
Remove that second name, not `mediarr.db`, and start Mediarr. Any other result, such as a
name outside a `.inspect-` folder or a symbolic link, is something else: keep the files.

## A log that still holds data

A crash or power cut during a write can leave data in `mediarr.db-wal`. SQLite can recover it, but silently drops everything from the first damaged entry, so a result that passes every check may still be missing recent changes. Mediarr therefore never does this at startup. It refuses to start until you decide. See [ADR-003](decisions/ADR-003-crash-recovery.md).

With Mediarr stopped, and `MEDIARR_CONFIG_DIR` set as usual:

1. Copy the whole configuration directory somewhere safe.
2. Look first:

   ```text
   mediarr inspect
   ```

   It checks a private copy and reports whether those checks pass and how much of the log SQLite would use. It changes no database file. It cannot say whether anything is missing. It exits with 0 only if these offline checks pass and the log is empty or absent. A start can still fail, for example on a read-only database or a port already in use.
3. Choose:
   - **An upgrade was interrupted:** [restoring](#restoring) the backup made just before it is the simplest choice.
   - **The checks fail:** restore a backup. `recover` will refuse.
   - **The checks pass and you accept that recent changes may be missing:**

     ```text
     mediarr recover --accept-possible-data-loss
     ```

`recover` repeats the checks, saves `mediarr.db` and `mediarr.db-wal` under `recovery/<time>-<n>/`, compares the saved copies with the originals byte for byte, and only then lets SQLite apply the log to the original. If saving fails, the originals are not touched. If it stops while applying the log, run it again; each run saves a new set and keeps the earlier ones.

**Space:** keep free at least twice the combined size of the database and log. Saved sets are never deleted, and `init` refuses a directory that holds any. Remove them yourself once you are sure. A set without a file named `complete` was interrupted and must not be relied on.

**To go back** to the state before recovery, move the current database files elsewhere and copy both files of a complete set into the configuration directory.

On Windows, directory entries cannot be flushed, so a power cut soon after saving could lose a set. The copy from step 1 covers that.

## Backups

A backup is made only when an upgrade is about to change an existing database. Names look like `mediarr-v1-<milliseconds>-0.db`, where the number after `v` is the schema version before the upgrade. Nothing overwrites or deletes them.

**They accumulate.** A failed upgrade that is retried, for example by a restart policy, makes another backup each time until the disk is full, after which the upgrade is refused. Remove old backups yourself once you are sure you do not need them. Configurable retention comes with the backup feature.

These are not a replacement for your own backups: they are on the same disk and are not made periodically.

## Restoring

1. Stop Mediarr.
2. Move `mediarr.db`, `mediarr.db-wal` and `mediarr.db-shm` into a new folder outside the configuration directory. Move all that exist, and do not delete them.
3. Copy (do not move) the chosen backup to `mediarr.db`.
4. Start a version of Mediarr that supports that schema version. A newer version will upgrade it again, after another backup.

Data written after the backup is not in it.

Backups are built in a temporary directory and appear in `backups/` only once checked.

## Checking while the server runs

A signed-in administrator can ask the server to run the start-up checks again on the open database, from the System section or the API ([ADR-009](decisions/ADR-009-first-local-job.md)). It reads only and repairs nothing. If it reports problems, stop Mediarr and run `mediarr inspect`. The limits below apply, and it does not test the disk.

## Limits of the checks

- A crash between creating a file's new name and removing its temporary one leaves both. On Unix, Mediarr then refuses the database until you delete the leftover `.inspect-*` directory while it is stopped.
- On Windows, Mediarr cannot flush directory entries, so a power cut may lose a newly linked file name.
