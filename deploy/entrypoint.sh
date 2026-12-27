#!/bin/sh
# Starts the server as root, the owner of this container: its commands
# (server_run_command) may install and run anything here. Only /data
# survives a redeploy, so their workspace and npm installs live there.
set -eu

mkdir -p /data/workspace/.npm-global /data/workspace/.uv /data/workspace/.bun

# Hold a folder for each user's Rayfish and Tailscale, which only that process
# reads.
mkdir -p /data/rayfish /data/tailscale
chmod 711 /data/rayfish /data/tailscale

# Servers agents wrote run as users of their own (see hosted.rs), which must not
# read the rest of the data, such as the config and the workspace. A config
# mounted read-only keeps its mode, and Thingy then tells the user.
for path in /data/*; do
    case "$path" in
        /data/mcp | /data/proxy | /data/rayfish | /data/tailscale) ;;
        *) chmod o-rwx "$path" 2>/dev/null || true ;;
    esac
done

exec env HOME=/root thingy-server "$@"
