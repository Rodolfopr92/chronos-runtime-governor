#!/usr/bin/env python3
"""Opt-in source overlay for exact upstream native CLI checkouts.
Only modifies disposable, clean checkouts explicitly supplied by the caller.
No network requests, commits, push, or upstream modifications.
"""
import argparse
import pathlib
import shutil
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
PINS = {
    "gridcraft": "0a7149122223aeceef92076189c9a6ab55c7f03b",
    "mailcraft": "1f3717f707395379d699bc4a6cd979c43e7e05d6",
}


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("app", choices=PINS)
    parser.add_argument("checkout", type=pathlib.Path)
    args = parser.parse_args()
    root = args.checkout.resolve()
    if root == ROOT or git(root, "rev-parse", "HEAD") != PINS[args.app]:
        raise SystemExit("refusing checkout: wrong pinned upstream revision")
    if git(root, "status", "--porcelain"):
        raise SystemExit("refusing non-clean checkout")
    cli = root / "apps" / (args.app + "-cli")
    manifest = cli / "Cargo.toml"
    source = cli / "src/main.rs"
    m, s = manifest.read_text(), source.read_text()
    sdk = (ROOT / "crates/chronos-client").as_posix()
    if m.count("[dependencies]\n") != 1 or s.count("fn main() -> ExitCode {") != 1:
        raise SystemExit("unexpected upstream anchors")
    if (cli / "src/chronos_profile.rs").exists():
        raise SystemExit("pilot already installed")
    # Add a dedicated CLI command, not a replacement for normal import/export.
    if args.app == "gridcraft":
        anchor = '        Some("info") => info(rest),'
        insert = '        #[cfg(target_os = "linux")]\n        Some("chronos-profile") => chronos_profile::run(rest, "gridcraft", chronos_client::Operation::Csv),\n'
    else:
        anchor = '    match run(&args) {'
        insert = '''    #[cfg(target_os = "linux")]
    if args.first().map(String::as_str) == Some("chronos-profile") {
        return match chronos_profile::run(args.get(1..).unwrap_or_default(), "mailcraft", chronos_client::Operation::Mail) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => { eprintln!("{error}"); ExitCode::FAILURE }
        };
    }
'''
    if s.count(anchor) != 1:
        raise SystemExit("unexpected CLI dispatch anchor")
    import json
    m = m.replace("[dependencies]\n", "[dependencies]\nchronos-client = { path = " + json.dumps(sdk) + " }\n")
    s = s.replace(anchor, insert + anchor)
    s = s.replace("fn main() -> ExitCode {", '#[cfg(target_os = "linux")]\nmod chronos_profile;\n\nfn main() -> ExitCode {')
    shutil.copyfile(ROOT / "integrations/craft/pilots/profile.rs", cli / "src/chronos_profile.rs")
    manifest.write_text(m)
    source.write_text(s)
    print("Prepared local pilot:", cli)


if __name__ == "__main__":
    main()
