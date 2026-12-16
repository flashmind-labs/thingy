#!/usr/bin/env bash
# Builds what "Run on this Mac" needs into the desktop bundle: thingy-server as
# a Tauri sidecar and a small Postgres 17 with pgvector and pg_trgm. The
# desktop recipes run it and add tauri.local.conf.json, which bundles them;
# a build without that config has no local server and says so in the app.
#
# Postgres and pgvector are built from source, pinned and checked, into
# target/local-server; a second run reuses them. APPLE_SIGNING_IDENTITY signs
# the Postgres binaries for a notarized build; unset they are signed ad hoc.
set -euo pipefail

PG_VERSION=17.12
PG_SHA256=9cf136a703d8ee2f83465c43be4e9e8e7930c82b0bfba13be7e2537be769ac55
PGVECTOR_VERSION=1.0.0
PGVECTOR_SHA256=4c51677b5620bce4544f06b34e354805ce05662be58927ae6119ce54c4d15952
TRIPLE=aarch64-apple-darwin

root=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
work="$target/local-server"
tauri="$root/apps/desktop/src-tauri"
jobs=$(sysctl -n hw.ncpu 2>/dev/null || nproc)

[[ $(uname -s) == Darwin ]] || { echo "the local server is built on a Mac" >&2; exit 1; }
mkdir -p "$work/src" "$tauri/binaries"

# The server, as the sidecar Tauri names by target.
cargo build --release --locked -p thingy-server --bin thingy-server --target "$TRIPLE" --manifest-path "$root/Cargo.toml"
cp "$target/$TRIPLE/release/thingy-server" "$tauri/binaries/thingy-server-$TRIPLE"

fetch() {
    local url=$1 file=$2 sum=$3

    if [[ ! -f $file ]]; then
        curl -fsSL "$url" -o "$file.part"
        mv "$file.part" "$file"
    fi

    echo "$sum  $file" | shasum -a 256 -c - >/dev/null || { rm -f "$file"; echo "$file does not match its checksum" >&2; exit 1; }
}

# A prefix without "postgres" in it, so files go to lib/postgresql and
# share/postgresql, where the trimmed copy below has them.
full="$work/pg-$PG_VERSION-vector-$PGVECTOR_VERSION"
if [[ ! -x $full/bin/postgres ]]; then
    fetch "https://ftp.postgresql.org/pub/source/v$PG_VERSION/postgresql-$PG_VERSION.tar.bz2" \
        "$work/src/postgresql-$PG_VERSION.tar.bz2" "$PG_SHA256"
    fetch "https://github.com/pgvector/pgvector/archive/refs/tags/v$PGVECTOR_VERSION.tar.gz" \
        "$work/src/pgvector-$PGVECTOR_VERSION.tar.gz" "$PGVECTOR_SHA256"

    build="$work/build"
    rm -rf "$build" "$full"
    mkdir -p "$build"
    tar -xjf "$work/src/postgresql-$PG_VERSION.tar.bz2" -C "$build"
    tar -xzf "$work/src/pgvector-$PGVECTOR_VERSION.tar.gz" -C "$build"

    # Nothing beyond the system: no ICU, readline or OpenSSL to bundle, and
    # time zones from macOS.
    (cd "$build/postgresql-$PG_VERSION" &&
        ./configure --prefix="$full" --without-icu --without-readline --without-openssl \
            --with-system-tzdata=/usr/share/zoneinfo >/dev/null &&
        make -s -j"$jobs" >/dev/null &&
        make -s install >/dev/null &&
        make -s -C contrib/pg_trgm install >/dev/null)
    (cd "$build/pgvector-$PGVECTOR_VERSION" &&
        make -s -j"$jobs" PG_CONFIG="$full/bin/pg_config" OPTFLAGS="" >/dev/null &&
        make -s install PG_CONFIG="$full/bin/pg_config" >/dev/null)
    rm -rf "$build"
fi

# Only what initdb and the server use, with libpq found beside the binaries,
# where tauri.local.conf.json takes it from.
out="$tauri/local-server/postgres"
rm -rf "$out"
mkdir -p "$out/bin" "$out/lib" "$out/share"
cp "$full/bin/postgres" "$full/bin/initdb" "$full/bin/pg_ctl" "$out/bin/"
cp "$full/lib/libpq.5.dylib" "$out/lib/"
cp -R "$full/lib/postgresql" "$out/lib/postgresql"
rm -rf "$out/lib/postgresql/pgxs" "$out/lib/postgresql/bitcode"
cp -R "$full/share/postgresql" "$out/share/postgresql"
rm -rf "$out/share/postgresql/man" "$out/share/postgresql/doc"

install_name_tool -id "@rpath/libpq.5.dylib" "$out/lib/libpq.5.dylib"
for bin in initdb pg_ctl postgres; do
    old=$(otool -L "$out/bin/$bin" | awk '/libpq\.5\.dylib/ {print $1}')
    [[ -z $old ]] || install_name_tool -change "$old" "@executable_path/../lib/libpq.5.dylib" "$out/bin/$bin"
done

identity=${APPLE_SIGNING_IDENTITY:--}
sign=(codesign --force --sign "$identity")
[[ $identity == - ]] || sign+=(--options runtime --timestamp)
find "$out" -type f \( -perm -u+x -o -name '*.dylib' \) -print0 | while IFS= read -r -d '' file; do
    if file "$file" | grep -q Mach-O; then "${sign[@]}" "$file" 2>/dev/null; fi
done

echo "server: $(du -sh "$tauri/binaries/thingy-server-$TRIPLE" | cut -f1), postgres: $(du -sh "$out" | cut -f1)"
