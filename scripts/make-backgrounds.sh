#!/usr/bin/env bash
# Draws the wood and metal tiles behind the board (UI-01) into
# app/src/assets/backgrounds/, from noise alone, so they carry no one else's
# licence. Needs ImageMagick 7. Only run it to change them: the tiles are
# committed. Every step wraps around the edges, so the tiles repeat seamlessly.
set -euo pipefail
OUT="$(cd "$(dirname "$0")/.." && pwd)/app/src/assets/backgrounds"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$OUT"

# noise SEED STRETCH SMOOTH FILE: grey noise drawn out into horizontal streaks.
noise() {
  magick -size 512x512 xc:gray50 -seed "$1" +noise Random -colorspace Gray \
    -virtual-pixel tile -motion-blur "0x$2+0" -blur "0x$3" -auto-level "$4"
}

# Wood: broad bands and fine grain, bent by a slow wave, on four planks.
noise 11 90 3 "$TMP/bands.png"
noise 12 28 0.5 "$TMP/grain.png"
# The wave leaves blank edges, so it bends three copies and keeps the middle.
magick "$TMP/bands.png" "$TMP/grain.png" -evaluate-sequence mean "$TMP/flat.png"
magick "$TMP/flat.png" "$TMP/flat.png" "$TMP/flat.png" -append \
  -wave 5x512 -gravity center -crop 512x512+0+0 +repage -auto-level "$TMP/wood.png"
planks=()
for i in 0 1 2 3; do
  # Each plank is its own stretch of the grain, a little lighter or darker.
  magick "$TMP/wood.png" -virtual-pixel tile -roll "+$((i * 173))+$((i * 211))" \
    -crop 512x128+0+0 +repage -modulate "$((94 + (i * 7) % 13))" \
    -fill 'gray(12%)' -draw 'rectangle 0,0 511,0' -fill 'gray(35%)' -draw 'rectangle 0,1 511,1' "$TMP/p$i.png"
  planks+=("$TMP/p$i.png")
done
magick "${planks[@]}" -append "$TMP/planks.png"
wood() { magick "$TMP/planks.png" +level-colors "$2,$3" -quality 82 -strip "$OUT/$1.jpg"; }
wood oak '#a87a45' '#dcb67e'
wood walnut '#4a2c1a' '#8a5a38'
wood ebony '#17110e' '#40322a'

# Metal: fine brushed streaks.
noise 21 60 0.4 "$TMP/brushed.png"
metal() { magick "$TMP/brushed.png" +level-colors "$2,$3" -quality 82 -strip "$OUT/$1.jpg"; }
metal steel '#9aa0a5' '#c9ced2'
metal gunmetal '#33383d' '#565d64'
