# Linux and container testing

The development PC has no Linux, so these checks run in a throwaway virtual machine. Nothing here needs elevation, a reboot, a change to Windows features or publishing the source.

## The machine used on 31 December 2026

| Item | Value |
|---|---|
| Emulator | QEMU 11.2.0, the Windows build linked from [qemu.org](https://www.qemu.org/download/) (`qemu-w64-setup-20261218.exe`, checked against its published SHA-512), unpacked with 7-Zip and never installed. QEMU is GPL-2.0 and is a tool only: nothing of it is part of Mediarr |
| Guest | Debian 13 `generic` cloud image (checked against Debian's `SHA512SUMS`), kernel 6.12.122 |
| Size | 8 virtual CPUs, 6 GiB, 40 GiB sparse disk; about 8 GB used on the host including downloads |
| Speed | Software emulation only. Do not take performance figures from it |
| Docker | Debian's `docker.io` 26.1.5 and `docker-buildx` 0.13.1 |
| Native tools | Rust 1.101.0 and Node 22.24.0, both checksummed |
| Isolation | SSH forwarded on host loopback with a throwaway key; no host folder shared. The guest has outbound network access, including to services on the host's loopback |

Both checksums come from the same servers as the files. The QEMU installer's signature did not validate to a trusted root on this PC, and the Debian checksum file is not signed.

The scripts and disk are in `%LOCALAPPDATA%\MediarrLinux`, outside the repository. `scripts/start-vm.ps1` there starts the machine and `scripts/g.sh` runs a command in it. The folder can be deleted when no longer wanted.

## Running the checks

Copy `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `rust-toolchain.toml`, `Dockerfile`, `.dockerignore`, `crates`, `frontend` (without `node_modules` and `dist`) and `scripts` into the guest. As an ordinary user:

```sh
(cd frontend && npm ci && npm run check && npm run lint && npm run format:check && npm test && npm run build)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
python3 scripts/smoke.py target/release/mediarr
```

Then the container, as root because it gives the test folder to the container's user:

```sh
sudo bash scripts/container_smoke.sh
```

The script uses only folders it creates and needs port 8967 free (or set `PORT`). It talks to the local Docker socket only, whatever context or `DOCKER_HOST` is set; names its image and container after its own scratch folder; refuses if either name is taken; and removes only what carries that run's label.

`sudo bash scripts/container_smoke_test.sh` checks its failure paths with a stand-in for Docker: taken names, a failed build or start, a shell in the image, remote settings and a server that never answers.

## Results on 31 December 2026

- Native: web checks and 103 web tests, format, lint, 191 Rust tests (2 ignored), locked release build and smoke, including `SIGTERM` shutdown.
- Container: all 30 checks of `container_smoke.sh`, repeated after its hardening with a remote Docker host and context configured. The image is 33.3 MB uncompressed. Rebuilt the same day with the indexer transport and its libraries: 33,354,914 bytes, smoke script passed again; native checks passed with 228 Rust tests (2 ignored). The server does not call the transport, so the image's certificate roots are still unused. Its failure paths are checked by `container_smoke_test.sh`, against a stand-in rather than a failing daemon.
- By hand: `admin create` through `docker run -it`, with the password not echoed; the README's commands as written; a kill followed by a start. `docker stats` showed 1.4 MiB for the idle server, and stopping took about 1 s. Both are emulated figures.

## What this found

- Several tests assumed the default file permissions of the machine. They now set them.
- About 3 % of runs of one test file failed with "in use". A child process started by another test thread can briefly share a lock that was just released. One thread at a time: 0 of 300 runs; default: 8 of 300; after the fix: 0 of 300. The same cause probably explains one failure to bind a just-freed port.
- A new Docker named volume, or a folder owned by root, is refused: the folder must belong to user 65532.

## Not covered

Docker 28 or later, Docker Desktop, rootless Docker, `compose`, ARM, real hardware speed or memory, a NAS or network file system, power loss, SELinux or AppArmor policy of other distributions, image vulnerability scanning and an SBOM, `SIGINT`, and sign-in in a container (not supported).
