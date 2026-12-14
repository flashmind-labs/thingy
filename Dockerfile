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

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home thingy \
    && mkdir /data && chown thingy:thingy /data
COPY --from=build /usr/local/bin/thingy-server /usr/local/bin/thingy-admin /usr/local/bin/
COPY deploy/entrypoint.sh /usr/local/bin/thingy-entrypoint
# Starts as root, then runs the server as thingy with no capabilities.
WORKDIR /data
# The server shuts down cleanly on ctrl-c only.
STOPSIGNAL SIGINT
ENTRYPOINT ["thingy-entrypoint"]
CMD ["/data/config.toml"]
