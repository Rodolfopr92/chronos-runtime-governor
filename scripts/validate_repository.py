#!/usr/bin/env python3
from pathlib import Path
import json

root = Path(__file__).resolve().parents[1]
required = [
    "README.md",
    "Cargo.toml",
    "crates/chronos-core/src/governor.rs",
    "crates/chronos-core/src/health.rs",
    "apps/desktop/src/App.tsx",
    "apps/desktop/src-tauri/src/lib.rs",
    "demo/index.html",
    "docs/PORTFOLIO_GUIDE.md",
    "docs/assets/dashboard.png",
]
missing = [path for path in required if not (root / path).is_file()]
if missing:
    raise SystemExit("missing required files: " + ", ".join(missing))

for path in root.rglob("*"):
    if path.is_file() and path.stat().st_size > 5_000_000:
        raise SystemExit(f"oversized repository file: {path.relative_to(root)}")

readme = (root / "README.md").read_text(encoding="utf-8")
for forbidden in ["example.com", "TODO: write README", "Tauri + React + Typescript"]:
    if forbidden in readme:
        raise SystemExit(f"placeholder remains in README: {forbidden}")

package = json.loads((root / "apps/desktop/package.json").read_text(encoding="utf-8"))
assert package["name"] == "chronos-desktop"
print("CHRONOS repository validation passed")
