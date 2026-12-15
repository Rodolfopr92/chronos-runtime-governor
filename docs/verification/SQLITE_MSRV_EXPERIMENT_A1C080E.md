# Bundled SQLite patch and Rust compatibility experiment

Dec 15, 2026. Baseline `f42e166b83583c61486ba446b2313bdf98a50c8b`; [experimental candidate](https://github.com/RodolfoPR92/chronos-runtime-governor/commit/a1c080e72dc06b75884262827a9bf53ed78e8a8c) `a1c080e72dc06b75884262827a9bf53ed78e8a8c` on `astra/chronos-sqlite-msrv-experiment`. The six changed Git blobs match the local test files. Draft PR #1 remains at the baseline, unmerged. This is not a production adoption of a new Rust support policy.

## Security and lockfiles

The [RustSec advisory](https://github.com/RustSec/advisory-db/blob/e38d1f9528843c0beafa140dfd9f646e74728dec/crates/libsqlite3-sys/RUSTSEC-2026-0459.md) lists `libsqlite3-sys >=0.39.0` as patched. On the first fixed upstream release line, Cargo resolved [rusqlite 0.41.1](https://github.com/rusqlite/rusqlite/releases/tag/v0.41.1) / `libsqlite3-sys 0.39.1`. Preserved bundled and cache support; did not opt into the new WASM default that pulls unrelated dependencies into these native builds. Neither system SQLite nor a fork was introduced. Hashlink changed with rusqlite, and only its old/new supporting lock entries changed. The test opens a real database and asks the linked SQLite for its version: **3.54.1 / 3054001** on both tested compilers. It does not execute a vulnerability reproducer.

On the same advisory database revision `e38d1f9528843c0beafa140dfd9f646e74728dec`, `cargo-audit 0.23.0` `audit --no-fetch --db <checkout> --json --file <lockfile>` returned one vulnerable match (RUSTSEC-2026-0459) in each baseline lock and zero vulnerable matches in each patched lock. Root retains seven unmaintained and one unsound advisory warning; Craft retains one maintenance warning. This is not a clean bill of health across npm or desktop dependencies.

## Verification on Linux x86_64, kernel 6.18.64

| Check | Status | Evidence |
|---|---|---|
| Baseline `cargo +1.85.0 check --locked -p chronos-core` | PASS | The old core floor was real, not just a manifest entry. |
| Candidate same Rust 1.85.0 command | FAIL (expected) | Cargo names Chronos core, rusqlite (1.89) and libsqlite3-sys (1.88). |
| Candidate `cargo +1.89.0 test --locked -p chronos-core --test sqlite_runtime_version -- --nocapture` | PASS | Core builds on proposed floor and the runtime check matched 3.54.1. |
| Candidate locked Rust 1.100.1 core/client debug and release tests | PASS | 52 distinct pass, zero fail, two real-ENOSPC tests ignored in each regular mode; the runtime test passed in both modes. Run `cargo +1.100.1 test --locked -p chronos-core -p chronos-client`, with `--release` for optimized. |
| Candidate locked Rust 1.100.1 Craft debug and release tests | PASS | 22 distinct pass, zero fail, four opt-in tests ignored. Run `cargo +1.100.1 test --locked --manifest-path integrations/craft/Cargo.toml`, with `--release` for optimized. No strict fallback counted. |
| Formatting and Clippy | PASS | `cargo +1.100.1 fmt --all -- --check`; locked all-target Clippy on core/client and on Craft, `-- -D warnings`. |
| Desktop minimum `cargo +1.89.0 check --locked -p chronos-desktop` | BLOCKED | VM lacks GLib/GTK/WebKit development libraries; not a verified desktop minimum. |
| Dedicated SQLite ENOSPC script | BLOCKED | `bash scripts/run_sqlite_enospc.sh` stopped before mount: no sudo. No claim of genuine filesystem exhaustion on this candidate. |
| Hosted exact candidate native, strict and actual upstream CLI results | NOT EXECUTED | No final CI on this candidate. Earlier results are not carried forward. |

The pinned compiler remains 1.100.1. The proposed manifests declare 1.89 for the workspace/core and desktop (formerly 1.85 and 1.88 respectively); SDK 1.80 and Craft 1.95 declarations are unchanged. The desktop minimum still needs its own hosted verification. The baseline continues to have the SQLite advisory until the experiment is adopted.

**Recommendation:** adopt the patched dependency on the draft once the compiler support tradeoff is accepted, with exact-candidate hosted native, real ENOSPC and strict-client verification. Add a minimum-version CI check before claiming support for that floor. If older Rust support is required, leave the experiment isolated and investigate a maintained backport rather than suppressing the advisory or silently relying on the system SQLite.
