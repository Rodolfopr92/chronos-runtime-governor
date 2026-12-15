#!/usr/bin/env python3
"""Matched strict-service latency observations, with identical CLI binaries."""
import argparse
from hashlib import file_digest
import json
import math
import os
from pathlib import Path
import subprocess

APPS = ("gridcraft", "mailcraft")
WINDOWS = ("steady", "burst", "grid-heavy", "mail-heavy")
ORDER = ("a", "b", "b", "a")


def distribution(values):
    values = sorted(values)
    return {"n": len(values), **{
        f"p{p}_ms": round(values[math.ceil(len(values) * p / 100) - 1], 3)
        for p in (50, 95, 99, 100)}} if values else {"n": 0}


def phases(report):
    if report["status"] != "PASS":
        raise ValueError("cannot summarize failed or blocked strict evidence")
    result = {}
    for app in APPS:
        result[app] = {}
        for window in WINDOWS:
            rows = [r for r in report["jobs"] if r["app"] == app
                    and r["workload_window"] == window and r["outcome"] == "completed"]
            pairs = [(r["submit_to_job_ms"], r["end_to_end_ms"]) for r in rows]
            if not pairs or any(not (0 <= a <= b < 25_100) for a, b in pairs):
                raise ValueError(f"missing or invalid timing observations: {app}/{window}")
            result[app][window] = {
                "cli_start_to_job": distribution([a for a, _ in pairs]),
                "cli_job_to_exit": distribution([b - a for a, b in pairs]),
                "cli_start_to_exit": distribution([b for _, b in pairs]),
            }
    return result


def digest(path):
    with path.open("rb") as f:
        return file_digest(f, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("a", "b", "grid_cli", "mail_cli", "output"):
        parser.add_argument(name, type=lambda p: Path(p).resolve())
    parser.add_argument("--seconds", choices=(30, 120), type=int, default=30)
    parser.add_argument("--profile", choices=("debug", "release"), default="debug")
    args = parser.parse_args()
    args.output.mkdir(exist_ok=False)
    roots = {label: getattr(args, label) for label in ("a", "b")}
    heads = {label: subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root,
                                           text=True).strip() for label, root in roots.items()}
    script = Path(__file__).resolve().parents[1] / "test_native_craft_soak.py"
    runner_digest = digest(script)
    binaries = {app: getattr(args, key) for app, key in zip(APPS, ("grid_cli", "mail_cli"))}
    cli_digests = {app: digest(path) for app, path in binaries.items()}
    authority_digests = {
        label: {name: digest(root / "integrations/craft/target" / args.profile / name)
                for name in ("chronos-craft-service", "chronos-craft-worker")}
        for label, root in roots.items()
    }
    report = {"cargo_profile": args.profile, "authority_binaries_sha256": authority_digests,
              "revision": heads, "sequence": ORDER, "seconds_per_run": args.seconds,
              "same_cli_binaries_sha256": cli_digests, "reference_workload_sha256": runner_digest,
              "kernel": os.uname().release, "machine": os.uname().machine,
              "available_logical_cpus": len(os.sched_getaffinity(0)), "runs": [],
              "limitations": [
                  "Build both checkouts using the same compiler/profile before running. This measures observable client phases, not parser-only timings.",
                  "JOB-to-exit includes response delivery and process teardown; start-to-JOB includes staging and upload.",
                  "Interpret differences across each AB/BA pair and workload window; no production threshold or pooled causal claim.",
              ]}
    try:
        for index, label in enumerate(ORDER):
            root = roots[label]
            local_script = root / "scripts/test_native_craft_soak.py"
            if digest(local_script) != runner_digest:
                raise ValueError("both checkouts must use this identical workload script")
            out = args.output / f"{index + 1}-{label}.json"
            subprocess.run(["python3", str(local_script), *map(str, binaries.values()),
                            "--seconds", str(args.seconds), "--output", str(out),
                            "--bins", str(root / "integrations/craft/target" / args.profile)],
                           cwd=root, check=True, timeout=args.seconds + 60)
            observed = json.loads(out.read_text())
            if observed["git_head"] != heads[label]:
                raise ValueError("checkout revision changed during experiment")
            if any(digest(path) != cli_digests[app] for app, path in binaries.items()):
                raise ValueError("CLI inputs changed during experiment")
            report["runs"].append({"arm": label, "raw_evidence": out.name, "phases": phases(observed)})
    finally:
        (args.output / "matched-latency.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
