#!/usr/bin/env python3
"""Enforce the architecture boundaries for Project Augustus."""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Iterable

ROOT = Path(__file__).resolve().parents[1]

FORBIDDEN_PATHS = (
    "godot/ui/eu4/interface",
    "godot/ui/eu4/mounted",
    "godot/ui/eu4/government_mechanics",
    "godot/ui/eu4/eu4_ui_preview.gd",
    "godot/ui/eu4/eu4_ui_preview.tscn",
    "godot/scenes/new_game",
    "crates/augustus-eu4/src/interface/mock.rs",
    "crates/augustus-eu4/src/world/localisation.rs",
    "crates/augustus-godot/src/map_session.rs",
)

CODE_SUFFIXES = {
    ".gd",
    ".rs",
    ".py",
    ".ts",
    ".tsx",
    ".js",
    ".jsx",
    ".c",
    ".cc",
    ".cpp",
    ".h",
    ".hpp",
}

CJK_RE = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]")
ASSET_RE = re.compile(
    r'''(?:\.dds\b|\.fnt\b|\.dlc\b|\.yml\b|default\.map\b|bookmarks\b|\.txt\b)''',
    re.IGNORECASE,
)
FORBIDDEN_SYMBOL_RE = re.compile(r"AugustusMap|gui_placeholders")


GD_STRING = r'''"""[\s\S]*?"""|\x27\x27\x27[\s\S]*?\x27\x27\x27|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*' '''.strip()
GD_TOKEN_RE = re.compile(
    r"#[^\n]*"
    rf"|(?P<lookup>\bget_node(?:_or_null)?\s*\(\s*\^?(?:{GD_STRING}))"
    rf"|(?P<shortcut>\$(?:{GD_STRING}|[\w.]+(?:/[\w.]+)*))"
    rf"|(?:{GD_STRING})"
)
RUST_LITERAL_RE = re.compile(r'//[^\n]*|/\*[\s\S]*?\*/|"(?:\\.|[^"\\])*"')
RUST_DATA_RE = re.compile(r"\b(enum|struct)\s+(?:r#)?\w+[^;{]*\{")
RUST_MEMBER_RE = re.compile(
    r"(?<=[{,])\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?(?:r#)?([A-Za-z_]\w*)\s*(?=[:({,}=])"
)
UI_MEMBER_RE = re.compile(r"(?:^|_)(?:tooltip|bbcode|sprite|texture_path)(?:_|$)")


def mask(text: str) -> str:
    return re.sub(r"[^\n]", " ", text)


def binder_violations(text: str) -> list[tuple[int, int]]:
    r'''Find deep paths and node disposal in for-loop bodies.

    >>> binder_violations('get_node("Panel/Title")\n$"A/B"\nget_node_or_null("A/B/C")')
    [(1, 7), (2, 7), (3, 7)]
    >>> binder_violations('get_node("Panel")\n$Panel\n# $A/B/C\nprint("$A/B")')
    []
    >>> binder_violations('for row in rows:\n\tif keep:\n\t\tcontinue\n\trow.queue_free()\nother.queue_free()')
    [(4, 8)]
    >>> binder_violations('for row in rows: row.queue_free()\nfor i in ids:\n    host.get_child(i).queue_free()')
    [(1, 8), (3, 8)]
    '''
    violations = []

    def check_path(match: re.Match[str]) -> str:
        if match.lastgroup and "/" in match[0]:
            violations.append((text.count("\n", 0, match.start()) + 1, 7))
        return mask(match[0])

    code = GD_TOKEN_RE.sub(check_path, text)
    loop_indents = []
    for number, line in enumerate(code.splitlines(), 1):
        statement = line.lstrip()
        if not statement:
            continue
        indent = len(line) - len(statement)
        while loop_indents and indent <= loop_indents[-1]:
            loop_indents.pop()
        if re.match(r"for\s+\w+\s+in\b", statement):
            loop_indents.append(indent)
        if loop_indents and re.search(r"\.\s*queue_free\s*\(", statement):
            violations.append((number, 8))
    return sorted(violations)


