# Bounded OOXML inspection

This is a finite, read-only inventory operation for conventional DOCX, XLSX and PPTX packages, not an Office renderer, editor or conformance validator. It identifies one recognized principal part declared in the UTF-8 `[Content_Types].xml` manifest and checks that the part exists. Other parts are streamed to check their actual expanded size and ZIP integrity, but their XML, URLs, relationships, embedded content and macros are never interpreted. No extraction, created output files, networking or filesystem path access is performed by the parser. Unsupported encodings, non-ASCII paths, ZIP64/multidisk, or unusual OPC namespace/path forms can be rejected; rejection does not establish a corrupt document.

Preflight bounds input to 8 MiB and the ordinary ZIP directory to 256 entries before archive metadata allocation. Reject reported duplicate names, case-folded collisions, overlapping entries, special names, links, encryption and codecs other than Stored/DEFLATE. Enforce a 4 MiB per-entry ceiling, 16 MiB expanded total, and 256 KiB manifest; the XML stream is further limited to 32 nesting levels and 16,384 events. DTD and entity references are disallowed. Cancellation is checked between bounded reads and XML events; the strict authority's independent kernel/supervisor controls remain necessary.

Dependencies: [ZIP 9.9.0](https://crates.io/crates/zip/9.9.0) (MIT; Rust 1.89), [quick-xml 0.42.0](https://crates.io/crates/quick-xml/0.42.0) (MIT; Rust 1.86), and Rust DEFLATE backend [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) (Zlib; resolved 0.6.9 advertises Rust 1.75). Disable ZIP default codecs, extraction APIs, AES and legacy codecs. [ZIP RustSec notices](https://rustsec.org/packages/zip.html) include extraction/legacy codecs/AES vulnerabilities; enabling those capabilities would require re-review. Use the updated XML branch above the documented [namespace parser](https://rustsec.org/advisories/RUSTSEC-2026-0195.html) and [DTD](https://rustsec.org/advisories/RUSTSEC-2026-0194.html) affected versions and impose bounded input independently. These observations are not a full-graph vulnerability scan. Packaging context: [ECMA-376, Part 2](https://ecma-international.org/publications-and-standards/standards/ecma-376/).

`cargo test --locked --manifest-path integrations/office/Cargo.toml` covers all three formats and bounded synthetic rejections; it does not establish strict worker execution.

## Independent generator compatibility

In a Python virtual environment, install the versions used for the compatibility
check: python-docx 1.2.0, XlsxWriter 3.3.5, and python-pptx 1.0.2. Then run from
the repository root:

    python3 scripts/test_office_generator_compat.py

The script creates synthetic documents in a temporary directory; it commits no
Office files. It cross-checks format identity, input bytes, entry count and
total measured expansion against Python's ZIP implementation, verifies each
pre-cancelled input is rejected, and checks that inspection never changes the
original. The ordinary Rust suite additionally verifies mid-read cooperative
cancellation at the next bounded chunk boundary without timing assumptions.

Coverage is conventional packages from these pinned generators, not files
saved by Microsoft Office or LibreOffice, alternate codecs/packaging, encrypted
or signed inputs, macros, rendering fidelity, or cancellation inside an
individual ZIP read. The independent compatibility pass runs the Office parser
directly, not the delegated strict worker.
