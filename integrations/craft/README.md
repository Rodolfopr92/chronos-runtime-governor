# Chronos / Craft integration

First native format adapter: bounded UTF-8 CSV profiling using craft-csv at an immutable upstream revision. The adapter is a separate Cargo workspace (Rust 1.95+) so the existing desktop/core builds do not pull in the Craft workspace or raise their declared toolchain floor.

Run from the repository root:

    cargo test --manifest-path integrations/craft/Cargo.toml
    cargo clippy --manifest-path integrations/craft/Cargo.toml --all-targets -- -D warnings

Input is an already authorized, open regular file positioned at its start. Limits: 8 MiB input, 100,000 records, 256 fields/record; 48 MiB estimated reservation, held through the owned blocking job. The parser is deliberately lenient, not a strict CSV validator. Cancellation is checked during reads and between records; one large record may delay cancellation. No contents are persisted or sent to an agent. Not a hostile-file sandbox. No actual RSS guarantee.

Source: https://github.com/storytold/craft-libs/blob/7fcabbefc8cb167a6b024d67cffa137b997604c3/crates/csv/src/lib.rs (MIT OR Apache-2.0). No Mailflare source used. Before production, resolve and review the dependency lock, measure peak RSS, test the full matrix, and isolate hostile parsers.