def ui_runtime_violations(text: str, relative: str) -> list[tuple[int, str]]:
    r"""Keep UI documents native, bindings declarative and color codes in Rust.

    >>> ui_runtime_violations('if ch == "\u00a7": pass\ntext.replace("\u00a7Y", "")', 'godot/scenes/game/example.gd')
    [(1, 'manual EU4 color code'), (2, 'manual EU4 color code')]
    >>> ui_runtime_violations(r'const COLOR_PREFIX := "\u00a7"' + '\n' + r'const COLOR_RESET := "\u00A7!"', 'godot/ui/runtime/ui_view.gd')
    [(1, 'manual EU4 color code'), (2, 'manual EU4 color code')]
    >>> ui_runtime_violations('JSON . parse_string(data)\nvar x = Expression.new()\neval(code)', 'godot/ui/runtime/ui_binding_engine.gd')
    [(1, 'JSON UI document'), (2, 'dynamic evaluation'), (3, 'dynamic evaluation')]
    >>> ui_runtime_violations('# Expression.new()\nprint("eval(x)")\nUiRichText.render(label, bridge.compile_rich_text("\u00a7Yword\u00a7!"))', 'godot/ui/runtime/example.gd')
    []
    >>> ui_runtime_violations('var color := "\u00a7G" if n > 0 else ("\u00a7R" if n < 0 else "")\nview.set_text(name, color + str(n) + "\u00a7!")', 'godot/scenes/game/example.gd')
    []
    >>> ui_runtime_violations('desc = desc.replace("$COUNTRY|Y$", "\u00a7Y" + name + "\u00a7!")\ntext.replace("\u00a7G" + ending, "")', 'godot/scenes/game/example.gd')
    [(2, 'manual EU4 color code')]
    >>> ui_runtime_violations('var prefs = JSON.parse_string(data)', 'godot/scenes/main_menu/main_menu.gd')
    []
    >>> ui_runtime_violations('JSON.parse_string(data)\ntext.split("\u00a7")', 'godot/autoload/game_session.gd')
    []
    """
    runtime = relative.startswith("godot/ui/runtime/")
    if not runtime and not relative.startswith("godot/scenes/"):
        return []
    violations = set()

    def inspect_token(match: re.Match[str]) -> str:
        token = match[0]
        if not token.startswith("#") and ("\u00a7" in token or r"\u00a7" in token.lower()):
            line_start = text.rfind("\n", 0, match.start()) + 1
            prefix = text[line_start:match.start()]
            suffix = text[match.end():].split("\n", 1)[0]
            literal = re.sub(r"(?i)\\u00a7", "\u00a7", token.strip('"\''))
            parsing = re.search(
                r"(?:==|!=|\bin|\.\s*(?:split|find|rfind|replace|contains|begins_with|ends_with|strip_edges)\s*\()\s*$", prefix
            )
            # Concatenating or selecting output markers is not a second parser.
            composing = literal != "\u00a7" and (
                re.search(r"(?:\+|\belse\s*\(?)\s*$", prefix)
                or re.match(r"\s*(?:\+|\bif\b)", suffix)
            )
            if parsing or (re.fullmatch(r"\u00a7\w?!?", literal) and not composing):
                violations.add((text.count("\n", 0, match.start()) + 1, "manual EU4 color code"))
        return mask(token)

    code = GD_TOKEN_RE.sub(inspect_token, text)
    if runtime:
        for expression, message in (
            (r"\bJSON\s*\.\s*parse_string\s*\(", "JSON UI document"),
            (r"\bExpression\b|\beval\s*\(", "dynamic evaluation"),
        ):
            for match in re.finditer(expression, code):
                violations.add((code.count("\n", 0, match.start()) + 1, message))
    return sorted(violations)


def ir_engine_dependencies(text: str) -> list[tuple[int, str]]:
    r"""Reject EU4 parser types, resource names and style constants in the IR.

    >>> ir_engine_dependencies('use super::{GuiDocument, GuiNode};\nconst PATH: &str = "interface/topbar.gui";')
    [(1, 'GuiDocument'), (1, 'GuiNode'), (2, 'interface/')]
    >>> ir_engine_dependencies('const FONT: &str = "vic_18";\nlet tint = EU4_COLOR_GREEN;\nlet path = r"gfx/interface/button.dds";')
    [(1, 'vic_18'), (2, 'EU4_COLOR_GREEN'), (3, 'gfx/')]
    >>> ir_engine_dependencies('// Use GuiNode in the adapter.\nstruct UiStyle { font: Option<String>, color: Option<Color> }')
    []
    """
    violations = []

    def inspect_literal(match: re.Match[str]) -> str:
        token = match[0]
        if token.startswith('"'):
            dependency = re.search(
                r"(?i)(?:interface|gfx|localisation|common|history)[/\\]|"
                r"[^\"/\\]+\.(?:gui|gfx|dds|tga|fnt)\b|"
                r"\b(?:vic|garamond|eu4)[_ -]?\d+\b|\u00a7[a-z!]",
                token,
            )
            if dependency:
                violations.append((text.count("\n", 0, match.start()) + 1, dependency[0]))
        return mask(token)

    code = RUST_LITERAL_RE.sub(inspect_literal, text)
    for match in re.finditer(r"\b(?:GuiDocument|GuiNode|EU4(?:_[A-Z0-9]+)+)\b", code):
        violations.append((code.count("\n", 0, match.start()) + 1, match[0]))
    return sorted(violations, key=lambda violation: violation[0])


