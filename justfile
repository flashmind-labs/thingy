set dotenv-load

server_config := ".dev/android-server.toml"
# The local Postgres `test-db` starts, which the server tests use.
test_db_url := "postgres://thingy:thingy@127.0.0.1:55450/thingy"

# Build the server
build-server:
    cargo build --package thingy-server

# Run the macOS desktop app from source
desktop-dev:
    cd apps/desktop && npm ci --silent
    cd apps/desktop/src-tauri && cargo tauri dev

# Build the desktop DMG
desktop-build:
    cd apps/desktop && npm ci --silent
    cd apps/desktop/src-tauri && PATH="/usr/bin:$PATH" cargo tauri build --bundles app
    bash scripts/package-macos-dmg.sh "${CARGO_TARGET_DIR:-apps/desktop/src-tauri/target}/release/bundle/macos/Thingy.app" target/thingy-macos.dmg

# Build the desktop DMG signed with a Developer ID from the keychain, with
# the native updater as the release workflow builds it.
desktop-build-signed:
    #!/usr/bin/env bash
    set -euo pipefail
    export APPLE_SIGNING_IDENTITY="${APPLE_SIGNING_IDENTITY:-Developer ID Application}"
    if ! security find-identity -v -p codesigning | grep -qF -- "$APPLE_SIGNING_IDENTITY"; then
        echo "no \"$APPLE_SIGNING_IDENTITY\" signing identity in the keychain" >&2
        exit 1
    fi

    bash scripts/download-sparkle.sh
    bash scripts/sign-sparkle.sh
    (cd apps/desktop && npm ci --silent)
    (cd apps/desktop/src-tauri && PATH="/usr/bin:$PATH" cargo tauri build --bundles app --features sparkle --config tauri.sparkle.conf.json)

    app="${CARGO_TARGET_DIR:-apps/desktop/src-tauri/target}/release/bundle/macos/Thingy.app"
    codesign --verify --deep --strict "$app"
    bash scripts/package-macos-dmg.sh "$app" target/thingy-macos.dmg

# Tag HEAD server-v<version> and push the tag
server-release version:
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{version}}" =~ ^0\.[0-9]+\.[0-9]+$ ]] || { echo "version must be like 0.2.3: every app stays on 0.x until production is ready" >&2; exit 1; }
    [[ $(git branch --show-current) == main ]] || { echo "release from main" >&2; exit 1; }
    [[ -z $(git status --porcelain) ]] || { echo "commit or stash your changes first" >&2; exit 1; }
    python3 scripts/changelog.py notes {{version}} --path changelogs/server.md > /dev/null
    git tag -a "server-v{{version}}" -m "Thingy server {{version}}"
    git push origin "server-v{{version}}"

# Set the desktop app's version, commit it and tag desktop-v<version>.
# Pushing the tag makes the desktop workflow build, sign, notarize and publish it.
desktop-release version:
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{version}}" =~ ^0\.[0-9]+\.[0-9]+$ ]] || { echo "version must be like 0.2.3: every app stays on 0.x until production is ready" >&2; exit 1; }
    [[ $(git branch --show-current) == main ]] || { echo "release from main" >&2; exit 1; }
    [[ -z $(git status --porcelain) ]] || { echo "commit or stash your changes first" >&2; exit 1; }
    ! git rev-parse -q --verify "refs/tags/desktop-v{{version}}" > /dev/null || { echo "desktop-v{{version}} already exists" >&2; exit 1; }
    python3 scripts/changelog.py freeze {{version}}
    sed -i.bak '1,/^version = /s/^version = ".*"$/version = "{{version}}"/' apps/desktop/src-tauri/Cargo.toml && rm apps/desktop/src-tauri/Cargo.toml.bak
    (cd apps/desktop/src-tauri && cargo update --workspace --offline --quiet)
    git commit --quiet -m "Release Thingy desktop {{version}}" changelogs/desktop.md changelogs/unreleased/desktop apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/Cargo.lock
    git tag -a "desktop-v{{version}}" -m "Thingy desktop {{version}}"
    echo "Tagged desktop-v{{version}}. Publish it with: git push origin main desktop-v{{version}}"

# Bump the desktop app, commit and publish main plus its release tag: just patch desktop.
# Add --dry-run to fetch and check versions without creating a release.
[positional-arguments]
patch +apps:
    #!/usr/bin/env bash
    set -euo pipefail
    uv run --script scripts/release.py patch "$@"

# Bump the desktop app to the next 0.x minor version and publish it.
[positional-arguments]
minor +apps:
    #!/usr/bin/env bash
    set -euo pipefail
    uv run --script scripts/release.py minor "$@"

# Release the desktop app with a patch bump.
[positional-arguments]
release *apps:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ $# == 0 ]]; then set -- all; fi
    uv run --script scripts/release.py patch "$@"

# Format, lint and test the desktop app
desktop-check:
    cd apps/desktop && npm ci --silent && npm run build && npm run check
    cd apps/desktop/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo nextest run

# Restart the server (kill old, start new)
restart-server:
    -pkill -f "thingy-server {{server_config}}"
    @sleep 1
    bash -c 'target/debug/thingy-server {{server_config}} > .dev/server.log 2>&1 & disown'
    @sleep 2
    @pgrep -f "thingy-server {{server_config}}" > /dev/null && echo "Server started" || (echo "Server failed to start, check .dev/server.log"; exit 1)

# Stop the local server
stop-server:
    -pkill -f "thingy-server {{server_config}}"

