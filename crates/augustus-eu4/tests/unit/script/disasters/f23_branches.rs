// SPDX-License-Identifier: GPL-3.0-only

use super::*;
#[test]
fn separate_disasters_keep_fractional_progress_and_the_french_empty_outcome() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("common/disasters");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("civic.txt"),r#"
    revolution = { progress = { modifier = { factor = 0.5 stability = 1 } } on_start = revolution.1 }
    french_revolution = { progress = { modifier = { factor = 0.75 stability = 1 } }
        on_start = french_revolution.1 on_end = french_revolution.18
        on_monthly = { events = { french_revolution.2 } random_events = { 800 = 0 100 = french_revolution.7 } } }
    "#).unwrap();
    let stack = ContentStack::single_base(root.path());
    let rules = compile(&stack, &Macros::default(), &mut vec![]);
    let generic = rules
        .definitions
        .iter()
        .find(|d| d.id == "revolution")
        .unwrap();
    let french = rules
        .definitions
        .iter()
        .find(|d| d.id == "french_revolution")
        .unwrap();
    assert_eq!(
        (
            generic.progress[0].monthly_milli,
            french.progress[0].monthly_milli
        ),
        (500, 750)
    );
    assert!(generic.monthly_random_events.is_empty());
    assert_eq!(
        french.monthly_random_events,
        [(800, None), (100, Some("french_revolution.7".into()))]
    );
    assert_eq!(french.monthly_events, ["french_revolution.2"]);
    assert_eq!(french.on_end_event.as_deref(), Some("french_revolution.18"));
}
