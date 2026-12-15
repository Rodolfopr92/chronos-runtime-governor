# Chronos / Craft integration

First native format adapter: bounded UTF-8 CSV profiling using craft-csv at an immutable upstream revision. The adapter is a separate Cargo workspace (Rust 1.95+) so the existing desktop/core builds do not pull in the Craft workspace or raise their declared toolchain floor.

Run from the repository root:

    cargo test --locked --manifest-path integrations/craft/Cargo.toml
    cargo clippy --locked --manifest-path integrations/craft/Cargo.toml --all-targets -- -D warnings

Input is an already authorized, open regular file positioned at its start. Limits: 8 MiB input, 100,000 records, 256 fields/record; 48 MiB estimated reservation, held through the owned blocking job. The parser is deliberately lenient, not a strict CSV validator. Cancellation is checked during reads and between records; one large record may delay cancellation. No contents are persisted or sent to an agent. Not a hostile-file sandbox. No actual RSS guarantee.

Source: https://github.com/storytold/craft-libs/blob/7fcabbefc8cb167a6b024d67cffa137b997604c3/crates/csv/src/lib.rs (MIT OR Apache-2.0). No Mailflare source used. Before production, review the committed Cargo-generated dependency lock, measure peak RSS, test the full matrix, and isolate hostile parsers.

## Communications ingestion

`mime::submit_mail_profile` uses the pinned craft-mime parser with the same bounded file intake and the shared Chronos budget. It reserves 64 MiB estimated memory, limits input and total decoded bytes to 8 MiB, parts to 128 and nesting to 12, and rejects parser-reported truncation. It reports counts and decoded lengths only, not message text, addresses, attachment names or files. It does not authenticate a sender, validate malware, extract attachments, or guarantee strict MIME conformance. Cancellation is checked before and after the upstream parser, which itself has no cancellation hook.

    cargo run --manifest-path integrations/craft/Cargo.toml --example mail_profile -- integrations/craft/fixtures/sample.eml

Synthetic fixture: two leaf parts, one named attachment, eight decoded attachment bytes. The input and output are local only.

See ../../docs/WORKSPACE_REVIEW.md for CI evidence and benchmark procedure.

Source: https://github.com/storytold/craft-libs/blob/7fcabbefc8cb167a6b024d67cffa137b997604c3/crates/mime/src/lib.rs

## Linux resource-limited worker

Build with `cargo build --locked --manifest-path integrations/craft/Cargo.toml --bin chronos-craft-worker`. Construct `isolated::IsolatedCraft::new` with the absolute trusted installed worker path, then use `csv` or `mail` with an authorized regular file at byte zero. Existing in-process functions are for trusted callers and benchmarks. Linux procfs and /usr/bin/prlimit are required. Limits: 128 MiB virtual address space, 5 CPU seconds, 10s parent wall deadline, 1 KiB output. Not an OS security sandbox or process-tree resource policy. See ../../docs/HIGH_PRIORITY_RUNTIME_2026-12-14.md for precise limits, failure semantics and CI evidence.
