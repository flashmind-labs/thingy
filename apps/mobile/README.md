# Mobile chat

Run `npm ci` in `apps/desktop` for the shared UI, then here. For browser tests, install Chromium and WebKit with
`npx playwright install chromium webkit`, then run `npm test`.

With the Android SDK and NDK configured, run:

```sh
npm run tauri android init
npm run tauri android build -- --debug --apk --target aarch64 x86_64
```

On Apple Silicon with Xcode and a booted iPhone simulator, run
`bash simulator.sh`. To generate the full Xcode project with Tauri, use:

```sh
npm run tauri ios init
npm run tauri ios build -- --debug --target aarch64-sim
```

Scan the QR code from `thingy-server link` for a new server. For an existing
account, choose Link a device on a connected device and scan its invitation.
Scanning connects immediately. Review pending approvals in the conversation.

The microphone button records up to a minute in the app and adds the words to
the message. `android.ts` adds the Android permissions it needs to the generated
project. The server must have transcription set up.
