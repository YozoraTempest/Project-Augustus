#!/usr/bin/env python3
"""Import the project and check production resources with the built GDExtension."""

import argparse
import csv
import gzip
from collections import Counter
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
SCENES = [
    "res://scenes/launcher/launcher.tscn",
    "res://scenes/main_menu/main_menu.tscn",
    "res://scenes/country_select/country_select.tscn",
    "res://scenes/settings/settings_dialog.tscn",
    "res://scenes/game/game.tscn",
]
ANSI = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")
FATAL = re.compile(
    r"SCRIPT ERROR|ERROR:|dynamic library not found|Can't open dynamic library|"
    r"Failed to load GDExtension|panic|Segmentation fault|ObjectDB instances were leaked|"
    r"resources still in use",
    re.IGNORECASE,
)
TIMEOUT = 180


def production_scripts() -> list[str]:
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "godot"], cwd=ROOT, encoding="utf-8"
    )
    scripts = [
        "res://" + path.removeprefix("godot/")
        for path in files.split("\0")
        if path.endswith(".gd") and not path.startswith("godot/tests/")
    ]
    if not scripts:
        raise SystemExit("No tracked production scripts found")
    return scripts


def audio_directory(root: Path, corrupt: bool) -> str:
    directory = root / ("corrupt_theme" if corrupt else "no_rule")
    music = directory / "music"
    music.mkdir(parents=True)
    tracks = ("maintheme", "peace_track", "zero_weight")
    for track in tracks:
        filename = f"{track}.ogg"
        if corrupt and track == "maintheme":
            (music / filename).write_bytes(b"invalid Vorbis data")
        else:
            shutil.copyfile(ROOT / "tests/fixtures/audio" / filename, music / filename)
    (music / "music.asset").write_text(
        "".join(f'music = {{ name = "{name}" file = "{name}.ogg" }}\n' for name in tracks),
        encoding="utf-8",
    )
    (music / "songs.txt").write_text(
        'song = { name = "peace_track" chance = { modifier = { factor = 1 } } }\n'
        'song = { name = "zero_weight" chance = { modifier = { factor = 0 } } }\n',
        encoding="utf-8",
    )
    if not corrupt:
        interface = directory / "interface"
        interface.mkdir()
        (interface / "musicplayer.gui").write_text(
            """guiTypes = {
    windowType = {
        name = "musicminicontroller_window"
        size = { x = 120 y = 40 }
        guiButtonType = { name = "musicplayer_button" }
        guiButtonType = { name = "music_pause_button" }
        guiButtonType = { name = "music_next_button" }
    }
    windowType = {
        name = "musicplayer_window"
        size = { x = 320 y = 200 }
        guiButtonType = { name = "play_button" }
        guiButtonType = { name = "prev_button" }
        guiButtonType = { name = "next_button" }
        guiButtonType = { name = "shuffle_button" }
        guiButtonType = { name = "weights_button" }
        guiButtonType = { name = "close_button" }
    }
}
""",
            encoding="utf-8",
        )
    return directory.as_posix()


