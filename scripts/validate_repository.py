#!/usr/bin/env python3
from __future__ import annotations

import json
from pathlib import Path

root = Path(__file__).resolve().parents[1]

required = [
    "README.md",
    "Cargo.toml",
    "crates/chronos-core/src/governor.rs",
    "crates/chronos-core/src/health.rs",
    "apps/desktop/src/App.tsx",
    "apps/desktop/src-tauri/src/lib.rs",
    "apps/desktop/src-tauri/icons/icon.png",
    "demo/index.html",
    "docs/PORTFOLIO_GUIDE.md",
    "docs/assets/dashboard.png",
]

missing = [path for path in required if not (root / path).is_file()]
if missing:
    raise SystemExit("missing required files: " + ", ".join(missing))

ignored_directories = {
    ".git",
    ".github-cache",
    ".vite",
    "coverage",
    "dist",
    "node_modules",
    "target",
}

for path in root.rglob("*"):
    if not path.is_file():
        continue

    relative = path.relative_to(root)

    # Build products are intentionally ignored by Git and must not be judged
    # as repository source files after local or CI compilation.
    if any(part in ignored_directories for part in relative.parts):
        continue

    if path.stat().st_size > 5_000_000:
        raise SystemExit(f"oversized repository source file: {relative}")

readme = (root / "README.md").read_text(encoding="utf-8")
for forbidden in [
    "example.com",
    "TODO: write README",
    "Tauri + React + Typescript",
    "OMPHALOS",
    "GOLDEN NEST",
]:
    if forbidden in readme:
        raise SystemExit(f"forbidden or placeholder text remains in README: {forbidden}")

package = json.loads(
    (root / "apps/desktop/package.json").read_text(encoding="utf-8")
)
if package.get("name") != "chronos-desktop":
    raise SystemExit("unexpected desktop package name")

print("CHRONOS repository validation passed")
