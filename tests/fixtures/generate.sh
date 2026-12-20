#!/usr/bin/env bash
# Regenerates the test fixtures with ffmpeg, an independent implementation.
#
# Each fixture comes with the pixels ffmpeg decodes from it: <name>.rgba
# (8-bit RGBA) or <name>.rgba64 (16-bit little-endian RGBA). The decoder tests
# compare against those, so the reference is never our own code.
#
# Usage: tests/fixtures/generate.sh   (needs ffmpeg 6 or later)
set -euo pipefail
cd "$(dirname "$0")"

ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }

# Source patterns: 7x5 with an alpha gradient (odd width exercises row
# padding), and 300x3 for RLE runs longer than 128 pixels.
ff -f lavfi -i "testsrc2=s=7x5:d=1,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255-X*30-Y*9'" \
  -frames:v 1 -f rawvideo source-7x5.rgba
ff -f lavfi -i "testsrc2=s=300x3:d=1,format=rgba,geq=r='if(lt(X,150),40,r(X,Y))':g='if(lt(X,150),80,g(X,Y))':b='b(X,Y)':a='255'" \
  -frames:v 1 -f rawvideo source-300x3.rgba

# fixture <file> <pix_fmt> <source> [extra encoder options...]
fixture() {
  local file=$1 pix_fmt=$2 source=$3 size=${3#source-}
  size=${size%.rgba}
  shift 3
  ff -f rawvideo -pix_fmt rgba -s "$size" -i "$source" -frames:v 1 -pix_fmt "$pix_fmt" "$@" "$file"
  case $pix_fmt in
    gray16be | rgb48be | rgba64be | ya16be) ff -i "$file" -f rawvideo -pix_fmt rgba64le "$file.rgba64" ;;
    *) ff -i "$file" -f rawvideo -pix_fmt rgba "$file.rgba" ;;
  esac
}

fixture bmp-rgb24.bmp bgr24 source-7x5.rgba
fixture bmp-bgra.bmp bgra source-7x5.rgba
fixture bmp-pal8.bmp pal8 source-7x5.rgba
fixture bmp-gray.bmp gray source-7x5.rgba
fixture bmp-rgb565.bmp rgb565le source-7x5.rgba
fixture bmp-rgb555.bmp rgb555le source-7x5.rgba
fixture bmp-rgb444.bmp rgb444le source-7x5.rgba
fixture bmp-rgb4.bmp rgb4_byte source-7x5.rgba
fixture bmp-mono.bmp monob source-7x5.rgba

fixture tga-bgr24-rle.tga bgr24 source-7x5.rgba
fixture tga-bgr24-raw.tga bgr24 source-7x5.rgba -rle 0
fixture tga-bgra-rle.tga bgra source-7x5.rgba
fixture tga-gray-rle.tga gray source-7x5.rgba
fixture tga-pal8-rle.tga pal8 source-7x5.rgba
fixture tga-rgb555-raw.tga rgb555le source-7x5.rgba -rle 0
fixture tga-wide-rle.tga bgr24 source-300x3.rgba

fixture qoi-rgb.qoi rgb24 source-7x5.rgba
fixture qoi-rgba.qoi rgba source-7x5.rgba
fixture qoi-wide.qoi rgb24 source-300x3.rgba

fixture pnm-mono.pbm monob source-7x5.rgba
fixture pnm-gray.pgm gray source-7x5.rgba
fixture pnm-gray16.pgm gray16be source-7x5.rgba
fixture pnm-rgb.ppm rgb24 source-7x5.rgba
fixture pnm-rgb48.ppm rgb48be source-7x5.rgba
fixture pnm-rgba.pam rgba source-7x5.rgba
fixture pnm-graya.pam ya8 source-7x5.rgba
fixture pnm-rgba64.pam rgba64be source-7x5.rgba

fixture png-rgb24.png rgb24 source-7x5.rgba
fixture png-rgba.png rgba source-7x5.rgba
fixture png-rgb48.png rgb48be source-7x5.rgba
fixture png-rgba64.png rgba64be source-7x5.rgba
fixture png-pal8.png pal8 source-7x5.rgba
fixture png-gray.png gray source-7x5.rgba
fixture png-graya.png ya8 source-7x5.rgba
fixture png-gray16.png gray16be source-7x5.rgba
fixture png-graya16.png ya16be source-7x5.rgba
fixture png-mono.png monob source-7x5.rgba
fixture png-wide.png rgb24 source-300x3.rgba

# PNG variants ffmpeg does not write; ffmpeg still decodes the references.
python3 generate_png.py 2>/dev/null || python generate_png.py
for file in png-interlaced-rgb.png png-gray4.png png-gray2-interlaced.png png-trns-rgb.png png-pal4-trns.png; do
  ff -i "$file" -f rawvideo -pix_fmt rgba "$file.rgba"
done
ff -i png-trns-gray16.png -f rawvideo -pix_fmt rgba64le png-trns-gray16.png.rgba64

# JPEG: smooth 35x21 gradients (odd, several MCUs) in each chroma layout ffmpeg
# writes (it writes no gray JPEG). Decoders may differ slightly in the inverse
# DCT and chroma upsampling; the test allows for it.
ff -f lavfi -i "gradients=s=35x21:d=1:c0=0x1d4ed8:c1=0xf97316:c2=0x22c55e:seed=3,format=rgba" -frames:v 1 -f rawvideo source-35x21.rgba
fixture jpeg-420.jpg yuvj420p source-35x21.rgba -q:v 2
fixture jpeg-422.jpg yuvj422p source-35x21.rgba -q:v 2
fixture jpeg-444.jpg yuvj444p source-35x21.rgba -q:v 2

# WebP through libwebp: lossless (exact), lossy with and without alpha (the
# gradients again, then with an alpha ramp). ffmpeg upsamples lossy chroma by
# repeating it where libwebp and browsers interpolate ("fancy upsampling");
# the test allows for it.
fixture webp-lossless.webp bgra source-7x5.rgba -c:v libwebp -lossless 1
fixture webp-lossless-wide.webp bgra source-300x3.rgba -c:v libwebp -lossless 1
fixture webp-lossy.webp yuv420p source-35x21.rgba -c:v libwebp -quality 90
ff -f lavfi -i "gradients=s=35x21:d=1:c0=0x1d4ed8:c1=0xf97316:c2=0x22c55e:seed=3,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255-X*7'" -frames:v 1 -f rawvideo source-35x21.rgba
fixture webp-lossy-alpha.webp yuva420p source-35x21.rgba -c:v libwebp -quality 90

rm source-*.rgba
echo "fixtures regenerated"
