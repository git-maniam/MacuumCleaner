#!/usr/bin/env bash
# Packages build/MacuumCleaner.app into a signed DMG. Usage: scripts/make_dmg.sh [--notarize]
# Run scripts/release.sh first (the app must already be signed, and stapled if notarizing).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IDENTITY="Developer ID Application: Ravi Subramaniam (XU8XWLY8Q9)"
PROFILE="macuum-notary"
VERSION="0.1.0"
APP="$ROOT/build/MacuumCleaner.app"
DMG="$ROOT/build/MacuumCleaner-$VERSION.dmg"
STAGE="$(mktemp -d)"

cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -volname "MacuumCleaner" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
codesign --force --timestamp --sign "$IDENTITY" "$DMG"
codesign --verify --verbose=2 "$DMG"

if [[ "${1:-}" == "--notarize" ]]; then
  xcrun notarytool submit "$DMG" --keychain-profile "$PROFILE" --wait
  xcrun stapler staple "$DMG"
  xcrun stapler validate "$DMG"
  spctl --assess --type open --context context:primary-signature -vv "$DMG"
fi
echo "DMG: $DMG"; shasum -a 256 "$DMG"
