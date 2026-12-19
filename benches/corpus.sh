#!/usr/bin/env bash
# Builds the real-content PNG corpus in tests/corpus (ignored by git).
#
# Usage: benches/corpus.sh
# Needs curl, sha256sum, ffmpeg and Chrome or Chromium (set CHROME to its path
# if it is not found).
#
#   photo/       The Kodak Lossless True Color Image Suite: 24 photographs,
#                768x512, released by Kodak for unrestricted use. Downloaded
#                once and checked against benches/kodak.sha256.
#   screenshot/  Pages from benches/pages rendered by headless Chrome at 1x
#                and 2x: antialiased text, flat UI, shadows and gradients.
#   graphic/     An app icon and an illustration on a transparent background,
#                at several sizes.
#   palette/     256-color versions with dithering, as saved by quantizing
#                tools such as pngquant (made here with ffmpeg's palettegen and
#                paletteuse, so they do not come from our own quantizer).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
corpus="$root/tests/corpus"
pages="$root/benches/pages"
mkdir -p "$corpus"/{photo,screenshot,graphic,palette}

# Photographs.
kodak=https://r0k.us/graphics/kodak/kodak
(
  cd "$corpus/photo"
  for i in $(seq -w 1 24); do
    [ -s "kodim$i.png" ] || curl -sSfL --retry 2 -o "kodim$i.png" "$kodak/kodim$i.png"
  done
  sha256sum --check --quiet "$root/benches/kodak.sha256"
)

# Rendered pages.
chrome=${CHROME:-}
if [ -z "$chrome" ]; then
  for candidate in google-chrome chromium chromium-browser chrome \
    "/c/Program Files/Google/Chrome/Application/chrome.exe" \
    "/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe" \
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"; do
    if command -v "$candidate" >/dev/null 2>&1 || [ -x "$candidate" ]; then
      chrome=$candidate
      break
    fi
  done
fi
[ -n "$chrome" ] || { echo "Chrome or Chromium not found: set CHROME" >&2; exit 1; }

native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
# render <output> <page> <width> <height> <scale> [extra flags]
render() {
  "$chrome" --headless=new --disable-gpu --hide-scrollbars --no-first-run \
    --user-data-dir="$(native "$profile")" --window-size="$3,$4" \
    --force-device-scale-factor="$5" "${@:6}" \
    --screenshot="$(native "$1")" "file:///$(native "$pages/$2")" >/dev/null 2>&1
  [ -s "$1" ] || { echo "rendering $2 failed" >&2; exit 1; }
}
for page in dashboard article editor; do
  render "$corpus/screenshot/$page.png" "$page.html" 1280 800 1
  render "$corpus/screenshot/$page@2x.png" "$page.html" 1280 800 2
done
clear=(--default-background-color=00000000)
render "$corpus/graphic/icon-512.png" icon.html 512 512 1 "${clear[@]}"
render "$corpus/graphic/icon-128.png" icon.html 512 512 0.25 "${clear[@]}"
render "$corpus/graphic/illustration.png" illustration.html 1200 800 1 "${clear[@]}"
render "$corpus/graphic/illustration@2x.png" illustration.html 1200 800 2 "${clear[@]}"

# Dithered palettes.
ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
# quantize <input> <output> <dither> [colors]
quantize() {
  ff -i "$1" -filter_complex \
    "[0]split[a][b];[a]palettegen=max_colors=${4:-256}:reserve_transparent=1[p];[b][p]paletteuse=dither=$3" \
    -frames:v 1 -pix_fmt pal8 "$2"
}
for i in 01 05 13 15 20 23; do
  quantize "$corpus/photo/kodim$i.png" "$corpus/palette/kodim$i-sierra.png" sierra2_4a
done
quantize "$corpus/photo/kodim03.png" "$corpus/palette/kodim03-floyd.png" floyd_steinberg
quantize "$corpus/photo/kodim07.png" "$corpus/palette/kodim07-bayer.png" bayer
quantize "$corpus/photo/kodim21.png" "$corpus/palette/kodim21-64.png" sierra2_4a 64
quantize "$corpus/screenshot/dashboard.png" "$corpus/palette/dashboard.png" none
quantize "$corpus/screenshot/article@2x.png" "$corpus/palette/article@2x.png" sierra2_4a
quantize "$corpus/graphic/illustration.png" "$corpus/palette/illustration.png" sierra2_4a

for kind in photo screenshot graphic palette; do
  printf "%-11s %3d files\n" "$kind" "$(ls "$corpus/$kind" | wc -l)"
done
