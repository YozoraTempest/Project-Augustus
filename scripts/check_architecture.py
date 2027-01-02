#!/usr/bin/env python3
"""Enforce the architecture boundaries for Project Augustus."""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Iterable

ROOT = Path(__file__).resolve().parents[1]

FORBIDDEN_PATHS = (
    "godot/scenes/map/map_landmarks.gd",
    "godot/scenes/map/map_landmarks.gd.uid",
    "godot/ui/eu4/interface",
    "godot/ui/eu4/mounted",
    "godot/ui/eu4/government_mechanics",
    "godot/ui/eu4/eu4_ui_preview.gd",
    "godot/ui/eu4/eu4_ui_preview.tscn",
    "godot/scenes/new_game",
    "crates/augustus-eu4/src/interface/mock.rs",
    "crates/augustus-eu4/src/interface/ir.rs",
    "crates/augustus-eu4/src/world/localisation.rs",
    "crates/augustus-godot/src/ui_bridge.rs",
    "godot/scenes/country_select/lobby_tooltip.gd",
    "godot/scenes/country_select/lobby_tooltip.gd.uid",
    "godot/ui/runtime/ui_data_context.gd",
    "godot/ui/runtime/ui_data_context.gd.uid",
    "godot/ui/runtime/ui_binding_engine.gd",
    "godot/ui/runtime/ui_binding_engine.gd.uid",
    "godot/ui/runtime/ui_feedback_bus.gd",
    "godot/ui/runtime/ui_feedback_bus.gd.uid",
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
RETIRED_SYMBOLS = (
    "AugustusMap", "gui_placeholders", "UiDataContext", "UiBindingEngine", "UiFeedbackBus",
    "UiSubscriptionEngine", "LobbyTooltip", "bind_sheet", "attach_context", "ui_root_context",
    "ui_feedback_bus", "poll_ui_patches", "query_virtual_slice", "ui_bridge_stats",
    "runtime_projection", "subscribe_slice", "set_subscription_active", "rebind_subscription",
    "unsubscribe_slice", "ui_bridge", "ui_data_context", "ui_binding_engine", "lobby_tooltip",
)
RETIRED_UIDS = ('uid://i5b83o2wx0ju', 'uid://bgfbmna2mvtbo', 'uid://b23k2hcvo0c8b', 'uid://c4xjdoqaovkl1')
FORBIDDEN_SYMBOL_RE = re.compile(r"(?<!\w)(?:" + "|".join(map(re.escape, RETIRED_SYMBOLS + RETIRED_UIDS)) + r")(?!\w)")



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
    '''Find deep paths and node disposal in for-loop bodies.'''
    violations = []

    def check_path(match: re.Match[str]) -> str:
        if match.lastgroup and "/" in match[0]:
            violations.append((text.count("\n", 0, match.start()) + 1, 7))
        return mask(match[0])

    code = GD_TOKEN_RE.sub(check_path, text)
    loop_indents: list[int] = []
    lambda_indents: list[int] = []
    for number, indent, statement in gd_statements(code):
        while loop_indents and indent <= loop_indents[-1]:
            loop_indents.pop()
        while lambda_indents and indent <= lambda_indents[-1]:
            lambda_indents.pop()
        in_loop = bool(loop_indents) and (not lambda_indents or loop_indents[-1] > lambda_indents[-1])
        header = re.match(r"for\s+\w+(?:\s*:\s*[\w.]+(?:\[[^\]]+\])?)?\s+in\b", statement)
        if header:
            loop_indents.append(indent)
            in_loop = True
        immediate, block_lambda = mask_lambda_bodies(statement)
        if block_lambda:
            lambda_indents.append(indent)
        if in_loop:
            for release in re.finditer(r"\.\s*(?:free|queue_free)\s*\(", immediate):
                violations.append((number + immediate.count("\n", 0, release.start()), 8))
    return sorted(violations)


GD_FUNCTION_RE = re.compile(r"\bfunc(?:\s+\w+)?\s*\(")
GD_IMMEDIATE_CALL_RE = re.compile(r"(?:\)\s*)+\.\s*callv?\s*\(")
GD_GROUPED_LAMBDA_RE = re.compile(r"(?<![\w)\]])\(\s*func\s*\(")


def immediately_called_lambda(statement: str, start: int, end: int) -> bool:
    call = GD_IMMEDIATE_CALL_RE.match(statement, end)
    if call is None:
        return False
    prefix = statement[:start].rstrip()
    for _ in range(call[0].split(".", 1)[0].count(")")):
        if not prefix.endswith("("):
            return False
        prefix = prefix[:-1].rstrip()
    # An argument to connect(...), for example, is not a grouped callable.
    return not prefix or not re.search(r"[\w)\]]$", prefix) or re.search(r"\breturn$", prefix) is not None


def mask_lambda_bodies(statement: str) -> tuple[str, bool]:
    """Mask only deferred function bodies, retaining surrounding call arguments."""
    block = False
    offset = 0
    while function := GD_FUNCTION_RE.search(statement, offset):
        depth = 1
        for index in range(function.end(), len(statement)):
            char = statement[index]
            if char in "([{":
                depth += 1
            elif char in ")]}":
                depth -= 1
            elif char == ":" and depth == 0:
                start = index + 1
                break
        else:
            break
        end = len(statement)
        for index in range(start, len(statement)):
            char = statement[index]
            if depth == 0 and char in ",)]}":
                end = index
                break
            if char in "([{":
                depth += 1
            elif char in ")]}":
                depth -= 1
        block |= not statement[start:].strip()
        if immediately_called_lambda(statement, function.start(), end):
            # Nested callbacks can still be deferred inside an immediate body.
            offset = start
        else:
            statement = statement[:start] + mask(statement[start:end]) + statement[end:]
            offset = end
    return statement, block


def gd_statements(code: str) -> Iterable[tuple[int, int, str]]:
    lines = code.splitlines()
    index = 0
    while index < len(lines):
        first = index
        line = lines[index]
        index += 1
        statement = line.lstrip()
        if not statement:
            continue
        indent = len(line[:len(line) - len(statement)].expandtabs(8))
        for_header = re.match(r"for\s", statement) is not None
        while index < len(lines):
            depth = sum(statement.count(char) for char in "([{") - sum(statement.count(char) for char in ")]}")
            continued = statement.rstrip().endswith(chr(92))
            # The indented body does not end an outer for header or a
            # grouped expression that may be invoked when it closes.
            statement_owns_body = for_header or GD_GROUPED_LAMBDA_RE.search(statement) is not None
            if not continued and (depth <= 0 or (not statement_owns_body and mask_lambda_bodies(statement)[1])):
                break
            statement = statement.rstrip(" \t").removesuffix(chr(92)) + "\n" + lines[index].strip()
            index += 1
        yield first + 1, indent, statement


WORLD_LISTENERS = {
    "godot/ui/runtime/ui_refresh_controller.gd": {"commit"},
    "godot/scenes/game/game.gd": {"_queue_world_refresh"},
    "godot/scenes/game/declare_war_dialog.gd": {"func"},
    "godot/scenes/game/binders/eu4_court_view.gd": {"func"},
    "godot/scenes/game/binders/eu4_minimap.gd": {"_sync_blip_changes"},
    "godot/scenes/game/binders/eu4_recruitment_view.gd": {"func"},
    "godot/scenes/game/binders/eu4_shipyard.gd": {"func"},
    "godot/scenes/game/binders/eu4_subjects_view.gd": {"_committed"},
    "godot/scenes/map/army_markers.gd": {"func"},
    "godot/scenes/map/province_map_view.gd": {"func"},
    "godot/scenes/map/settlements.gd": {"func"},
}


def check_commit_rules(errors: list[str]) -> int:
    files = iter_files("godot", {".gd"})
    for path in files:
        relative = rel(path)
        text = read_text(path)
        code = GD_TOKEN_RE.sub(lambda match: mask(match[0]), text)
        if relative.startswith("godot/scenes/game/"):
            shift_code = code.replace(chr(92), " ")
            for match in re.finditer(r"(?<![\w.])(?:0[xX]0*1|0[bB]0*1|0*1)(?![\w.])(?:\s*\))*\s*<<", shift_code):
                number = code.count("\n", 0, match.start()) + 1
                errors.append(f"{relative}:{number}: rule 11: use AugustusSession.DIRTY_*")
        allowed = set(WORLD_LISTENERS.get(relative, ()))
        for match in re.finditer(r"\.\s*world_committed\b", code):
            callback = re.match(r"\s*\.\s*connect\s*\(\s*(\w+)", code[match.end():])
            if callback and callback[1] in allowed:
                allowed.remove(callback[1])
            else:
                number = code.count("\n", 0, match.start()) + 1
                errors.append(f"{relative}:{number}: rule 12: use UiRefreshController for world commits")
        for token in GD_TOKEN_RE.finditer(text):
            if token[0] not in (chr(34) + "world_committed" + chr(34), chr(39) + "world_committed" + chr(39)):
                continue
            prefix = code[:token.start()].rstrip()
            if re.search(r"(?:\.\s*connect\s*\(\s*|\bSignal\s*\([^,]+,\s*)$", prefix):
                number = code.count("\n", 0, token.start()) + 1
                errors.append(f"{relative}:{number}: rule 12: use UiRefreshController for world commits")
    return len(files)


SCENE_TREE_MUTATIONS = {
    ("godot/scenes/country_select/lobby_game_flow.gd", "adopt_menu_map", "reparent"): 1,
    ("godot/scenes/game/game.gd", "adopt_opening_map", "reparent"): 1,
    ("godot/scenes/game/game.gd", "_ready", "reparent"): 1,
    ("godot/scenes/game/binders/eu4_court_view.gd", "setup", "reparent"): 1,
    ("godot/scenes/game/binders/eu4_diplomacy_page.gd", "setup", "reparent"): 1,
    ("godot/scenes/game/binders/eu4_minimap.gd", "setup", "reparent"): 2,
    ("godot/scenes/game/binders/eu4_recruitment_view.gd", "_mount", "reparent"): 1,
    ("godot/scenes/game/binders/eu4_shipyard.gd", "_mount_document", "reparent"): 1,
    ("godot/scenes/game/binders/eu4_army_view.gd", "_present_rows", "remove_child"): 1,
    ("godot/scenes/game/binders/eu4_decisions_view.gd", "_bind_row", "remove_child"): 1,
}


def check_scene_tree_mutations(errors: list[str]) -> int:
    def mask_token(match: re.Match[str]) -> str:
        # An unquoted shortcut can include the method name in $Node.reparent(...).
        if match["shortcut"] and match[0][1] not in "\"'":
            return match[0]
        return mask(match[0])

    files = iter_files("godot/scenes", {".gd"})
    remaining = SCENE_TREE_MUTATIONS.copy()
    tokens = re.compile(
        r"^(?:(?:static\s+)?func\s+(?P<scope>\w+)|(?=\S))"
        r"|(?P<declaration>\bfunc\s+\w+)"
        r"|\b(?P<method>reparent|remove_child)\s*\(", re.MULTILINE
    )
    for path in files:
        relative = rel(path)
        code = GD_TOKEN_RE.sub(mask_token, read_text(path)).replace("\\\n", " \n")
        scope = ""
        for match in tokens.finditer(code):
            if match["declaration"]:
                continue
            method = match["method"]
            if not method:
                scope = match["scope"] or ""
                continue
            key = (relative, scope, method)
            if remaining.get(key, 0):
                remaining[key] -= 1
                continue
            number = code.count("\n", 0, match.start()) + 1
            errors.append(f"{relative}:{number}: rule 13: unregistered {method}() in {scope or '<global>'}; "
                          "use mount_template or UiListController instead of moving static .gui controls")
    return len(files)


def ui_runtime_violations(text: str, relative: str) -> list[tuple[int, str]]:
    """Keep UI documents native, bindings declarative and color codes in Rust."""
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
            if not runtime or parsing or (re.fullmatch(r"\u00a7\w?!?", literal) and not composing):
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


ENGINE_DEPENDENCY_RE = re.compile(
    r"\b(?:augustus-core|augustus-eu4|augustus-godot|godot|jomini|rust_decimal)\b"
)
ENGINE_RESOURCE_RE = re.compile(
    r"(?i)\b(?:interface|gfx|localisation|common|history|map|dlc)[/\\]"
    r"|\.(?:gui|gfx|dds|tga|fnt)\b|\b(?:vic|garamond|eu4)[_ -]?\d+\b"
)
ENGINE_COLOR_RE = re.compile(r"§|\\u\{0*[aA]7\}")
ENGINE_SYMBOL_RE = re.compile(
    r"\b(?:GuiDocument|GuiNode|EU4_\w*)\b"
    r"|\b(?:godot|augustus_eu4|augustus_core|augustus_godot|jomini|rust_decimal)\s*::"
    r"|\b(?:use|extern\s+crate)\s+(?:godot|augustus_eu4|augustus_core|augustus_godot|jomini|rust_decimal)\b"
)


def core_ui_members(text: str) -> Iterable[tuple[int, str]]:
    '''Find UI names in named fields or enum variants, outside comments and strings.'''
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
        global_class = re.search(r"(?m)^class_name\s+(\w+)", references[path])
        class_reference = re.compile(rf"\b{global_class[1]}\b") if global_class else None
        referenced = any(
            other != path
            and (
                relative in text
                or f"res://{relative}" in text
                or basename in text
                or (
                    class_reference
                    and other.suffix == ".gd"
                    and any(class_reference.search(line) for line in code_lines_without_comments(text))
                )
            )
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



# These uses are local platform integration, Steam metadata, or project files.
LOCAL_FILE_ACCESS = {
    ("godot/scenes/debug/performance_capture.gd", "export_csv"): (
        # One new project-owned directory per export, never a caller-supplied path.
        'var path := "user://performance/%s-%d" % [Time.get_datetime_string_from_system().replace(":", "-"), Time.get_ticks_usec()] '
        'error = DirAccess.make_dir_absolute(path) if error != OK: return {"error": error} '
        'var file_name := path.path_join("metrics.csv") var file := FileAccess.open(file_name, FileAccess.WRITE) '
        'if file == null: error = FileAccess.get_open_error()',
    ),
    ("godot/autoload/game_session.gd", "game_directory"): (
        # Windows native window icon, not an in-game asset.
        'var icon := value.path_join("assets/icon.ico") '
        'if FileAccess.file_exists(icon): DisplayServer.set_native_icon.call_deferred(icon)',
    ),
    ("godot/autoload/game_session.gd", "_serve_debug_screenshot"): (
        # Request file for the project's screenshot IPC.
        'var request_path := debug_directory.path_join("request.json") '
        'if not FileAccess.file_exists(request_path): return '
        'var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(request_path))',
    ),
    ("godot/autoload/game_session.gd", "_write_debug_file"): (
        # Screenshot IPC heartbeat and result writes.
        "var path := debug_directory.path_join(file_name) "
        "var file := FileAccess.open(path, FileAccess.WRITE)",
    ),
    ("godot/scenes/launcher/eu4_install.gd", "_candidates_from_steam_root"): (
        # Steam's library and app manifests, not EU4 content.
        'var vdf_path := root.path_join("steamapps/libraryfolders.vdf") '
        'if FileAccess.file_exists(vdf_path): for library in _library_paths(_read_text(vdf_path)):',
        'var manifest := library.path_join("steamapps/appmanifest_%s.acf" % EU4_APP_ID) '
        'if FileAccess.file_exists(manifest): '
        'var installdir := _vdf_value(_read_text(manifest), "installdir").strip_edges()',
    ),
    ("godot/scenes/launcher/eu4_install.gd", "_read_text"): (
        # Shared only by the two Steam metadata reads above.
        "static func _read_text(path: String) -> String: "
        "var file := FileAccess.open(path, FileAccess.READ)",
    ),
    ("godot/scenes/save/save_browser.gd", "_refresh"): (
        # Project save timestamps, after filtering by the project extension.
        'if name.get_extension().to_lower() != EXTENSION.trim_prefix(".") or directory.is_link(name): '
        'continue var path := current_directory().path_join(name) '
        'files.append({"name": name, "path": path, "mtime": FileAccess.get_modified_time(path)})',
    ),
}

FILE_ACCESS_APIS = {"FileAccess", "ZIPReader"}
GD_FILE_ACCESS_STRING = GD_STRING.replace(r"\\.", r"\\(?:\r\n|[\s\S])")
GD_FILE_ACCESS_TOKEN = re.compile(
    r"(?P<skip>#[^\n]*|\\\r?\n|\s+)"
    # Prefer escape-aware triple-quoted strings to avoid recognizing API names
    # after an escaped triple-quote delimiter in a multiline string.
    r'|"""(?:\\[\s\S]|(?!""")[^\\])*"""'
    r"|'''(?:\\[\s\S]|(?!''')[^\\])*'''"
    rf"|{GD_FILE_ACCESS_STRING}|\w+|[^\s]"
)


def file_access_tokens(text: str) -> Iterable[re.Match[str]]:
    return (match for match in GD_FILE_ACCESS_TOKEN.finditer(text) if not match["skip"])


def file_access_violations(relative: str, text: str) -> Iterable[tuple[int, str]]:
    """Restrict direct access by API reference, regardless of where paths come from."""
    tokens = list(file_access_tokens(text))
    values = [match[0] for match in tokens]
    permits = {
        scope: [tuple(match[0] for match in file_access_tokens(fragment)) for fragment in fragments]
        for (path, scope), fragments in LOCAL_FILE_ACCESS.items()
        if path == relative
    }
    scope = ""
    allowed_until = 0
    line = 1
    previous_start = 0
    for index, match in enumerate(tokens):
        start = match.start()
        line += text.count("\n", previous_start, start)
        previous_start = start
        value = values[index]
        if start == 0 or text[start - 1] == "\n":
            if value == "static" and values[index + 1:index + 2] == ["func"]:
                scope = values[index + 2]
            elif value in {"func", "var"}:
                scope = values[index + 1]
            elif value in {"@", "class", "class_name", "const", "enum", "extends", "signal"}:
                scope = ""

        if index >= allowed_until:
            for fragment in permits.get(scope, ()):
                end = index + len(fragment)
                if tuple(values[index:end]) == fragment:
                    permits[scope].remove(fragment)
                    allowed_until = end
                    break
        if index < allowed_until:
            continue
        if value in FILE_ACCESS_APIS or (
            relative == "godot/scenes/launcher/eu4_install.gd" and value == "_read_text"
        ):
            yield line, value


def check_file_access(errors: list[str]) -> int:
    # This narrow write permit must reject path substitution, reads and reuse.
    export = "godot/scenes/debug/performance_capture.gd"
    permit, = LOCAL_FILE_ACCESS[export, "export_csv"]
    for unsafe in (
        permit.replace("user://performance/", "user://"),
        permit.replace("FileAccess.WRITE", "FileAccess.READ"),
        permit.replace("FileAccess.open(file_name,", "FileAccess.open(input,"),
        permit.replace("DirAccess.make_dir_absolute(path)", "OK"),
        permit + "\n    " + permit,
    ):
        if not any(file_access_violations(export, "func export_csv(input):\n    " + unsafe)):
            errors.append(f"{export}: performance CSV permit accepted an unsafe write or read")
    files = iter_files("godot", {".gd"})
    for path in files:
        relative = rel(path)
        for number, api in file_access_violations(relative, read_text(path)):
            errors.append(f"{relative}:{number}: unregistered {api} access; use the Rust bridge for EU4 assets")
    rust_files = iter_files("crates/augustus-godot/src", {".rs"})
    for path in rust_files:
        for number, line in enumerate(read_text(path).splitlines(), 1):
            if re.search(r"\bZipReader\b", line, re.IGNORECASE):
                errors.append(f"{rel(path)}:{number}: use augustus-engine VFS instead of ZipReader")
    return len(files) + len(rust_files)


def check_binder_rules(errors: list[str]) -> int:
    files = iter_files("godot/scenes", {".gd"})
    for path in files:
        for number, rule in binder_violations(read_text(path)):
            if rule == 7 and not rel(path).startswith("godot/scenes/game/binders/"):
                continue
            message = (
                "use UiView names instead of deep node paths" if rule == 7
                else "use UiListController.retire_rows instead of freeing nodes in a for loop"
            )
            errors.append(f"{rel(path)}:{number}: rule {rule}: {message}")
    return len(files)


def check_ui_runtime_rules(errors: list[str]) -> int:
    files = [path for base in ("godot/ui/runtime", "godot/scenes") for path in iter_files(base, {".gd"})]
    for path in files:
        relative = rel(path)
        for number, message in ui_runtime_violations(read_text(path), relative):
            errors.append(f"{relative}:{number}: rule 9: {message}")
    return len(files)


def check_engine_purity(errors: list[str]) -> int:
    return check_portable_crate("crates/augustus-engine", "engine", errors)


def check_sample_module_purity(errors: list[str]) -> int:
    return check_portable_crate("examples/sample-module", "sample module", errors)


def check_portable_crate(base: str, label: str, errors: list[str]) -> int:
    manifest = ROOT / base / "Cargo.toml"
    for number, line in enumerate(read_text(manifest).splitlines(), 1):
        for match in ENGINE_DEPENDENCY_RE.finditer(line):
            errors.append(f"{rel(manifest)}:{number}: {label} dependency {match[0]!r}")

    checked = 1
    for path in iter_files(f"{base}/src", {".rs"}):
        checked += 1
        text = read_text(path)
        relative = rel(path)
        source = RUST_LITERAL_RE.sub(
            lambda token: mask(token[0]) if token[0].startswith(("//", "/*")) else token[0],
            text,
        )
        for pattern in (ENGINE_SYMBOL_RE, ENGINE_RESOURCE_RE, EU4_SHADER_SYNTAX, ENGINE_COLOR_RE):
            for match in pattern.finditer(source):
                number = source.count("\n", 0, match.start()) + 1
                errors.append(f"{relative}:{number}: forbidden content in {label} {match[0]!r}")

        if base == "crates/augustus-engine" and not path.is_relative_to(ROOT / base / "src/ui"):
            for number, name in core_ui_members(text):
                errors.append(f"{relative}:{number}: UI member {name!r} in augustus-engine")
            for number, line in enumerate(code_lines_without_comments(text), 1):
                if CJK_RE.search(line):
                    errors.append(f"{relative}:{number}: CJK text in augustus-engine code")
    return checked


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
    for base in ("crates", "apps", "examples", "godot"):
        for path in iter_files(base, CODE_SUFFIXES | {".tscn", ".tres"}):
            checked += 1
            text = read_text(path)
            if path.suffix in {".gd", ".py", ".tscn", ".tres"}:
                text = GD_TOKEN_RE.sub(lambda token: mask(token[0]) if token[0].startswith("#") else token[0], text)
                if path.suffix in {".tscn", ".tres"}:
                    text = re.sub(r"(?m)^\s*;[^\n]*", lambda token: mask(token[0]), text)
            else:
                text = RUST_LITERAL_RE.sub(lambda token: mask(token[0]) if token[0].startswith(("//", "/*")) else token[0], text)
            for match in FORBIDDEN_SYMBOL_RE.finditer(text):
                number = text.count("\n", 0, match.start()) + 1
                errors.append(f"{rel(path)}:{number}: retired symbol {match[0]!r}")
    return checked


EU4_SHADER_SYNTAX = re.compile(
    r"\bshader_type\s+(?:spatial|canvas_item|particles|sky|fog|texture_blit)\s*;"
    r"|\brender_mode\s+(?:[A-Za-z_]\w*\s*,\s*)*[A-Za-z_]\w*\s*;"
    r"|\.gdshader(?:inc)?\b"
    r"|\buniform\s+sampler2D\s+[A-Za-z_]\w*\s*[:;=\[]"
    r"|\b(?:EU4_PAINT_GLYPH|STOCK_SHADOW_CAPTURE|MAP_RIM)\b"
)
RUST_SHADER_LITERAL = re.compile(
    r'(?P<raw>(?<!\w)(?:br|cr|r)(?P<hashes>\#*)")'
    r'|(?P<quoted>")|(?P<char>\'(?:[^\'\\\n]|\\(?:x[0-9a-fA-F]{2}|u\{[\da-fA-F_]+\}|.))\')'
    r'|(?P<line>//)|(?P<block>/\*)'
)
SHADER_TEXT_COMMENT = re.compile(r'"(?:\\.|[^"\\])*"|(?<!:)//[^\n]*|/\*.*?\*/', re.S)
STRING_ESCAPE = re.compile(r'\\(?:x[0-9a-fA-F]{2}|u\{[\da-fA-F_]+\}|\n[ \t\r\n]*|.)', re.S)


CONCAT_OPEN = re.compile(r"\bconcat\s*!\s*([([{])")
CONCAT_TOKEN = re.compile(r"\s*(\bconcat\s*!\s*[([{]|\S)")
CONCAT_CLOSE = {"(": ")", "[": "]", "{": "}"}


def concat_literals(source: str, start: int, closing: str, strings: dict):
    """Read comma-separated string literals or nested concat! calls."""
    positions = []
    need_value = True
    while token := CONCAT_TOKEN.match(source, start):
        start = token.end()
        value = token[1]
        if value == closing:
            return start, positions
        if not need_value:
            if value != ",":
                return None
            need_value = True
        elif value == "@" and token.start(1) in strings:
            positions.append(token.start(1))
            need_value = False
        elif CONCAT_OPEN.fullmatch(value):
            nested = concat_literals(source, start, CONCAT_CLOSE[value[-1]], strings)
            if nested is None:
                return None
            start, args = nested
            positions.extend(args)
            need_value = False
        else:
            return None
    return None


def rust_shader_regions(text: str):
    """Yield source code and individual string contents, preserving diagnostic offsets."""
    start = end = 0
    code = []
    strings = {}
    while match := RUST_SHADER_LITERAL.search(text, end):
        code.append(text[end:match.start()])
        end = match.end()
        if match.lastgroup == "line":
            newline = text.find("\n", end)
            end = len(text) if newline < 0 else newline
        elif match.lastgroup == "block":
            depth = 1
            while depth and (delimiter := re.search(r"/\*|\*/", text[end:])):
                end += delimiter.end()
                depth += 1 if delimiter[0] == "/*" else -1
            if depth:
                end = len(text)
        elif match["raw"] or match["quoted"]:
            start = end
            if match["raw"]:
                close = '"' + match["hashes"]
                found = text.find(close, start)
                stop = len(text) if found < 0 else found
            else:
                close = '"'
                found = re.match(r'(?:\\.|[^"\\])*', text[start:], re.S)
                stop = start + found.end()
            content = text[start:stop]
            end = min(stop + len(close), len(text))
            if match["raw"]:
                strings[match.start()] = (content, range(start, stop))
            else:
                decoded, offsets = [], []
                cursor = 0
                for escape in STRING_ESCAPE.finditer(content):
                    decoded.append(content[cursor:escape.start()])
                    offsets.extend(range(start + cursor, start + escape.start()))
                    value = escape[0][1:]
                    if value.startswith("x") and len(value) == 3:
                        value = chr(int(value[1:], 16))
                    elif value.startswith("u{"):
                        number = int(value[2:-1].replace("_", ""), 16)
                        value = chr(number) if number <= 0x10ffff else " "
                    elif value.startswith("\n"):
                        value = ""
                    else:
                        value = {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}.get(value, value)
                    decoded.append(value)
                    offsets.extend([start + escape.start()] * len(value))
                    cursor = escape.end()
                decoded.append(content[cursor:])
                offsets.extend(range(start + cursor, stop))
                strings[match.start()] = ("".join(decoded), offsets)
        masked = re.sub(r"[^\n]", " ", text[match.start():end])
        if match.start() in strings:
            masked = "@" + masked[1:]
        code.append(masked)
    code.append(text[end:])
    source = "".join(code)
    for invocation in CONCAT_OPEN.finditer(source):
        concat = concat_literals(source, invocation.end(), CONCAT_CLOSE[invocation[1]], strings)
        if concat is not None:
            _, positions = concat
            args = [strings.pop(pos) for pos in positions]
            yield "".join(value for value, _ in args), [offset for _, offsets in args for offset in offsets]
    yield from strings.values()
    yield source, range(len(text))


def check_eu4_shader_purity(errors: list[str]) -> int:
    base = ROOT / "crates/augustus-eu4/src"
    checked = 0
    for path in sorted(base.rglob("*")):
        if not path.is_file():
            continue
        suffix = path.suffix.lower()
        if suffix in {".gdshader", ".gdshaderinc"}:
            errors.append(f"{rel(path)}:1: Godot shader resource {suffix}")
            checked += 1
            continue
        if suffix not in {".rs", ".shader", ".fxh", ".glsl", ".hlsl", ".inc", ".txt", ".lua"}:
            continue
        checked += 1
        text = path.read_text(encoding="utf-8", errors="replace")
        regions = rust_shader_regions(text) if suffix == ".rs" else ((text, range(len(text))),)
        for value, offsets in regions:
            value = SHADER_TEXT_COMMENT.sub(
                lambda m: re.sub(r"[^\n]", " ", m[0]) if m[0].startswith(("//", "/*")) else m[0], value
            )
            for match in EU4_SHADER_SYNTAX.finditer(value):
                line = text.count("\n", 0, offsets[match.start()]) + 1
                keyword = match[0].split()[0].rstrip(";")
                errors.append(f"{rel(path)}:{line}: Godot shader syntax {keyword}")
    return checked


def main() -> int:
    errors: list[str] = []
    counts = {
        "forbidden paths": check_forbidden_paths(errors),
        "orphan scripts": check_orphan_gameplay_scripts(errors),
        "FileAccess rules": check_file_access(errors),
        "Binder rules 7/8": check_binder_rules(errors),
        "UI runtime (rule 9)": check_ui_runtime_rules(errors),
        "engine purity": check_engine_purity(errors),
        "sample module purity": check_sample_module_purity(errors),
        "EU4 shader purity": check_eu4_shader_purity(errors),
        "core purity (rule 10)": check_core_purity(errors),
        "country_select limit": check_country_select_limit(errors),
        "retired symbols": check_retired_symbols(errors),
        "commit rules 11/12": check_commit_rules(errors),
        "scene tree rules": check_scene_tree_mutations(errors),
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