def core_ui_members(text: str) -> Iterable[tuple[int, str]]:
    r'''Find UI names in named fields or enum variants, outside comments and strings.

    >>> list(core_ui_members('struct Card { pub tooltip: String, sprite_name: String }\nenum Display { BBCode(String), Entry { texture_path: String } }'))
    [(1, 'tooltip'), (1, 'sprite_name'), (2, 'BBCode'), (2, 'texture_path')]
    >>> list(core_ui_members('enum Outcome { Applied }\nfn render() { let tooltip = "sprite"; }\n// struct Draft { tooltip: String }'))
    []
    '''
    code = RUST_LITERAL_RE.sub(lambda match: mask(match[0]), text)
    for declaration in RUST_DATA_RE.finditer(code):
        depth = 1
        start = declaration.end() - 1
        end = len(code)
        for brace in re.finditer(r"[{}]", code[start + 1 :]):
            depth += 1 if brace[0] == "{" else -1
            if not depth:
                end = start + 1 + brace.start()
                break
        for member in RUST_MEMBER_RE.finditer(code, start, end + 1):
            name = member[1]
            if declaration[1] == "struct" and code[member.end()] != ":":
                continue
            snake_case = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name).lower()
            if UI_MEMBER_RE.search(snake_case):
                yield code.count("\n", 0, member.start(1)) + 1, name


def rel(path: Path) -> str:
    return path.relative_to(ROOT).as_posix()


def read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        return path.read_text(encoding="utf-8", errors="replace")


def code_lines_without_comments(text: str) -> list[str]:
    """Remove line and block comments while retaining line positions."""
    result: list[str] = []
    in_block = False
    for original in text.splitlines():
        line = original
        output = []
        index = 0
        while index < len(line):
            if in_block:
                end = line.find("*/", index)
                if end < 0:
                    index = len(line)
                    continue
                in_block = False
                index = end + 2
                continue
            if line.startswith("//", index):
                break
            if line.startswith("/*", index):
                in_block = True
                index += 2
                continue
            output.append(line[index])
            index += 1
        result.append("".join(output))
    return result


def iter_files(directory: str, suffixes: Iterable[str] | None = None) -> list[Path]:
    base = ROOT / directory
    if not base.exists():
        return []
    paths = [path for path in base.rglob("*") if path.is_file()]
    if suffixes is not None:
        paths = [path for path in paths if path.suffix.lower() in suffixes]
    return sorted(paths)


def check_forbidden_paths(errors: list[str]) -> int:
    count = 0
    for item in FORBIDDEN_PATHS:
        path = ROOT / item
        if path.exists():
            errors.append(f"forbidden path exists: {item}")
        count += 1
    return count


def check_orphan_gameplay_scripts(errors: list[str]) -> int:
    files = iter_files("godot/scenes", {".gd"})
    reference_files = iter_files("godot", {".gd", ".tscn"}) + [ROOT / "godot/project.godot"]
    references = {path: read_text(path) for path in reference_files if path.exists()}
    checked = 0
    for path in files:
        checked += 1
        relative = rel(path)
        basename = path.name
        referenced = any(
            other != path
            and (relative in text or f"res://{relative}" in text or basename in text)
            for other, text in references.items()
        )
        if referenced:
            continue
        gameplay_name = re.search(
            r"(?:panel|dialog|overview|binder|preview|play|new_game)", basename,
            re.IGNORECASE,
        )
        if gameplay_name:
            errors.append(f"{relative}: orphan gameplay script is not referenced by a .tscn/.gd/project.godot")
    return checked


def file_access_violations(text: str, relative: str) -> list[int]:
    r"""Reject direct EU4 asset access, excluding the synthetic diplomacy fixture builder.

    >>> fixture = 'godot/tests/m2a_diplomacy_smoke.gd'
    >>> text = 'func _prepare_foreign_world(world: String):\n\tvar data = FileAccess.get_file_as_string(world.path_join("map/default.map"))'
    >>> file_access_violations(text, fixture)
    []
    >>> file_access_violations(text, 'godot/scenes/game/example.gd')
    [2]
    >>> file_access_violations(text + '\n\tFileAccess.get_file_as_string("install/map/default.map")\nfunc other():\n\tFileAccess.get_file_as_string(world.path_join("map/default.map"))', fixture)
    [3, 5]
    >>> file_access_violations('func _prepare_foreign_world(world: String):\n\tvar files = {tags: FileAccess.get_file_as_string(tags) + "ENG = countries/Acceptance.txt"}', fixture)
    []
    """
    fixture_builder = False
    violations = []
    for number, line in enumerate(code_lines_without_comments(text), 1):
        if line.startswith("func "):
            fixture_builder = (
                relative == "godot/tests/m2a_diplomacy_smoke.gd"
                and line.startswith("func _prepare_foreign_world(")
            )
        if "FileAccess" not in line or not ASSET_RE.search(line):
            continue
        if fixture_builder and line.count("FileAccess") == 1 and re.search(
            r"\bFileAccess\.get_file_as_string\((?:tags\)|world\.path_join\()", line
        ):
            continue
        violations.append(number)
    return violations


