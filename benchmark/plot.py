#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0

"""Creates a chart (SVG) from the benchmark results written by `lits-bench run --csv`: the size
of LiTS and general-purpose compressors compared to storing the values as raw floats."""

import argparse
import csv
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
from matplotlib.ticker import FuncFormatter, MultipleLocator  # noqa: E402

# reference palette of the chart design guidelines (categorical slots 1-3, validated for
# color vision deficiencies) and chart chrome
SURFACE = "#fcfcfb"
INK = "#0b0b0b"
INK_SECONDARY = "#52514e"
MUTED = "#898781"
GRID = "#e1e0d9"
BASELINE = "#c3c2b7"

SERIES = [
    # (CSV column, label, color, marker)
    ("lits", "LiTS (scaled integers, 1 KiB blocks)", "#2a78d6", "o"),
    ("deflate_4k", "deflate, 4 KiB blocks (e.g. miniz on ESP32)", "#eb6834", "s"),
    ("xz", "xz -9, whole file (PC only)", "#1baf7a", "^"),
]

GROUPS = [("sensor", "Sensor and meter data"), ("other", "Other benchmark datasets (Elf, NAB)")]


def load(path):
    rows = []
    with open(path, newline="") as f:
        for r in csv.DictReader(f):
            raw = float(r["raw_f32"])
            rows.append(
                {
                    "name": r["dataset"],
                    "group": r["group"],
                    "channels": int(r["channels"]),
                    "vector": r["vector"] == "1",
                    "irregular": r["timestamps"] == "irregular",
                    # size in percent of the raw floats
                    "values": [100 * float(r[c]) / raw if r[c] else None for c, *_ in SERIES],
                }
            )
    return rows


def label(r):
    details = []
    if r["channels"] > 1:
        details.append(f"vector, {r['channels']} ch." if r["vector"] else f"{r['channels']} series")
    if r["irregular"]:
        details.append("irregular")
    return f"{r['name']} ({', '.join(details)})" if details else r["name"]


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
    groups = [(title, sorted((r for r in rows if r["group"] == key),
                             key=lambda r: r["values"][0]))
              for key, title in GROUPS]
    groups = [(title, g) for title, g in groups if g]
    xmax = max(max(v for v in r["values"] if v is not None) for r in rows)
    xmax = max(100, xmax) * 1.04

    fig, axes = plt.subplots(
        len(groups), 1, sharex=True, facecolor=SURFACE,
        figsize=(10, 1.8 + 0.34 * len(rows) + 0.6 * len(groups)),
        gridspec_kw={"height_ratios": [len(g) + 1.2 for _, g in groups]},
    )
    axes = axes if len(groups) > 1 else [axes]

    for ax, (title, group) in zip(axes, groups):
        ax.set_facecolor(SURFACE)
        n = len(group)
        y = list(range(n))[::-1]
        # raw floats as reference
        ax.axvline(100, color=BASELINE, lw=1.5, zorder=1)
        for yi, r in zip(y, group):
            present = [v for v in r["values"] if v is not None]
            ax.plot([min(present), max(present)], [yi, yi], color=GRID, lw=2, zorder=1)
        for i, (_, name, color, marker) in enumerate(SERIES):
            points = [(r["values"][i], yi) for yi, r in zip(y, group) if r["values"][i]]
            ax.scatter(
                [p[0] for p in points], [p[1] for p in points], s=64, marker=marker,
                color=color, edgecolors=SURFACE, linewidths=1.5,
                zorder=3 + (len(SERIES) - i), label=name,
            )
        # LiTS size in percent of raw as direct label on the right
        for yi, r in zip(y, group):
            ax.annotate(
                f"{r['values'][0]:.1f}%", xy=(1.0, yi), xycoords=("axes fraction", "data"),
                xytext=(8, 0), textcoords="offset points", va="center", fontsize=10,
                color=INK, fontweight="bold",
            )
        ax.set_title(title, loc="left", fontsize=11, fontweight="bold", color=INK, pad=6)
        ax.set_yticks(y, [label(r) for r in group])
        ax.set_ylim(-0.7, n - 0.3)
        ax.set_xlim(0, xmax)
        ax.xaxis.set_major_locator(MultipleLocator(20))
        ax.xaxis.set_major_formatter(FuncFormatter(lambda v, _: f"{v:.0f}%"))
        ax.grid(axis="x", color=GRID, lw=0.8)
        ax.set_axisbelow(True)
        ax.tick_params(axis="y", length=0)
        ax.tick_params(axis="x", length=0, labelbottom=True)
        for side in ["top", "right", "left"]:
            ax.spines[side].set_visible(False)
        ax.spines["bottom"].set_color(BASELINE)

    axes[0].annotate(
        "LiTS vs.\nraw", xy=(1.0, 1.0), xycoords="axes fraction", xytext=(8, 4),
        textcoords="offset points", va="bottom", fontsize=8, color=MUTED,
    )
    axes[-1].set_xlabel(
        "Size compared to raw floats (100% = 4 bytes per value, plus a 4-byte timestamp per "
        "row\nfor irregular time series; lower is better)"
    )
    # title and legend at a fixed distance from the top (in inches)
    height = fig.get_figheight()
    fig.text(0.01, 1 - 0.3 / height, "LiTS benchmark: size compared to storing raw floats",
             ha="left", va="center", fontsize=14, fontweight="bold", color=INK)
    handles, labels = axes[0].get_legend_handles_labels()
    fig.legend(
        handles, labels, loc="center left", bbox_to_anchor=(0.005, 1 - 0.65 / height), ncol=3,
        frameon=False, fontsize=9, labelcolor=INK_SECONDARY, handletextpad=0.4,
        columnspacing=1.5,
    )
    fig.tight_layout(rect=(0, 0, 1, 1 - 0.9 / height))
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
