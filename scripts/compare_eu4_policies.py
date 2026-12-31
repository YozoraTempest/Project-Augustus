#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Compare local policy exports for the same unmodified EU4 1.37.5 installation."""

import argparse
import csv
from collections import Counter, defaultdict
from pathlib import Path

IDENTITY = ("policy", "file", "line", "key", "occurrence")
BINDING = ("target", "unit", "state")


def fields(row, names):
    return tuple(row[name] for name in names)


def read(path, *, subset=False):
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = list(csv.DictReader(stream))
    indexed = {fields(row, IDENTITY): row for row in rows}
    if not rows or len(indexed) != len(rows):
        raise ValueError(f"{path}: empty export or duplicate occurrence")
    if not subset and len(rows) != 387:
        raise ValueError(f"{path}: expected 387 distinct occurrences")
    return indexed


def check_source(root, rows):
    """Independently enumerate the one-line scalar declarations in vanilla files."""
    expected = {}
    reserved = {"monarch_power", "allow", "potential", "ai_will_do", "effect", "removed_effect"}
    for path in sorted((root / "common/policies").glob("*.txt")):
        depth = 0
        counts = Counter()
        policy = None
        for number, line in enumerate(path.read_text(encoding="cp1252").splitlines(), 1):
            text = line.partition("#")[0]
            if "=" in text:
                key, raw = (part.strip() for part in text.split("=", 1))
                if depth == 0:
                    policy = key
                    counts.clear()
                elif depth == 1 and key not in reserved:
                    counts[key] += 1
                    identity = (policy, path.relative_to(root).as_posix(), str(number),
                                key, str(counts[key]))
                    expected[identity] = raw
            depth += text.count("{") - text.count("}")
        if depth:
            raise ValueError(f"{path}: unbalanced declarations")
    actual = {key: row["raw"] for key, row in rows.items()}
    if expected != actual:
        raise ValueError(f"source mismatch: {expected.items() ^ actual.items()}")
    print("verified source occurrences", len(expected))


def summary(rows):
    policies = defaultdict(list)
    for row in rows.values():
        policies[row["policy"]].append(row)
    if len(policies) != 203:
        raise ValueError("expected 203 distinct policies")
    counts = Counter(row["state"] for row in rows.values())
    missing = {r["key"] for r in rows.values() if r["state"] == "UnmappedKey"}
    print("occurrences", counts, "distinct unmapped", len(missing))
    print("registered targets", sorted({r["target"] for r in rows.values()
                                        if r["state"] == "Consumed"}))
    classes = Counter()
    allowed = set()
    for name, effects in policies.items():
        status = {fields(r, ("power", "class", "executable", "gaps")) for r in effects}
        if len(status) != 1:
            raise ValueError(f"{name}: inconsistent policy metadata")
        power, category, executable, gaps = status.pop()
        classes[power, category] += 1
        if executable == "true":
            if category != "FirstBatch" or gaps or any(
                r["state"] != "Consumed" or not r["target"] or r["unit"] == "Unknown"
                for r in effects
            ):
                raise ValueError(f"{name}: executable despite incomplete support")
            allowed.add(name)
    print("effects on executable policies", sum(len(policies[name]) for name in allowed))
    print("classification", classes)
    print("executable", len(allowed), sorted(allowed))
    return allowed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--branch", action="append", default=[], type=Path,
                        help="Independent full or domain export, repeat once per branch")
    parser.add_argument("--source", type=Path, help="Read-only vanilla game directory")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    before, after = read(args.before), read(args.after)
    if args.source:
        check_source(args.source, before)
    branches = []
    for path in args.branch:
        # A domain export may omit unrelated rows. Only the actual merged export
        # determines the final policy state, including cross-domain unlocks.
        selected = read(path, subset=True)
        print(path, "branch rows", len(selected))
        branches.append(before | selected)
    for table in [after, *branches]:
        if table.keys() != before.keys():
            raise ValueError(f"occurrences changed: {table.keys() ^ before.keys()}")
    initial, final = summary(before), summary(after)
    print("added", sorted(final - initial), "removed", sorted(initial - final))
    changes = []
    for identity, old in before.items():
        new = after[identity]
        original = fields(old, BINDING)
        edits = set()
        for table in [after, *branches]:
            row = table[identity]
            if fields(row, ("raw", "power")) != fields(old, ("raw", "power")):
                raise ValueError(f"{identity}: different content")
        for table in branches:
            binding = fields(table[identity], BINDING)
            if binding != original:
                edits.add(binding)
        if branches and (edits or {original}) != {fields(new, BINDING)}:
            raise ValueError(f"{identity}: conflicting or missing registration {edits}")
        changes.append({**new, **{f"before_{k}": old[k] for k in
                                  (*BINDING, "class", "executable", "gaps")}})
    with args.output.open("x", encoding="utf-8-sig", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=changes[0].keys())
        writer.writeheader()
        writer.writerows(changes)


if __name__ == "__main__":
    main()
