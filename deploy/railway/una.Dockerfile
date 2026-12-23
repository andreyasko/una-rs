# syntax=docker/dockerfile:1
# una-rs on Railway. Unlike the root Dockerfile, which is the release image:
# no BuildKit cache mounts (Railway wants its own cache ids), root, so the
# process can write to a volume Railway mounts as root, and one process that
# serves, runs jobs and migrates.

# The web app (web/): static files the server embeds and serves. The
# image fails when an inline script has no CSP hash or the first load
# grows past its budget.
FROM node:24-bookworm-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build && npm run check-build && npm run budget

# The sync core's worker (docs/web-offline.md, "The build"): the core in
# WebAssembly with SQLite, its glue and the worker's script, put into the
# web app's build by scripts/build-sync-core.sh, then held to its budget.
# The tools first, so a change to the sources reuses them: the wasm target
# and llvm-tools of the pinned toolchain (its llvm-ar writes the symbol
# table SQLite's archive needs), wasm-bindgen-cli at the crate's
# wasm-bindgen version, binaryen 133's wasm-opt (Debian's is older), clang
# for SQLite's C, and node from the web stage for the worker's script.
FROM rust:1.99-slim-bookworm AS sync-core
ARG TARGETARCH
RUN apt-get update \
    && apt-get install -y --no-install-recommends clang curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup target add wasm32-unknown-unknown && rustup component add llvm-tools
RUN cargo install wasm-bindgen-cli --version 0.2.130 --locked
RUN case "$TARGETARCH" in amd64) arch=x86_64 ;; arm64) arch=aarch64 ;; \
        *) echo "no binaryen release for $TARGETARCH" >&2; exit 1 ;; esac \
    && curl -fsSL "https://github.com/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-$arch-linux.tar.gz" \
        | tar -xz -C /opt \
    && ln -s /opt/binaryen-version_133/bin/wasm-opt /usr/local/bin/wasm-opt
COPY --from=web /usr/local/bin/node /usr/local/bin/node
COPY . .
COPY --from=web /web/dist web/dist
COPY --from=web /web/node_modules web/node_modules
RUN scripts/build-sync-core.sh \
    && node web/scripts/budget.mjs --require-sync

FROM rust:1.99-slim-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake clang pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# Queries are checked against the committed .sqlx data; no database needed.
ENV SQLX_OFFLINE=true
COPY . .
# Built into the binary by the embed-web feature, with the sync core's
# worker in it. Touched, because cargo decides whether to embed it again by
# mtimes, and a cached layer of the web stage keeps those of an older
# build: without this, a binary built earlier from a newer web/ could keep
# that build.
COPY --from=sync-core /src/web/dist web/dist
RUN find web/dist -exec touch {} +
# Railway passes the deployed commit as a build argument of this name; .git
# isn't in the context.
ARG RAILWAY_GIT_COMMIT_SHA=""
ENV UNA_BUILD_COMMIT=$RAILWAY_GIT_COMMIT_SHA
RUN cargo build --release --locked -p una --features embed-web,otel

FROM debian:bookworm-slim
ARG RAILWAY_GIT_COMMIT_SHA=""
LABEL org.opencontainers.image.revision=$RAILWAY_GIT_COMMIT_SHA
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/una /usr/local/bin/una
ENV UNA_ENVIRONMENT=production \
    UNA_HTTP__BIND=0.0.0.0:8080 \
    UNA_HTTP__ADMIN_BIND=127.0.0.1:9464
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/una"]
# One instance serves, runs jobs and applies migrations before starting.
CMD ["serve", "--with-worker", "--migrate"]
