# Mediarr

One application. All your media.

Mediarr is planned as a free, self-hosted media manager: one Rust program with an embedded web interface and optional modules for movies, TV, music, books, indexers, subtitles, quality profiles and requests. Anime libraries managed by Shoko will be observed, never modified.

**Mediarr is at a very early stage.** It currently serves a status page and a health check. It cannot manage media yet and has no release or published image. Sign-in is off unless switched on: for [a home network](#docker) with one line in the compose file, or for [development](#sign-in-for-development) on this computer.

## Run it from source

Needs PowerShell 7, Rust 1.101.0 and Node 22.18 or later. Building and testing happen in a scratch directory outside the project:

```powershell
pwsh -File scripts/check.ps1 -Scratch $env:LOCALAPPDATA\mediarr-build
$env:MEDIARR_CONFIG_DIR = 'C:\path\to\an\existing\folder'
$mediarr = "$env:LOCALAPPDATA\mediarr-build\target\release\release\mediarr.exe"
& $mediarr init    # first time only
& $mediarr admin create    # only needed for sign-in for development
& $mediarr
```

Then open <http://127.0.0.1:8967>.

| Variable | Meaning |
|---|---|
| `MEDIARR_CONFIG_DIR` | Required. An existing directory, given as an absolute path. Mediarr does not create it. It holds the [database](docs/DATABASE.md). |
| `MEDIARR_BIND` | Address and port. Defaults to `127.0.0.1:8967`. |
| `MEDIARR_DEV_SIGNIN` | `1` switches on [sign-in for development](#sign-in-for-development). Off by default. |

`mediarr healthcheck` checks the server at that address. `mediarr modules` lists the planned modules; none is available yet, and it needs no settings or database.

After a crash, Mediarr may refuse to start. `mediarr inspect` and `mediarr recover` handle that; [read this first](docs/DATABASE.md#a-log-that-still-holds-data).

If the address is already in use, Mediarr stops with an error. It never switches to another port by itself.

### Sign-in for development

This is for this computer only, and not for remote use. It shows what was read from the settings file at start, the build version, running time and database schema, and the list of planned modules, can check the database when you ask, and signs you out; nothing can be changed. It needs an account (`admin create`), your own [blocklist file](docs/DATABASE.md#the-administrator-account), a loopback address with a fixed port, and no other program on that port at `127.0.0.1` or `[::1]`.

```powershell
$env:MEDIARR_DEV_SIGNIN = '1'
& $mediarr
```

Then open <http://mediarr.localhost:8967> (or your port), the only address that accepts sign-in; `localhost` and `127.0.0.1` show a link to it. Edge, Chrome and Firefox passed a headless check on Windows; Safari is unsupported. Cookies are not separated by port, so another program you visit at `mediarr.localhost` would receive the session cookie. It cannot make your browser act on Mediarr, but a program holding a stolen cookie can use it until the session ends. The limits are in [ADR-007](docs/decisions/ADR-007-sign-in.md).

### Try the development search

This searches a made-up test program on your own computer. It is not indexer support: nothing real is contacted or downloaded. With a sign-in account set up as above, start the test server in one window:

```powershell
python -I scripts/search_fixture.py
```

In the window that runs Mediarr, with `MEDIARR_CONFIG_DIR` set:

```powershell
[IO.File]::WriteAllText((Join-Path $env:MEDIARR_CONFIG_DIR 'settings.json'), '{"version": 1, "modules": {"enabled": ["indexers"]}}')
$env:MEDIARR_DEV_SIGNIN = '1'
$env:MEDIARR_DEV_SEARCH_FIXTURE_PORT = '8968'
& $mediarr
```

Sign in and search for `harbour` or `paper`. `error`, `broken` and `slow` show failures; after `error`, Mediarr waits 30 seconds before asking again. To switch it off, set `"enabled": []` or clear the variable, then restart.

### Settings file

`settings.json` in the configuration directory is optional. Without it every module is disabled, and Mediarr never creates it. The environment variables above are not set there. No module is available yet, so the only useful content is a file that enables nothing:

```json
{"version": 1, "modules": {"enabled": []}}
```

It must be plain JSON (no comments or trailing commas), UTF-8 without a byte-order mark, at most 64 KiB, a real file rather than a link, and on Unix not writable by group or others. Hard links are refused on Unix only; Windows does not detect them. If anything is wrong, including listing a module that is not available, the server does not start. Check a file without starting anything:

```powershell
mediarr config check                  # the one in MEDIARR_CONFIG_DIR
mediarr config check C:\path\to\new.json
```

It changes nothing and can run while the server is running. A change takes effect at the next start. Other commands, such as `inspect` and `admin reset-password`, do not read the file.

### Let the system choose a port

```powershell
$env:MEDIARR_BIND = '127.0.0.1:0'
```

The operating system assigns a free port when Mediarr starts, and the log line shows it: `url=http://127.0.0.1:<port>`. The port can differ on each start. To run `mediarr healthcheck`, set `MEDIARR_BIND` to the reported address first.

### Docker

Paste this into Docker Compose or Dockge ([the same file](deploy/compose.yaml)). There is
nothing else to run: in an empty config folder the first start makes the database.

```yaml
services:
  mediarr:
    image: ghcr.io/rackoy06/mediarr-server:latest
    container_name: mediarr
    environment:
      - PUID=568
      - PGID=568
      - TZ=Europe/London
      - MEDIARR_SIGNIN=lan
    volumes:
      - ./configs/mediarr:/config
    ports:
      - 8967:8967
    networks:
      - arr
    restart: unless-stopped

# Leave this out when the stack already has an `arr` network.
networks:
  arr:
```

Open `http://your-server-ip:8967` and create the administrator account straight away: until
it exists, anyone who can reach the page can create it. There is nothing to manage yet once signed in.

**Home network only.** This is plain HTTP, so passwords and sessions can be read by someone on
the network. Do not forward the port on your router
([ADR-017](docs/decisions/ADR-017-sign-in-on-a-home-network.md)). Leave out `MEDIARR_SIGNIN`
for a status page only. `MEDIARR_ALLOWED_HOSTS` adds names, comma separated, that a browser
may use besides IP addresses and `localhost`.

- `PUID` and `PGID` are the user that owns the files; 65532 when unset, never 0. Existing
  files are never given a new owner ([changing them](docs/DATABASE.md#changing-puid-or-pgid)).
- `TZ` has no effect yet.
- Keep the config folder. A wrong, renamed or emptied folder starts a new, empty Mediarr
  without an error.
- A folder with other files and no database is refused and left as it is. That includes a
  folder holding only `mediarr.lock`: a database may have been lost, or a first start
  interrupted. Check which before emptying it, or use a new folder.
- A forgotten password is replaced with the server stopped:
  `docker compose run --rm mediarr admin reset-password`.

To build the image yourself: `docker build -t mediarr:local .`. The design is in
[ADR-016](docs/decisions/ADR-016-first-start-on-a-new-volume.md); it was checked on Debian
([Linux testing](docs/LINUX_TESTING.md)). The licences of what the image contains are inside
it, under `/usr/share/doc/mediarr`. Mediarr's own licence is not yet decided.

## Documents

| Topic | Document |
|---|---|
| Current state and next step | [Status](docs/STATUS.md) |
| Product requirements | [Specification](docs/MEDIARR_SPECIFICATION.md) |
| Technical design | [Architecture](docs/ARCHITECTURE.md) |
| Linux and container testing | [Linux testing](docs/LINUX_TESTING.md) |
| HTTP API | [API](docs/API.md) |
| Dependencies and licences | [Dependencies](docs/DEPENDENCIES.md) |
| Accepted decisions | [Decision records](docs/decisions/README.md) |
| Build sequence and acceptance gates | [Roadmap](docs/ROADMAP.md) |
| What works, by feature | [Parity ledger](docs/PARITY.md) |
| Database, upgrades and restoring | [Database](docs/DATABASE.md) |
| Tests | [Test plan](docs/TEST_PLAN.md) |
| Measured results | [Performance baseline](docs/BASELINE.md) |
| Performance targets and method | [Performance](docs/PERFORMANCE.md) |
| Threats and controls | [Threat model](docs/security/THREAT_MODEL.md) |
| External services | [Integration contracts](docs/integrations/README.md) |

To contribute, read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md). For security matters, see [SECURITY.md](SECURITY.md).

## Licence

Not decided. AGPL-3.0-only is proposed and awaits owner approval and a dependency review. Until a licence file is added, no open-source licence has been granted.
