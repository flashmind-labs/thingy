#!/bin/sh
# Stands in for `ray rootless`: a new port at each start, the same files.
set -eu
dir=$RAYFISH_ROOTLESS_DIR
starts=$(($(cat "$dir/starts" 2>/dev/null || echo 0) + 1))
echo "$starts" > "$dir/starts"
echo "$@" > "$dir/args"
echo "$$" > "$dir/pid"
[ ! -e "$dir/broken" ] || exit 1
printf 'pass%s' "$starts" > "$dir/proxy-password"
port=$(cat "$dir/port" 2>/dev/null || echo $((40000 + starts)))
echo "Rayfish rootless is ready. Keep this terminal open."
echo "  SOCKS5 proxy: socks5h://127.0.0.1:$port"
exec sleep 1000
