# syntax=docker/dockerfile:1
# una and the fan-out load tool for a run on Linux beside the compose
# database (load/README.md, "On Linux").

FROM rust:1.99-slim-bookworm AS build
WORKDIR /src
ENV SQLX_OFFLINE=true
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p una -p una-fanout \
    && cp target/release/una target/release/una-fanout /usr/local/bin/

FROM debian:bookworm-slim
# `ps` for the load tool's CPU and memory samples.
RUN apt-get update && apt-get install -y --no-install-recommends procps ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/una /usr/local/bin/una-fanout /usr/local/bin/
COPY load/linux/run.sh /usr/local/bin/una-load
ENTRYPOINT ["/usr/local/bin/una-load"]
