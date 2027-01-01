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

Open `http://your-nas-ip:8967` straight after deploying, and create your account with a
user name and a password of at least 15 characters. **Do this before telling anyone else
the address:** whoever creates the account first controls Mediarr. This is also true after updating an
install that has the sign-in line but never had an account made. After that, sign in with
your name and password. If a new installation already asks you to sign in, someone else got
there first: run `docker compose run --rm mediarr admin reset-password` with Mediarr stopped.

**Titles.** The Titles page finds films, shows and anime with their posters. It needs your own
free TMDB token, for personal use: make an account at themoviedb.org, open Settings, then API,
and copy the **API Read Access Token**. Releases for a title come from Prowlarr, below, which is
connected on the Releases page.

**Search.** Once signed in, enter your Prowlarr address and its API key (Prowlarr, Settings,
General). With both in the same `arr` network the address is `http://prowlarr:9696`; otherwise
use `http://your-nas-ip:9696`. Searching downloads nothing.

**Home network only.** The page is not encrypted, so someone on the same network could read
your password: use one you use nowhere else, and do not forward the port on your router
([ADR-017](decisions/ADR-017-sign-in-on-a-home-network.md)). Sign-in lasts 7 days unused and
ends when Mediarr restarts. There is nothing to manage yet once you are in.

- Use the address with numbers. To use a name such as `tower.local`, add
  `- MEDIARR_ALLOWED_HOSTS=tower.local`, or the page is refused.
- Forgotten password: stop the container, then run
  `docker compose run --rm mediarr admin reset-password`.
- If the log says other users can reach the configuration directory, the folder was made with
  wider permissions. Run the `chmod` it names, or use a new, empty folder.
- `TZ` has no effect yet.
- With `MEDIARR_SIGNIN=off`, the address shows only "Mediarr is running".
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
