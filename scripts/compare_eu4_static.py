# SPDX-License-Identifier: GPL-3.0-only
"""Offline join of a static_coverage export and a historical EU4 audit."""

import argparse
import csv
import json
from collections import Counter, defaultdict
from pathlib import Path


TRACE = {
    "selection": "读取选择", "assembly": "装配", "provider": "提供者", "scope": "作用域",
    "unit": "单位", "eligibility": "资格", "consumer": "专用读取", "observation": "观测",
    "blocker": "阻断", "reason": "判定边界", "timed": "动态实例",
    "timed_blocker": "动态归因限制", "order": "覆盖策略", "actual": "规则值",
    "eligible_count": "合格关系数", "sample": "样本",
    "precision": "精度", "target": "下游", "kind": "资源分量",
    "country_power": "国家资源段", "suppressed": "月增抑制",
    "mechanic_id": "机制", "power_id": "资源", "power_supported": "资源支持",
    "first_block": "首个阻断",
    "country_basis": "国家实时基数", "unverified_sources": "未核来源",
    "privateering": "私掠资格与节点预览", "comparison": "名额比较", "site": "扩建层数与报价", "unit_state": "单位资格与报价",
    "aggregate": "汇总", "consumption": "消费", "settlement": "结算",
    "accounts": "资源账户", "overlord": "并行宗主路径",
    "aggregate_reader": "汇总入口", "subject": "并行属国路径",
    "overlord_fallback": "宗主旧表回落", "subject_missing": "属国缺表",
    "fallback": "使用旧表", "contract": "在役合同", "relation": "合格关系样本",
    "requires": "适用条件", "reader_origin": "读取分类", "control_assigned": "控制已分配",
}


def compare(report, history):
    # Do not join by ordinal alone. A replacement at the same path can change
    # any coefficient, even if all line numbers happen to stay the same.
    current = defaultdict(list)
    for block in report["blocks"]:
        for field in block["fields"]:
            current[block["name"], field["raw_key"]].append((block, field))
    for number, old in enumerate(history, 1):
        pair = old.get("修正块") or old["块"], old["键"]
        rows = current.pop(pair, [])
        status = old.get("主状态", old.get("六轮", old.get("五轮", "")))
        previous = old.get("工具有效", old.get("五轮旧口径", ""))
        exact = [
            (b, f)
            for b, f in rows
            if b["layer"] == 0 and b["path"] == (old.get("来源") or old["路径"])
            and (not old.get("块行") or b["line"] == int(old["块行"]))
            and f["line"] == int(old["行"])
        ]
        if not rows:
            yield (number, *pair, status, "缺失", "", "", "",
                   previous, "", *([""] * len(TRACE)))
            continue
        for b, f in rows:
            match = "位置一致" if (b, f) in exact else "同名其他声明"
            yield number, *pair, status, match, *observation(b, f, previous)
    for pair, rows in current.items():
        for b, f in rows:
            yield "", *pair, "", "新增", *observation(b, f)


def observation(block, field, previous=""):
    source = f"{block['layer_id']}/{block['path']}:{field['line']}#{field['ordinal']}"
    trace = field.get("trace", {})

    def value(key):
        item = trace.get(key, field.get(key))
        return json.dumps(item, ensure_ascii=False) if isinstance(item, (list, dict)) else item

    return (source, field["binding"], field["status"], previous,
            int(bool(field.get("effective"))), *(value(k) for k in TRACE))


def reader_changes(report, history):
    """Count each historical pair once, even if several layers declare it."""
    current = defaultdict(set)
    for block in report["blocks"]:
        for field in block["fields"]:
            pair = block["name"], field["raw_key"]
            origins = current[pair]
            trace = field.get("trace", {})
            if isinstance(trace.get("consumer"), str) and trace.get("blocker") is None:
                origins.add(trace.get("reader_origin") or "未分类")

    previous = {(r["块"], r["键"]): r["七包读"] == "1" for r in history}
    for pair, read in previous.items():
        if pair not in current:
            yield "声明缺失"
        elif read:
            yield "保留读点" if current[pair] else "读点撤销或受阻"
        elif not current[pair]:
            yield "仍无未阻断读点"
        elif len(current[pair]) > 1:
            yield "多路径待核"
        else:
            origin, = current[pair]
            yield "新增·" + ("配置或其他变化待核" if origin == "既有入口" else origin)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("report", "history", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    report = json.loads(args.report.read_text(encoding="utf-8"))
    with args.history.open(encoding="utf-8-sig", newline="") as file:
        history = list(csv.DictReader(file))
        rows = list(compare(report, history))
    with args.output.open("x", encoding="utf-8-sig", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(["历史序号", "块", "原始键", "旧主状态", "匹配", "位置", "现行归属", "本次观察",
                         "旧工具有效", "本次旧口径有效", *TRACE.values()])
        writer.writerows(rows)
    print(Counter(row[4] for row in rows))
    print(Counter(row[7] for row in rows))
    if history and "七包读" in history[0]:
        print("与历史七包相比（同配置才可归因）", Counter(reader_changes(report, history)))


if __name__ == "__main__":
    main()
