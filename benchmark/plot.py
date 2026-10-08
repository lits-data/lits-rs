#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0

"""Creates a chart (SVG) from the benchmark results written by `lits-bench run --csv`."""

import argparse
import csv
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
from matplotlib.ticker import FuncFormatter, LogLocator, NullFormatter  # noqa: E402

# reference palette of the chart design guidelines (categorical slots 1-3, validated for
# color vision deficiencies) and chart chrome
SURFACE = "#fcfcfb"
INK = "#0b0b0b"
INK_SECONDARY = "#52514e"
MUTED = "#898781"
GRID = "#e1e0d9"
BASELINE = "#c3c2b7"

LITS = "LiTS int 1k"
GENERAL = ["CSV gz", "CSV xz", "bin zst", "bin xz"]

SERIES = [
    # (label, color, marker)
    ("LiTS (scaled integers, 1 KiB blocks)", "#2a78d6", "o"),
    ("Best general-purpose compressor (gzip / xz / zstd)", "#eb6834", "s"),
    ("Gorilla (doubles, as in the paper)", "#1baf7a", "^"),
]


def number(value):
    return float(value) if value else None


def load(path):
    rows = []
    with open(path, newline="") as f:
        for r in csv.DictReader(f):
            general = [(number(r[m]), m) for m in GENERAL if number(r[m])]
            best, best_name = min(general) if general else (None, "")
            rows.append(
                {
                    "name": r["dataset"],
                    "channels": int(r["channels"]),
                    "vector": r["vector"] == "1",
                    "raw": number(r["Raw"]),
                    "values": [number(r[LITS]), best, number(r["Gorilla f64"])],
                    "best_name": best_name,
                }
            )
    # real datasets first, then synthetic ones
    rows.sort(key=lambda r: (r["name"].startswith("synth"), r["name"]))
    return rows


def plot(rows, out):
    plt.rcParams.update(
        {
            "font.family": "sans-serif",
            "font.size": 10,
            "svg.fonttype": "none",
            # deterministic SVG output, so that only real changes show up in git diffs
            "svg.hashsalt": "lits",
            "text.color": INK,
            "axes.labelcolor": INK_SECONDARY,
            "xtick.color": MUTED,
            "ytick.color": INK,
        }
    )
    n = len(rows)
    fig, ax = plt.subplots(figsize=(10, 1.6 + 0.42 * n), facecolor=SURFACE)
    ax.set_facecolor(SURFACE)
    y = list(range(n))[::-1]

    for yi, r in zip(y, rows):
        present = [v for v in r["values"] + [r["raw"]] if v]
        # range line from the smallest to the largest size of the row
        ax.plot([min(present), max(present)], [yi, yi], color=GRID, lw=2, zorder=1)
        ax.plot(r["raw"], yi, marker="|", ms=12, mew=2, color=BASELINE, zorder=2)

    for i, (label, color, marker) in enumerate(SERIES):
        points = [(r["values"][i], yi) for yi, r in zip(y, rows) if r["values"][i]]
        ax.scatter(
            [p[0] for p in points],
            [p[1] for p in points],
            s=64,
            marker=marker,
            color=color,
            edgecolors=SURFACE,
            linewidths=1.5,
            zorder=3 + (len(SERIES) - i),
            label=label,
        )
    ax.plot([], [], marker="|", ms=12, mew=2, ls="", color=BASELINE,
            label="Uncompressed binary")

    # improvement of LiTS compared to the best general-purpose compressor
    for yi, r in zip(y, rows):
        lits, best, _ = r["values"]
        if lits and best:
            ax.annotate(
                f"{best / lits:.1f}×",
                xy=(1.0, yi),
                xycoords=("axes fraction", "data"),
                xytext=(8, 0),
                textcoords="offset points",
                va="center",
                fontsize=10,
                color=INK if best > lits else INK_SECONDARY,
                fontweight="bold" if best > lits else "normal",
            )
    ax.annotate(
        "LiTS gain vs. best\ngeneral-purpose",
        xy=(1.0, 1.0),
        xycoords="axes fraction",
        xytext=(8, 4),
        textcoords="offset points",
        va="bottom",
        fontsize=8,
        color=MUTED,
    )

    def label(r):
        if r["channels"] == 1:
            return r["name"]
        if r["vector"]:
            return f"{r['name']} (vector, {r['channels']} ch.)"
        return f"{r['name']} ({r['channels']} series)"

    labels = [label(r) for r in rows]
    ax.set_yticks(y, labels)
    ax.set_ylim(-0.7, n - 0.3)
    ax.set_xscale("log")
    ax.xaxis.set_major_locator(LogLocator(base=10))
    ax.xaxis.set_major_formatter(FuncFormatter(lambda v, _: f"{v:g}"))
    ax.xaxis.set_minor_formatter(NullFormatter())
    ax.grid(axis="x", which="major", color=GRID, lw=0.8)
    ax.grid(axis="x", which="minor", color=GRID, lw=0.4, alpha=0.6)
    ax.set_axisbelow(True)
    ax.set_xlabel("Bytes per value (log scale, lower is better)")
    ax.tick_params(axis="y", length=0)
    ax.tick_params(axis="x", which="both", length=0)
    for side in ["top", "right", "left"]:
        ax.spines[side].set_visible(False)
    ax.spines["bottom"].set_color(BASELINE)

    fig.suptitle(
        "LiTS benchmark: compressed size per value",
        x=0.01, ha="left", fontsize=14, fontweight="bold", color=INK,
    )
    ax.legend(
        loc="lower left", bbox_to_anchor=(0, 1.01), ncol=2, frameon=False,
        fontsize=9, labelcolor=INK_SECONDARY, handletextpad=0.4, columnspacing=1.5,
    )
    fig.tight_layout()
    fig.savefig(out, facecolor=SURFACE, metadata={"Date": None})
    print(f"wrote {out}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path, help="CSV file from lits-bench run --csv")
    parser.add_argument("output", type=Path, help="output file (.svg or .png)")
    args = parser.parse_args()
    plot(load(args.results), args.output)


if __name__ == "__main__":
    main()
