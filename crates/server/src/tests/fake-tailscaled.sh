#!/bin/sh
# Stands in for `tailscaled`: writes its process id next to itself. The test
# answers on its control socket.
echo "$$" >> "$(dirname "$0")/pids"
exec sleep 1000
