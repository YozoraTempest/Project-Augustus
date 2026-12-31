// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeSet, path::PathBuf};

pub(super) fn required_path(name: &str, value: Option<std::ffi::OsString>) -> PathBuf {
    let path = value.filter(|v| !v.is_empty()).unwrap_or_else(|| {
        panic!("请设置 {name}，EU4_GAME_DIR 指向 1.37.5 游戏目录，M7_LEDGER 指向含建国决议和事件逐条依赖的零付费 Markdown 台账")
    });
    PathBuf::from(path)
}

pub(super) fn table<'a>(
    ledger: &'a str,
    heading: &str,
    header: &str,
    column: usize,
    total: usize,
) -> BTreeSet<&'a str> {
    let mut lines = ledger
        .lines()
        .skip_while(|line| *line != "## 1.37.5 零付费")
        .skip(1)
        .take_while(|line| !line.starts_with("## "));
    assert!(
        lines.any(|line| line == heading),
        "零付费章节缺少 {heading}"
    );
    assert_eq!(lines.next(), Some(header), "{heading} 列名不符");
    assert_eq!(
        lines.next(),
        Some("|---|---|---|---|---|---|---|"),
        "{heading} 缺少表头分隔行"
    );
    let mut ids = BTreeSet::new();
    for line in lines.take_while(|line| !line.is_empty()) {
        let fields: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
        assert!(
            fields.len() == 7 && fields.iter().all(|s| !s.is_empty()),
            "{heading} 行不完整 {line}"
        );
        let id = fields[column];
        assert!(ids.insert(id), "{heading} 重复 ID {id}");
    }
    assert_eq!(ids.len(), total, "{heading} 条数不符");
    ids
}

// 只裁剪与局面无关的条件。脚本未支持不代表原版不可达。
pub(super) fn candidate(
    expr: &augustus_core::script::TriggerExpr,
    count_terms: bool,
    dlcs: &BTreeSet<String>,
) -> bool {
    fn possible(
        expr: &augustus_core::script::TriggerExpr,
        count_terms: bool,
        want: bool,
        dlcs: &BTreeSet<String>,
    ) -> bool {
        use augustus_core::script::TriggerExpr::*;
        let child = |expr, value| possible(expr, count_terms, value, dlcs);
        match expr {
            Always(value) => *value == want,
            HasDlc(name) => dlcs.contains(name) == want,
            Not(e) => child(e, !want),
            ScriptDescription(_, e) | HiddenTrigger(e) => child(e, want),
            And(xs) if want => xs.iter().all(|e| child(e, true)),
            And(xs) => xs.iter().any(|e| child(e, false)),
            Or(xs) if want => xs.iter().any(|e| child(e, true)),
            Or(xs) => xs.iter().all(|e| child(e, false)),
            TriggerIf { limit, body } if want => child(limit, false) || child(body, true),
            TriggerIf { limit, body } => child(limit, true) && child(body, false),
            // 与运行时 at_least 一致。只有贸易节点的两种集合按成员展开。
            CalcTrueIf { amount, terms }
                if count_terms
                    && !matches!(
                        terms.as_slice(),
                        [AllTradeNode(_) | AllTradeNodeMemberProvince(_)]
                    ) =>
            {
                if want {
                    terms.iter().filter(|e| child(e, true)).count() >= *amount
                } else {
                    terms.iter().filter(|e| !child(e, false)).count() < *amount
                }
            }
            _ => true,
        }
    }
    possible(expr, count_terms, true, dlcs)
}

mod tests {
    use super::*;

    #[test]
    fn dlc_and_thresholds_do_not_hide_unknown_conditions() {
        use augustus_core::script::TriggerExpr::*;
        let dlcs = BTreeSet::from(["free".into()]);
        let trigger = And(vec![HasDlc("free".into()), Unsupported]);
        assert!(candidate(&trigger, true, &dlcs));
        assert!(!candidate(&trigger, true, &BTreeSet::new()));
        let threshold = CalcTrueIf {
            amount: 2,
            terms: vec![trigger],
        };
        assert!(candidate(&threshold, false, &dlcs));
        assert!(!candidate(&threshold, true, &dlcs));
        assert!(candidate(&Not(Box::new(threshold)), true, &dlcs));
    }

    const SAMPLE: &str = "## 1.37.5 零付费
### 事件逐条依赖
|事件|文件|直接入口|T|E|M|未解析修正 ID|
|---|---|---|---|---|---|---|
|a|a.txt|—|—|—|—|—|
";

    #[test]
    #[should_panic(expected = "请设置 M7_LEDGER")]
    fn missing_ledger_path() {
        required_path("M7_LEDGER", None);
    }

    #[test]
    #[should_panic(expected = "条数不符")]
    fn missing_row() {
        table(
            SAMPLE,
            "### 事件逐条依赖",
            "|事件|文件|直接入口|T|E|M|未解析修正 ID|",
            0,
            2,
        );
    }

    #[test]
    #[should_panic(expected = "重复 ID a")]
    fn duplicate_does_not_replace_missing_row() {
        table(
            &format!("{SAMPLE}|a|b.txt|—|—|—|—|—|"),
            "### 事件逐条依赖",
            "|事件|文件|直接入口|T|E|M|未解析修正 ID|",
            0,
            2,
        );
    }
}
