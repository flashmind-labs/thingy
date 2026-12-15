### Changed

- Desktop (macOS): live mode's capsule says "Starting…" with a spinner until
  the microphone sends sound, then its dot turns green and breathes and the
  ready sound plays, so you know it hears you.
- Desktop (macOS): while live mode works with a connected app, the capsule
  says what it does next to the app's logo, such as "Checking your Outlook
  inbox", instead of the raw tool call.

### Fixed

- Desktop (macOS): live mode starts listening much sooner with AirPods and
  other Bluetooth microphones. A microphone that stays silent with echo
  cancellation is remembered and opens without it on later launches.
- Desktop (macOS): words live mode has already understood show white in the
  capsule; only the words still being recognised are grey.
