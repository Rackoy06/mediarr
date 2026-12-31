# Trying Mediarr on TrueNAS SCALE with Dockge

Written for the owner's setup and **not yet run on TrueNAS**. The image was checked in a Debian machine ([Linux testing](LINUX_TESTING.md)).

**What you will see:** the status page only. Sign-in, and with it the test search, does not work from another device yet ([ADR-015](decisions/ADR-015-sign-in-from-another-device.md)). The page has no sign-in: **anyone on your home network** who opens the address sees that Mediarr is running. Do not forward the port on your router.

`IMAGE` below means this exact build, which GitHub pulled back and started successfully on 31 December 2026:

```
ghcr.io/rackoy06/mediarr@sha256:790e15b698d879ec9e07550c74256660ba3a28f25cd7a3d553adbe57b0585ab2
```

It names one build for good; the `latest` tag changes.

## Once

1. On GitHub, create a **classic** personal access token with only the `read:packages` scope and a short expiry. GitHub's [container registry documentation](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry) says the registry takes only classic tokens. The scope covers every package your account can read, so keep the token private and never paste it into a chat.
2. In the TrueNAS shell, replace `POOL` with your pool's name and `IMAGE` with the reference above. The token is typed at a prompt, so it is not in the command history. Signing out afterwards removes it from the NAS; the downloaded image stays.

```sh
sudo docker login ghcr.io -u Rackoy06
sudo docker pull IMAGE
sudo docker logout ghcr.io
```

3. Make a new folder and the database. `mkdir` stops if the folder already exists, and nothing after it then runs. Do not reuse a folder, and never point this at media or another app's data.

```sh
D=/mnt/POOL/mediarr-trial-20261231
sudo mkdir "$D" && sudo chown 65532:65532 "$D" && sudo chmod 700 "$D" && sudo docker run --rm -v "$D":/config IMAGE init
```

The last command should say `Created the database.`

## In Dockge

Create a stack named `mediarr`, replace `IMAGE`, `POOL` and `NAS_ADDRESS` (the NAS's address on your home network, such as the one you open Dockge at), then deploy:

```yaml
services:
  mediarr:
    image: IMAGE
    restart: unless-stopped
    read_only: true
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    volumes:
      - /mnt/POOL/mediarr-trial-20261231:/config
    ports:
      - "NAS_ADDRESS:8967:8967"
```

Naming the address keeps the port off the NAS's other interfaces. Open `http://NAS_ADDRESS:8967`. Expect "Mediarr is running", and the container shown as healthy after about half a minute.

## A newer build

Repeat step 2 with the new reference, change `image:` in the stack and deploy again.

## If it does not work

Send the exact message from the shell or the Dockge log. If it mentions permissions, the folder's dataset may use access lists that override `chown` and `chmod`.
