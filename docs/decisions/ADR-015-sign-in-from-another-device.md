# ADR-015: Sign-in from another device

- Status: **proposal only.** Nothing is implemented. Needs GPT's design review, then the owner's explicit approval: it changes who can reach sign-in.
- Date: 2026-12-31
- Would extend [ADR-007](ADR-007-sign-in.md), which allows sign-in on loopback only.

## Why now

The owner runs containers with Dockge on TrueNAS SCALE and browses from another device. A published container port then shows only the status page: no sign-in, so no setup view, database check or test search. Nothing signed-in can be tried where it will actually be used.

## Proposed: behind the operator's HTTPS reverse proxy, home network only

```
browser ── HTTPS ──> reverse proxy ── HTTP, private container network ──> Mediarr
```

| Point | Proposal |
|---|---|
| Switch | `MEDIARR_PUBLIC_ORIGIN=https://<name>[:port]`, off by default and separate from the development switch; both set is an error |
| Accepted | `Host` and `Origin` exactly that origin. `http`, a path or a second name is refused at start |
| Forwarded headers | Not read, so nothing is trusted from them |
| Cookie and CSRF | Unchanged: `__Host-`, `Secure`, `HttpOnly`, `SameSite=Strict`, origin and custom header |
| Exposure | Mediarr's port is not published; only the proxy shares its container network |
| Accounts | As now: one administrator made from a terminal, blocklist file required |

**What Mediarr cannot check:** that the hop to it is private, or that the proxy really serves HTTPS. A published Mediarr port would carry passwords in clear if someone typed its address; the `Host` check refuses that request, but only after it has crossed the network. The instructions must not publish the port.

## Must be decided before any code

1. **Guessing and lockout.** Today 100 failures stop sign-in until restart, so anyone on the network could lock the owner out, and a restart clears the count. Behind a proxy every client looks the same. Options: a capped delay with no full stop (weaker against NIST's limit); a persisted counter (needs the durability decision of [ADR-004](ADR-004-durability.md)); or per-client limits from a trusted proxy header (adds trust rules). ADR-007's delay counted during verification is also to be revisited.
2. **Sessions.** Proposed: stay in memory, so no database write is added.
3. **Public internet.** Proposed: not supported, stated plainly. It needs its own review.
4. **The test search.** Its fixed `127.0.0.1` boundary can stay: a sidecar running the test program in Mediarr's network namespace (`network_mode: "service:mediarr"`) reaches it. This needs a Python image in the trial file, not in Mediarr.
5. **Cost on the NAS.** Password hashing time and memory there are unmeasured.

## Alternatives

| Option | Why not first |
|---|---|
| TLS inside Mediarr with the operator's certificate | No proxy needed, but Mediarr takes on certificates and a TLS server, and the `ring` question of [ADR-013](ADR-013-indexer-transport.md) |
| SSH tunnel to a loopback bind | No new code, but needs a host network in Docker and is not how anyone would use it |
| Plain HTTP on the home network | Sends the password and session readable. Not offered |

## Tests it would need

Every refusal at start; wrong, missing and extra `Host` and `Origin`; forged forwarded headers ignored; lockout behaviour; a real reverse proxy with a throwaway certificate in the disposable VM; the three browsers; unchanged loopback development sign-in.

## Questions for the owner, after review

1. May Mediarr accept sign-in from other devices on your home network, over HTTPS?
2. Do you already run a reverse proxy with a certificate and a name for it (for example Nginx Proxy Manager, Traefik or Caddy), or Tailscale?
