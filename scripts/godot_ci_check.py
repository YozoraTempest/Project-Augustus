#!/usr/bin/env python3
"""Import the project and check production resources with the built GDExtension."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile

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


def run_step(name, command, env, expected=()):
    print(f"Godot {name}...", flush=True)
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

    log = ANSI.sub("", output.decode("utf-8", errors="replace"))
    lines = log.splitlines()
    if not failure and FATAL.search(log):
        failure = "error in log despite exit code 0"
    for marker in expected:
        if not failure and lines.count(marker) != 1:
            failure = f"expected exactly one '{marker}'"
    if failure:
        print(log, flush=True)
        raise SystemExit(f"Godot {name} failed: {failure}")
    for marker in expected:
        print(marker)
    print(f"Godot {name} passed")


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


if __name__ == "__main__":
    main()
