#!/usr/bin/env python3
"""Lose a completed response exactly once, in a disposable strict authority."""
import argparse
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import time

from test_strict_worker_recovery import BINS, CSV, MAIL, monitor

# Keep the drop after releasing the finished lease and before sending any bytes.
ANCHOR = "                let written = stream.write_all(output.as_bytes());"
ATTEMPT_ANCHOR = "    if !words[4].bytes().all(|b| b.is_ascii_digit()) {"
ATTEMPT = """    // Test-only observation of an authenticated submission before admission,
    // including attempts that would be rejected as busy.
    let audit = std::env::var_os("CHRONOS_QA_SUBMISSION_LOG")
        .ok_or_else(|| io::Error::other("missing QA submission log path"))?;
    let record = format!("{} {}\\n", words[1], words[3]);
    OpenOptions::new().append(true).create(true).mode(0o600).open(audit)?
        .write_all(record.as_bytes())?;
"""
FAULT = """                // Test-only overlay: record exactly one completed frame and close
                // this connection without sending any bytes of that frame.
                let path = std::env::var_os("CHRONOS_QA_DROP_TERMINAL")
                    .ok_or_else(|| io::Error::other("missing QA terminal marker path"))?;
                match OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
                    Ok(mut marker) => {
                        marker.write_all(output.as_bytes())?;
                        return Ok(());
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
"""


def prepare(root):
    source = root / "integrations/craft/src/service.rs"
    original = source.read_text()
    if any(original.count(anchor) != 1 for anchor in (ANCHOR, ATTEMPT_ANCHOR)) or FAULT in original:
        raise SystemExit("strict service terminal overlay anchor changed")
    source.write_text(original.replace(ANCHOR, FAULT + ANCHOR)
                      .replace(ATTEMPT_ANCHOR, ATTEMPT + ATTEMPT_ANCHOR))


def exercise(parent, service, apps):
    (role, binary, fixture, native, client_output), (peer, peer_binary, peer_fixture, _, peer_output) = apps
    start = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="chronos-loss-") as path:
        base = Path(path)
        runtime = base / "r"
        runtime.mkdir(mode=0o700)
        marker = base / "discarded"
        audit = base / "submissions"
        role_record = b"gridcraft csv" if role == "gridcraft" else b"mailcraft mail"
        peer_record = b"gridcraft csv" if peer == "gridcraft" else b"mailcraft mail"
        env = os.environ.copy()
        env.pop("CHRONOS_PILOT_VERIFY_CANCEL", None)
        # Only the separately built authority sees this variable.
        daemon = subprocess.Popen(
            [str(service), str(runtime), str(BINS / "chronos-craft-worker"), str(parent),
             "gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor"],
            env={**env, "CHRONOS_QA_DROP_TERMINAL": str(marker),
                 "CHRONOS_QA_SUBMISSION_LOG": str(audit)},
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )
        try:
            assert select.select([daemon.stdout], [], [], 10)[0], "strict startup timeout"
            ready = daemon.stdout.readline(256).decode().strip()
            assert ready.startswith("READY "), ready
            directory = Path(ready.removeprefix("READY "))
            assert directory.parent == runtime
            before = monitor(directory, "admission")
            assert before == (0, 0, 0, 0, 0, 0, 0)
            assert monitor(directory, "monitor") == (8, 512, 0, 0, 0, 0)
            document = base / role
            document.write_bytes(fixture)
            outcome = subprocess.run([binary, "chronos-profile", runtime, document],
                                     capture_output=True, timeout=15, env=env)
            match = re.fullmatch(rb"JOB ([a-f0-9-]{36})\n", outcome.stdout)
            assert outcome.returncode != 0 and match, (outcome.returncode, outcome.stdout)
            diagnostic = b"Chronos job outcome unknown; do not automatically retry"
            if role == "gridcraft":
                diagnostic = b"gridcraft-cli: " + diagnostic
            assert outcome.stderr.strip() == diagnostic, outcome.stderr
            assert audit.read_bytes().splitlines() == [role_record], "client replayed submission"
            assert marker.read_bytes() == b"OK " + match[1] + b" " + native + b"\n"
            after = monitor(directory, "admission")
            assert after[:5] == (0, 1, 0, 0, 0), after
            assert monitor(directory, "monitor") == (8, 512, 1, 0, 0, 0)
            assert not list(parent.glob("chronos-*")), "lost-result worker group survived"

            # Verify another actual CLI can run after the ambiguous result.
            document = base / peer
            document.write_bytes(peer_fixture)
            recovery = subprocess.run([peer_binary, "chronos-profile", runtime, document],
                                      capture_output=True, timeout=15, env=env, check=True)
            followup = re.fullmatch(rb"JOB ([a-f0-9-]{36})\nOK \1 " + peer_output + rb"\n",
                                    recovery.stdout)
            assert followup and followup[1] != match[1], recovery.stdout
            assert audit.read_bytes().splitlines() == [role_record, peer_record]
            assert monitor(directory, "admission")[:5] == (0, 2, 0, 0, 0)
            assert monitor(directory, "monitor") == (8, 512, 2, 0, 0, 0)
            assert not list(parent.glob("chronos-*")), "peer worker group survived"
        finally:
            daemon.stdin.close()
            try:
                assert daemon.wait(timeout=15) == 0
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
                raise
            assert not list(runtime.glob("chronos-*")) and not (runtime / "current").exists()
            assert not list(parent.glob("chronos-*")), "worker group survived shutdown"
        return {"status": "PASS", "client": role, "peer": peer,
                "submission_attempts_before_peer": 1, "finished_before_losing_reply": 1, "admitted_before_peer": after[1],
                "peer_successes": 1, "duplicate_executions_observed": 0,
                "worker_groups_after_shutdown": 0,
                "elapsed_seconds": round(time.monotonic() - start, 3)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("prepare-overlay").add_argument("root", type=Path)
    run = modes.add_parser("run")
    for key in ("service", "gridcraft", "mailcraft", "report"):
        run.add_argument(key, type=Path)
    args = parser.parse_args()
    if args.mode == "prepare-overlay":
        prepare(args.root)
        return
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    if parent.name != "chronos-ci-sandbox.service" or not (parent / "cgroup.controllers").is_file():
        raise SystemExit("requires the dedicated delegated CHRONOS test unit")
    grid = ("gridcraft", args.gridcraft.resolve(strict=True), CSV, b"csv 8 2 2 44", b"csv 2 2")
    mail = ("mailcraft", args.mailcraft.resolve(strict=True), MAIL,
            f"mail {len(MAIL)} 1 5 0 0".encode(), b"mail 1 0")
    service = args.service.resolve(strict=True)
    result = {"revision": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
              "test": "strict-craft-clis-lost-terminal", "trials": [
                  exercise(parent, service, (grid, mail)),
                  exercise(parent, service, (mail, grid)),
              ]}
    report = json.dumps(result, indent=2) + "\n"
    args.report.write_text(report)
    print(report, end="")


if __name__ == "__main__":
    main()
