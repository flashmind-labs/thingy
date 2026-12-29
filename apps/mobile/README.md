# Phone app

The phone app shows the desktop's window (`apps/desktop`) in a Tauri shell. Run `npm ci` in `apps/desktop`, then here.
`npm test` checks the Android project's settings.

With the Android SDK and NDK configured, run:

```sh
npm run tauri android init
npm run tauri android build -- --apk --target aarch64 \
  --config '{"build":{"beforeBuildCommand":"cd ../desktop && npm run build"}}'
```

Tauri runs `beforeBuildCommand` here, not in `src-tauri`, so the path in `tauri.conf.json` does not
lead to the desktop app. `--config` puts the right one in its place.

On Apple Silicon with Xcode and a booted iPhone simulator, run
`bash simulator.sh`. To generate the full Xcode project with Tauri, use:

```sh
npm run tauri ios init
npm run tauri ios build -- --debug --target aarch64-sim \
  --config '{"build":{"beforeBuildCommand":"cd ../desktop && npm run build"}}'
```

On Android, `tauri.android.conf.json` names the one link that opens the app:
`thingy://share`, which the page of a share link hands to it.

Scan the QR code from `thingy-server link` for a new server. For an existing
account, choose Link a device on a connected device and scan its invitation.
Scanning connects immediately. Review pending approvals in the conversation.

The microphone button records in the web view and streams the sound to the
server, whose words show in the message as they are heard. The server must have
transcription set up. On Android 13 and later, Dictation in Settings, Voice can
hand the sound to the phone's own recognizer instead (`android/SpeechPlugin.kt`).
`android.ts` adds the Android permissions it needs to the generated project.
