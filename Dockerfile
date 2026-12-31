# syntax=docker/dockerfile:1

FROM node:22-trixie-slim@sha256:45721e27b64d8e502e2f73c1662ecc4ec1e21da6c750402cbff7b508b4e42298 AS web
WORKDIR /src/frontend
COPY frontend/.npmrc frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

FROM rust:1.101.0-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY --from=web /src/frontend/dist/ frontend/dist/
RUN cargo build --release --locked --package mediarr-app
# The marker a new named volume receives from the image (ADR-016).
RUN install -d -m 0700 /seed/config \
    && printf 'mediarr new volume marker 1\n' > /seed/config/.mediarr-new-volume \
    && chmod 0600 /seed/config/.mediarr-new-volume

# Distroless: the C runtime, CA certificates and time zones, with no shell or package manager.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=build /src/target/release/mediarr /usr/local/bin/mediarr
COPY --from=build --chown=65532:65532 /seed/ /
# Published ports cannot reach loopback inside the container.
ENV MEDIARR_CONFIG_DIR=/config MEDIARR_BIND=0.0.0.0:8967
EXPOSE 8967
USER nonroot
# There is deliberately no VOLUME: a forgotten /config mount must fail instead of hiding data loss.
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s CMD ["/usr/local/bin/mediarr", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/mediarr"]
