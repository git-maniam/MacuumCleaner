#!/usr/bin/env bash
# Builds build/MacuumCleaner.app (unsigned). Usage: scripts/build_app.sh
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="0.1.0"
BUNDLE_ID="io.github.git-maniam.macuumcleaner"
APP="$ROOT/build/MacuumCleaner.app"

cd "$ROOT"
cargo build --release -p macuumcleaner-ffi
(cd app && swift build -c release)
BIN="$(cd app && swift build -c release --show-bin-path)/MacuumCleaner"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/MacuumCleaner"
cp app/Resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp app/Resources/MacuumCleaner.entitlements "$ROOT/build/MacuumCleaner.entitlements"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>MacuumCleaner</string>
    <key>CFBundleDisplayName</key><string>MacuumCleaner</string>
    <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleExecutable</key><string>MacuumCleaner</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSPrincipalClass</key><string>NSApplication</string>
    <key>NSHumanReadableCopyright</key><string>Copyright © 2026 MacuumCleaner contributors. MIT License.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist"
echo "Built $APP"
