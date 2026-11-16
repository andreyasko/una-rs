# syntax=docker/dockerfile:1
# NEO web (NEO_APP=web) or Studio (NEO_APP=studio) on Railway, built from
# `neo/` (.dockerignore leaves out node_modules, builds and .env files).
# yarn.lock is committed and the install keeps to it, as CI's does: an image
# gets the versions CI tested.

FROM node:24-bookworm

ARG NEO_APP=web
# Next reads these at build time: public variables are inlined, and Studio's
# /api/v1 rewrite is fixed when it builds.
ARG NEO_BACKEND=una-rs
ARG UNA_RS_URL
ARG APP_URL
ARG NEXT_PUBLIC_APP_URL
# The page builder's preview: Studio frames NEO's /studio-preview, and NEO
# allows only Studio to frame it (a header fixed when NEO builds).
ARG NEXT_PUBLIC_SITE_URL
ARG NEXT_PUBLIC_STUDIO_URL
ENV NEO_APP=$NEO_APP \
    NEO_BACKEND=$NEO_BACKEND \
    NEXT_PUBLIC_NEO_BACKEND=$NEO_BACKEND \
    UNA_RS_URL=$UNA_RS_URL \
    APP_URL=$APP_URL \
    NEXT_PUBLIC_APP_URL=$NEXT_PUBLIC_APP_URL \
    NEXT_PUBLIC_SITE_URL=$NEXT_PUBLIC_SITE_URL \
    NEXT_PUBLIC_STUDIO_URL=$NEXT_PUBLIC_STUDIO_URL \
    NEXT_TELEMETRY_DISABLED=1 \
    NODE_OPTIONS=--max-old-space-size=6144

WORKDIR /app
COPY . .
RUN corepack enable && yarn install --frozen-lockfile --non-interactive --network-timeout 600000
RUN if [ "$NEO_APP" = studio ]; then yarn workspace studio build; else yarn build; fi

ENV NODE_ENV=production
# `next start` listens on $PORT, which Railway sets.
CMD if [ "$NEO_APP" = studio ]; then cd apps/studio && exec ../../node_modules/.bin/next start -p "${PORT:-3020}"; \
    else cd apps/next && exec ../../node_modules/.bin/next start -p "${PORT:-3000}"; fi
