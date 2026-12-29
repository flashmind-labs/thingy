#!/bin/sh
# Chrome as `agent-browser` starts it, without what tells a site that a program
# drives it: "HeadlessChrome" in its name, and `navigator.webdriver`. The build
# fills in the version, so the name matches the client hints Chrome sends.
exec /opt/chrome/chrome \
    --disable-blink-features=AutomationControlled \
    --user-agent="Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/@MAJOR@.0.0.0 Safari/537.36" \
    "$@"
