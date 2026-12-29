# SPDX-License-Identifier: GPL-3.0-only
"""Offline join of a static_coverage export and a historical EU4 audit."""

import argparse
import csv
import json
from collections import Counter, defaultdict
from pathlib import Path


def compare(report, history):
    # Do not join by ordinal alone. A replacement at the same path can change
    # any coefficient, even if all line numbers happen to stay the same.
    current = defaultdict(list)
    for block in report["blocks"]:
        for field in block["fields"]:
            current[block["name"], field["raw_key"]].append((block, field))
    for number, old in enumerate(history, 1):
        pair = old["修正块"], old["键"]
        rows = current.pop(pair, [])
        exact = [
            (b, f)
            for b, f in rows
            if b["layer"] == 0 and b["path"] == old["来源"]
            and b["line"] == int(old["块行"]) and f["line"] == int(old["行"])
        ]
        if not rows:
            yield number, *pair, old["主状态"], "缺失", "", "", ""
            continue
        for b, f in rows:
            match = "位置一致" if (b, f) in exact else "同名其他声明"
            yield number, *pair, old["主状态"], match, *observation(b, f)
    for pair, rows in current.items():
        for b, f in rows:
            yield "", *pair, "", "新增", *observation(b, f)


def observation(block, field):
    source = f"{block['layer_id']}/{block['path']}:{field['line']}#{field['ordinal']}"
    return source, field["binding"], field["status"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("report", "history", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    report = json.loads(args.report.read_text(encoding="utf-8"))
    with args.history.open(encoding="utf-8-sig", newline="") as file:
        rows = list(compare(report, csv.DictReader(file)))
    with args.output.open("x", encoding="utf-8-sig", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(["历史序号", "块", "原始键", "旧主状态", "匹配", "位置", "现行归属", "本次观察"])
        writer.writerows(rows)
    print(Counter(row[4] for row in rows))
    print(Counter(row[-1] for row in rows))


if __name__ == "__main__":
    main()
