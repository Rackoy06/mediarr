# Mediarr

One application. All your media.

Mediarr is planned as a free, self-hosted media manager: one Rust program with an embedded web interface and optional modules for movies, TV, music, books, indexers, subtitles, quality profiles and requests. Anime libraries managed by Shoko will be observed, never modified.

**Mediarr is at a very early stage.** It currently serves a status page and a health check. It cannot manage media yet and has no release or published image. There is no sign-in by default; an [opt-in for development](#sign-in-for-development) works on this computer only.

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

Built and checked on Debian with Docker 26.1.5 in an emulated machine ([Linux testing](docs/LINUX_TESTING.md)); a private image is built on GitHub, and nothing is published publicly. A disposable trial on a new named volume needs none of the steps below ([compose file](deploy/dockge-trial.yaml), [ADR-016](docs/decisions/ADR-016-first-start-on-a-new-volume.md)). Inside the container Mediarr listens on port 8967; the host side is your choice. These commands follow Docker's [port publishing](https://docs.docker.com/engine/network/port-publishing/) and [`docker port`](https://docs.docker.com/reference/cli/docker/container/port/) documentation.

```sh
docker build -t mediarr:local .

# First time only: create the database. On Linux the folder must belong to user 65532:
#   sudo chown 65532:65532 /path/to/config && sudo chmod 700 /path/to/config
# A new named volume belongs to root and is refused.
docker run --rm -v /path/to/config:/config mediarr:local init

# Optional: create the administrator, with the server stopped. Sign-in does not work in a container.
# The folder must be private (chmod 700).
docker run --rm -it -v /path/to/config:/config mediarr:local admin create

# Fixed host port (use 127.0.0.1:9000:8967 for a different one)
docker run -d --name mediarr -v /path/to/config:/config -p 127.0.0.1:8967:8967 mediarr:local

# Or let Docker choose a free host port, then look it up
docker run -d --name mediarr -v /path/to/config:/config -p 127.0.0.1::8967 mediarr:local
docker port mediarr 8967
```

An automatically assigned port can change when the container restarts, so look it up again. Keep `127.0.0.1` in the mapping: a container has no sign-in, and Docker otherwise publishes on every interface. Docker warns that releases before 28.0.0 can still expose such ports to the local network segment. Leave `MEDIARR_BIND` unset so the built-in health check keeps working.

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
