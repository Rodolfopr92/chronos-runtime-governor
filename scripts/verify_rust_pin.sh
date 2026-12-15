#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
pin=$(sed -n 's/^channel = "\([0-9][0-9.]*\)"$/\1/p' rust-toolchain.toml)
[[ "$pin" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
if [[ ${1:-} == --install ]]; then
  rustup toolchain install "$pin" --profile minimal --component rustfmt,clippy
fi
actual=$(rustc -V)
[[ "$actual" == "rustc $pin "* ]] || {
  printf 'Expected Rust %s, got %s\n' "$pin" "$actual" >&2
  exit 1
}
printf 'source_sha=%s\n' "$(git rev-parse HEAD)"
rustup show active-toolchain
rustc -Vv
cargo -V
uname -srmo
sha256sum Cargo.lock integrations/craft/Cargo.lock package-lock.json
