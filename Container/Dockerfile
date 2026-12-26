# Copyright (c) 2026 the Sarita project authors
#
# The sarita-arena-runner image. Build it from the repository's folder:
#   docker build -t sarita-arena -f Container/Dockerfile .
# Three stages:
#   web   - Node builds the web interface (web/dist) and fetches esbuild's native binary;
#   build - Rust builds the runner with its default features and `serve`, embedding web/dist;
#   final - slim Debian with the runner, esbuild and tini, as a non-root user in /work.

ARG RUST_IMAGE=docker.io/library/rust:1.98.1-trixie
ARG NODE_IMAGE=docker.io/library/node:24-trixie-slim
ARG BASE_IMAGE=docker.io/library/debian:trixie-slim

FROM ${NODE_IMAGE} AS web
ARG ESBUILD_VERSION=0.25.12
WORKDIR /src/web
# Dependencies first (cached while package files are unchanged), then the sources.
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund --loglevel=error
COPY web/ ./
RUN rm -rf dist && npm run build && test -f dist/index.html
# esbuild for TypeScript mocks and scenarios: its native Linux binary (Go, static; needs no Node at run time).
WORKDIR /esbuild
RUN echo '{}' > package.json \
    && npm install --no-audit --no-fund --loglevel=error "esbuild@${ESBUILD_VERSION}" \
    && cp node_modules/@esbuild/linux-*/bin/esbuild /esbuild/esbuild-bin \
    && /esbuild/esbuild-bin --version

FROM ${RUST_IMAGE} AS build
WORKDIR /src
COPY . .
COPY --from=web /src/web/dist web/dist
# The registry and the target folder are cache mounts, so a rebuild after a source change is incremental; the
# binary is copied out of the cache in the same step.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    CARGO_PROFILE_RELEASE_STRIP=true cargo build --release --locked -p sarita-arena-cli --features serve \
    && cp target/release/sarita-arena-runner /usr/local/bin/sarita-arena-runner

FROM ${BASE_IMAGE}
# tini as process 1: passes Ctrl-C and `docker stop` on to the runner and reaps processes it does not wait for.
RUN apt-get update \
    && apt-get install -y --no-install-recommends tini \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 1000 --user-group arena \
    && mkdir -p /work && chown arena:arena /work
COPY --from=build /usr/local/bin/sarita-arena-runner /usr/local/bin/sarita-arena-runner
COPY --from=web /esbuild/esbuild-bin /usr/local/bin/esbuild
USER arena
WORKDIR /work
ENTRYPOINT ["/usr/bin/tini", "--", "sarita-arena-runner"]
CMD ["--help"]
