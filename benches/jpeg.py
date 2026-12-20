#!/usr/bin/env python3
"""JPEG benchmark: rupa-image against libjpeg-turbo and mozjpeg.

Encodes the photographs of the real corpus (benches/corpus.sh) at several
qualities with each encoder, decodes every result with libjpeg-turbo (which
places chroma as JFIF does), and prints total size with mean SSIM and PSNR
(measured by ffmpeg), plus VMAF and XPSNR with --full. Then BD-rates: rupa's
mean size difference against each encoder at equal score, over the range both
cover (negative: rupa is smaller).

Needs: a release build of rupa-image, ffmpeg on PATH, Python with Pillow
(libjpeg-turbo), and for mozjpeg Node with the sharp package (set SHARP to
its directory, for example SHARP=/tmp/tools/node_modules/sharp).

Usage: benches/jpeg.py [--full] [work-dir]
"""

import glob
import json
import math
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


def scores(source, jpeg, full):
    """SSIM and PSNR over R, G, B; with `full`, VMAF and XPSNR (Y weighted 4:1:1)."""
    decoded = jpeg[:-4] + ".decoded.png"
    Image.open(jpeg).convert("RGB").save(decoded)

    def ffmpeg(graph):
        return subprocess.run(
            ["ffmpeg", "-hide_banner", "-i", decoded, "-i", source, "-lavfi", graph, "-f", "null", "-"],
            capture_output=True, text=True, check=True).stderr

    out = ffmpeg("[0:v]format=gbrp[a];[1:v]format=gbrp[b];[a][b]ssim;"
                 "[0:v]format=gbrp[c];[1:v]format=gbrp[d];[c][d]psnr")
    result = {"ssim": float(re.search(r"All:([0-9.]+)", out).group(1)),
              "psnr": float(re.search(r"average:([0-9.]+)", out).group(1))}
    if full:
        yuv = "[0:v]format=yuv444p[a];[1:v]format=yuv444p[b];[a][b]"
        out = ffmpeg(yuv + "libvmaf")
        result["vmaf"] = float(re.search(r"VMAF score: ([0-9.]+)", out).group(1))
        y, u, v = map(float, re.findall(r"y:\s*([0-9.]+)\s+u:\s*([0-9.]+)\s+v:\s*([0-9.]+)",
                                         ffmpeg(yuv + "xpsnr"))[-1])
        result["xpsnr"] = (4 * y + u + v) / 6
    return result


def bd_rate(a, b, metric):
    """Mean size difference of curve `a` against `b` at equal `metric`, in %."""
    def log_bytes(curve, score):
        points = sorted(curve, key=lambda p: p[metric])
        for p, q in zip(points, points[1:]):
            if p[metric] <= score <= q[metric]:
                t = (score - p[metric]) / (q[metric] - p[metric]) if q[metric] > p[metric] else 0
                return math.log(p["bytes"]) * (1 - t) + math.log(q["bytes"]) * t
        return None
    low = max(min(p[metric] for p in a), min(p[metric] for p in b))
    high = min(max(p[metric] for p in a), max(p[metric] for p in b))
    diffs = []
    for i in range(101):
        score = low + (high - low) * i / 100
        x, y = log_bytes(a, score), log_bytes(b, score)
        if x is not None and y is not None:
            diffs.append(x - y)
    return (math.exp(sum(diffs) / len(diffs)) - 1) * 100 if diffs else float("nan")


def main():
    args = [a for a in sys.argv[1:] if a != "--full"]
    full = "--full" in sys.argv[1:]
    work = args[0] if args else tempfile.mkdtemp()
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
    metrics = ["ssim", "psnr"] + (["vmaf", "xpsnr"] if full else [])
    curves = {}
    for encoder in encoders:
        curves[encoder] = []
        for q in QUALITIES:
            files = [(p, os.path.join(work, f"{encoder}-{os.path.basename(p)[:-4]}-{q}.jpg"))
                     for p in photos]
            results = [scores(p, j, full) for p, j in files]
            point = {"quality": q, "bytes": sum(os.path.getsize(j) for _, j in files)}
            for m in metrics:
                point[m] = sum(r[m] for r in results) / len(results)
            curves[encoder].append(point)
            shown = "  ".join(f"{m.upper()} {point[m]:.5f}" if m == "ssim" else f"{m.upper()} {point[m]:.3f}"
                              for m in metrics)
            print(f"{encoder:14} q{q}: {point['bytes']:9d} bytes  {shown}", flush=True)
    for other in encoders[1:]:
        rates = "  ".join(f"{m.upper()} {bd_rate(curves['rupa'], curves[other], m):+.2f}%" for m in metrics)
        print(f"BD-rate of rupa against {other}: {rates}")
    with open(os.path.join(work, "results.json"), "w") as f:
        json.dump(curves, f, indent=1)


if __name__ == "__main__":
    main()
