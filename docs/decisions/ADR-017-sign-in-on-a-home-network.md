# ADR-017: sign-in on a home network

Status: accepted. The owner asked for the sign-in Radarr and Sonarr use (31 December 2026).
GPT approved it with two changes: it is opt-in, and the first account needs a setup code.

## What is built

`MEDIARR_SIGNIN=lan` serves a browser sign-in form over plain HTTP. Without it (unset,
empty or `off`) the server has no sign-in routes, so an upgrade adds nothing to a network.

- **First account.** While there is no account, each start makes a setup code of 80 random
  bits and writes it to the server's log, and nowhere else. It lasts 30 minutes, works once,
  and nothing is hashed or written without it. A restart makes a new one. With an account, or
  a database that cannot be read, there is no code and no setup. `admin create` and
  `admin reset-password` remain, with the server stopped.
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
  device on the network could otherwise cause. Wrong setup codes earn no wait: the code is
  too long to guess.
- **Passwords** keep the 15-character minimum and built-in refusals of ADR-005. A
  `password-blocklist.txt` is used when present but is not required.

## Limits

- **Plain HTTP is not private.** Whoever can read the network can read the password and the
  session cookie, and use the cookie. OWASP's
  [Session Management Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)
  calls for HTTPS throughout a session; this mode does not provide it. Do not forward the port
  on a router. HTTPS stays a later mode, with its own cookie name and no falling back to this.
- Cookies are not separated by port: other programs on the same address receive this cookie.
- Anyone who can read the container's log before the first account exists can create it.
- A device on the network can slow the owner's sign-in by failing on purpose.
- One account. Household accounts that the administrator approves are a later slice
  (specification section 14).

This replaces, for this mode only, the loopback and `Secure` cookie limits of
[ADR-007](ADR-007-sign-in.md) and the HTTPS proxy proposed in
[ADR-015](ADR-015-sign-in-from-another-device.md). The development sign-in is unchanged, and
the test search stays with it.
