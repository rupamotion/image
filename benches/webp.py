#!/usr/bin/env python3
"""WebP benchmark: rupa-image against libwebp (cwebp's library, through ffmpeg).

Lossless: every image of the real corpus (benches/corpus.sh) is written as a
lossless WebP by rupa-image at default and max effort and by libwebp at its
slowest, smallest setting (method 6, quality 100, as `cwebp -lossless -m 6
-q 100`). Every file is decoded by ffmpeg and must give back the source
pixels (libwebp may change the color of fully transparent pixels, which
counts as equal).

Lossy: the photographs are encoded at several qualities by rupa-image and by
libwebp at methods 4 (cwebp's default) and 6. Every file is decoded by
rupa-image (whose decoder upsamples chroma as libwebp and browsers do), and
scored against the source with ffmpeg: SSIM and PSNR over R, G and B. Then
BD-rates: rupa's mean size difference against each libwebp at equal score,
over the range both cover (negative: rupa is smaller).

Needs: a release build of rupa-image and ffmpeg with libwebp on PATH.

Usage: benches/webp.py [--lossless | --lossy] [work-dir]
"""

import glob
import math
import os
import re
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

QUALITIES = [50, 60, 70, 80, 90]
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RUPA = os.path.join(ROOT, "target", "release", "rupa-image")
if os.name == "nt":
    RUPA += ".exe"
CATEGORIES = ["photo", "screenshot", "graphic", "palette"]


def run(*args):
    return subprocess.run(args, check=True, capture_output=True)


def rgba(path):
    return run("ffmpeg", "-v", "error", "-i", path, "-f", "rawvideo", "-pix_fmt", "rgba", "-").stdout


def visible(pixels):
    """Pixels with the color of fully transparent ones cleared."""
    out = bytearray(pixels)
    for i in range(3, len(out), 4):
        if out[i] == 0:
            out[i - 3:i] = b"\0\0\0"
    return bytes(out)


def libwebp(source, out, *options):
    run("ffmpeg", "-v", "error", "-y", "-i", source, "-pix_fmt", "bgra", "-c:v", "libwebp", *options, out)


def timed(fn, *args):
    start = time.perf_counter()
    fn(*args)
    return time.perf_counter() - start


def lossless(work):
    encoders = {
        "rupa": lambda s, o: run(RUPA, "convert", s, "-o", o, "--force"),
        "rupa max": lambda s, o: run(RUPA, "convert", s, "-o", o, "--force", "-e", "max"),
        "libwebp -m 6": lambda s, o: libwebp(s, o, "-lossless", "1", "-compression_level", "6", "-quality", "100"),
    }
    print("Lossless (bytes; time in seconds)")
    for category in CATEGORIES:
        sources = sorted(glob.glob(os.path.join(ROOT, "tests", "corpus", category, "*.png")))
        if not sources:
            sys.exit("run benches/corpus.sh first")
        png = sum(os.path.getsize(s) for s in sources)
        line = [f"{category:11} PNG {png:9d}"]
        for name, encode in encoders.items():
            total, seconds = 0, 0.0
            for source in sources:
                out = os.path.join(work, f"{name.replace(' ', '_')}-{category}-{os.path.basename(source)[:-4]}.webp")
                seconds += timed(encode, source, out)
                total += os.path.getsize(out)
                exact = rgba(out) == rgba(source)
                if not exact and not (name.startswith("libwebp") and visible(rgba(out)) == visible(rgba(source))):
                    sys.exit(f"{out}: pixels differ from {source}")
            line.append(f"{name} {total:9d} ({seconds:5.1f} s)")
        print("  ".join(line), flush=True)


def scores(source, webp):
    png = webp[:-5] + ".png"
    run(RUPA, "convert", webp, "-o", png, "--force")
    out = subprocess.run(
        ["ffmpeg", "-hide_banner", "-i", png, "-i", source, "-lavfi",
         "[0:v]format=gbrp[a];[1:v]format=gbrp[b];[a][b]ssim;"
         "[0:v]format=gbrp[c];[1:v]format=gbrp[d];[c][d]psnr", "-f", "null", "-"],
        capture_output=True, text=True, check=True).stderr
    return (float(re.search(r"All:([0-9.]+)", out).group(1)),
            float(re.search(r"average:([0-9.]+)", out).group(1)))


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


def lossy(work):
    photos = sorted(glob.glob(os.path.join(ROOT, "tests", "corpus", "photo", "*.png")))
    if not photos:
        sys.exit("run benches/corpus.sh first")
    encoders = {
        "rupa": lambda s, o, q: run(RUPA, "convert", s, "-o", o, "-q", str(q), "--force"),
        "libwebp -m 4": lambda s, o, q: libwebp(s, o, "-quality", str(q), "-compression_level", "4"),
        "libwebp -m 6": lambda s, o, q: libwebp(s, o, "-quality", str(q), "-compression_level", "6"),
    }

    def job(args):
        name, photo, q = args
        out = os.path.join(work, f"{name.replace(' ', '_')}-{os.path.basename(photo)[:-4]}-{q}.webp")
        seconds = timed(encoders[name], photo, out, q)
        return name, q, os.path.getsize(out), seconds, *scores(photo, out)

    jobs = [(n, p, q) for n in encoders for p in photos for q in QUALITIES]
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        results = list(pool.map(job, jobs))
    print(f"Lossy, {len(photos)} photographs (bytes, mean SSIM and PSNR)")
    curves = {}
    for name in encoders:
        curves[name] = []
        for q in QUALITIES:
            rows = [r for r in results if r[0] == name and r[1] == q]
            point = {"bytes": sum(r[2] for r in rows), "ssim": sum(r[4] for r in rows) / len(rows),
                     "psnr": sum(r[5] for r in rows) / len(rows)}
            curves[name].append(point)
            print(f"{name:13} q{q}: {point['bytes']:9d}  SSIM {point['ssim']:.5f}  PSNR {point['psnr']:.3f}")
    for other in list(encoders)[1:]:
        print(f"BD-rate of rupa against {other}: SSIM {bd_rate(curves['rupa'], curves[other], 'ssim'):+.2f}%  "
              f"PSNR {bd_rate(curves['rupa'], curves[other], 'psnr'):+.2f}%")


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    flags = [a for a in sys.argv[1:] if a.startswith("--")]
    work = args[0] if args else tempfile.mkdtemp()
    os.makedirs(work, exist_ok=True)
    if "--lossy" not in flags:
        lossless(work)
    if "--lossless" not in flags:
        lossy(work)


if __name__ == "__main__":
    main()
