#!/usr/bin/env bash
set -euo pipefail

REPO="${1:-Rodolfopr92/chronos-runtime-governor}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 scripts/validate_repository.py

git init >/dev/null 2>&1 || true
git branch -M main
git add .
if ! git diff --cached --quiet; then
  git commit -m "Publish CHRONOS runtime governor showcase v0.1.0"
fi

if ! git remote get-url origin >/dev/null 2>&1; then
  gh repo create "$REPO" \
    --public \
    --source . \
    --remote origin \
    --description "Standalone Rust/Tauri workload governor and observability showcase"
fi

git push -u origin main

echo "Published: https://github.com/$REPO"
