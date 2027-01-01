# ADR-017: sign-in on a home network

Status: accepted. The owner asked for the sign-in Radarr and Sonarr use (31 December 2026).
GPT approved it with two changes: it is opt-in, and the first account needed a setup code.

Changed 1 January 2027: the owner removed the setup code. In a busy Dockge stack the log
buried it, and the person installing Mediarr opens it first. The owner was told that until
the account exists anyone who can reach the page can create it, and accepted that.

## What is built

The container serves a browser sign-in form over plain HTTP unless `MEDIARR_SIGNIN=off`,
which leaves no sign-in routes. A native run needs `MEDIARR_SIGNIN=lan`. On by default in the
container since 1 January 2027, by the owner's choice: updating an install without the line
adds the sign-in page, and its first visitor takes the account.

- **First account.** While there is no account, the first valid request makes the
  administrator, and only one can. This includes an existing installation with the mode
  already on and no account. With an account there is no setup, and with a database that
  cannot be read the server does not start. `admin create` and `admin reset-password`
  remain, with the server stopped.
- **Host.** Every request, pages included, must name a private or loopback address (and
  100.64.0.0/10, which Tailscale uses), `localhost`, or a name in `MEDIARR_ALLOWED_HOSTS`,
  written the one way a browser writes it. Forwarded headers are ignored. This stops another
  web page reaching Mediarr through its own domain name. It proves nothing about where a
  request comes from.
- **Changes** need `Origin` to be the same host and port as `Host`, the custom header and a
  JSON body.
- **Session.** Cookie `mediarr_session`, `HttpOnly`, `SameSite=Strict`, host only. It ends
  after 7 days unused, 30 days in all, or a restart. At most 8 at once.
- **Guessing.** One password or account is checked at a time. After 5 failures the wait
  doubles up to 60 seconds, counted from the failure. There is no permanent stop, which any
  device on the network could otherwise cause.
- **Passwords** keep the 15-character minimum and built-in refusals of ADR-005. A
  `password-blocklist.txt` is used when present but is not required.

- **File permissions.** Changed 1 January 2027 after a TrueNAS install refused to start:
  in the container, this mode and the account commands remove group and other access from
  the directory and database files, under the instance lock, on handles opened without
  following links. Owner bits stay, links are left alone, and where the host will not allow
  it they still refuse. Tests use POSIX modes; no TrueNAS access list has been tested.

## Limits

- **Plain HTTP is not private.** Whoever can read the network can read the password and the
  session cookie, and use the cookie. OWASP's
  [Session Management Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)
  calls for HTTPS throughout a session; this mode does not provide it. Do not forward the port
  on a router. HTTPS stays a later mode, with its own cookie name and no falling back to this.
- Cookies are not separated by port: other programs on the same address receive this cookie.
- Until the first account exists, anyone who can reach the page can take it. Someone who
  finds a sign-in form instead of account creation on a new installation was not first:
  `admin reset-password` with the server stopped takes the account back.
- A device on the network can slow the owner's sign-in by failing on purpose.
- One account. Household accounts that the administrator approves are a later slice
  (specification section 14).

This replaces, for this mode only, the loopback and `Secure` cookie limits of
[ADR-007](ADR-007-sign-in.md) and the HTTPS proxy proposed in
[ADR-015](ADR-015-sign-in-from-another-device.md). The development sign-in is unchanged, and
the test search stays with it.

## Remember me (1 January 2027)

The owner asked for a sign-in that lasts "until the user logs out by choice", restarts
included. It is a box that is off by default. Ticked, the SHA-256 of the session token and of
the password hash are written to `sessions.json`, private to its owner; the session has no
expiry on the server, and the cookie asks for the 400 days browsers allow, renewed on each
visit. Sign out, "Sign out everywhere" and `admin reset-password` end it. A sign-out that
cannot be written fails and says so. Unticked sessions are as before.

GPT advised a 30-day absolute expiry instead, following OWASP's guidance on session
expiry. The owner's instruction is kept. The cost: over plain HTTP, a cookie copied from
the network works until one of those three.
