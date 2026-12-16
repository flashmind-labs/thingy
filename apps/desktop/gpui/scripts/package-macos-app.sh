#!/usr/bin/env bash
# Builds the GPUI app and packs it as ThingyNext.app, which installs beside
# Thingy.app: its own bundle id, name, login item and URL scheme. It reads
# Thingy.app's key and saved state and never writes them.
#
# Usage: bash apps/desktop/gpui/scripts/package-macos-app.sh [options]
#   --out DIR         where ThingyNext.app goes (default: target/gpui-macos)
#   --scheme NAME     the URL scheme it claims (default: thingy-next). Only
#                     one app gets thingy:// links; claim it at cutover.
#   --feed URL        Sparkle feed. Without one the bundle has no updater.
#   --sparkle PATH    Sparkle.framework to embed with the feed (default:
#                     the one scripts/download-sparkle.sh fetches)
#   --no-build        package the release binary already built
#
# Signing: APPLE_SIGNING_IDENTITY names the identity, ad hoc ("-") by
# default. A Developer ID signs with the hardened runtime and the
# entitlements; run scripts/sign-sparkle.sh first when embedding Sparkle.
# With APPLE_API_KEY_PATH, APPLE_API_KEY_ID and APPLE_API_ISSUER_ID set as
# well, the app is notarized and stapled.
set -euo pipefail

root=$(cd "$(dirname "$0")/../../../.." && pwd)
gpui="$root/apps/desktop/gpui"
tauri="$root/apps/desktop/src-tauri"
out="$root/target/gpui-macos"
scheme=thingy-next
feed=
sparkle="$tauri/sparkle/Sparkle.framework"
build=1

while [[ $# -gt 0 ]]; do
    case $1 in
        --out) out=$2; shift 2 ;;
        --scheme) scheme=$2; shift 2 ;;
        --feed) feed=$2; shift 2 ;;
        --sparkle) sparkle=$2; shift 2 ;;
        --no-build) build=0; shift ;;
        *) echo "unknown option $1" >&2; exit 1 ;;
    esac
done

[[ $(uname) == Darwin ]] || { echo 'build ThingyNext.app on a Mac' >&2; exit 1; }
[[ $scheme =~ ^[a-z][a-z0-9+.-]*$ ]] || { echo "not a URL scheme: $scheme" >&2; exit 1; }

identity="${APPLE_SIGNING_IDENTITY:--}"
id=com.flashmind.thingy.next
name=ThingyNext
binary=thingy-gpui
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$gpui/Cargo.toml" | head -1)
target_dir="${CARGO_TARGET_DIR:-$gpui/target}"

if [[ $build == 1 ]]; then
    (cd "$gpui" && cargo build --release)
fi

app="$out/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp "$target_dir/release/$binary" "$app/Contents/MacOS/$binary"
cp "$tauri/icons/icon.icns" "$app/Contents/Resources/icon.icns"

updater=
if [[ -n $feed ]]; then
    [[ -d $sparkle ]] || { echo "no Sparkle.framework at $sparkle: run scripts/download-sparkle.sh" >&2; exit 1; }
    ditto "$sparkle" "$app/Contents/Frameworks/Sparkle.framework"
    cp "$tauri/Sparkle-LICENSE.txt" "$app/Contents/Resources/"
    # The released app's key; the feed must be this app's own, or Sparkle
    # would offer Thingy.app as an update.
    updater="	<key>SUFeedURL</key>
	<string>$feed</string>
	<key>SUPublicEDKey</key>
	<string>FngKNNWKoL668elFXKs0q5FISZkd353iGdLZt3Q42to=</string>
	<key>SUEnableAutomaticChecks</key>
	<true/>
	<key>SUAutomaticallyUpdate</key>
	<false/>
	<key>SUScheduledCheckInterval</key>
	<integer>3600</integer>"
fi

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>Thingy Next</string>
	<key>CFBundleExecutable</key>
	<string>$binary</string>
	<key>CFBundleIconFile</key>
	<string>icon</string>
	<key>CFBundleIdentifier</key>
	<string>$id</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>$name</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>CFBundleURLTypes</key>
	<array>
		<dict>
			<key>CFBundleURLName</key>
			<string>$id</string>
			<key>CFBundleURLSchemes</key>
			<array>
				<string>$scheme</string>
			</array>
		</dict>
	</array>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.productivity</string>
	<key>LSMinimumSystemVersion</key>
	<string>13.0</string>
	<key>LSUIElement</key>
	<true/>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSAppleEventsUsageDescription</key>
	<string>Thingy reads and uses pages in Chrome when you ask the assistant to.</string>
	<key>NSMicrophoneUsageDescription</key>
	<string>Thingy listens in live mode, while you hold Option in the bar or after you tap it twice, so you can talk to it.</string>
$updater
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist" >/dev/null

entitlements="$tauri/Entitlements.plist"
if [[ $identity == - ]]; then
    # Ad hoc: no hardened runtime, so an ad hoc Sparkle still loads.
    if [[ -d "$app/Contents/Frameworks/Sparkle.framework" ]]; then
        codesign --force --deep --sign - "$app/Contents/Frameworks/Sparkle.framework"
    fi
    codesign --force --sign - --entitlements "$entitlements" "$app"
else
    codesign --force --options runtime --timestamp --entitlements "$entitlements" \
        --sign "$identity" "$app"
fi
codesign --verify --strict "$app"

if [[ $identity != - && -n ${APPLE_API_KEY_PATH:-} ]]; then
    : "${APPLE_API_KEY_ID:?Set APPLE_API_KEY_ID}"
    : "${APPLE_API_ISSUER_ID:?Set APPLE_API_ISSUER_ID}"
    zip="$out/$name.zip"
    ditto -c -k --keepParent "$app" "$zip"
    xcrun notarytool submit "$zip" --key "$APPLE_API_KEY_PATH" \
        --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER_ID" --wait --timeout 30m
    rm -f "$zip"
    xcrun stapler staple "$app"
    spctl --assess --type execute --verbose=2 "$app"
fi

echo "$app"
