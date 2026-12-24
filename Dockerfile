# syntax=docker/dockerfile:1
# The release image of the server: `una` with ffmpeg beside it, run by a user
# that isn't root. `serve`, `worker` and `migrate` are commands of this one
# image; docs/operations.md says how to run them.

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
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install wasm-bindgen-cli --version 0.2.130 --locked
RUN case "$TARGETARCH" in amd64) arch=x86_64 ;; arm64) arch=aarch64 ;; \
        *) echo "no binaryen release for $TARGETARCH" >&2; exit 1 ;; esac \
    && curl -fsSL "https://github.com/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-$arch-linux.tar.gz" \
        | tar -xz -C /opt \
    && ln -s /opt/binaryen-version_133/bin/wasm-opt /usr/local/bin/wasm-opt
COPY --from=web /usr/local/bin/node /usr/local/bin/node
COPY . .
COPY --from=web /web/dist web/dist
COPY --from=web /web/node_modules web/node_modules
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    scripts/build-sync-core.sh \
    && node web/scripts/budget.mjs --require-sync

FROM rust:1.99-slim-bookworm AS build
# aws-lc-sys compiles C with cmake and generates its bindings with clang.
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
# .git isn't in the context, so the commit comes in as an argument:
# --build-arg UNA_BUILD_COMMIT=$(git rev-parse HEAD). Declared after COPY so
# a new commit doesn't invalidate the layers above.
ARG UNA_BUILD_COMMIT=""
ENV UNA_BUILD_COMMIT=$UNA_BUILD_COMMIT
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p una --features embed-web,otel \
    && cp target/release/una /usr/local/bin/una

FROM debian:bookworm-slim
# ca-certificates for S3, SMTP and outbound links over TLS; ffmpeg (with
# ffprobe) for video jobs, which otherwise serve the original file.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists/*
# The id distroless's nonroot had, so a volume written by the image this one
# replaces stays writable. Its mount point moves with the working directory,
# from /home/nonroot/data: docs/operations.md tells 0.5 sites to remount it.
RUN groupadd --gid 65532 una \
    && useradd --uid 65532 --gid una --home-dir /var/lib/una --no-create-home --shell /usr/sbin/nologin una \
    && install -d -o una -g una /var/lib/una /var/lib/una/data
COPY --from=build /usr/local/bin/una /usr/local/bin/una
# Relative paths in the configuration (media.local_path is data/media) land
# under /var/lib/una/data: mount a volume there to keep local files.
WORKDIR /var/lib/una
USER una
ENV UNA_ENVIRONMENT=production \
    UNA_HTTP__BIND=0.0.0.0:8080 \
    UNA_HTTP__ADMIN_BIND=127.0.0.1:9464
# /metrics has no sign-in: to scrape it, set UNA_HTTP__ADMIN_BIND to an address only
# the monitoring network reaches.
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/una"]
CMD ["serve"]
# Last, so a build that differs only in these reuses every layer above. None
# has a default the build could get wrong: an unset one is an empty label.
ARG UNA_BUILD_COMMIT=""
ARG UNA_BUILD_VERSION=""
ARG UNA_BUILD_SOURCE=""
LABEL org.opencontainers.image.title="una" \
      org.opencontainers.image.description="UNA community platform server" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version=$UNA_BUILD_VERSION \
      org.opencontainers.image.revision=$UNA_BUILD_COMMIT \
      org.opencontainers.image.source=$UNA_BUILD_SOURCE