def ui_directory(root: Path, x: int, width: int) -> str:
    directory = root / f"ui-{x}-{width}"
    interface = directory / "interface"
    interface.mkdir(parents=True)
    (interface / "matchmaking.gui").write_text(
        """guiTypes = {
    windowType = {
        name = "dialog"
        orientation = CENTER
        origo = CENTER
        size = { x = 400 y = 200 }
        guiButtonType = {
            name = "action"
            position = { x = %d y = 64 }
            quadTextureSprite = "GFX_ci_action"
        }
        instantTextBoxType = { name = "caption" font = "ci_font" maxWidth = 80 maxHeight = 20 }
        editBoxType = { name = "entry" font = "ci_font" size = { x = 80 y = 20 } }
        instantTextBoxType = { name = "heading" font = "ci_font" maxWidth = 80 maxHeight = 20 }
        windowType = { name = "slot_a" size = { x = 16 y = 16 } }
        windowType = { name = "slot_b" size = { x = 16 y = 16 } }
        listboxType = { name = "compact" position = { x = 20 y = 100 } size = { x = 100 y = 60 } spacing = -8 }
        listboxType = { name = "spaced" position = { x = 160 y = 100 } size = { x = 100 y = 60 } spacing = 4 }
    }
    windowType = { name = "ci_template_item" size = { x = 8 y = 8 } }
    windowType = {
        name = "choice_row"
        size = { x = 80 y = 16 }
        guiButtonType = { name = "choose" quadTextureSprite = "GFX_ci_action" }
    }
}
""" % x, encoding="utf-8",
    )
    (interface / "ci_ui_test.gfx").write_text(
        """spriteTypes = {
    spriteType = { name = "GFX_ci_action" texturefile = "interface/action.tga" }
}
bitmapfonts = {
    bitmapfont = { name = "ci_font" path = "interface/ci_font" color = 0xff123456 }
}
""", encoding="utf-8",
    )
    (interface / "ci_font.fnt").write_text(
        """info face="CI" size=8
common lineHeight=8 base=7 scaleW=4 scaleH=8 pages=1
page id=0 file="ci_font.tga"
chars count=1
char id=73 x=0 y=0 width=3 height=7 xoffset=0 yoffset=0 xadvance=4 page=0
""", encoding="utf-8",
    )
    # Top-left origin, white glyph I on transparent BGRA pixels.
    atlas = struct.pack("<BBB9xHHBB", 0, 0, 2, 4, 8, 32, 0x28)
    for row in ["1110", *(["0100"] * 5), "1110", "0000"]:
        atlas += b"".join(bytes((255, 255, 255, 255 * int(pixel))) for pixel in row)
    (interface / "ci_font.tga").write_bytes(atlas)
    overlays = directory / "augustus/ui_overlays"
    overlays.mkdir(parents=True)
    (overlays / "heading.json").write_text(
        """{"patches": [{
    "patch_id": "heading", "target_document": "interface/matchmaking.gui",
    "target_node_name": "heading", "op": {"override_style": {"theme_token": "text.heading"}}
}]}""", encoding="utf-8",
    )
    # Uncompressed 24-bit true-color TGA, BGR pixels.
    header = struct.pack("<BBB9xHHBB", 0, 0, 2, width, 16, 24, 0)
    (interface / "action.tga").write_bytes(header + bytes((48, 128, 224)) * width * 16)
    return directory.as_posix()


def run_step(name, command, env, expected=(), warning=None, expected_errors=()):
    print(f"Godot {name}...", flush=True)
    start = time.perf_counter()
    try:
        result = subprocess.run(
            command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            timeout=TIMEOUT,
        )
        output = result.stdout
        failure = f"exit code {result.returncode}" if result.returncode else ""
    except subprocess.TimeoutExpired as exc:
        output = exc.stdout or b""
        failure = f"timed out after {TIMEOUT}s"

    elapsed = time.perf_counter() - start
    log = ANSI.sub("", output.decode("utf-8", errors="replace"))
    lines = log.splitlines()
    allowed = Counter(expected_errors)
    for error, count in allowed.items():
        actual = lines.count(error)
        if not failure and actual != count:
            failure = f"expected {count} occurrence(s) of '{error}', got {actual}"
    remaining = "\n".join(line for line in lines if line not in allowed)
    if not failure and FATAL.search(remaining):
        failure = "error in log despite exit code 0"
    if not failure and warning and log.count(f"WARNING: {warning}") != 1:
        failure = f"expected exactly one warning for {warning}"
    for marker in expected:
        if not failure and lines.count(marker) != 1:
            failure = f"expected exactly one '{marker}'"
    if failure:
        print(log, flush=True)
        raise SystemExit(f"Godot {name} failed after {elapsed:.2f}s: {failure}")
    for marker in expected:
        print(marker)
    print(f"Godot {name} passed in {elapsed:.2f}s", flush=True)