# Start a local Postgres with pgvector for the server and the tests
test-db:
    #!/usr/bin/env bash
    set -euo pipefail
    # Disposable and tuned for speed: data in memory, nothing synced to disk,
    # and connections for every test thread. An older thingy-pg is replaced.
    if ! docker inspect -f '{{{{.Config.Cmd}}' thingy-pg 2>/dev/null | grep -q fsync=off; then
        docker rm -f thingy-pg >/dev/null 2>&1 || true
        docker run -d --name thingy-pg --restart unless-stopped -e POSTGRES_USER=thingy -e POSTGRES_PASSWORD=thingy -e POSTGRES_DB=thingy \
            -p 127.0.0.1:55450:5432 --tmpfs /var/lib/postgresql/data --shm-size 1g pgvector/pgvector:pg17 \
            -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c max_connections=1000 >/dev/null
    fi
    docker start thingy-pg >/dev/null
    until docker exec thingy-pg pg_isready -h 127.0.0.1 -U thingy >/dev/null 2>&1; do sleep 1; done
    echo "export THINGY_TEST_DATABASE_URL={{test_db_url}}"

# Run the server tests against the local Postgres, all or a filter: just test --test apps
test *filter: test-db
    #!/usr/bin/env bash
    set -euo pipefail
    trap '{{just_executable()}} -f {{justfile()}} test-db-clean || true' EXIT
    THINGY_TEST_DATABASE_URL={{test_db_url}} cargo nextest run -p thingy-server {{filter}}

# Drop the databases killed tests left in thingy-pg, which are held in memory
test-db-clean:
    #!/usr/bin/env bash
    set -euo pipefail
    # Other worktrees may be testing: a database in use, or made in the last
    # minute and perhaps not connected to yet, stays for the next run to drop.
    docker exec -i thingy-pg psql -q -U thingy -d thingy <<'SQL'
    SELECT format('DROP DATABASE IF EXISTS %I', datname) FROM pg_database d
    WHERE datname LIKE 'test\_%'
      AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datid = d.oid)
      AND (pg_stat_file('base/' || oid || '/PG_VERSION', true)).modification < now() - interval '1 minute'
    \gexec
    SQL

# Runs in the server container, found by name or set with THINGY_SERVER_CONTAINER.
# Add --fresh or --before-message TEXT, --thinking LEVEL, --max-calls N and --sequential.
# Shows the runs live on a terminal; the report goes to the file.
# Compare models on one prompt in a chat, acting on nothing: just eval-models .dev/evals/x.md --user ID --chat ID --prompt "..." --models a,b
[positional-arguments]
eval-models out *args:
    #!/usr/bin/env bash
    set -euo pipefail
    out="$1"; shift
    case "$out" in
        *..*) echo "the report path must not leave .dev/" >&2; exit 1 ;;
        .dev/*) ;;
        *) echo "reports hold private chat data: write them under .dev/" >&2; exit 1 ;;
    esac
    container="${THINGY_SERVER_CONTAINER:-$(docker ps --format '{{{{.Names}}' | grep -E '^thingy-.*-server-1$' | head -n 1 || true)}"
    if [[ -z "$container" ]]; then echo "no server container found; set THINGY_SERVER_CONTAINER" >&2; exit 1; fi
    mkdir -p "$(dirname "$out")"
    tty=(); if [[ -t 1 ]]; then tty=(-t); fi
    # The report waits in the container while the view uses the terminal, then comes out.
    inside="$(docker exec "$container" mktemp)"
    trap 'docker exec "$container" rm -f "$inside" >/dev/null 2>&1 || true' EXIT
    docker exec "${tty[@]}" "$container" thingy-server admin eval-models --out "$inside" "$@"
    docker exec "$container" cat "$inside" > "$out.part"
    mv "$out.part" "$out"
    echo "report: $out"

# Print app tools' arguments: `just tool-schema GMAIL_MOVE_TO_TRASH
# FASTMAIL_DELETE_EMAIL`, or `just tool-schema --list outlook` for a toolkit.
tool-schema *args:
    uv run -q --with 'psycopg[binary]' --with httpx python -I scripts/tool-schema.py --config {{server_config}} {{args}}

# Model spend per kind of turn and the costliest user-days: just usage [days]
usage days="14":
    uv run -q --with 'psycopg[binary]' python -I scripts/usage.py --config {{server_config}} {{days}}

# Problem reports in R2, newest first: just reports
reports:
    uv run -q --with boto3 python -I scripts/reports.py --config {{server_config}} list

# Download and unzip a report to target/reports/<id>: just report R-ABC...
report id:
    uv run -q --with boto3 python -I scripts/reports.py --config {{server_config}} get {{id}}

# Delete a solved report's zip and manifest: just report-solved R-ABC...
report-solved id:
    uv run -q --with boto3 python -I scripts/reports.py --config {{server_config}} solved {{id}}

# Run the prompt evals against the real model in the dev config. They cost
# money. `just eval search` runs the cases whose name contains "search".
eval filter="": test-db
    THINGY_TEST_DATABASE_URL={{test_db_url}} THINGY_EVAL="{{filter}}" \
        cargo test -p thingy-server --test evals -- --ignored --nocapture

# Follow-up chips for fixed turns, each graded by a judge model: just eval-followups [filter]
eval-followups filter="":
    THINGY_EVAL="{{filter}}" cargo test -p thingy-server --test followups -- --ignored --nocapture

# The reply gates on fixed replies, judged by Jev: just eval-gates [filter]
eval-gates filter="":
    THINGY_EVAL="{{filter}}" cargo test -p thingy-server --test gates -- --ignored --nocapture

# List the OpenRouter models Thingy could use, newest first: just models [max-output-price] [filter]
models *args:
    cargo run -q --package thingy-server -- models {{args}}

# Tail server logs
logs:
    tail -f .dev/server.log
