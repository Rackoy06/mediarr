# ADR-015: Sign-in from another device

- Status: **proposal only.** Nothing is implemented. GPT has reviewed it and recommends a limited trial, as written below. It still needs the owner's explicit approval: it changes who can reach sign-in.
- Date: 2026-12-31
- Would extend [ADR-007](ADR-007-sign-in.md), which allows sign-in on loopback only.

## Why now

The owner runs containers with Dockge on TrueNAS SCALE and browses from another device. A published container port then shows only the status page: no sign-in, so no setup view, database check or test search. Nothing signed-in can be tried where it will actually be used.

## Proposed: a limited trial, home network only, behind the operator's HTTPS proxy

```
browser ── HTTPS ──> reverse proxy ── HTTP, private container network ──> Mediarr
```

| Point | Proposal |
|---|---|
| Switch | `MEDIARR_PUBLIC_ORIGIN=https://<name>[:port]`, off by default and separate from the development switch; both set is an error |
| Origin | One canonical origin, validated at start: `https`, a name and optional port, no path, trailing slash, user name, query or second value |
| Accepted | `Host` exactly as the browser sent it and `Origin` exactly the canonical one |
| Forwarded headers | Ignored by Mediarr |
| Cookie and CSRF | Unchanged: `__Host-`, `Secure`, `HttpOnly`, `SameSite=Strict`, origin and custom header |
| Backend port | **Not published.** Mediarr shares a container network with the proxy only |
| Accounts | One administrator made from a terminal; blocklist file required |

The proxy must, as part of the trial:

- pass the original `Host` unchanged and strip forwarded headers a client sent;
- admit only the intended home network, with no port forwarded from the router;
- limit sign-in request rate, body size and time, before they reach Mediarr;
- serve Mediarr at the root of its name: no path prefix or rewriting.

**What Mediarr cannot check:** that the hop to it is private, that the proxy serves HTTPS, or that any of the proxy rules above are in place. A published backend port would carry a password in clear before the `Host` check refused it.

## Guessing and lockout

Keep one Argon2 verification at a time for the whole application, and a capped wait **counted from the failure**, not from the start of verification. Drop the full stop after 100 failures for this mode: anyone on the network could otherwise lock the owner out until a restart. Do not limit by client address inside Mediarr, which sees only the proxy. Per-client rate limiting is the proxy's job.

This is weaker than NIST's limit of 100 consecutive failures, and someone on the network can still slow the owner's sign-in while attacking. Both are accepted only for the trial. The counter stays in memory, so there are no database writes.

## Trial limits

- **Expiry:** the switch takes an end date, and Mediarr refuses to start in this mode after it and ends the mode if it passes while running. The length is for the owner to agree; two weeks is proposed.
- **Recovery:** unset the variable and restart. That returns to the status page, ends every session and changes no data. A forgotten password is reset with `admin reset-password` as now.
- **Public internet:** not supported.
- **Sessions:** in memory, as now.

## Acceptance before the trial

In the disposable virtual machine, with a real reverse proxy and a throwaway certificate:

- every refusal at start, and the expiry;
- wrong, missing, repeated and extra `Host` and `Origin`; cross-site requests; forged forwarded headers;
- the backend unreachable from the host and from every other container network, and no way past the proxy;
- the proxy's network restriction and limits, shown by refused requests;
- no password, cookie or session in Mediarr's or the proxy's logs, and none in the image or compose file;
- lockout behaviour, three browsers, unchanged loopback development sign-in, unchanged database bytes.

## The test search

Its fixed `127.0.0.1` boundary can stay: a sidecar running the test program in Mediarr's network namespace (`network_mode: "service:mediarr"`) reaches it. This needs a Python image in the trial file, not in Mediarr. Password hashing time on the NAS is unmeasured.

## Alternatives

| Option | Why not first |
|---|---|
| TLS inside Mediarr with the operator's certificate | No proxy needed, but Mediarr takes on certificates and a TLS server, and the `ring` question of [ADR-013](ADR-013-indexer-transport.md) |
| SSH tunnel to a loopback bind | Needs a host network in Docker and is not how anyone would use it |
| Plain HTTP on the home network | Sends the password and session readable. Not offered |

## Before asking for approval

Know what the owner actually has: a reverse proxy (which one), a name that resolves to it on the home network, and a certificate the browser trusts. Without those the trial cannot run. Then ask for explicit approval to build it.
