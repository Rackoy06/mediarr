# ADR-007: Sign-in

- Status: design approved by GPT for local development with the changes below; `admin reset-password` and the backend are accepted for Windows development testing; the interface is implemented for review
- Date: 2026-12-30

## Review decisions

These override anything below that differs, as does "Backend as built": in particular, a refused password is no longer told apart from a wrong one.

- Explicit opt-in, loopback only; no Docker, remote or proxy use. In-memory bounded sessions and a failure count that restart clears, with no NIST conformance claim and no request-time SQLite writes.
- No sharing of cookies across `localhost` or `127.0.0.1`: **one canonical browser origin** on a dedicated `.localhost` name with the bound port, and no aliases for any authentication route. Cookie flags are not weakened.
- Exact `Origin`, custom header and no CORS on state-changing requests, including sign-in and sign-out; no synchroniser token for this design. To be tested independently.
- A valid operator blocklist file is **required** to switch sign-in on. It says nothing about coverage. The password is checked again after correct verification, within the admission limits, before a session is issued. No policy rewriting and no fallback at sign-in.
- Secrets and token comparison use reviewed library primitives, not hand-written constant-time code. This replaces the dependency note below; the libraries are still to be chosen.
- `admin reset-password` first, on its own (done).

## Backend as built

| Item | Behaviour |
|---|---|
| Switch | `MEDIARR_DEV_SIGNIN=1`; `0` or unset is off, anything else is an error. `MEDIARR_BIND` must be `127.0.0.1` or `[::1]` with a fixed port. An automatic port was left out: taking one free port on two address families needs a retry loop, for no development need |
| Listeners | The port is taken on `127.0.0.1` and `[::1]` before either serves; if either fails, the start fails. Both share one connection limit |
| Origin | `http://mediarr.localhost:<port>` only |
| Startup | Owner-only check, exactly one valid administrator, the accepted hash form, and a valid, non-empty blocklist file |
| Libraries | `argon2` verifies, `getrandom` makes tokens, `ctutils` compares them in constant time, `serde_json` reads bodies; all were already in the lockfile |
| Each admitted, well-formed attempt | One full pass over the list, then one hash (the account's or a dummy), whatever the name or password |
| Unusable list (missing, damaged, empty) | The same `503` for every credential |
| Wrong, unknown, disallowed or listed | The same `401`, with general recovery advice. The person is deliberately not told which |
| Failure count | Cleared only when a session is issued. The verification permit is held until then |

**Recovery message.** Because a password that is right but now listed or disallowed gets the same answer as a wrong one, its owner is not told why. Every `401` therefore says the password may no longer be used and names `admin reset-password`.

**Memory.** Wiping is best effort. The extracted name and password, their NFC copy and the blocklist line buffers are wiped. The request body in the HTTP library's buffers, the JSON parser's scratch space, the file reader's buffer and Argon2's intermediate copies outside its wiped blocks are not. Swap and core dumps are not covered.

**Cost.** Release build on an i5-10400F, five sign-ins each, file cached by the operating system:

| Blocklist | Median | Longest |
|---|---|---|
| One short line | 26 ms | 35 ms |
| 500,000 lines, 16.5 MB | 331 ms | 344 ms |
| 16 MiB, long ASCII lines | 311 ms | 328 ms |
| 16 MiB, decomposed text to normalise | 253 ms | 278 ms |

The pass runs on the blocking pool under the one permit, so a full-size list limits sign-in to about three attempts a second. Low-end hardware and slow storage are unmeasured. Rerun with `cargo test --release -p mediarr-app measure_sign_in -- --ignored --nocapture`.

On this Windows PC, while a socket held `127.0.0.1` or `::1`, a second socket of the same user could not bind the same address, with or without `SO_REUSEADDR`, and a wildcard listener on the port, opened before or after, received none of the loopback connections. Other users and Linux are untested.

## Interface

The page asks `GET /api/v1/session` first: `404` keeps the status page, `401` shows the form, `403` points to the canonical address, `200` shows the signed-in view with the read-only module list and sign-out. The cookie is never read by script, nothing is stored in the browser, and the password field is emptied as soon as it is sent. The form has no field names, and the content security policy forbids a native submission. Text the browser already holds in memory cannot be wiped.

`node scripts/browser_check.mjs <binary> [screenshot directory]` drives the real binary in headless Edge 159, Chrome 159 and Firefox 162 with throwaway profiles. All passed on 30 December 2026: keyboard sign-in, cookie attributes, reload, another port, the refused aliases, sign-out, restart, unreachable server, unusable list, throttling, sign-in off, and unchanged database bytes. Not covered: a visible window, password managers, screen readers, Safari and other operating systems.

## Dedicated hostname: feasibility

A throwaway local page on `http://mediarr.localhost:<port>` set `__Host-…; Path=/; Secure; HttpOnly; SameSite=Strict`, using a new temporary profile for each browser. No browser was installed and no system setting changed.

| Observation | Edge 159.0.4402.78 | Chrome 159.0.8154.113 | Firefox 162.0.2 |
|---|---|---|---|
| Name resolves, cookie stored and sent back | Yes | Yes | Yes |
| Sent to `localhost` or `127.0.0.1` | No | No | No |
| Sent to another port on `mediarr.localhost` | Yes | Yes | Yes |
| `Max-Age=0` clears it | Yes | Yes | Yes |
| `Origin` on `POST` is the exact origin; `Sec-Fetch-Site: same-origin` | Yes | Yes | Yes |

So the name works in these browsers and keeps the cookie away from other loopback names. It does **not** separate ports: any server reached under `mediarr.localhost` receives the cookie, and `Sec-Fetch-Site` there reads `same-origin` for that server's own requests, so Mediarr's exact `Origin` check is what rejects them.

Limits: headless runs on this Windows PC only; a person's HTTPS-only settings, extensions and other operating systems are untested. Safari was not available and is unsupported. The probe listened on `127.0.0.1` only, which is why the backend takes both addresses.

## Proposal in brief

Build sign-in first as an **explicitly local development milestone**: loopback only, sessions held in memory, no database write while serving. Remote and production sign-in is a separate design with its own gates.

| | Local milestone | Remote or production (later) |
|---|---|---|
| Reach | Loopback bind only; off unless switched on | Configured public address over TLS |
| Sessions | In memory, ended by restart | Decide: keep in memory, or persist |
| Failure counter | In memory, reset by restart | Persisted, which needs the durability decision of [ADR-004](ADR-004-durability.md) |
| Request-time SQLite writes | None | Likely |
| Password coverage | Built-in rules and optional operator file | A decided coverage requirement |
| Roles | One administrator | Roles, library scopes, API tokens, audit |
| Also needed | | Trusted proxy rules, Argon2 tuning on low-end hardware |

## Local milestone

### Switching it on

`MEDIARR_DEV_SIGNIN=1`. Without it, nothing changes and the routes below do not exist. With it, startup fails unless:

- the bind address is loopback;
- an account exists (there is no default account and no setup page);
- the directory passes the owner-only check used by `admin create`;
- the stored role is `admin` and the stored hash is one Mediarr accepts.

So Docker, which binds all interfaces, cannot use this milestone. A proxy on the same machine is unsupported and cannot be reliably detected.

The account is read once at startup. Request handling never touches the database, so the server still writes nothing and ADR-004 stays deferred. It does not stay deferred for persisted sessions or counters.

### Routes

| Route | Access | Purpose |
|---|---|---|
| `POST /api/v1/session` | Anyone, under the rules below | Sign in |
| `DELETE /api/v1/session` | Session | Sign out this session |
| `GET /api/v1/session` | Session | User name and role |
| `GET /api/v1/modules` | Session with role `admin` | The first protected resource: the module catalog |

Health and the web assets stay public. Every other API route is denied unless it declares who may use it; a test enumerates them. The interface gains a sign-in form, a signed-in view and a sign-out button.

### Session and cookie

- 32 random bytes from the operating system, sent as hex. A new one at every sign-in; a presented cookie is never adopted.
- At most 8 sessions; a ninth ends the oldest.
- Ends after 30 minutes idle or 12 hours in total, checked against both the monotonic and the wall clock so sleep does not extend it.
- Sign-out, restart and therefore every offline command end sessions. Nothing about sessions is in the database or a backup, so a restore cannot revive one.
- `Set-Cookie: __Host-mediarr_session=…; Path=/; Max-Age=43200; Secure; HttpOnly; SameSite=Strict`, and `Cache-Control: no-store`.

NIST requires session cookies to be `Secure`. Over plain HTTP that works only where the browser treats loopback as trustworthy: Firefox does for `localhost` ([bug 1618113](https://bugzilla.mozilla.org/show_bug.cgi?id=1618113)) and MDN [describes the localhost exception](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Set-Cookie); Safari [did not as of April 2026](https://bugs.webkit.org/show_bug.cgi?id=232088). `127.0.0.1` is [potentially trustworthy](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Secure_Contexts), but no source read says cookies follow. **Acceptance needs a real Chromium and Firefox check at both addresses;** Safari is unsupported. There is no non-`Secure` fallback.

**Cookies are not separated by port** ([RFC 6265bis](https://datatracker.ietf.org/doc/html/draft-ietf-httpbis-rfc6265bis)). Another web server on the same host name receives this cookie when the browser visits it, and could replay it. No cookie attribute prevents this. Accept it for development and say so; a dedicated name such as `mediarr.localhost` might separate it, unverified.

### Host, Origin and cross-site requests

- Session routes and protected routes require `Host` to be exactly `127.0.0.1`, `localhost` or `[::1]` with the bound port. This is meant to stop a hostile name that resolves to loopback (DNS rebinding); it is our reasoning, no source was read. The health route is exempt, since the health check sends `Host: localhost`.
- `POST` and `DELETE` also require: `Origin` present and equal to `http://` plus that `Host`; `Sec-Fetch-Site`, if sent, equal to `same-origin`; a header `X-Mediarr-Request: 1`; and for `POST`, `Content-Type: application/json`.
- No CORS headers. These apply to sign-in too, against login CSRF. `SameSite` alone is not enough: another port is the same site.

The [OWASP CSRF guidance](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html) supports origin checks, Fetch Metadata with a fallback, and custom headers for script requests. A synchroniser token is left out; review whether to add one.

### Admission limits

| Limit | Value |
|---|---|
| Sign-in body | 4 KiB, received within 10 seconds (the server has no body timeout today) |
| Password verifications at once | 1, off the async threads; a second is refused, not queued |
| After 5 consecutive failures | Wait 1 s, doubling to at most 15 minutes, answered with `429` and `Retry-After` |
| After 100 consecutive failures | Sign-in disabled until restart |
| Accepted hash | Exactly the current form: Argon2id, version 19, m=19456, t=2, p=1, 16-byte salt, 32-byte result, bounded length. Anything else fails startup |

An attempt is counted before it is verified, so parallel requests cannot outrun the counter. As built, each wait is also counted from that moment, so a slow verification uses up part of it. GPT kept this for local development (30 December 2026); **revisit before any remote sign-in**. There is one counter, not one per name or address. NIST limits consecutive failures to 100 by disabling the authenticator; a counter that restart clears **does not meet that** and is acceptable only because a remote party cannot reach or restart the server. Another local user can lock the owner out until restart.

### Failures, logs and secrets

- Unknown name, wrong password and input outside the rules all answer `401` with the same body. Each runs one verification, against a fixed dummy hash where there is no matching account.
- Throttled and busy answers do not depend on the name.
- Logs record sign-in, sign-out, failure counts and throttling. Never a name as typed (people type passwords there), password, body, cookie or session value, in any form.

### Passwords chosen under weak or unknown screening

Nothing records how the existing password was screened, and adding that would be a migration. Instead, after a **correct** password, apply the current rules and the operator file to it. If it is now refused, give no session and say to run the reset command. A bad file refuses sign-in. This costs no write and follows later changes to the rules at the next sign-in; existing sessions are unaffected until restart.

This is a check at use, not proof of coverage. Without an operator file only the built-in rules apply, and the milestone claims no conformance. NIST requires a forced change only on evidence of compromise; refusing a listed password here is stricter and is the operator's choice of list.

### Reset

`mediarr admin reset-password`, part of this milestone, since sign-in makes a forgotten password matter.

- Typed at a terminal, with the server stopped (instance lock) and the owner-only check.
- Names the account and asks for confirmation, then applies the same rules and file as `create`.
- Replaces only the hash, in one transaction followed by a checkpoint, with the same three outcomes as `create`: not changed, uncertain, or written but not checkpointed.
- Whoever can write the configuration directory can reset it; that is the authority model.
- Restoring an older backup, or a recovery that loses the change, brings the **old password** back. Documentation and the command must say to reset again. A compromised password stays in old backups' hashes.

## Verification

Synthetic accounts, temporary directories and loopback only.

| Threat | Test |
|---|---|
| Exposure by configuration | Flag off: no routes. Non-loopback bind, no account, open permissions, unknown role or altered hash parameters: startup fails |
| Missing authorization | Every API route without, with an expired, forged and signed-out cookie |
| Guessing and overload | Backoff and cap with an injected clock; parallel attempts; second verification refused; oversized and slow bodies |
| Account discovery | Identical status, headers and body; one verification each |
| Cross-site | Wrong or missing `Host`, `Origin`, header and content type; `same-site` from another port; no state change |
| Fixation and expiry | Planted cookie ignored; new value each time; idle, absolute, clock jumps, ninth session, restart |
| Weak or listed password | Listed after creation; damaged file; no session either way |
| Reset | Running server, piped input, listed password, failure and crash points, old password refused, restore brings it back |
| Leaks | Canary name, password and token absent from captured logs, responses and files |
| No writes | Database bytes and empty log unchanged after a full session |
| Browser | Chromium and Firefox, both addresses: cookie stored, sent and cleared |

## Dependencies

Random bytes need `getrandom` as a direct dependency; 0.4.4 is already in the lockfile. Nothing else new is expected: tokens are compared in constant time by hand and hex needs no library. To be confirmed at implementation.

## For review

1. A switch plus loopback-only, with Docker excluded.
2. Accept the port-sharing exposure, or try `mediarr.localhost` first.
3. Accept an in-memory failure cap that restart clears.
4. Checking the password again at sign-in.
5. Custom header and origin checks without a synchroniser token.
6. Reset in the same milestone.

## Sources

[NIST SP 800-63B-4](https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-63B-4.pdf) (password blocklist, rate limiting 3.2.2, reauthentication 2.1 and 5.2, cookies 5.1.1: overall timeout at most 30 days at AAL1, inactivity optional); OWASP [session](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html), [authentication](https://cheatsheetseries.owasp.org/cheatsheets/Authentication_Cheat_Sheet.html) and [password storage](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) sheets. Timeouts and limits above are chosen values, not quotations. The cookie draft read has expired; check for its RFC.
