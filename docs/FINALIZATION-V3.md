# CHRONOS Finalization v3

This patch completes the standalone Tauri packaging boundary.

## Corrected defects

- Adds the Tauri application icon set required by `tauri::generate_context!()`.
- Makes the icon list explicit in `tauri.conf.json`.
- Refuses to operate on repositories inside desktop Trash paths.
- Prefers the canonical `$HOME/Cloud Money/chronos-runtime-governor` workspace.
- Clones the public repository into the canonical workspace when no active local clone exists.
- Retains the CI, TypeScript, documentation, and privacy corrections from public-polish v2.
