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
    cargo build --release --package thingy-server --bin thingy-server \
    && cp target/release/thingy-server /usr/local/bin/

FROM node:lts-trixie-slim AS web
WORKDIR /src
COPY apps/diagrams/assets apps/diagrams/assets
COPY apps/desktop apps/desktop
RUN cd apps/desktop && npm ci --silent && npm run build

# agent-browser with `--stealth-attach`, which keeps sites from seeing that it
# drives their pages. Go back to its npm build once a release has it:
# https://github.com/vercel-labs/agent-browser/pull/2974
FROM rust:1.99-slim-trixie AS agent-browser
RUN apt-get update && apt-get install -y --no-install-recommends patch && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# Version 0.45.1, the same as the npm package below.
ADD https://github.com/vercel-labs/agent-browser.git#d0f06133e8e30f699c6ac7d435e4dd04c899beea .
COPY deploy/agent-browser-stealth-attach.patch /tmp/
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    patch -p1 < /tmp/agent-browser-stealth-attach.patch \
    && cargo build --release --locked --manifest-path cli/Cargo.toml \
    && cp cli/target/release/agent-browser /usr/local/bin/

FROM node:lts-trixie-slim AS node
FROM ghcr.io/astral-sh/uv:0.14.0 AS uv
FROM oven/bun:1.5.0-slim AS bun

FROM ubuntu:26.04
# The tools server_run_command offers: a shell with the usual tools, Node,
# uv and Bun (for npx, uvx and bunx MCP servers) and agent-browser with
# Lightpanda, plus Chrome for what Lightpanda cannot do. tini reaps what
# commands leave behind.
RUN export DEBIAN_FRONTEND=noninteractive \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates tini bash curl git python3 jq procps fonts-liberation passwd libatomic1 unzip \
        libasound2t64 libatk-bridge2.0-0t64 libcups2t64 libdrm2 libgbm1 libgtk-3-0t64 \
        libnss3 libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libxkbcommon0 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir /data
COPY --from=node /usr/local/bin/node /usr/local/bin/
COPY --from=uv /uv /uvx /usr/local/bin/
COPY --from=bun /usr/local/bin/bun /usr/local/bin/
RUN ln -s bun /usr/local/bin/bunx && uv --version && bun --version
COPY --from=node /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
COPY --from=agent-browser /usr/local/bin/agent-browser /tmp/agent-browser
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && npm install -g agent-browser@0.45.1 \
    && npm cache clean --force \
    && case "$(uname -m)" in x86_64) arch=x64 ;; *) arch=arm64 ;; esac \
    && mv /tmp/agent-browser "/usr/local/lib/node_modules/agent-browser/bin/agent-browser-linux-$arch" \
    && agent-browser --help | grep -q stealth-attach \
    && agent-browser --version \
    && printf '%s\n' 'PATH="/data/workspace/.npm-global/bin:/data/workspace/.uv/bin:/data/workspace/.bun/bin:$PATH"' > /etc/profile.d/thingy.sh
# The full Chrome, which agent-browser runs without a window: sites block the
# smaller chrome-headless-shell. `agent-browser` finds it as `chromium`. Its
# offers to save or change a password are off, as they could take the clicks
# from a page and do not show in its pictures.
COPY deploy/chromium.sh /usr/bin/chromium
RUN version=159.0.8154.112 \
    && case "$(uname -m)" in \
        x86_64) arch=linux64 sum=6b10f4a9d82f26bff4c2ad4884f3ff955245de7cd8c9ec0745eee485fdd2f4eb ;; \
        aarch64) arch=linux-arm64 sum=e843c235a8544e90d5db31d8113d49b3cffc40e57e3701280791a455c2994b5d ;; \
        *) echo "no Chrome build for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /tmp/chrome.zip "https://storage.googleapis.com/chrome-for-testing-public/$version/$arch/chrome-$arch.zip" \
    && echo "$sum  /tmp/chrome.zip" | sha256sum -c - \
    && unzip -q /tmp/chrome.zip -d /opt \
    && rm /tmp/chrome.zip \
    && mv "/opt/chrome-$arch" /opt/chrome \
    && sed -i "s/@MAJOR@/${version%%.*}/" /usr/bin/chromium \
    && chmod 755 /usr/bin/chromium \
    && mkdir -p /etc/opt/chrome_for_testing/policies/managed \
    && echo '{"PasswordLeakDetectionEnabled": false, "PasswordManagerEnabled": false}' > /etc/opt/chrome_for_testing/policies/managed/thingy.json \
    && chromium --version
