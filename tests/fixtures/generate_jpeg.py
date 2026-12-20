#!/usr/bin/env python3
"""JPEG fixtures that ffmpeg does not write: progressive, restart markers,
gray and CMYK, written by libjpeg through Pillow from the same smooth 35x21
gradients as the ffmpeg JPEG fixtures. Each gets the pixels ffmpeg decodes
from it as <name>.rgba, like the other fixtures.

Usage: tests/fixtures/generate_jpeg.py   (needs Pillow and ffmpeg)
"""

import os
import subprocess

from PIL import Image

os.chdir(os.path.dirname(os.path.abspath(__file__)))


def ff(*args):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


ff("-f", "lavfi", "-i",
   "gradients=s=35x21:d=1:c0=0x1d4ed8:c1=0xf97316:c2=0x22c55e:seed=3,format=rgb24",
   "-frames:v", "1", "source-35x21.png")
source = Image.open("source-35x21.png").convert("RGB")
fixtures = {
    "jpeg-progressive.jpg": lambda f: source.save(f, quality=90, progressive=True),
    "jpeg-restart.jpg": lambda f: source.save(f, quality=90, restart_marker_blocks=2),
    "jpeg-gray.jpg": lambda f: source.convert("L").save(f, quality=90, progressive=True),
    "jpeg-cmyk.jpg": lambda f: source.convert("CMYK").save(f, quality=90),
}
for name, write in fixtures.items():
    write(name)
    ff("-i", name, "-f", "rawvideo", "-pix_fmt", "rgba", name + ".rgba")
os.remove("source-35x21.png")
print("JPEG fixtures regenerated")
