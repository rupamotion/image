#!/usr/bin/env bash
# PNG optimization benchmark: rupa-image against oxipng.
#
# Usage: benches/png.sh [work-dir]          synthetic corpus, generated here
#        benches/png.sh --real [work-dir]   real content from benches/corpus.sh
# Needs ffmpeg and oxipng on PATH, and a release build of rupa-image:
#   cargo build --release -p rupamotion-image-cli
#
# Every output is decoded and compared with the input pixels; a "!" after a
# size marks an output whose pixels differ.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
real=false
if [ "${1:-}" = --real ]; then
  real=true
  shift
fi
work=${1:-$(mktemp -d)}
rupa="$root/target/release/rupa-image"
[ -x "$rupa" ] || rupa="$rupa.exe"
mkdir -p "$work/corpus"
cd "$work"

ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
png() { ff -f lavfi -i "$2" -frames:v 1 "${@:3}" "corpus/$1.png"; }

if $real; then
  [ -d "$root/tests/corpus/photo" ] || { echo "run benches/corpus.sh first" >&2; exit 1; }
  inputs=("$root"/tests/corpus/*/*.png)
else
# Synthetic images covering the usual kinds of PNG content.
png ui-testcard "testsrc2=s=1280x720:d=1"
png flat-bars "smptehdbars=s=1280x720:d=1"
png fractal "mandelbrot=s=1024x768:end_pts=1" -pix_fmt rgb24
png fractal-gray "mandelbrot=s=1024x768:end_pts=1" -pix_fmt gray
png gradient "gradients=s=1024x1024:d=1:c0=0x1d4ed8:c1=0xf97316:seed=7" -pix_fmt rgb24
png cells "cellauto=s=800x600:rule=110" -pix_fmt monob
png life "life=s=640x480:mold=10:r=25:ratio=0.5:death_color=#00A050:life_color=#E0F0A0" -pix_fmt rgb24
png alpha "testsrc2=s=800x600:d=1,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='if(lt(X,400),255,255*Y/600)'"
png noise "nullsrc=s=512x512:d=1,geq=random(1)*255:128:128" -pix_fmt rgb24
  inputs=(corpus/*.png)
fi

# Hash of the pixels: decode with the png crate (independent of our encoder) and
# write Netpbm, whose layout depends only on the pixels. ffmpeg cannot be used
# here: its conversions from gray or palette to RGBA are not bit-exact.
pixels() { "$rupa" convert "$1" -o "$work/pixels.pam" --force >/dev/null && md5sum <"$work/pixels.pam" | cut -d' ' -f1; }
bytes() { wc -c <"$1" | tr -d ' '; }
now() { date +%s.%N; }

printf "%-24s %9s | %9s %6s | %9s %6s | %9s %6s | %9s %6s\n" \
  image input "oxipng" "s" "oxipng max" "s" "rupa" "s" "rupa max" "s"
for input in "${inputs[@]}"; do
  name=$(basename "$input" .png)
  $real && name="$(basename "$(dirname "$input")")/$name"
  reference=$(pixels "$input")
  row=$(printf "%-24s %9s" "$name" "$(bytes "$input")")
  for tool in "oxipng --strip safe -o 2" "oxipng --strip safe -o max" "rupa -e default" "rupa -e max"; do
    out="out/${tool// /_}/$name.png"
    mkdir -p "$(dirname "$out")"
    start=$(now)
    case $tool in
      oxipng*) ${tool} --quiet --out "$out" "$input" ;;
      rupa*) "$rupa" optimize "$input" -o "$out" --force ${tool#rupa } >/dev/null ;;
    esac
    seconds=$(awk "BEGIN { print $(now) - $start }")
    mark=" "
    [ "$(pixels "$out")" = "$reference" ] || mark="!"
    row+=$(printf " | %8s%s %6.2f" "$(bytes "$out")" "$mark" "$seconds")
  done
  echo "$row"
done | tee "$work/results.txt"

# Totals per kind of content (the part of the name before "/").
$real || exit 0
echo
awk -F'|' '
  { split($1, head, " "); kind = head[1]; sub(/\/.*/, "", kind)
    n[kind]++; input[kind] += head[2]
    for (i = 2; i <= 5; i++) { split($i, cell, " "); size[kind, i] += cell[1]; time[kind, i] += cell[2] } }
  END {
    for (kind in n) {
      printf "%-24s %9d", kind " (" n[kind] ")", input[kind]
      for (i = 2; i <= 5; i++) printf " | %9d %6.2f", size[kind, i], time[kind, i]
      printf "\n"
    }
  }' "$work/results.txt" | sort
