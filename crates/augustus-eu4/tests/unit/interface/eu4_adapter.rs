// SPDX-License-Identifier: GPL-3.0-only

    use super::*;
    use crate::interface::parse_gui_bytes;
    use std::path::Path;

    fn lowered(relative: &str, source: &str) -> UiDocument {
        let document = parse_gui_bytes(Path::new(relative), source.as_bytes())
            .expect("synthetic GUI fixture parses");
        lower_gui_document(&document, relative, "test")
    }

    fn horizontal_value(node: &UiNode) -> Option<&UiValue> {
        node.extensions
            .iter()
            .find(|field| field.key.eq_ignore_ascii_case("horizontal"))
            .map(|field| &field.value)
    }

    #[test]
    fn countryreform_numeric_horizontal_lowers_to_runtime_horizontal_list() {
        let lowered = lowered(
            "interface\\countryreformview.gui",
            r#"
windowType = {
    name = "root"
    listboxType = {
        name = "reform_level_1"
        size = { x = 500 y = 500 }
        horizontal = 2
    }
}
"#,
        );
        let list = &lowered.roots[0].children[0];
        assert_eq!(list.name.as_deref(), Some("reform_level_1"));
        assert_eq!(horizontal_value(list), Some(&UiValue::Bool(true)));
    }

    #[test]
    fn numeric_horizontal_outside_reform_document_and_other_numbers_stay_declared() {
        let fixture = r#"
windowType = {
    name = "root"
    listboxType = {
        name = "reform_level_1"
        horizontal = 2
    }
    listboxType = {
        name = "reform_level_2"
        horizontal = 0
    }
}
"#;
        let elsewhere = lowered("interface/other.gui", fixture);
        let list = &elsewhere.roots[0].children[0];
        assert_eq!(horizontal_value(list), Some(&UiValue::Integer(2)));
        let reform = lowered("interface/countryreformview.gui", fixture);
        let zero = &reform.roots[0].children[1];
        assert_eq!(horizontal_value(zero), Some(&UiValue::Integer(0)));
    }
