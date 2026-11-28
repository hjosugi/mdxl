#!/usr/bin/env python3
"""Compare public Excel 2016 reference PDFs with mdxl's output from their workbooks."""

import argparse
import hashlib
import json
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen

from PIL import Image, ImageChops, ImageStat

ROOT = "https://www.job-card.mhlw.go.jp/sites/default/files/static/format/"
CASES = {
    "a3": (
        "(A3)履歴書",
        "13636db6fb3422d32dddaee19ba4af3c4dc030992ce639dda3a9f959998fb5a6",
        "68616ae901d86c7b5c421df3c7cf1c13fcdb40f3985f65b51c97a8f1a78b25c0",
    ),
    "a4": (
        "(A4)履歴書",
        "2748056842f949e41f2367576764b7e0787e45f424b691db15123258295e0b0a",
        "d42e31d244cece38cf37ea21002f7beaeff3f490d61ea64e4de00879d584ce13",
    ),
}
BASELINE = Path(__file__).with_name("baseline.json")
FIXTURES = Path(__file__).with_name("fixtures")


def source(cache, key, name, suffix, digest):
    path = cache / f"{key}.{suffix}"
    if path.exists() or cache == FIXTURES:
        data = path.read_bytes()
    else:
        directory = "excel" if suffix == "xlsx" else "pdf"
        url = f"{ROOT}{directory}/{quote(name)}.{suffix}"
        with urlopen(url, timeout=30) as response:
            data = response.read()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"{key}.{suffix}: source checksum mismatch")
    if not path.exists():
        path.write_bytes(data)
    return path


def raster(pdf, out, stem):
    subprocess.run(["pdftoppm", "-gray", "-r", "72", pdf, out / stem], check=True)
    return sorted(out.glob(f"{stem}-*.pgm"), key=lambda p: int(p.stem.rsplit("-", 1)[1]))


def ink(image):
    return ImageStat.Stat(ImageChops.invert(image)).sum[0]


def compare(reference, actual, diff_dir, key):
    results = []
    for page, (ref, generated) in enumerate(zip(reference, actual), 1):
        with Image.open(ref) as reference_image, Image.open(generated) as actual_image:
            a, b = reference_image.convert("L"), actual_image.convert("L")
        same_size = a.size == b.size
        if any(abs(x - y) > 1 for x, y in zip(a.size, b.size)):
            raise ValueError(f"{key} page {page}: different paper sizes {a.size}, {b.size}")
        # The engines round the edges of A-series paper differently by up to 1 px.
        crop = (0, 0, min(a.width, b.width), min(a.height, b.height))
        a, b = a.crop(crop), b.crop(crop)
        diff = ImageChops.difference(a, b)
        foreground = ImageChops.darker(a, b).point(lambda v: 255 if v < 245 else 0)
        if not foreground.getbbox():
            raise ValueError(f"{key} page {page}: both reference and output are blank")
        mean = ImageStat.Stat(diff, foreground).mean[0] / 255
        # Comparing 8 px areas also catches larger layout shifts across the page.
        small = (max(1, a.width // 8), max(1, a.height // 8))
        low_a = a.resize(small, Image.Resampling.BOX)
        low_b = b.resize(small, Image.Resampling.BOX)
        low_diff = ImageStat.Stat(ImageChops.difference(low_a, low_b)).sum[0]
        results.append({
            "ink_diff": round(mean, 5),
            "ink_ratio": round(ink(b) / max(1, ink(a)), 5),
            "layout_diff": round(low_diff / max(1, ink(low_a)), 5),
            "identical": same_size and diff.getbbox() is None,
        })
        if diff_dir:
            diff.save(diff_dir / f"{key}-{page}.png")
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mdxl", default="mdxl")
    parser.add_argument("--cache", type=Path, default=FIXTURES,
                        help="use the bundled fixtures by default, or download originals to this directory")
    parser.add_argument("--diff-dir", type=Path)
    parser.add_argument("--strict", action="store_true", help="require identical raster output")
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    if args.diff_dir:
        args.diff_dir.mkdir(parents=True, exist_ok=True)
    baseline = json.loads(BASELINE.read_text())
    passed = True
    for key, (name, xhash, phash) in CASES.items():
        workbook = source(args.cache, key, name, "xlsx", xhash)
        reference = source(args.cache, key, name, "pdf", phash)
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            pdf = out / "mdxl.pdf"
            subprocess.run([args.mdxl, "convert", workbook, pdf], check=True)
            refs, pages = raster(reference, out, "excel"), raster(pdf, out, "mdxl")
            metrics = compare(refs, pages, args.diff_dir, key)
        print(json.dumps(dict(case=key, excel_pages=len(refs), mdxl_pages=len(pages), pages=metrics)))
        limits = baseline[key]
        if len(refs) != len(pages) or len(refs) != limits["excel_pages"]:
            passed = False
            continue
        if args.strict:
            passed &= all(m["identical"] for m in metrics)
        else:
            passed &= all(
                m["ink_diff"] <= limit["max_diff"]
                and limit["min_ink"] <= m["ink_ratio"] <= limit["max_ink"]
                and m["layout_diff"] <= limit["max_layout"]
                for m, limit in zip(metrics, limits["pages"], strict=True)
            )
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
