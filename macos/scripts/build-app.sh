#!/usr/bin/env bash
# Builds RemoteSSH.app (release) into ./dist. Works with Command Line Tools only (no Xcode).
set -euo pipefail
cd "$(dirname "$0")/.."

# The macOS 27 SDK turns SwiftUI's @State into a macro whose plugin ships only with Xcode.
# With Command Line Tools we build against the newest 26.x SDK instead.
if [ -z "${SDKROOT:-}" ] && ! xcode-select -p | grep -q Xcode.app; then
  SDK=$(ls -d /Library/Developer/CommandLineTools/SDKs/MacOSX26*.sdk 2>/dev/null | sort -V | tail -1 || true)
  [ -n "$SDK" ] && export SDKROOT="$SDK"
fi

# SWIFT_BUILD_FLAGS: extra flags for this Mac, e.g. "--build-system native" without the Metal Toolchain.
# shellcheck disable=SC2086
swift build -c release --product RemoteSSH ${SWIFT_BUILD_FLAGS:-}
# shellcheck disable=SC2086
BIN=$(swift build -c release --show-bin-path ${SWIFT_BUILD_FLAGS:-})/RemoteSSH
# VERSION may be passed in (the release workflow uses the tag); otherwise the nearest vX.Y.Z tag is used.
VERSION=${VERSION:-$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || echo "1.0.0")}
VERSION=${VERSION#v}

APP=dist/RemoteSSH.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/RemoteSSH"

# Sparkle (the updater, Sources/RemoteSSH/Support/Updater.swift): the prebuilt framework SwiftPM downloaded goes
# into Contents/Frameworks, where the app loads it from. ditto keeps the framework's symlinks and permissions.
mkdir -p "$APP/Contents/Frameworks"
ditto .build/artifacts/sparkle/Sparkle/Sparkle.xcframework/macos-arm64_x86_64/Sparkle.framework "$APP/Contents/Frameworks/Sparkle.framework"
install_name_tool -add_rpath @executable_path/../Frameworks "$APP/Contents/MacOS/RemoteSSH"

# License texts for About > Legal (Sources/RemoteSSH/Views/AboutView.swift): the app's own, and one file per
# third-party package linked into the app. swift-argument-parser is a build-time tool dependency, not linked.
cp ../LICENSE "$APP/Contents/Resources/LICENSE.txt"
mkdir -p "$APP/Contents/Resources/Licenses"
for dir in .build/checkouts/*; do
  name=$(basename "$dir")
  [ "$name" = swift-argument-parser ] && continue
  file=$(find "$dir" -maxdepth 1 -type f \( -iname 'LICENSE*' -o -iname 'COPYING*' \) | sort | head -1)
  [ -n "$file" ] || { echo "No license file in $dir" >&2; exit 1; }
  cat "$file" > "$APP/Contents/Resources/Licenses/$name.txt"
  notice=$(find "$dir" -maxdepth 1 -type f -iname 'NOTICE*' | head -1)
  if [ -n "$notice" ]; then printf '\n\n%s\n' "$(cat "$notice")" >> "$APP/Contents/Resources/Licenses/$name.txt"; fi
done

ICONSET=$(mktemp -d)/RemoteSSH.iconset
mkdir -p "$ICONSET"
cp ../assets/icon.png "$ICONSET/base.png"  # regenerate with ../scripts/make-icon.swift
for s in 16 32 128 256 512; do
  sips -z $s $s "$ICONSET/base.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) "$ICONSET/base.png" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
rm "$ICONSET/base.png"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/RemoteSSH.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>RemoteSSH</string>
  <key>CFBundleDisplayName</key><string>RemoteSSH</string>
  <key>CFBundleIdentifier</key><string>app.remotessh.RemoteSSH</string>
  <key>CFBundleExecutable</key><string>RemoteSSH</string>
  <key>CFBundleIconFile</key><string>RemoteSSH</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <!-- Files the app downloads get the quarantine flag, so Gatekeeper checks them before they run. -->
  <key>LSFileQuarantineEnabled</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright (c) 2026 Fahed Alhammadi</string>
  <!-- Sparkle: the feed of the newest GitHub release (written by scripts/appcast.sh), the public half of the
       update key (the same Ed25519 key as UPDATE_PUBLIC_KEY in electron/src/main/updateSignature.ts, as raw
       base64; scripts/appcast.sh refuses to sign with a key that doesn't match it), and daily checks on by
       default without Sparkle's "check automatically?" question. -->
  <key>SUFeedURL</key><string>https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest/download/appcast.xml</string>
  <key>SUPublicEDKey</key><string>g17hZdrkZ1h5z2SalL38Cn4Vb1afmsUtHOVpMAR5884=</string>
  <key>SUEnableAutomaticChecks</key><true/>
  <!-- Updates download in the background and are installed when the app quits (a switch in Settings > Updates). -->
  <key>SUAutomaticallyUpdate</key><true/>
</dict>
</plist>
PLIST

# SIGN_IDENTITY (a "Developer ID Application: …" certificate in the keychain) signs for distribution, with the
# hardened runtime and a secure timestamp that notarization requires. Without it, an ad-hoc signature keeps
# Gatekeeper/Keychain consistent on this Mac.
if [ -n "${SIGN_IDENTITY:-}" ]; then
  # Sparkle's helpers are signed one by one, inside out, as its documentation asks (never --deep: the downloader
  # service keeps its own entitlements).
  SPARKLE="$APP/Contents/Frameworks/Sparkle.framework"
  SIGN=(codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY")
  "${SIGN[@]}" "$SPARKLE/Versions/B/XPCServices/Installer.xpc"
  "${SIGN[@]}" --preserve-metadata=entitlements "$SPARKLE/Versions/B/XPCServices/Downloader.xpc"
  "${SIGN[@]}" "$SPARKLE/Versions/B/Autoupdate"
  "${SIGN[@]}" "$SPARKLE/Versions/B/Updater.app"
  "${SIGN[@]}" "$SPARKLE"
  "${SIGN[@]}" "$APP"
else
  codesign --force --deep --sign - "$APP"
fi
echo "Built $APP"
