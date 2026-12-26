#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Trusted local EU4 check. --mods takes independent content folders or .mod files."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

from godot_ci_check import ANSI, FATAL, ROOT

RELEASE = ROOT / "target/release"
DRIVER = Path(__file__).with_suffix(".gd").resolve()
MISSING = "SKIPPED / NOT RUN (missing game dir)"


@contextmanager
def step(name):
    print(f"RUN {name}", flush=True)
    start = time.monotonic()
    status = "FAIL"
    try:
        yield
        status = "PASS"
    finally:
        print(f"{status} {name} {time.monotonic() - start:.2f}s", flush=True)


def prepare(directory):
    env = os.environ.copy()
    for key in ("APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                "XDG_CACHE_HOME", "XDG_STATE_HOME", "AUGUSTUS_EU4_PROFILE"):
        path = directory / key
        path.mkdir()
        env[key] = str(path)

    # Import a clean project. Editor builds select the debug slot in the manifest.
    project = directory / "godot"
    shutil.copytree(ROOT / "godot", project, ignore=shutil.ignore_patterns(".godot"))
    library = {"win32": "augustus_godot.dll", "darwin": "libaugustus_godot.dylib"}.get(
        sys.platform, "libaugustus_godot.so")
    target = directory / "target/debug"
    target.mkdir(parents=True)
    shutil.copyfile(RELEASE / library, target / library)
    # Register before import, as in godot_ci_check.py.
    (project / ".godot").mkdir()
    (project / ".godot/extension_list.cfg").write_text("res://augustus.gdextension\n")
    return env, project


def stage_mod(profile, source):
    # Give each process just the requested descriptor. Preserve replace_path rules.
    mods = profile / "mod"
    mods.mkdir()
    dest = mods / "selected.mod"
    if source.is_dir():
        descriptor = source / "descriptor.mod"
        text = descriptor.read_text(encoding="utf-8-sig") if descriptor.exists() else 'name="Selected"'
        dest.write_text(text + f'\npath="{source.as_posix()}"\n', encoding="utf-8")
    elif source.suffix.lower() == ".mod":
        # A launcher descriptor often points at mod/foo relative to the EU4 profile.
        def absolute(match):
            path = Path(match[2].replace("\\", "/"))
            for base in (source.parent.parent, source.parent):
                target = base / path
                if target.exists():
                    return f'{match[1]}="{target.as_posix()}"'
            return match[0]

        text = source.read_text(encoding="utf-8-sig")
        dest.write_text(re.sub(r'(?m)^\s*(path|archive)\s*=\s*"([^"]+)"', absolute, text),
                        encoding="utf-8")
    else:
        raise ValueError(f"Expected mod directory or .mod: {source}")
    return "mod/selected.mod"


def godot(command, env, marker=False):
    result = subprocess.run(command, env=env, cwd=ROOT, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=300)
    try:
        output = result.stdout.decode("utf-8")
    except UnicodeDecodeError:
        # The Windows console wrapper may emit the system code page.
        output = result.stdout.decode("mbcs" if os.name == "nt" else "utf-8", errors="replace")
    log = ANSI.sub("", output)
    if marker or result.returncode or FATAL.search(log):
        print(log, flush=True)
    if result.returncode or FATAL.search(log):
        raise RuntimeError(f"Godot failed (exit {result.returncode})")
    if marker and log.splitlines().count("AUGUSTUS_REAL_OK") != 1:
        raise RuntimeError("Missing Godot completion marker")


def probe(game, env):
    try:
        result = subprocess.run([RELEASE / "augustus-server", "probe", "--case", "all",
                                 "--game-dir", game], env=env, stdout=subprocess.PIPE, timeout=900)
    except subprocess.TimeoutExpired as error:
        if error.stdout:
            print(error.stdout.decode("utf-8", errors="replace"), flush=True)
        raise
    print(result.stdout.decode("utf-8"))
    result.check_returncode()
    cases = {}
    for line in result.stdout.splitlines():
        item = json.loads(line)
        case, data = item["case"], item["result"]
        if case in cases or data["pass"] is not True:
            raise ValueError(f"Duplicate or failed case: {case}")
        cases[case] = data
    if cases.keys() != {"v1", "v2", "v3", "v5"} or cases["v2"]["leaks"] != 0:
        raise ValueError("Expected four probe cases and zero v2 leaks")
    for case in ("v2", "v3"):
        faith = cases[case].get("faith")
        if not isinstance(faith, dict) or faith.get("pass") is not True:
            raise ValueError(f"Expected passing {case} faith subitem")
    if cases["v2"]["faith"].get("leaks") != 0:
        raise ValueError("Expected zero v2 faith leaks")
    for case in ("v2", "v3"):
        policies = cases[case].get("policies")
        if not isinstance(policies, dict) or policies.get("pass") is not True:
            raise ValueError(f"Expected passing {case} policies subitem")
    if cases["v2"]["policies"].get("leaks") != 0:
        raise ValueError("Expected zero v2 policies leaks")
    for case in ("v2", "v3"):
        mechanics = cases[case].get("mechanics")
        if not isinstance(mechanics, dict) or mechanics.get("pass") is not True:
            raise ValueError(f"Expected passing {case} mechanics subitem")
        layers = mechanics.get("mounted", [])
        if (len(layers) != 4 or len({layer["id"] for layer in layers}) != 4
                or any(layer["bytes"] <= 0 for layer in layers)
                or layers != cases["v2"]["mechanics"]["mounted"]):
            raise ValueError(f"Missing or inconsistent {case} mechanics archives")
        parliament = cases[case].get("parliament")
        if (not isinstance(parliament, dict) or parliament.get("pass") is not True
                or parliament.get("leaks") != 0 or parliament.get("leaked_events") != 0
                or parliament.get("failures") != []
                or parliament.get("checks", 0) <= 0 or parliament.get("cleared") is not True):
            raise ValueError(f"Expected passing {case} parliament subitem with zero leaks")
        for field in ("manual_seats", "removed_seats", "started", "conceded", "passed"):
            if parliament.get(field, 0) <= 0:
                raise ValueError(f"Missing {case} parliament activity: {field}")
        packets = parliament.get("packets", [])
        if (not any(p.get("row_raw_diff_bytes", 0) > 0 for p in packets)
                or not any(p.get("event_delta_bytes", 0) > 0 for p in packets)):
            raise ValueError(f"Empty {case} parliament row or event payload")
    privacy = cases["v2"]["parliament"]["items"]
    for key in ("issue", "bribe", "quote", "other_mod", "event61", "event62",
                "switch", "merged_clear", "merged_order", "resync"):
        if privacy.get(key, 0) <= 0:
            raise ValueError(f"Missing parliament privacy check: {key}")
    bandwidth = cases["v3"]["parliament"]
    baselines = bandwidth["baselines"]
    queries = bandwidth["queries"]
    months = bandwidth["month_bytes"]
    if not (bandwidth["days"] == 365 and bandwidth["ordinary_days"] + len(months) == 365
            and 0 < bandwidth["ordinary_mean_bytes"] <= 2500 and months
            and max(months) == bandwidth["month_max_bytes"] <= 15000
            and len(baselines) == 2 and all(0 < size <= 250000 for size in baselines)
            and 0 < bandwidth["eight_clients_mbps"] < 1.5
            and 0 < bandwidth["wire_bytes"] * 8 * 8 * 15 / 365 / 1e6 < 1.5
            and queries and all(0 < size <= 65536 for size in queries)):
        raise ValueError("Incomplete or over-budget parliament bandwidth")
    # v5 pass includes the server's recovery deadline and receipt checks.


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("quick", "full"), default="quick")
    parser.add_argument("--game-dir", type=Path, default=os.getenv("EU4_GAME_DIR", "D:/Home/EU4/eu4-runtime"))
    parser.add_argument("--godot", default="D:/Home/Augustus/tool/Godot_v4.7.2-stable_win64_console.exe")
    parser.add_argument("--mods", help="Comma-separated paths, mounted one at a time")
    parser.add_argument("--skip-build", action="store_true")
    args = parser.parse_args()
    game = args.game_dir.resolve()
    required = ("map/default.map", "common/defines.lua", "common/technology.txt",
                "common/technologies/mil.txt", "interface/startgamedialog.gui")
    if not all((game / path).is_file() for path in required):
        print(MISSING, game)
        return 2
    if args.skip_build:
        print("SKIPPED build (--skip-build)")
    else:
        build = ["cargo", "build", "--release", "--locked", "-p", "augustus-godot"]
        if args.mode == "full":
            build.extend(["-p", "augustus-server", "-p", "augustus-cli"])
        with step("release build"):
            subprocess.run(build, cwd=ROOT, check=True)
    with step(args.mode), tempfile.TemporaryDirectory(prefix="augustus-real-") as tmp:
        directory = Path(tmp)
        with step("cold import"):
            env, project = prepare(directory)
            command = [args.godot, "--headless", "--path", project]
            godot([*command, "--editor", "--import"], env)
        driver = [*command, "--script", DRIVER, "--", game.as_posix()]
        with step("vanilla FRA HUD immediate quit"):
            godot([*driver, "hud"], env, True)
        with step("vanilla administration pages, state order and replay"):
            godot([*driver, "administration"], env, True)
        with step("vanilla bookmarks and audio sample"):
            godot([*driver, "sample"], env, True)
        if args.mods:
            for i, path in enumerate(args.mods.split(",")):
                if not path.strip():
                    parser.error("Empty mod path")
                source = Path(path.strip()).resolve(strict=True)
                with step(f"mod bookmarks and audio sample {source.name}"):
                    profile = directory / f"profile-{i}"
                    profile.mkdir()
                    mod = stage_mod(profile, source)
                    godot([*driver, "sample", mod], dict(env, AUGUSTUS_EU4_PROFILE=str(profile)), True)
        else:
            print("SKIPPED mods (none requested)")
        if args.mode == "full":
            with step("server probe all"):
                probe(game, env)
            with step("FRA 365 days save/reload"):
                subprocess.run([RELEASE / "augustus", "headless-sim", "--game-dir", game,
                                "--years", "1", "--player", "FRA", "--save-at-year", "0"],
                               env=env, check=True, timeout=900)
    return 0


if __name__ == "__main__":
    sys.exit(main())
