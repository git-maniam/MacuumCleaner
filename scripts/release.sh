#!/usr/bin/env bash
# Build, sign, verify, zip; optionally notarize + staple. Usage: scripts/release.sh [--notarize]
# Notary credentials live in the keychain profile "macuum-notary"; nothing secret is handled here.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IDENTITY="Developer ID Application: Ravi Subramaniam (XU8XWLY8Q9)"
PROFILE="macuum-notary"
NOTARIZE=0
[[ "${1:-}" == "--notarize" ]] && NOTARIZE=1

"$ROOT/scripts/build_app.sh"
APP="$ROOT/build/MacuumCleaner.app"
ZIP="$ROOT/build/MacuumCleaner-0.1.0.zip"
ENT="$ROOT/build/MacuumCleaner.entitlements"

codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$IDENTITY" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
# Gatekeeper assessment is expected to be "Unnotarized Developer ID" before notarization.
spctl --assess --type execute -vv "$APP" || echo "spctl: not yet accepted (expected before notarization)"

rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"

if [[ $NOTARIZE -eq 1 ]]; then
  xcrun notarytool submit "$ZIP" --keychain-profile "$PROFILE" --wait
  xcrun stapler staple "$APP"
  xcrun stapler validate "$APP"
  codesign --verify --deep --strict --verbose=2 "$APP"
  spctl --assess --type execute -vv "$APP"
  rm -f "$ZIP"
  ditto -c -k --keepParent "$APP" "$ZIP"   # re-zip with stapled ticket
fi
echo "Release artifact: $ZIP"