def check_file_access(errors: list[str]) -> int:
    checked = 0
    whitelist = {
        "godot/autoload/game_session.gd",
        "godot/scenes/launcher/eu4_install.gd",
    }
    for path in iter_files("godot", {".gd"}):
        checked += 1
        relative = rel(path)
        if relative in whitelist:
            continue
        for number in file_access_violations(read_text(path), relative):
            errors.append(f"{relative}:{number}: FileAccess may not directly read EU4 assets")
    return checked


def check_binder_rules(errors: list[str]) -> int:
    files = iter_files("godot/scenes/game/binders", {".gd"})
    for path in files:
        for number, rule in binder_violations(read_text(path)):
            message = (
                "use UiView names instead of deep node paths" if rule == 7
                else "use UiView.bind_keyed_list instead of freeing nodes in a for loop"
            )
            errors.append(f"{rel(path)}:{number}: rule {rule}: {message}")
    return len(files)


def check_ui_runtime_rules(errors: list[str]) -> int:
    files = [path for base in ("godot/ui/runtime", "godot/scenes") for path in iter_files(base, {".gd"})]
    for path in files:
        relative = rel(path)
        for number, message in ui_runtime_violations(read_text(path), relative):
            errors.append(f"{relative}:{number}: rule 9: {message}")
    path = ROOT / "crates/augustus-eu4/src/interface/ir.rs"
    for number, dependency in ir_engine_dependencies(read_text(path)):
        errors.append(f"{rel(path)}:{number}: IR purity: engine-specific dependency {dependency!r}")
    return len(files) + 1


def check_core_purity(errors: list[str]) -> int:
    files = iter_files("crates/augustus-core/src", {".rs"})
    checked = 0
    for path in files:
        checked += 1
        text = read_text(path)
        for number, name in core_ui_members(text):
            errors.append(f"{rel(path)}:{number}: rule 10: UI member {name!r} in augustus-core")
        lines = code_lines_without_comments(text)
        for number, line in enumerate(lines, 1):
            if CJK_RE.search(line):
                errors.append(f"{rel(path)}:{number}: CJK text in augustus-core code")
        if path.name == "country.rs":
            for number, line in enumerate(lines, 1):
                if re.search(r"DiplomaticTie|government_reforms|icon\s*:\s*String", line):
                    errors.append(f"{rel(path)}:{number}: forbidden country symbol")
        if path.name == "save.rs":
            for number, line in enumerate(lines, 1):
                if "uses_unified_military" in line:
                    errors.append(f"{rel(path)}:{number}: forbidden save symbol")
    return checked


def check_country_select_limit(errors: list[str]) -> int:
    path = ROOT / "godot/scenes/country_select/country_select.gd"
    if not path.exists():
        errors.append(f"missing required file: {rel(path)}")
        return 0
    lines = read_text(path).splitlines()
    if len(lines) > 450:
        errors.append(f"{rel(path)}: {len(lines)} lines exceeds the 450-line limit")
    return 1


def check_retired_symbols(errors: list[str]) -> int:
    checked = 0
    for base in ("crates", "apps", "godot"):
        for path in iter_files(base, CODE_SUFFIXES):
            checked += 1
            for number, line in enumerate(code_lines_without_comments(read_text(path)), 1):
                if FORBIDDEN_SYMBOL_RE.search(line):
                    errors.append(f"{rel(path)}:{number}: retired symbol found")
    return checked


def main() -> int:
    errors: list[str] = []
    counts = {
        "forbidden paths": check_forbidden_paths(errors),
        "orphan scripts": check_orphan_gameplay_scripts(errors),
        "FileAccess rules": check_file_access(errors),
        "Binder rules 7/8": check_binder_rules(errors),
        "UI runtime (rule 9) and IR purity": check_ui_runtime_rules(errors),
        "core purity (rule 10)": check_core_purity(errors),
        "country_select limit": check_country_select_limit(errors),
        "retired symbols": check_retired_symbols(errors),
    }
    if errors:
        print("Architecture check failed")
        for error in errors:
            print(f"- {error}")
        print(f"{len(errors)} violation(s) found")
        return 1
    summary = ", ".join(f"{name}={count}" for name, count in counts.items())
    print(f"Architecture check passed ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
