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
        lines = code_lines_without_comments(read_text(path))
        for number, line in enumerate(lines, 1):
            if "FileAccess" not in line:
                continue
            if ASSET_RE.search(line):
                errors.append(
                    f"{relative}:{number}: FileAccess may not directly read EU4 assets"
                )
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