def check_performance_exports(directory: Path) -> None:
    files = list(directory.glob("**/performance/*/metrics.csv"))
    if len(files) != 2 or (directory / "performance.blocker").read_bytes() != b"reserved":
        raise SystemExit("Expected two distinct exports and an untouched directory blocker")
    columns = (
        "scope,start_date,end_date,days,elapsed_ms,paused_ms,total_ms,script_ms,domestic_ms,"
        "war_ms,peace_ms,prepare_ms,other_ms,publish_ms,dispatch_ms,frame_intervals,"
        "frame_p95_ms,frame_p99_ms,received_date,refreshed_date"
    ).split(",")
    for path in files:
        if not path.resolve().is_relative_to(directory.resolve()):
            raise SystemExit("CSV outside isolated session")
        with path.open(encoding="utf-8", newline="") as stream:
            header, window, *days, frontend = csv.reader(stream)
        if (header != columns or window[0] != "window" or frontend[0] != "frontend"
                or int(window[3]) != len(days) or len(days) < 2
                or any(len(row) != len(columns) for row in [window, *days, frontend])
                or any(row[0] != "day" or float(row[6]) <= 0 for row in days)
                or days[-1][2] != window[2] or frontend[-2:] != [window[2], window[2]]):
            raise SystemExit("Incomplete performance CSV or inconsistent final date")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--godot", required=True)
    args = parser.parse_args()
    scripts = production_scripts()
    command = [args.godot, "--headless", "--path", "godot"]

    # Register before cold import to avoid a shutdown crash (godotengine/godot#111645).
    extensions = ROOT / "godot/.godot/extension_list.cfg"
    extensions.parent.mkdir(exist_ok=True)
    extensions.write_text("res://augustus.gdextension\n", encoding="utf-8")

    with tempfile.TemporaryDirectory(prefix="augustus-ci-") as directory:
        env = os.environ.copy()
        for key in ("APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"):
            path = Path(directory) / key
            path.mkdir()
            env[key] = str(path)
        run_step("import", [*command, "--editor", "--import"], env)
        run_step(
            "load check",
            [*command, "--script", "res://tests/ci_load_check.gd", "--", *scripts, *SCENES],
            env,
            [
                "Autoloads and GDExtension ready",
                f"Loaded {len(scripts)} scripts and {len(SCENES)} scenes",
                "AUGUSTUS_CI_LOAD_CHECK_OK",
            ],
        )
        run_step(
            "audio check",
            [*command, "--script", "res://tests/ci_audio_check.gd", "--",
             audio_directory(Path(directory), False), audio_directory(Path(directory), True)],
            env,
            ["AUGUSTUS_CI_AUDIO_CHECK_OK"],
            warning="Menu music: maintheme",
        )
        session_root = Path(directory) / "session_game"
        (Path(directory) / "performance.blocker").write_bytes(b"reserved")
        shutil.copytree(ROOT / "tests/fixtures/mini_eu4", session_root)
        modifiers = session_root / "common/static_modifiers/mini.txt"
        source = modifiers.read_text(encoding="utf-8")
        if source.count("base_values = {") != 1:
            raise ValueError("Expected one base_values in the miniature court scenario")
        modifiers.write_text(
            source.replace("base_values = {", "base_values = { advisor_pool = 1 "),
            encoding="utf-8",
        )
        for relative, data in [
            ("common/static_modifiers/prices.txt", "inflation = { infantry_cost = 0.01 cavalry_cost = 0.02 }"),
            ("decisions/prices.txt", "country_decisions = { raise_prices = { potential = { always = yes } "
             "allow = { always = yes } effect = { add_inflation = 2.56 } } }"),
            ("common/static_modifiers/strain.txt", "war_exhaustion = { global_regiment_recruit_speed = 0.02 }"),
            ("decisions/strain.txt", "country_decisions = { strain = { potential = { always = yes } "
             "allow = { always = yes } effect = { add_war_exhaustion = 5 } } }"),
            ("common/advisortypes/court.txt", "archivist = { monarch_power = ADM }"),
            ("common/defines/office.lua", "NDefines.NEconomy.ADVISOR_COST = 0"),
        ]:
            output = session_root / relative
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(data, encoding="utf-8")
        # The version must be checked even before any world data can be read.
        (Path(directory) / "session.augustus.old").write_bytes(b'{"schema_version":13}')
        (Path(directory) / "session.augustus.previous").write_bytes(b'{"schema_version":27}')
        (Path(directory) / "session.augustus.future").write_bytes(
            gzip.compress(b'{"schema_version":4294967295}')
        )
        run_step(
            "session check",
            [*command, "--script", "res://tests/ci_session_check.gd", "--",
             session_root.as_posix(),
             (Path(directory) / "session.augustus").as_posix()],
            env,
            ["AUGUSTUS_CI_SESSION_CHECK_OK"],
        )
        check_performance_exports(Path(directory))
        static_place = "ERROR: place_template 禁止搬移静态 .gui 子控件，仅允许动态模板或根窗口就地停靠：action"
        with tempfile.TemporaryDirectory(prefix="augustus-ui-") as ui:
            run_step(
                "ui mechanics check",
                [*command, "--script", "res://tests/ci_ui_mechanics_check.gd", "--",
                 ui_directory(Path(ui), 40, 32), ui_directory(Path(ui), 240, 32),
                 ui_directory(Path(ui), 240, 64)],
                env,
                ["AUGUSTUS_CI_UI_MECHANICS_CHECK_OK"],
                expected_errors=(
                    "ERROR: move_template 仅允许移动已挂载的动态模板，禁止搬移静态 .gui 控件：static_move:action",
                    static_place,
                    static_place,
                ),
            )


if __name__ == "__main__":
    main()
