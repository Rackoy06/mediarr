# syntax=docker/dockerfile:1

FROM node:22-trixie-slim@sha256:45721e27b64d8e502e2f73c1662ecc4ec1e21da6c750402cbff7b508b4e42298 AS web
WORKDIR /src/frontend
COPY frontend/.npmrc frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/ ./
# The commit of this build, for the link to its source.
ARG REVISION=main
RUN VITE_REVISION="$REVISION" npm run build

FROM rust:1.101.0-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY --from=web /src/frontend/dist/ frontend/dist/
RUN cargo build --release --locked --package mediarr-app
# Tells the program that it is in this image. A variable could be overridden, a file not.
RUN touch /mediarr-container
# The licence files of what is distributed (deploy/NOTICES.md). A library without one stops
# the build, so that it is looked at.
RUN set -eu; mkdir -p /notices/crates; cp -r "$(rustc --print sysroot)/share/doc/rust" /notices/rust; \
    cd /usr/local/cargo/registry/src/*/; \
    for crate in *; do \
        files=$(find "$crate" -maxdepth 1 -type f \( -iname 'licen*' -o -iname 'copying*' -o -iname 'notice*' -o -iname 'unlicense*' \)); \
        [ -n "$files" ] || { echo "no licence file in $crate"; exit 1; }; \
        mkdir "/notices/crates/$crate"; cp $files "/notices/crates/$crate/"; \
    done

# Distroless: the C runtime, CA certificates and time zones, with no shell or package manager.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=build /src/target/release/mediarr /usr/local/bin/mediarr
COPY --from=build /mediarr-container /etc/mediarr-container
COPY --from=build /notices/ /usr/share/doc/mediarr/
COPY --from=web /src/frontend/node_modules/svelte/LICENSE.md /usr/share/doc/mediarr/web/svelte.md
COPY --from=web /src/frontend/node_modules/vite/LICENSE.md /usr/share/doc/mediarr/web/vite.md
COPY deploy/NOTICES.md /usr/share/doc/mediarr/NOTICES.md
COPY LICENSE /usr/share/doc/mediarr/LICENSE
# Published ports cannot reach loopback inside the container.
ENV MEDIARR_CONFIG_DIR=/config MEDIARR_BIND=0.0.0.0:8967
EXPOSE 8967
# Starts as root only to switch to PUID and PGID, which default to 65532 (ADR-016).
USER 0:0
# There is deliberately no VOLUME: a forgotten /config mount must fail instead of hiding data loss.
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s CMD ["/usr/local/bin/mediarr", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/mediarr"]
# Makes the database when /config is an empty mount. Any command given to the container replaces it.
CMD ["--initialize-new-volume"]
