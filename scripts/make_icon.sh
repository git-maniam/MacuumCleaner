#!/usr/bin/env bash
# Regenerates app/Resources/AppIcon.icns from AppIcon.svg (Quick Look renders the SVG).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RES="$ROOT/app/Resources"; T="$(mktemp -d)"; SET="$T/AppIcon.iconset"; mkdir "$SET"
qlmanage -t -s 1024 -o "$T" "$RES/AppIcon.svg" >/dev/null 2>&1
M="$T/AppIcon.svg.png"
for s in 16 32 128 256 512; do
  sips -z $s $s "$M" --out "$SET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) "$M" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$RES/AppIcon.icns"
cp "$M" "$RES/AppIcon.png"; rm -rf "$T"; echo "Wrote $RES/AppIcon.icns"
