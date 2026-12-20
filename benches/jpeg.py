#!/usr/bin/env python3
"""JPEG benchmark: rupa-image against libjpeg-turbo and mozjpeg.

Encodes the photographs of the real corpus (benches/corpus.sh) at several
qualities with each encoder, decodes every result with libjpeg-turbo (which
places chroma as JFIF does), and prints total size and mean SSIM (measured by
ffmpeg). Encoders use different quantization tables, so compare sizes at equal
SSIM, not at equal quality numbers.

Needs: a release build of rupa-image, ffmpeg on PATH, Python with Pillow
(libjpeg-turbo), and for mozjpeg Node with the sharp package (set SHARP to
its directory, for example SHARP=/tmp/tools/node_modules/sharp).

Usage: benches/jpeg.py [work-dir]
"""

import glob
import json
import os
import re
import subprocess
import sys
import tempfile

from PIL import Image

QUALITIES = [50, 60, 70, 80, 90]
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RUPA = os.path.join(ROOT, "target", "release", "rupa-image")
if os.name == "nt":
    RUPA += ".exe"

# mozjpeg through sharp, which builds libvips with it.
SHARP_SCRIPT = """
const [sharpDir, out, qualities, ...files] = process.argv.slice(1);
const sharp = require(sharpDir);
const path = require("path");
(async () => {
  for (const file of files)
    for (const q of qualities.split(",")) {
      const name = path.basename(file, ".png");
      await sharp(file).jpeg({ quality: Number(q), mozjpeg: true })
        .toFile(path.join(out, `mozjpeg-${name}-${q}.jpg`));
    }
})();
"""


def ssim(source, jpeg):
    decoded = jpeg[:-4] + ".decoded.png"
    Image.open(jpeg).convert("RGB").save(decoded)
    result = subprocess.run(
        ["ffmpeg", "-hide_banner", "-i", source, "-i", decoded, "-lavfi",
         "[0:v]format=gbrp[a];[1:v]format=gbrp[b];[a][b]ssim", "-f", "null", "-"],
        capture_output=True, text=True, check=True)
    return float(re.search(r"All:([0-9.]+)", result.stderr).group(1))


def main():
    work = sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp()
    os.makedirs(work, exist_ok=True)
    photos = sorted(glob.glob(os.path.join(ROOT, "tests", "corpus", "photo", "*.png")))
    if not photos:
        sys.exit("run benches/corpus.sh first")
    encoders = ["rupa", "libjpeg-turbo"]
    for photo in photos:
        name = os.path.basename(photo)[:-4]
        image = Image.open(photo).convert("RGB")
        for q in QUALITIES:
            out = os.path.join(work, f"rupa-{name}-{q}.jpg")
            subprocess.run([RUPA, "convert", photo, "-o", out, "-q", str(q), "--force"],
                           check=True, capture_output=True)
            image.save(os.path.join(work, f"libjpeg-turbo-{name}-{q}.jpg"), quality=q,
                       optimize=True, progressive=True, subsampling=2)
    if os.environ.get("SHARP"):
        subprocess.run(["node", "-e", SHARP_SCRIPT, os.environ["SHARP"], work,
                        ",".join(map(str, QUALITIES)), *photos], check=True)
        encoders.append("mozjpeg")
    results = []
    for encoder in encoders:
        for q in QUALITIES:
            files = [(p, os.path.join(work, f"{encoder}-{os.path.basename(p)[:-4]}-{q}.jpg"))
                     for p in photos]
            size = sum(os.path.getsize(j) for _, j in files)
            mean = sum(ssim(p, j) for p, j in files) / len(files)
            results.append({"encoder": encoder, "quality": q, "bytes": size, "ssim": mean})
            print(f"{encoder:14} q{q}: {size:9d} bytes  SSIM {mean:.5f}", flush=True)
    with open(os.path.join(work, "results.json"), "w") as f:
        json.dump(results, f, indent=1)


if __name__ == "__main__":
    main()
