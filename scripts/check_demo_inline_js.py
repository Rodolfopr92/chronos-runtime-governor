#!/usr/bin/env python3
from __future__ import annotations

from pathlib import Path
import re
import subprocess
import tempfile

demo = Path("demo/index.html")

if not demo.is_file():
    raise SystemExit(f"Missing browser demo: {demo}")

html = demo.read_text(encoding="utf-8")
scripts = re.findall(
    r"<script(?![^>]*\bsrc=)[^>]*>(.*?)</script>",
    html,
    flags=re.IGNORECASE | re.DOTALL,
)

scripts = [script.strip() for script in scripts if script.strip()]

if not scripts:
    raise SystemExit("No inline JavaScript found in demo/index.html")

with tempfile.NamedTemporaryFile(
    mode="w",
    suffix=".js",
    encoding="utf-8",
    delete=False,
) as temporary:
    temporary.write("\n\n".join(scripts))
    temporary_path = Path(temporary.name)

try:
    subprocess.run(
        ["node", "--check", str(temporary_path)],
        check=True,
    )
finally:
    temporary_path.unlink(missing_ok=True)

print(
    "CHRONOS browser demo JavaScript passed syntax validation "
    f"({len(scripts)} inline script block)."
)
