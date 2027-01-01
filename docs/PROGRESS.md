# Mediarr development progress

[Mediarr — Development Dashboard](t3-thread://v2/e34c16e7-c00c-4507-98ba-f0149d2798e1/mcp:launch:832272a332a4c18d81337086208ba521b03a69fc3425447d686f8ef784fe280f) is reserved for owner-facing updates. T3 currently starts an agent turn when sending to an idle thread, so this file is the reporting fallback.

Claude Code appends one entry after each meaningful checkpoint, using actual implementation evidence and distinguishing independent review from its own checks. Record the phase, outcome, results, limitations and next milestone. Include launch and verification steps when a build is ready for owner testing. For meaningful frontend changes, save a screenshot of the running build from a disposable setup in `docs/screenshots/` when capture is available. This repository log is the reporting channel; nothing is posted to a dashboard thread (owner, 1 January 2027). Development proceeds after reporting.

## 2026-12-30 · Phase 0 · Foundation planning

Reviewed the scope and accepted the first runnable slice. Verified two-way T3 communication with Claude. The workspace held planning documents only, so build and runtime checks began in Phase 1. Next milestone was the runnable Windows foundation.

## 2026-12-30 · Phase 1A · Runnable foundation and port configuration

Built the embedded status page, health API, configuration validation and bounded shutdown. Added stalled-client protection and changed the default port to 8967. Native port 0 and opt-in automatic Docker host-port selection preserve the manual override.

Independent Windows checks passed through the port checkpoint, including 34 Rust tests, 8 frontend tests, the locked release build and smoke tests on both default and automatic ports. An earlier 30-second run before SQLite measured 55 ms median startup over 19 later runs and an 8.5 MiB idle working set. Docker mappings still need runtime verification. Next milestone was SQLite initialization and migrations. [Measurement details](BASELINE.md)

![Mediarr status page running on Windows with a temporary database](screenshots/phase-1-status.png)

Captured in T3’s browser from the running Phase 1 Windows release build when this log was created.

## 2026-12-30 · Phase 1B · SQLite foundation

Added explicit database initialization, single-instance locking, transactional migrations and verified backups before upgrades. Independently reproduced 54 Rust tests, 8 frontend tests, 9 script tests, the locked release build and smoke tests. The smoke test verified that an initialized database is reused on restart.

A short Windows sample with a nearly empty database measured 92 ms median startup over four later runs and a 9.8 MiB idle working set over 30 seconds. These are preliminary measurements. The database stores schema history only. Next milestone was offline inspection and recovery. [Measurement details](BASELINE.md)

## 2026-12-30 · Phase 1B · Offline recovery · Ready for Windows testing

Added `mediarr inspect` and explicit offline recovery. Inspection uses a private copy. Recovery preserves the original database and log before applying it. Independently reproduced 65 Rust tests, 8 frontend tests, 9 script tests, the locked release build and release smoke.

In PowerShell 7, use the locally verified build and a new test directory:

```powershell
$env:MEDIARR_CONFIG_DIR = [IO.Directory]::CreateTempSubdirectory('mediarr-test-').FullName
$env:MEDIARR_BIND = '127.0.0.1:8967'
$mediarr = Join-Path $env:LOCALAPPDATA 'MediarrBuild-8344d1ed89934430bad02b22f844c61c/verify/target/release/release/mediarr.exe'
& $mediarr init
& $mediarr
```

Open <http://127.0.0.1:8967> and confirm the page reports that Mediarr is running. Stop it with Ctrl+C, run `& $mediarr inspect` and check that the offline checks pass and the write-ahead log is empty or absent. Run `& $mediarr` again to confirm it reuses the database.

Docker and Linux runtime checks are pending. A damaged log can leave recent commits missing after explicit recovery. Performance was last measured at the previous checkpoint. Claude is assessing the durability and corruption policy for automatic restart before Mediarr stores application data. [Current status](STATUS.md) · [Recovery guide](DATABASE.md)

## 2026-12-30 · Phase 1B · Durability assessment

Claude ran temporary bundled-SQLite fixtures on Windows. Thirty process kills per journal mode preserved acknowledged commits in both modes. Separate corruption fixtures demonstrated that SQLite integrity checks could pass while recovered data was incomplete or mixed. GPT reviewed the findings and deferred a journal mode change. Power loss, Linux behavior and commit speed remain unverified. The Windows build is unchanged. Next milestone is the read-only module manifest while the policy for application-data writes remains open. [Durability assessment](decisions/ADR-004-durability.md)

## 2026-12-30 · Phase 1 · Read-only module catalog

The `mediarr modules` command lists nine planned capabilities without configuration or a database. Independent Windows verification passed 69 Rust tests, 8 frontend tests, 9 script tests, the locked release build and release smoke. The smoke test confirmed that the command leaves a fresh config directory empty. No frontend or runtime performance changes were measured. Linux and Docker runtime checks remain pending.

The Windows build is ready to try. With `$mediarr` set to the binary above, run `& $mediarr modules` and confirm that it lists nine entries, all marked planned. Next milestone is the design for secure first-admin setup, including storage and restart behavior before credentials are written.

## 2026-12-30 · Phase 1 · First-admin setup design

GPT reviewed Claude’s design and approved implementation of an offline, interactive first-admin command for the development build. The design requires atomic creation, password hashing, verified upgrade backups and explicit recovery after an interrupted write. Login and unattended provisioning are outside this milestone. Password blocklist coverage needs review before login is enabled. This checkpoint changed the design only, so there are no new test results or performance measurements. [First-admin design](decisions/ADR-005-first-admin.md)

## 2026-12-30 · Phase 1 · First-admin CLI · Ready for Windows testing

The offline command creates one administrator using a hidden password prompt. Independent Windows verification passed 91 Rust tests, 8 frontend tests, the locked release build, release smoke and all five automated console scenarios. The test harness was fixed after it hit an invalid handle under noninteractive execution. The final local console run finished 41 ms after the last answer, with a 27.4 MiB peak working set. This is a single development-PC measurement.

Use the Windows launch instructions above with a new disposable config folder. After `& $mediarr init` and before starting the server, run `& $mediarr admin create` in an interactive terminal. Use a throwaway password, verify the prompt hides it, then run the command again and confirm it refuses a second administrator. Sign-in is unavailable. The frontend is unchanged.

Unix permission checks still need runtime verification. Windows ACLs are not checked, and Docker is untested. Next is reviewing an offline password blocklist before sign-in. [First-admin design](decisions/ADR-005-first-admin.md)

## 2026-12-30 · Phase 1 · Password screening assessment

Claude reviewed candidate dataset documentation. The assessment did not establish a suitable redistributable source or measure coverage for passwords of 15 or more characters. GPT scoped an optional, bounded operator-supplied text list for offline development, alongside existing password rules. No list was downloaded and there are no new test results or measurements. Sign-in still requires a review of screening coverage and restart behavior. [Password screening assessment](decisions/ADR-006-password-blocklist.md)

## 2026-12-30 · Phase 1 · Offline password screening · Ready for Windows testing

`admin create` checks an optional local blocklist as well as the built-in rules. I independently verified the locked release build, 99 Rust tests, 8 web tests, 9 script tests, release smoke and all 6 console checks. The console checks confirmed refusal of listed passwords and malformed files. Full-size file performance, Unix permission checks and Docker runtime behavior remain unverified.

With a fresh disposable database and the server stopped, put one synthetic candidate of at least 15 characters in `password-blocklist.txt` in the config folder. Save it as UTF-8 without a byte-order mark. Run `& $mediarr admin create` and confirm the listed candidate is refused. The frontend is unchanged. Next is a secure sign-in design. [Format and launch guidance](DATABASE.md#the-administrator-account)

## 2026-12-30 · Phase 1 · Sign-in design review

GPT approved progressing toward an opt-in local development sign-in with sessions held in memory. Before adding HTTP sign-in, Claude will implement offline password reset and check whether a dedicated loopback hostname can support secure session cookies in available browsers. Cookies are shared across ports on the same hostname, so a generic loopback hostname is excluded for authenticated use. No new build or test evidence at this checkpoint. [Sign-in proposal](decisions/ADR-007-sign-in.md)

## 2026-12-30 · Phase 1 · Offline password reset · Ready for Windows testing

The offline reset command updates only the administrator’s password hash after interactive confirmation. A database restored in rollback mode is refused until an ordinary start converts it. GPT independently reproduced 110 Rust tests, 8 web tests, 7 console checks, the locked release build and smoke test after the refusal fix.

With a disposable database and a test administrator already created, stop the server and run `& $mediarr admin reset-password`. Type the account name to confirm and enter a new throwaway password twice. Verify that the password stays hidden. The frontend is unchanged, and sign-in remains unavailable.

Separately, Claude’s Windows headless probe verified secure cookie storage, use and clearing on a dedicated loopback hostname in Edge, Chrome and Firefox. The same hostname still shares cookies across ports. The next milestone is the local sign-in backend. Linux and Docker runtime checks remain pending. [Sign-in proposal and browser results](decisions/ADR-007-sign-in.md)

## 2026-12-30 · Phase 1 · Local sign-in backend

The opt-in Windows backend accepts a single local origin over both loopback families and uses bounded in-memory sessions. Review corrected credential-dependent screening responses and kept the verification permit until session issuance. GPT independently reproduced the locked build, 134 Rust tests, 8 frontend tests and release smoke. Claude’s separate release measurement used five attempts per fixture on the development PC. The median was 26 ms with one blocklist line and 253–331 ms with full-size stress fixtures. Low-end performance remains unmeasured.

The browser interface is still pending, so there is no new hands-on milestone. Next is the sign-in page and end-to-end browser checks. Docker, Linux runtime and remote sign-in remain outside the verified scope. [Sign-in design](decisions/ADR-007-sign-in.md)

## 2026-12-30 · Phase 1 · Local sign-in · Ready for Windows testing

The browser can sign in, reload the read-only planned-module list and sign out. Review fixed late responses that could interfere with sign-out and tightened browser fixture cleanup. GPT independently reproduced the locked release build, 134 Rust tests, 31 frontend tests, release smoke and the end-to-end checks in headless Edge 159, Chrome 159 and Firefox 162. Browser tests verified that a restart expires the session and that the database bytes stayed unchanged. The earlier backend timing remains the latest performance measurement. Visible-browser accessibility, screen readers, Linux and Docker remain unverified.

![Mediarr sign-in form at a 1280×800 viewport](screenshots/sign-in-form-1280x800.png)

[Signed-in module list at 390×844](screenshots/signed-in-390x844.png). Both captures show the running Windows release build in Edge with a disposable account.

Open PowerShell 7 on the development PC. Use a throwaway administrator password of at least 15 characters when prompted.

```powershell
$env:MEDIARR_CONFIG_DIR = [IO.Directory]::CreateTempSubdirectory('mediarr-signin-test-').FullName
$env:MEDIARR_BIND = '127.0.0.1:8967'
$mediarr = Join-Path $env:LOCALAPPDATA 'MediarrBuild-8344d1ed89934430bad02b22f844c61c/verify/target/release/release/mediarr.exe'
[IO.File]::WriteAllText((Join-Path $env:MEDIARR_CONFIG_DIR 'password-blocklist.txt'), "example blocked phrase`n")
& $mediarr init
& $mediarr admin create
$env:MEDIARR_DEV_SIGNIN = '1'
& $mediarr
```

Open <http://mediarr.localhost:8967> in Edge, Chrome or Firefox. Sign in, verify that all nine modules are marked planned, reload the page and confirm you remain signed in, then sign out. Restarting the server should also end a session. This is for testing on the same machine with a disposable browser profile and database. Remote access is unsupported.

Next is validated central configuration and setup. [Local sign-in limits](decisions/ADR-007-sign-in.md)

## 2026-12-30 · Phase 1 · Purple palette · Ready for Windows testing

Purple now anchors both themes, with lavender-tinted backgrounds, muted plum text and rose error indicators. The favicon matches. GPT independently reproduced the locked build, 134 Rust tests, 50 frontend tests and release smoke. Claude passed the existing browser flow in headless Edge, Chrome and Firefox. The lowest measured contrast among the checked text pairings was 6.64:1 in light mode and 8.24:1 in dark mode. No performance measurements were taken for the palette.

Restart the updated Windows build using the preceding launch instructions and select light or dark appearance on your system. Verify the sign-in screen, buttons and error feedback in each theme. The captures below are from the running build in headless Edge at 1280×800. Screen-reader checks remain pending. The next milestone is offline configuration validation.

![Purple sign-in page in dark mode](screenshots/purple-sign-in-form-1280x800-dark.png)

[Purple sign-in page in light mode](screenshots/purple-sign-in-form-1280x800-light.png)

## 2026-12-30 · Phase 1 · Offline configuration validation · Ready for Windows testing

Mediarr reads optional `settings.json` on startup. An absent file leaves all modules disabled. Invalid settings stop startup before database access or network binding. GPT independently reproduced the locked release build, 150 Rust tests, 50 frontend tests and release smoke. Unix-only checks were type-checked, and Windows cannot detect extra hard links. No new frontend changes or performance measurements.

With the updated Windows binary, run `& $mediarr config check` against a disposable configuration directory, or `& $mediarr config check C:\path\to\candidate.json` against an explicit test file. A file containing `{"version":1,"modules":{"enabled":[]}}` should pass. A planned module in the list should be refused, leaving the test file unchanged. Next is an authenticated read-only setup preview. [Configuration decision](decisions/ADR-008-configuration-and-setup.md)

## 2026-12-30 · Phase 1 · Signed-in setup preview · Ready for Windows testing

The signed-in setup view shows which settings were loaded at startup, which modules are available and how to validate a settings file before restarting. GPT independently verified 153 Rust tests, 60 frontend tests, the locked release build, release smoke and headless Edge, Chrome and Firefox end-to-end checks. Editing a disposable settings file while running did not change the preview until restart. The browser checks left database bytes unchanged. No performance measurements were taken.

Use the local sign-in instructions above. Sign in with a disposable account and check that Setup reports defaults when there is no settings file. Add the valid all-disabled example above, reload the page, then restart and sign in again. The source should change to settings.json only after restart. Next is basic authenticated system diagnostics. Settings writes, Linux and Docker remain pending.

![Signed-in setup preview in Edge, dark theme, 1280×1200](screenshots/purple-setup-1280x1200-dark.png)

[Light theme at 390×844](screenshots/purple-setup-390x844-light.png)

## 2026-12-30 · Phase 1 · System details · Ready for Windows testing

The signed-in System section reports the build version, elapsed running time and database schema at startup. GPT independently reproduced the locked release build, 155 Rust tests, 78 frontend tests, release smoke and the refresh flow in headless Edge, Chrome and Firefox. The browser checks left database bytes unchanged. The comparison against performance budgets is still pending.

Using the local sign-in instructions above, open **System** after signing in. Wait a few seconds, select **Refresh system details**, and verify the elapsed time increases. Stop the server and try refreshing again to verify the unavailable message. The next milestone is a 15-minute Windows release idle measurement. Linux and Docker runtime checks remain pending.

![System details and setup in the running Windows release build, Edge dark theme](screenshots/purple-system-1280x1500-dark.png)

## 2026-12-30 · Phase 1 · Windows release baseline

Claude ran 20 starts, a 15-minute idle sample and 2,000 sequential health requests on the development PC. Later starts had an 83 ms median, idle working set was 10.1 MiB, CPU was below timer resolution and liveness p95 was 0.30 ms. GPT reviewed the method and reproduced a short harness run on a separately built binary. The full run was performed once. Its health latency does not establish the paginated API budget, and neither run measured Linux, Docker, NAS or sign-in performance.

This checkpoint changes no application behavior and has no new hands-on test. Next is a bounded local job design and its restart policy. [Command, conditions and results](BASELINE.md)

## 2026-12-30 · Phase 1 · On-demand database check design

GPT approved a backend slice for one administrator-requested database check. It uses a read-only SQLite connection, one worker and no queue. The result lives in memory and disappears at restart. The design requires cancellation and deadline handling without releasing the worker slot early. The journal mode and explicit recovery policy stay in place. Durable jobs and external actions remain pending. This was a design checkpoint with no new build, tests or measurements. [Database check proposal](decisions/ADR-009-first-local-job.md)

## 2026-12-30 · Phase 1 · On-demand database check backend

The signed-in API can start, inspect and cancel one read-only check. The worker keeps the directory lock while its SQLite connection can still be open, including when shutdown stops waiting. GPT independently reproduced the locked release build, 178 Rust tests, 78 frontend tests, release smoke and a live Windows shutdown check that cancelled an active check and exited in 0.06 s. A real blocked disk read and Unix runtime behavior remain unverified.

The frontend is unchanged. Next is the signed-in database check panel and browser verification. [Job and recovery boundaries](decisions/ADR-009-first-local-job.md)

## 2026-12-30 · Phase 1 · Database check in the browser · Ready for Windows testing

The signed-in System section can now check the database, cancel a running check and show the result. Nothing starts by itself, and a restart forgets the result. Claude's own checks passed: locked gates with 178 Rust tests (1 measurement skipped) and 103 frontend tests, release smoke, the browser flow in headless Edge 159, Chrome 159 and Firefox 162, and a Windows shutdown during an active check. GPT has not yet reviewed this interface. Cancelling in a real browser was not exercised, because a check on a new database finishes at once; frontend tests cover it. Screen readers, a stuck disk read, Linux and Docker remain unverified.

![Database check result in the signed-in view](screenshots/purple-check-1280x1900-light.png)

[The same at 390×844, dark](screenshots/purple-check-390x844-dark.png). Both are from the running release build in headless Edge with a disposable account.

To try it, open PowerShell 7 on the development PC and choose a throwaway password of at least 15 characters when asked:

```powershell
$env:MEDIARR_CONFIG_DIR = [IO.Directory]::CreateTempSubdirectory('mediarr-try-').FullName
$env:MEDIARR_BIND = '127.0.0.1:8967'
$mediarr = Join-Path $env:LOCALAPPDATA 'MediarrBuild-8344d1ed89934430bad02b22f844c61c/impl/target/release/release/mediarr.exe'
[IO.File]::WriteAllText((Join-Path $env:MEDIARR_CONFIG_DIR 'password-blocklist.txt'), "example blocked phrase`n")
& $mediarr init
& $mediarr admin create
$env:MEDIARR_DEV_SIGNIN = '1'
& $mediarr
```

Open <http://mediarr.localhost:8967>, sign in and press **Check database** under System. Expect "No problems found". Press Ctrl+C to stop. This works on that computer only.

Next: decide the database journal policy, which durable jobs depend on. Container testing still waits for the owner's choice of Docker or hosted CI. [Phase 1 gates](STATUS.md)

## 2026-12-30 · Phase 1 · Database check accepted

GPT accepted the database check controls for Windows testing from the source and Claude's recorded locked and browser runs, without repeating them. Cancel in a real browser, Linux and screen readers remain untested. The proposal to change the database journal so that Mediarr restarts by itself after a crash was not approved: it could accept a mixture of committed and uncommitted data. The current journal and explicit recovery stay. Next is Phase 1 work that does not depend on it.

## 2026-12-30 · Phase 1 · API described

The HTTP API now has a [summary](API.md) and an OpenAPI file that the tests compare with the running routes. Writing them exposed two sign-in delay tests that could fail on a busy machine, because a slow development build spent the one-second delay checking the password; both now start the delay again after earning it. 182 Rust tests (one measurement ignored) and 103 web tests passed in a locked run, and the 158 unit tests passed five more times. Three options for a first write are [written down](decisions/ADR-011-first-write.md) for review. Nothing to test by hand.

## 2026-12-30 · Phase 1 · API description generated

GPT accepted the hand-written API file only as interim evidence and deferred the offline settings command until there is a real setting to change. The file is now generated from the route types; the generator is used only by tests and is not part of the server. 183 Rust tests (one measurement ignored) and 103 web tests passed in a locked run, with the licence and advisory audits. It has not been checked by an OpenAPI validator, so it remains a draft. Nothing to test by hand.

## 2026-12-30 · Phase 1 · API draft accepted

GPT accepted generating the API file from the route types, with one fix: the check for an out-of-date file could be turned into a silent rewrite by an environment variable. The check now only reads, and regeneration is a separate test run by name. The five contract tests passed and a deliberately altered copy was rejected without being changed; the full gates were not repeated. The file is still an unvalidated draft. Later the same day, the delayed, timed-out and unavailable sign-in replies were also checked against it; a full locked run then passed 185 Rust tests (one measurement and one maintenance test ignored) and 103 web tests. Nothing to test by hand.

## 2026-12-30 · Phase 1 · API draft validated

The API file passed `openapi-spec-validator` 0.9.0, run by hand from a disposable environment; five broken copies were refused. The maintenance test that rewrites the file now refuses links. What is left of Phase 1 cannot be done here: [status](STATUS.md) set out the one decision that would unlock Linux and container testing. Nothing to test by hand.

## 2026-12-31 · Phase 1 · Linux and the container run

GPT relayed the owner's authorization to choose and run Linux testing. A throwaway Debian machine under QEMU needed no reboot, elevation or Windows change. The web checks, lint, locked release build, smoke and 191 Rust tests passed, and the image built and passed 31 container checks, including both port mappings, a read-only root and a clean stop. Two faults in the tests themselves were found and fixed (file permission assumptions and an intermittent lock race); no production code changed. Awaiting review. [Details](LINUX_TESTING.md).

## 2026-12-31 · Phase 1 · Container gate accepted, smoke script hardened

GPT accepted the Linux and Docker results for Debian 13 with Docker 26.1.5 in the emulated machine. The privileged smoke script now uses only the local Docker socket, refuses taken names, removes only what it labelled, reads the image to confirm it has no shell and limits each health request. Its failure paths passed against a stand-in for Docker, and the real run passed all 30 checks. The earlier entry's "31" was a miscount; that run had 30. A permission error now says to check that Mediarr can write to the configuration directory; locked Windows checks passed with 186 Rust tests (2 ignored) and 103 web tests. The image was not rebuilt for the message change.

## 2026-12-31 · Phase 2 readiness · Indexer reply parser

GPT approved one narrow slice of the Indexers brief: reading Torznab capability and search replies, with no network, settings, route or page. The parser returns only titles, categories, dates, sizes and counts, and refuses oversized, truncated, unexpected or document-type replies. Reading the XML library's source showed two ways a small reply could cost a lot of time or memory; both are capped before parsing. Locked Windows checks passed with 200 Rust tests (2 ignored) and 103 web tests; licence and advisory audits passed. Fixtures are invented, so this says nothing about a real indexer. Awaiting review. Nothing to test by hand.

## 2026-12-31 · Phase 2 readiness · Parser accepted, transport designed

GPT accepted the parser boundaries with two fixes, now made: only a real XML declaration decides the encoding, and the date forms read are documented. The design for connecting to indexers is written and not implemented. It found one blocker: the TLS libraries need the ISC licence, which the project's policy does not allow yet. Awaiting review. Nothing to test by hand.

## 2026-12-31 · Phase 2 readiness · Indexer transport, not yet in use

GPT approved the transport design with changes, and it is now written and tested against fake servers on this machine only. It refuses addresses outside the chosen public or local list, verifies certificates, follows no redirect, never sends a key without TLS, and limits time, size and concurrency. The running server does not call it, so there is nothing to test by hand.

Windows gates passed with 223 Rust tests (2 ignored); native Linux checks passed, and the container image built and passed its smoke script. The release program grew from 3,961,856 to 4,271,616 bytes as built, and to 6,007,296 in a temporary copy that actually calls the transport. To review: rustls now deprecates the approved `ring` provider for lacking post-quantum key exchange.

GPT's review of the transport asked for two fixes, now made: a reply that takes too long to read now ends at the request's deadline, and response headers have an exact size limit. Windows locked gates passed with 225 Rust tests (2 ignored). The `ring` provider is accepted for this unused slice only.

## 2026-12-31 · Phase 2 · Local test search · Ready for Windows testing

A signed-in administrator can now search a made-up test program on the same computer. It is off unless three things are set, and the `indexers` module can be turned off again by editing `settings.json` and restarting. Results show as plain text with size, date and seeders; nothing is downloaded or saved. **This is not indexer support:** no real indexer, key or internet address can be used ([ADR-014](decisions/ADR-014-development-search.md)).

Claude's checks on Windows: locked gates with 237 Rust tests (2 ignored) and 119 web tests; the browser flow in headless Edge, Chrome and Firefox. Native Linux checks in the virtual machine passed with 243 Rust tests (2 ignored); the container image was not rebuilt. The release program grew to 5,867,008 bytes (from 4,271,616), as the TLS libraries are now linked in. Not yet reviewed independently. One quirk: searching within a few hundred milliseconds of pressing Cancel can report that a search is still running.

![Test search results in dark mode](screenshots/purple-search-1280x1000-dark.png)

[Light](screenshots/purple-search-1280x1000-light.png) · narrow screen [dark](screenshots/purple-search-390x844-dark.png) and [light](screenshots/purple-search-390x844-light.png)

To try it, open two PowerShell 7 windows on the development PC, both in the project folder. In the first, start the test program:

```powershell
python -I scripts/search_fixture.py
```

In the second, set up a throwaway installation (choose a password of at least 15 characters when asked):

```powershell
$env:MEDIARR_CONFIG_DIR = [IO.Directory]::CreateTempSubdirectory('mediarr-try-').FullName
$env:MEDIARR_BIND = '127.0.0.1:8967'
$mediarr = Join-Path $env:LOCALAPPDATA 'MediarrBuild-8344d1ed89934430bad02b22f844c61c/impl/target/release/release/mediarr.exe'
[IO.File]::WriteAllText((Join-Path $env:MEDIARR_CONFIG_DIR 'password-blocklist.txt'), "example blocked phrase`n")
[IO.File]::WriteAllText((Join-Path $env:MEDIARR_CONFIG_DIR 'settings.json'), '{"version": 1, "modules": {"enabled": ["indexers"]}}')
$env:MEDIARR_DEV_SIGNIN = '1'
$env:MEDIARR_DEV_SEARCH_FIXTURE_PORT = '8968'
& $mediarr init
& $mediarr admin create
& $mediarr
```

Open <http://mediarr.localhost:8967>, sign in and search for `harbour` (3 results) or `paper` (2). Try `slow` then Cancel, `broken`, and `error` (Mediarr then waits 30 seconds). To switch it off, press Ctrl+C, change `["indexers"]` to `[]` in `settings.json` and start again: the search disappears.

Next: review, then your trial. Real indexers need key storage, a TLS decision and a verified provider contract.

GPT's focused review found one gap, now fixed: a session that ended while the search text was still arriving could still start a search. It is now refused without contacting the test program; the new test fails without the fix. The final Windows program was rebuilt and passed the locked gates (238 Rust tests, 2 ignored; 119 web), release smoke and the three-browser check. The API description also passed `openapi-spec-validator` 0.9.0 (manual run). The launch steps above apply to this build.

**Accepted by GPT for Windows testing** (test fixture only), on the source and the evidence above; the tests were not repeated independently. Linux passed before the final session-check fix and was not rerun, and the container image does not include the search. Live providers and keys remain unauthorised.

## 2026-12-31 · Phase 1 · Paste-and-deploy trial · Ready for the owner's Dockge test

The owner asked for Mediarr to start like an ordinary container. A compose argument now makes the database on the first start of a new named volume, with no folder or `init` step ([ADR-016](decisions/ADR-016-first-start-on-a-new-volume.md)). GPT reviewed it, asked for changes, and accepted the revision for a private, disposable status-page trial.

Claude's checks: Windows locked gates, 241 Rust tests (2 ignored); image build, 69 volume checks and 31 container checks in a Debian machine; a first start killed at 104 points, each retried (55 started, 48 refused with no database, 1 known two-name case with [documented recovery](DATABASE.md#a-database-with-two-names)). Full native Linux tests had **one failure**: a 10-second parser timing test on the emulated CPU. Run alone it passed (7.5 s); the code it times did not change. GitHub pulled the private image back and ran the compose file through start, restart, recreate and a missing database.

**To try it** ([full steps](TRUENAS.md)): sign in to the private registry once, download the image, paste the compose file into Dockge with your NAS address, deploy. Check the page, restart, then take the stack down and deploy again. **Keep the volume `mediarr-trial-config`:** removing it destroys the database, and a missing volume is made new without warning. Not yet run on TrueNAS or Dockge.

## 2026-12-31 · Phase 1 · Public image · Opened by the owner

The image is now `ghcr.io/rackoy06/mediarr-server`, set up like the owner's other containers: `PUID`, `PGID`, a config folder and no commands ([ADR-016](decisions/ADR-016-first-start-on-a-new-volume.md), [steps](TRUENAS.md)). `latest` (`sha256:c5a8842f…`) passed GitHub's compose checks and downloads without signing in. The repository and the older package stay private. The owner opened the status page.

GPT accepted it for the status-page trial. Claude's checks: Windows locked gates; focused Linux tests (70), 89 setup checks, image smoke and a crash sweep in a Debian machine. The last **full** Linux run, before the final fix, had **one failure**, the parser timing test on an emulated CPU. Still a status page only: no sign-in from another device and no media features.

## 2027-01-01 · Phase 1 · Sign-in on a home network · Ready for the owner's trial

Like Radarr, a browser sign-in, switched on with `- MEDIARR_SIGNIN=lan` ([ADR-017](decisions/ADR-017-sign-in-on-a-home-network.md), [steps](TRUENAS.md)). The first account needs a setup code from the container's log. Plain HTTP, for a home network only.

Claude's checks: Windows locked gates, frontend 130 tests, a 20-step run in headless Edge, and on a Debian machine the image, the compose file and an upgrade from the published image (unchanged without the new line). One native Linux failure: the parser timing test on an emulated CPU, which passed alone. Not run on TrueNAS.

![Creating the first account](screenshots/lan-first-account-390.png)
