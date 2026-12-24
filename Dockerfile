# syntax=docker/dockerfile:1
FROM rust:1.99-slim-trixie AS source
WORKDIR /src
COPY . .

# CI runs this stage before building the image. The tests need the Postgres
# named by THINGY_TEST_DATABASE_URL, so build it with `--network host`.
FROM source AS check
RUN rustup component add rustfmt clippy
ARG THINGY_TEST_DATABASE_URL
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo fmt --all --check \
    && cargo clippy -p thingy-server -p thingy-proto --all-targets -- -D warnings \
    && THINGY_TEST_DATABASE_URL="$THINGY_TEST_DATABASE_URL" cargo test -p thingy-server -p thingy-proto

FROM source AS build
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --package thingy-server --bin thingy-server --bin thingy-admin \
    && cp target/release/thingy-server target/release/thingy-admin /usr/local/bin/

FROM node:lts-trixie-slim AS node
FROM ghcr.io/astral-sh/uv:0.14.0 AS uv
FROM oven/bun:1.5.0-slim AS bun

FROM ubuntu:26.04
ARG TARGETARCH
ARG TGCLI_VERSION=v0.4.4
# The tools server_run_command offers: a shell with the usual tools, Node,
# uv and Bun (for npx, uvx and bunx MCP servers), tgcli/tgcli-mcp (for the
# official Telegram app) and agent-browser with Chrome for Testing. tini reaps
# what commands leave behind.
RUN export DEBIAN_FRONTEND=noninteractive \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates tini bash curl git python3 jq procps fonts-liberation passwd libatomic1 unzip \
        libasound2t64 libatk-bridge2.0-0t64 libcups2t64 libdrm2 libgbm1 libgtk-3-0t64 \
        libnss3 libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libxkbcommon0 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir /data
RUN arch="${TARGETARCH:-$(dpkg --print-architecture)}" \
    && curl -fsSL "https://github.com/dgrr/tgcli/releases/download/${TGCLI_VERSION}/tgcli-linux-${arch}" -o /usr/local/bin/tgcli \
    && curl -fsSL "https://github.com/dgrr/tgcli/releases/download/${TGCLI_VERSION}/tgcli-mcp-linux-${arch}" -o /usr/local/bin/tgcli-mcp \
    && chmod +x /usr/local/bin/tgcli /usr/local/bin/tgcli-mcp \
    && tgcli --version \
    && tgcli-mcp --version
COPY --from=node /usr/local/bin/node /usr/local/bin/
COPY --from=uv /uv /uvx /usr/local/bin/
COPY --from=bun /usr/local/bin/bun /usr/local/bin/
RUN ln -s bun /usr/local/bin/bunx && uv --version && bun --version
COPY --from=node /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && npm install -g agent-browser@0.45.1 \
    && npm cache clean --force \
    && agent-browser install \
    && ln -s "$(find /root/.agent-browser/browsers -type f -name chrome -print -quit)" /usr/bin/chromium \
    && chromium --version \
    && rm -rf /var/lib/apt/lists/* \
    && agent-browser --version \
    && printf '%s\n' 'PATH="/data/workspace/.npm-global/bin:/data/workspace/.uv/bin:/data/workspace/.bun/bin:$PATH"' > /etc/profile.d/thingy.sh
COPY --from=build /usr/local/bin/thingy-server /usr/local/bin/thingy-admin /usr/local/bin/
COPY deploy/entrypoint.sh /usr/local/bin/thingy-entrypoint
# Runs the server as root: it owns this container and its commands may
# install and run anything in it.
WORKDIR /data
# The server shuts down cleanly on ctrl-c only; tini passes it on.
STOPSIGNAL SIGINT
ENTRYPOINT ["tini", "--", "thingy-entrypoint"]
CMD ["/data/config.toml"]
