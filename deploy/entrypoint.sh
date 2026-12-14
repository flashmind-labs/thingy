#!/bin/sh
# Starts the server as `thingy` with no capabilities.
set -eu

if [ "$(id -u)" = 0 ]; then
    exec setpriv --reuid thingy --regid thingy --init-groups \
        --inh-caps=-all --bounding-set=-all \
        env HOME=/home/thingy thingy-server "$@"
fi

exec thingy-server "$@"
