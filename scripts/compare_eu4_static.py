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
    "related_quote": "关联报价", "payment": "扣付边界", "direction": "增益方向", "script": "段级脚本",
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
        status = old.get("主状态", old.get("七轮", old.get("六轮", old.get("五轮", ""))))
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
        item = block.get("script") if key == "script" else trace.get(key, field.get(key))
        return json.dumps(item, ensure_ascii=False) if isinstance(item, (list, dict)) else item

    return (source, field["binding"], field["status"], previous,
            int(bool(field.get("effective"))), *(value(k) for k in TRACE))


def reader_changes(report, history, column="七包读"):
    """Count each historical pair once, even if several layers declare it."""
    current = defaultdict(set)
    for block in report["blocks"]:
        for field in block["fields"]:
            pair = block["name"], field["raw_key"]
            origins = current[pair]
            trace = field.get("trace", {})
            if isinstance(trace.get("consumer"), str) and trace.get("blocker") is None:
                origins.add(trace.get("reader_origin") or "未分类")

    previous = {(r["块"], r["键"]): r[column] == "1" for r in history}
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


def pair_rows(report):
    """Keep structural replacement separate from per-reader key inheritance."""
    pairs = defaultdict(list)
    for block in report["blocks"]:
        for field in block["fields"]:
            pairs[block["name"], field["raw_key"]].append((block, field))
    for pair, entries in pairs.items():
        traces = [f["trace"] for _, f in entries]
        readers = [t for t in traces if t.get("consumer") and t.get("blocker") is None]
        yield pair, {
            "结构保留": int(any(b["last_layer_block"] for b, _ in entries)),
            "声明": [(b["layer"], b["path"], f["line"], f["ordinal"], f["raw"], f["assignment"])
                     for b, f in entries],
            "装配": int(any(t["assembly"] == "一致" for t in traces)),
            "读取": int(bool(readers)),
            "明细": int(any(t["aggregate"] == "已见明细" for t in traces)),
            "预览": int(any(t["consumption"] == "预览" for t in traces)),
            "终点": int(any(t["consumption"] == "终点已查询" for t in traces)),
            "样本": int(any(f.get("sample") is not None or f["trace"].get("sample") is not None
                          for _, f in entries)),
            "结算": int(any(t.get("settlement") not in (None, "未执行") for t in traces)),
            "读点": sorted({t["consumer"] for t in readers}),
            "分类": sorted({t.get("reader_origin") or "未分类" for t in readers}),
            "阻断": int(any(t.get("blocker") is not None for t in traces)),
            "路径": [[t.get(k) for k in ("selection", "assembly", "provider", "scope", "actual",
                                         "blocker", "eligibility", "observation", "consumption",
                                         "target", "payment", "direction", "timed", "related_quote")] for t in traces],
        }


def compare_exports(current, previous):
    """Join like-for-like exports. A new reader alone cannot establish a gameplay change."""
    for path in sorted(current.glob("*.json")):
        new = json.loads(path.read_text(encoding="utf-8"))
        old = json.loads((previous / path.name).read_text(encoding="utf-8"))
        if new["selection"] != old["selection"]:
            raise ValueError(f"{path.name} 的内容或顺序不同")
        before, after = dict(pair_rows(old)), dict(pair_rows(new))
        for pair in sorted(before.keys() | after.keys()):
            a, b = before.get(pair, {}), after.get(pair, {})
            if new["opening_error"] or old["opening_error"]:
                change = "开局失败"
            elif new["date"] != old["date"]:
                change = "日期变化"
            elif not a or not b:
                change = "声明新增" if b else "声明缺失"
            elif a["声明"] != b["声明"] or a["结构保留"] != b["结构保留"]:
                change = "声明变化"
            elif b["读取"] and not a["读取"]:
                change = "新增读点·待核玩法"
            elif a["读取"] and not b["读取"]:
                change = "读点撤销或受阻"
            elif b["读取"]:
                change = "保留读点" if a["读点"] == b["读点"] else "读点变化"
            else:
                change = "仍未定位"
            row = {"配置": path.stem, "块": pair[0], "键": pair[1], "变化": change}
            for key in a or b:
                for prefix, state in [("旧", a), ("新", b)]:
                    value = state.get(key)
                    row[prefix + key] = (json.dumps(value, ensure_ascii=False, separators=(",", ":"))
                                         if isinstance(value, list) else value)
            yield row


def matrix(args):
    rows = list(compare_exports(args.report, args.history))
    if not rows:
        raise ValueError("未找到可对照的声明")
    with args.output.open("x", encoding="utf-8-sig", newline="") as file:
        writer = csv.DictWriter(file, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("report", "history", "output"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--matrix", action="store_true", help="按同名 JSON 对照当前和历史目录")
    parser.add_argument("--read-column", choices=("七包读", "全包读"), default="七包读",
                        help="指定历史 CSV 的读点列，默认七包读")
    args = parser.parse_args()
    if args.matrix:
        return matrix(args)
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
    if history and args.read_column in history[0]:
        print(f"与历史{args.read_column}相比（同配置才可归因）",
              Counter(reader_changes(report, history, args.read_column)))


if __name__ == "__main__":
    main()
