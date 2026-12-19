#!/bin/sh
# Starts the server as root, the owner of this container: its commands
# (server_run_command) may install and run anything here. Only /data
# survives a redeploy, so their workspace and npm installs live there.
set -eu

mkdir -p /data/workspace/.npm-global /data/workspace/.uv /data/workspace/.bun

exec env HOME=/root thingy-server "$@"
