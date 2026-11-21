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

FROM rust:1.99-slim-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake clang pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# Queries are checked against the committed .sqlx data; no database needed.
ENV SQLX_OFFLINE=true
COPY . .
# Built into the binary by the embed-web feature. Touched, because cargo
# decides whether to embed it again by mtimes, and a cached layer of the
# web stage keeps those of an older build: without this, a binary built
# earlier from a newer web/ could keep that build.
COPY --from=web /web/dist web/dist
RUN find web/dist -exec touch {} +
# Railway passes the deployed commit as a build argument of this name; .git
# isn't in the context.
ARG RAILWAY_GIT_COMMIT_SHA=""
ENV UNA_BUILD_COMMIT=$RAILWAY_GIT_COMMIT_SHA
RUN cargo build --release --locked -p una --features embed-web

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
