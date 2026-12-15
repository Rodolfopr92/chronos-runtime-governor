#!/usr/bin/env python3
"""Fail closed on unexpected lockfile changes in disposable upstream pilots."""
from pathlib import Path
import subprocess
import sys
import tomllib


def packages(text):
    result = {}
    for package in tomllib.loads(text)["package"]:
        key = (package["name"], package["version"], package.get("source"))
        if key in result:
            raise ValueError(f"duplicate lock package: {key}")
        result[key] = package
    return result


def check(root):
    old = packages(subprocess.check_output(
        ["git", "-C", str(root), "show", "HEAD:Cargo.lock"], text=True
    ))
    new = packages((root / "Cargo.lock").read_text())
    sdk = ("chronos-client", "0.1.0", None)
    if set(new) - set(old) != {sdk} or set(old) - set(new):
        raise RuntimeError(f"{root.name}: unexpected package identity changes")
    sdk_deps = new[sdk].get("dependencies", [])
    if len(sdk_deps) != 1 or sdk_deps[0].split()[0] != "rustix":
        raise RuntimeError(f"{root.name}: unexpected SDK dependencies")
    changed = []
    for key, before in old.items():
        after = new[key]
        if before == after:
            continue
        # The only expected upstream edge is CLI -> SDK.
        if key[0] != root.name + "-cli":
            raise RuntimeError(f"{root.name}: unrelated lock change: {key}")
        expected = dict(before)
        expected["dependencies"] = sorted(before.get("dependencies", []) + ["chronos-client"])
        actual = dict(after)
        actual["dependencies"] = sorted(after.get("dependencies", []))
        if expected != actual:
            raise RuntimeError(f"{root.name}: unexpected CLI dependency change")
        changed.append(key)
    if len(changed) != 1:
        raise RuntimeError(f"{root.name}: expected exactly one CLI dependency change")
    print(f"{root.name}: existing packages unchanged except CLI -> SDK; locked build permitted")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("expected two pinned upstream checkouts")
    for arg in sys.argv[1:]:
        check(Path(arg).resolve())
