#!/bin/sh
# Stands in for `cloudflared`: writes down how it was started, next to itself.
set -eu
dir=$(dirname "$0")
echo "$@" > "$dir/args"
echo "$TUNNEL_TOKEN" > "$dir/token"
echo "$$" >> "$dir/pids"
exec sleep 1000
