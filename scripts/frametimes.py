"""Summarises a frame trace written with RUST_GLASS_TRACE.

    python scripts/frametimes.py trace.txt [--from SECONDS] [--to SECONDS]

Prints the median, 95th percentile and worst of the UI, encode, GPU and
interval times, and how many frame intervals missed one or two refreshes
of a display at --hz (120 by default). Intervals are only counted while
frames follow each other: the first frame after an idle gap has none.
"""

import argparse
import re
import statistics

LINE = re.compile(
    r"t=(?P<t>[\d.]+) frame ui (?P<ui>[\d.]+) encode (?P<enc>[\d.]+) gpu (?P<gpu>[\d.]+|-) "
    r"interval (?P<iv>[\d.]+) ms, (?P<passes>\d+) passes"
)


def pct(values, p):
    if not values:
        return float("nan")
    v = sorted(values)
    return v[min(len(v) - 1, int(round(p / 100 * (len(v) - 1))))]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("trace")
    ap.add_argument("--from", dest="start", type=float, default=0.0)
    ap.add_argument("--to", dest="end", type=float, default=1e18)
    ap.add_argument("--hz", type=float, default=120.0)
    a = ap.parse_args()

    cols = {"ui": [], "encode": [], "gpu": [], "cpu": [], "interval": []}
    passes = []
    with open(a.trace, encoding="utf-8") as f:
        for line in f:
            m = LINE.search(line)
            if not m:
                continue
            t = float(m["t"])
            if t < a.start or t > a.end:
                continue
            ui, enc = float(m["ui"]), float(m["enc"])
            cols["ui"].append(ui)
            cols["encode"].append(enc)
            cols["cpu"].append(ui + enc)
            if m["gpu"] != "-":
                cols["gpu"].append(float(m["gpu"]))
            iv = float(m["iv"])
            if iv > 0:
                cols["interval"].append(iv)
            passes.append(int(m["passes"]))

    n = len(cols["ui"])
    print(f"{n} frames")
    for name, v in cols.items():
        if v:
            print(
                f"  {name:<9} median {statistics.median(v):6.2f}  p95 {pct(v, 95):6.2f}  "
                f"max {max(v):6.2f} ms"
            )
    iv = cols["interval"]
    if iv:
        period = 1000.0 / a.hz
        late = sum(1 for x in iv if x > period * 1.5)
        very = sum(1 for x in iv if x > period * 2.5)
        print(
            f"  {len(iv)} intervals at {a.hz:g} Hz: {late} missed a refresh, "
            f"{very} missed two or more (worst {max(iv):.1f} ms)"
        )
    if passes:
        print(f"  passes: median {statistics.median(passes):g}, max {max(passes)}")


if __name__ == "__main__":
    main()
