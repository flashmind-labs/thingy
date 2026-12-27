#!/bin/bash
# Build for an Apple Silicon simulator using Xcode's command line tools.
set -euo pipefail
cd "$(dirname "$0")"
npm run build
cd src-tauri
cargo build --target aarch64-apple-ios-sim --features tauri/custom-protocol

cd target/aarch64-apple-ios-sim/debug
app=Thingy.app
library=libthingy_mobile_lib.dylib
mkdir -p "$app/Frameworks"
cp ../../launcher/ios/AppIcon-60x60@2x.png "$app/AppIcon@2x.png"
cp ../../launcher/ios/AppIcon-60x60@3x.png "$app/AppIcon@3x.png"
cp "$library" "$app/Frameworks/"
install_name_tool -id "@rpath/$library" "$app/Frameworks/$library"

xcrun --sdk iphonesimulator clang -target arm64-apple-ios16.0-simulator \
  -x c - -L"$app/Frameworks" -lthingy_mobile_lib \
  -Wl,-rpath,@executable_path/Frameworks -o "$app/Thingy" <<'C'
extern void start_app(void);
int main(void) {
    start_app();
    return 0;
}
C

cat > "$app/Info.plist" <<'JSON'
{
  "CFBundleIdentifier": "app.thingy.mobile",
  "CFBundleExecutable": "Thingy",
  "CFBundleName": "Thingy",
  "CFBundleIcons": { "CFBundlePrimaryIcon": { "CFBundleIconFiles": ["AppIcon"] } },
  "NSCameraUsageDescription": "Take photos for your messages, and scan a QR code to connect to your assistant.",
  "NSLocationWhenInUseUsageDescription": "Tell your assistant where you are, for answers about places near you.",
  "NSMicrophoneUsageDescription": "Record what you say to write a message.",
  "CFBundleVersion": "1",
  "CFBundleShortVersionString": "0.1.0",
  "CFBundlePackageType": "APPL",
  "UILaunchScreen": {},
  "MinimumOSVersion": "16.0"
}
JSON
plutil -convert xml1 "$app/Info.plist"
codesign --force --deep --sign - "$app"
xcrun simctl install "${1:-booted}" "$app"
xcrun simctl launch "${1:-booted}" app.thingy.mobile
