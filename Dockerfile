# syntax=docker/dockerfile:1

FROM rust:1.99-slim-bookworm AS build
WORKDIR /src
# Queries are checked against the committed .sqlx data; no database needed.
ENV SQLX_OFFLINE=true
COPY . .
# .git isn't in the context, so the commit comes in as an argument:
# --build-arg UNA_BUILD_COMMIT=$(git rev-parse HEAD). Declared after COPY so
# a new commit doesn't invalidate the layers above.
ARG UNA_BUILD_COMMIT=""
ENV UNA_BUILD_COMMIT=$UNA_BUILD_COMMIT
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p una \
    && cp target/release/una /usr/local/bin/una

FROM gcr.io/distroless/cc-debian12:nonroot
ARG UNA_BUILD_COMMIT=""
LABEL org.opencontainers.image.revision=$UNA_BUILD_COMMIT
COPY --from=build /usr/local/bin/una /usr/local/bin/una
ENV UNA_ENVIRONMENT=production \
    UNA_HTTP__BIND=0.0.0.0:8080 \
    UNA_HTTP__ADMIN_BIND=127.0.0.1:9464
# /metrics has no sign-in: to scrape it, set UNA_HTTP__ADMIN_BIND to an address only
# the monitoring network reaches.
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/una"]
CMD ["serve"]
