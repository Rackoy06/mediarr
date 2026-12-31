# Mediarr on TrueNAS SCALE with Dockge

The image is public. On 31 December 2026 the owner opened the status page from it; restart and
redeploy have not been reported from TrueNAS. GitHub runs [the compose file](../deploy/compose.yaml)
against each build before naming it.

Add this service to your stack and deploy. There is no token, folder or command to set up.
If the stack already has the `arr` network, leave out the last two lines.

```yaml
services:
  mediarr:
    image: ghcr.io/rackoy06/mediarr-server:latest
    container_name: mediarr
    environment:
      - PUID=568
      - PGID=568
      - TZ=Europe/London
    volumes:
      - ./configs/mediarr:/config
    ports:
      - 8967:8967
    networks:
      - arr
    restart: unless-stopped

networks:
  arr:
```

Open `http://your-nas:8967`. Expect "Mediarr is running", and the container shown as healthy
after about half a minute.

**It is a status page only so far.** Sign-in, and with it the test search, does not work from
another device yet ([ADR-015](decisions/ADR-015-sign-in-from-another-device.md)). The page
has no sign-in: anyone on your network who opens the address sees it. Do not forward the port
on your router.

- `TZ` has no effect yet.
- If the log says the folder holds files but no database, do not delete `mediarr.lock` to get
  past it before checking whether a database was lost. For a new installation, use a new,
  empty folder.
- The database is in `./configs/mediarr`, beside your other apps' folders. If that folder is
  emptied, renamed or mistyped, Mediarr starts new and empty without an error.
- To update, pull the image and redeploy, as for your other containers.
- If it does not start, send the message in the log. A dataset with access lists may stop
  Mediarr from taking over a new folder; the log then says which user it wanted.

## If you ran the earlier private trial

It used a volume named `mediarr-trial-config`. The block above starts fresh in
`./configs/mediarr` and leaves that volume alone. Remove the old stack; the token can be
revoked on GitHub.
