# Source inventory
Baseline exact Git tree, not the worktree. [Per-file ledger](baseline-inventory.tsv) includes every tracked entry. Used [cloc 2.10](https://github.com/AlDanial/cloc/tree/v2.10), script SHA-256 `bf59272455172108072a0a106379f7509fd4349bdcfd85203bac038ccd286d83`, with duplicate counting enabled to preserve physical inventory. Run Git archive at baseline, `git ls-tree -r --name-only REV > tracked.list`, and from the extracted snapshot run `perl cloc --list-file=../tracked.list --skip-uniqueness --by-file --json`. Counts treat inline Rust tests as part of their containing source file, while dedicated tests are separate. Physical text lines include ignored text; binary count has no meaningful lines. The cloc notion of code is lexical and includes prose/JSON when grouped in those languages.

| Category | Files | Physical text lines | cloc code | cloc comments |
|---|---:|---:|---:|---:|
| Production/demo source | 35 | 8,263 | 7,549 | 225 |
| Standalone tests | 11 | 1,827 | 1,730 | 19 |
| Verification scripts/fixtures | 32 | 3,748 | 3,302 | 139 |
| Examples/pilots | 5 | 343 | 327 | 7 |
| CI | 10 | 842 | 804 | 8 |
| Documentation/assets | 70 | 1,978 | 1,427 | 0 |
| Generated/manifest | 7 | 5,009 | 5,009 | 0 |
| Dependency lockfiles | 4 | 8,641 | 2,335 | 0 |
| Historical evidence | 4 | 4,925 | 4,925 | 0 |
| Configuration | 24 | 352 | 297 | 1 |
| Total | 202 | 35,928 | 27,705 | 399 |

2,191,361 tracked bytes. cloc classified 186 files (29,545 lines including 1,441 blank); 16 unclassified entries include binary assets, Git metadata files and Cargo lockfiles. Rust 40 files / 8,872 code lines; Python 22 / 2,856; TypeScript 7 / 672; JavaScript 2 / 178; HTML 2 / 98; shell 6 / 129; YAML 10 / 804. Remaining classified languages and physical counts are per-file in the ledger; generated Tauri schemas and compact/historical data are not production source.
