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
    gray16be | rgb48be | rgba64be) ff -i "$file" -f rawvideo -pix_fmt rgba64le "$file.rgba64" ;;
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

rm source-*.rgba
echo "fixtures regenerated"
