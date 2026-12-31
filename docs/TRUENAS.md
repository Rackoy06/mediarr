# Trying Mediarr on TrueNAS SCALE with Dockge

Written for the owner's setup and **not yet run on TrueNAS**. The image was checked in a Debian machine ([Linux testing](LINUX_TESTING.md)).

**What you will see:** the status page only. Sign-in, and with it the test search, does not work from another device yet ([ADR-015](decisions/ADR-015-sign-in-from-another-device.md)). The page has no sign-in: anyone on your home network who opens the address sees that Mediarr is running. Do not forward the port from your router.

Use a new, empty folder. Never point Mediarr at a media folder or another app's data.

## Once

1. On GitHub, create a **classic** personal access token with only the `read:packages` scope. It lets the NAS download the private image. Keep it to yourself; do not paste it into a chat.
2. In the TrueNAS shell, replacing `POOL` with your pool's name:

```sh
sudo docker login ghcr.io -u Rackoy06      # paste the token when asked for a password
sudo docker pull ghcr.io/rackoy06/mediarr:latest
sudo mkdir -p /mnt/POOL/mediarr-test/config
sudo chown 65532:65532 /mnt/POOL/mediarr-test/config
sudo chmod 700 /mnt/POOL/mediarr-test/config
sudo docker run --rm -v /mnt/POOL/mediarr-test/config:/config ghcr.io/rackoy06/mediarr:latest init
```

The last command should say `Created the database.` Docker keeps the token on the NAS in root's Docker settings; `sudo docker logout ghcr.io` removes it.

## In Dockge

Create a stack named `mediarr` with this file, then deploy it:

```yaml
services:
  mediarr:
    image: ghcr.io/rackoy06/mediarr:latest
    restart: unless-stopped
    read_only: true
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    volumes:
      - /mnt/POOL/mediarr-test/config:/config
    ports:
      - "8967:8967"
```

Open `http://<your NAS address>:8967`. Expect "Mediarr is running", and the container shown as healthy after about half a minute.

## A newer build

Dockge's own update may not have your registry login. In the TrueNAS shell run `sudo docker pull ghcr.io/rackoy06/mediarr:latest`, then deploy the stack again in Dockge.

## If it does not work

Send the exact message from the shell or the Dockge log. If it mentions permissions, the folder's dataset may use access lists that override `chown` and `chmod`.
