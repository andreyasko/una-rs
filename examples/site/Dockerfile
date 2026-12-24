# syntax=docker/dockerfile:1
# The site's server image, as una-rs's own release image is built: the
# binary with ffmpeg beside it, run by a user that isn't root. `serve`,
# `worker` and `migrate` are commands of this one image.
#
# This example's una-rs crates are paths into the checkout around it, so it
# builds from that checkout's root:
#   docker build -f examples/site/Dockerfile .
# A site in its own repository, its una-rs crates a git tag, builds from its
# own root with --build-arg SITE=. Add --ssh default when cargo has to fetch a
# private repository inside the build (the RUN below mounts the agent).

FROM rust:1.99-slim-bookworm AS build
# aws-lc-sys compiles C with cmake and generates its bindings with clang;
# git and ssh fetch git dependencies.
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake clang pkg-config git openssh-client \
    && rm -rf /var/lib/apt/lists/*
ARG SITE=examples/site
WORKDIR /src
# The site's queries are checked against its .sqlx/, una-rs's against
# una-rs's: no database is needed.
ENV SQLX_OFFLINE=true CARGO_NET_GIT_FETCH_WITH_CLI=true
COPY . .
ARG UNA_BUILD_COMMIT=""
ENV UNA_BUILD_COMMIT=$UNA_BUILD_COMMIT
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    --mount=type=ssh \
    mkdir -p ~/.ssh && ssh-keyscan github.com >> ~/.ssh/known_hosts 2>/dev/null; \
    cd "$SITE" \
    && cargo build --release --locked -p site --target-dir /src/target \
    && cp /src/target/release/site /usr/local/bin/site

FROM debian:bookworm-slim
# ca-certificates for S3, SMTP and outbound links over TLS; ffmpeg (with
# ffprobe) for video jobs, which otherwise serve the original file.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists/*
RUN groupadd --gid 65532 una \
    && useradd --uid 65532 --gid una --home-dir /var/lib/una --no-create-home --shell /usr/sbin/nologin una \
    && install -d -o una -g una /var/lib/una /var/lib/una/data
COPY --from=build /usr/local/bin/site /usr/local/bin/site
# Relative paths in the configuration (media.local_path is data/media) land
# under /var/lib/una/data: mount a volume there to keep local files.
WORKDIR /var/lib/una
USER una
ENV UNA_ENVIRONMENT=production \
    UNA_HTTP__BIND=0.0.0.0:8080 \
    UNA_HTTP__ADMIN_BIND=127.0.0.1:9464
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/site"]
CMD ["serve"]
