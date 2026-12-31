# Trying Mediarr on TrueNAS SCALE with Dockge

Written for the owner's setup and **not yet run on TrueNAS or Dockge**. On 31 December 2026 GitHub pulled this exact image back and ran [the compose file](../deploy/dockge-trial.yaml) with it: first start, status page, restart, recreate, and refusal after the database was removed.

**What you will see:** the status page only. Sign-in, and with it the test search, does not work from another device yet ([ADR-015](decisions/ADR-015-sign-in-from-another-device.md)). The page has no sign-in: **anyone on your home network** who opens the address sees that Mediarr is running. Do not forward the port on your router. Use it with nothing you want to keep.

## Once: download the private image

1. On GitHub, create a **classic** personal access token with only the `read:packages` scope and a short expiry. GitHub's [container registry documentation](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry) says the registry takes only classic tokens. The scope covers every package your account can read, so keep the token private and never paste it into a chat.
2. In the TrueNAS shell, run these one at a time. The token is typed at a prompt, so it is not in the command history. Signing out removes it from the NAS; the downloaded image stays.

```sh
sudo docker login ghcr.io -u Rackoy06
sudo docker pull ghcr.io/rackoy06/mediarr@sha256:3cb70c920f837cefb500a633a3dd5884d120b3037c26ee18679acf09fb4f6277
sudo docker logout ghcr.io
```

## In Dockge

Create a stack named `mediarr`, paste this, replace `NAS_ADDRESS` with the NAS's address on your home network (such as the one you open Dockge at), and deploy. There is no folder or `init` step.

```yaml
services:
  mediarr:
    image: ghcr.io/rackoy06/mediarr@sha256:3cb70c920f837cefb500a633a3dd5884d120b3037c26ee18679acf09fb4f6277
    command: ["--initialize-new-volume"]
    restart: unless-stopped
    read_only: true
    cap_drop: [ALL]
    security_opt: ["no-new-privileges:true"]
    ports:
      - "NAS_ADDRESS:8967:8967"
    volumes:
      - config:/config
volumes:
  config:
    name: mediarr-trial-config
```

## Check it

1. Open `http://NAS_ADDRESS:8967`. Expect "Mediarr is running", and the container shown as healthy after about half a minute. The log says `new volume: created an empty database`.
2. Restart the stack. The page comes back.
3. Take the stack down (not only stop) and deploy it again. The page comes back, and the new log does **not** say `created an empty database`: it kept the one it had.

## The volume

The database is in the Docker volume `mediarr-trial-config`. Restarting, redeploying and taking the stack down keep it.

- **Removing the volume destroys the database**, for example with `docker compose down -v`, `docker volume rm` or a prune that includes volumes.
- A removed, renamed or misspelled volume is made new and empty without any warning. Mediarr cannot tell that from a first start, so keep the `name:` line as it is.
- If the log says the directory `is not a new volume`, the database is missing from a used volume. Nothing is made or changed; send the message.

## A newer build

Repeat the download with the new reference, change `image:` in the stack and deploy again. Dockge cannot fetch a private image while you are signed out, so its update button will fail.

## If it does not work

Send the exact message from the shell or the Dockge log.

## Not this

A TrueNAS dataset path as `/config` still needs the folder ownership and `init` steps in the [README](../README.md#docker), and Mediarr refuses to start it with the argument above.