RUN case "$(uname -m)" in \
        x86_64) sum=72b2d02b9deddbd168e9aef5ee57636fd016585413d26f6d5846d48944343e82 ;; \
        aarch64) sum=3e48324f29e8894e37794f32d6169b8f5a69bbbeda4744389f8511f0ce6c1260 ;; \
        *) echo "no Lightpanda build for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /usr/local/bin/lightpanda "https://github.com/lightpanda-io/browser/releases/download/1.0.10/lightpanda-$(uname -m)-linux" \
    && echo "$sum  /usr/local/bin/lightpanda" | sha256sum -c - \
    && chmod +x /usr/local/bin/lightpanda \
    && lightpanda version
# Rayfish, which joins the users' private networks. The server runs one for each
# user as `rayfish`, since its rootless mode refuses root. Keep the version the
# same as `ray-proto` in crates/server/Cargo.toml.
RUN case "$(uname -m)" in \
        x86_64) sum=67073fed61f5e179fbbfd4d6a9cf5ff6515cb35272f465ccad3a13c105052e75 ;; \
        aarch64) sum=33caed21c28c6cfc3bf814aff0ba65ae3d8e13d99b2cf7ecc48fe20203e1a8b5 ;; \
        *) echo "no Rayfish build for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /usr/local/bin/ray "https://github.com/rayfish/rayfish/releases/download/v0.5.24/ray-linux-$(uname -m)-musl" \
    && echo "$sum  /usr/local/bin/ray" | sha256sum -c - \
    && chmod 755 /usr/local/bin/ray \
    && groupadd --system --gid 47200 rayfish \
    && useradd --system --uid 47200 --gid rayfish --no-create-home --shell /usr/sbin/nologin rayfish \
    && ray version
# Tailscale, which joins the users' tailnets. The server runs one for each
# signed-in user as `tailscale`, and needs only the daemon.
RUN case "$(uname -m)" in \
        x86_64) arch=amd64 sum=c5913f5e0ffe507759df6bdc318c6668b808dd798dd48ccdb085403c3b702eb7 ;; \
        aarch64) arch=arm64 sum=76acc25127c51ea02241030e996e986144d8b9e1097140bba84bd37853ed0c28 ;; \
        *) echo "no Tailscale build for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /tmp/tailscale.tgz "https://pkgs.tailscale.com/stable/tailscale_1.106.6_$arch.tgz" \
    && echo "$sum  /tmp/tailscale.tgz" | sha256sum -c - \
    && tar -xzf /tmp/tailscale.tgz -C /usr/local/bin --strip-components=1 --no-same-owner "tailscale_1.106.6_$arch/tailscaled" \
    && rm /tmp/tailscale.tgz \
    && groupadd --system --gid 47202 tailscale \
    && useradd --system --uid 47202 --gid tailscale --no-create-home --shell /usr/sbin/nologin tailscale \
    && tailscaled --version
# cloudflared, which publishes the server on the owner's Cloudflare domain. The
# server runs it as `cloudflared`.
RUN case "$(uname -m)" in \
        x86_64) arch=amd64 sum=758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2 ;; \
        aarch64) arch=arm64 sum=4dcab96c353485a9b7f3919c2762f2875560553469460c821a696b6f16e2d947 ;; \
        *) echo "no cloudflared build for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /usr/local/bin/cloudflared "https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-linux-$arch" \
    && echo "$sum  /usr/local/bin/cloudflared" | sha256sum -c - \
    && chmod 755 /usr/local/bin/cloudflared \
    && groupadd --system --gid 47201 cloudflared \
    && useradd --system --uid 47201 --gid cloudflared --no-create-home --shell /usr/sbin/nologin cloudflared \
    && cloudflared --version
# 1Password CLI, for users who connect a 1Password Service Account for secrets.
RUN case "$(uname -m)" in \
        x86_64) arch=amd64 sum=261fe3844a43e7e83a3d85e8a9f36411729436a1d3add1dc7dd46cbbceebe9e5 ;; \
        aarch64) arch=arm64 sum=e56c379fabafb393ce699258e484694abe464870fb41f35ce1b5c3f17868ba61 ;; \
        *) echo "no 1Password CLI build for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /tmp/op.zip "https://cache.agilebits.com/dist/1P/op2/pkg/v2.42.0/op_linux_${arch}_v2.42.0.zip" \
    && echo "$sum  /tmp/op.zip" | sha256sum -c - \
    && unzip -q /tmp/op.zip op -d /usr/local/bin \
    && rm /tmp/op.zip \
    && chmod 755 /usr/local/bin/op \
    && op --version
COPY --from=build /usr/local/bin/thingy-server /usr/local/bin/
COPY --from=web /src/apps/desktop/dist /usr/local/share/thingy-web
COPY deploy/entrypoint.sh /usr/local/bin/thingy-entrypoint
ENV THINGY_WEB_DIR=/usr/local/share/thingy-web
# Runs the server as root: it owns this container and its commands may
# install and run anything in it.
WORKDIR /data
# The server shuts down cleanly on ctrl-c only; tini passes it on.
STOPSIGNAL SIGINT
ENTRYPOINT ["tini", "--", "thingy-entrypoint"]
CMD ["/data/config.toml"]
