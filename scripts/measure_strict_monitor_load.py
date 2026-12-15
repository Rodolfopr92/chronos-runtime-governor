#!/usr/bin/env python3
"""Measure ordinary authenticated monitoring alongside bounded strict CSV work.

This runs only in the delegated CI sandbox against an authority it launches.
No session-policy changes, synthetic delays, stopped workers, or replay.
"""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import select
import socket
import subprocess
import tempfile
import time

from test_native_craft_soak import delegated_parent, distro, groups, key_values, proc_sample

APPS = tuple(f"batch-{i}" for i in range(4))
ROLE = "chronos-monitor"
RESULT = rb"JOB ([0-9a-f-]{36})\nOK \1 csv 8 2 2 44\n"


def control(directory, role, secret, operation):
    start = time.monotonic()
    connected = None
    data = {}
    try:
        with socket.socket(socket.AF_UNIX) as stream:
            stream.settimeout(.75)
            stream.connect(str(directory / "service.sock"))
            connected = time.monotonic()
            stream.sendall(f"CHRONOS/2 {role} {secret} {operation} 0\n".encode())
            with stream.makefile("rb") as reader:
                words = reader.readline(192).split()
                if words == [b"ERR", b"busy"]:
                    outcome = "busy"
                elif operation == "caps" and words == [b"CAPS", b"2", b"csv", b"limit-errors"]:
                    outcome = "ok"
                elif operation == "admission" and words[:2] == [b"ADMISSION", b"2"] and len(words) == 9:
                    data = dict(zip(("waiting", "admitted", "rejected", "timed_out",
                                     "abandoned", "peak_waiting", "max_wait_us"),
                                    map(int, words[2:])))
                    outcome = "ok"
                elif operation == "monitor" and words[:2] == [b"STATE", b"2"] and len(words) == 8:
                    data = dict(zip(("slots", "memory_mib", "completed", "failed",
                                     "cancelled", "timed_out"), map(int, words[2:])))
                    apps = []
                    for _ in APPS:
                        row = reader.readline(192).split()
                        if len(row) != 5 or row[0] != b"APP":
                            raise ValueError("invalid app row")
                        apps.append(row[1].decode("ascii"))
                        tuple(map(int, row[2:]))
                    if tuple(sorted(apps)) != APPS or reader.readline(192) != b"END\n":
                        raise ValueError("incomplete snapshot")
                    outcome = "ok"
                else:
                    outcome = "invalid_reply"
    except TimeoutError:
        outcome = "timeout"
    except OSError:
        outcome = "transport"
    except ValueError:
        outcome = "invalid_reply"
    finish = time.monotonic()
    return {"operation": operation, "outcome": outcome,
            "e2e_ms": round((finish - start) * 1000, 3),
            "connect_ms": round((connected - start) * 1000, 3) if connected else None,
            "exchange_ms": round((finish - connected) * 1000, 3) if connected else None,
            **data}


def jobs(executable, directory, app, fixture, deadline):
    rows = []
    while time.monotonic() < deadline:
        start = time.monotonic()
        try:
            result = subprocess.run([executable, directory, app, "csv", fixture],
                                    stdin=subprocess.DEVNULL, capture_output=True, timeout=5)
            match = re.fullmatch(RESULT, result.stdout)
            ok = result.returncode == 0 and match is not None
        except subprocess.TimeoutExpired:
            ok = False
        rows.append({"outcome": "completed" if ok else "unknown",
                     "e2e_ms": round((time.monotonic() - start) * 1000, 3)})
        if not ok:
            break  # Never replay an unknown result.
    return rows


def counters(parent):
    return {"cpu": key_values(parent / "cpu.stat"),
            "mem_peak_bytes": int((parent / "memory.peak").read_text()),
            "memory_events": key_values(parent / "memory.events")}


def summarize(rows):
    ok = [r for r in rows if r["outcome"] == "ok"]
    return {"outcomes": dict(Counter(r["outcome"] for r in rows)),
            "e2e": distro([r["e2e_ms"] for r in ok]),
            "connect": distro([r["connect_ms"] for r in ok]),
            "exchange": distro([r["exchange_ms"] for r in ok])}


def arm(parent, binaries, fixture, name, work, polling, seconds):
    with tempfile.TemporaryDirectory(prefix="chronos-monitor-check-") as root:
        root = Path(root)
        runtime = root / "r"
        runtime.mkdir(mode=0o700)
        service = subprocess.Popen(
            [binaries / "chronos-craft-service", runtime, binaries / "chronos-craft-worker",
             parent, *[app + ":csv" for app in APPS], ROLE + ":monitor"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )
        try:
            if not select.select([service.stdout], [], [], 10)[0]:
                raise RuntimeError("strict startup timed out")
            ready = service.stdout.readline(256).decode("ascii").strip()
            if not ready.startswith("READY "):
                raise RuntimeError("strict startup did not complete")
            directory = Path(ready[6:])
            if directory.parent != runtime:
                raise RuntimeError("unexpected strict discovery directory")
            tok = (directory / f"{ROLE}.token").read_text().strip()
            app_tok = (directory / f"{APPS[0]}.token").read_text().strip()
            initial = control(directory, ROLE, tok, "monitor")
            if (initial.get("slots"), initial.get("memory_mib"), initial.get("completed")) != (8, 512, 0):
                raise RuntimeError("unexpected initial strict authority state")
            probes, proc = [], []
            before = counters(parent)
            start = time.monotonic()
            deadline = start + seconds
            with ThreadPoolExecutor(max_workers=len(APPS)) as pool:
                futures = [pool.submit(jobs, binaries / "chronos-craft-client", directory,
                                       app, fixture, deadline) for app in APPS] if work else []
                scheduled = start
                while scheduled < deadline:
                    time.sleep(max(0, scheduled - time.monotonic()))
                    if time.monotonic() >= deadline:
                        break
                    proc.append(proc_sample(service.pid))
                    if polling:
                        for role, secret, command in ((ROLE, tok, "monitor"),
                                                      (APPS[0], app_tok, "caps"),
                                                      (ROLE, tok, "admission")):
                            if time.monotonic() >= deadline:
                                break
                            row = control(directory, role, secret, command)
                            row["at_ms"] = round((time.monotonic() - start) * 1000, 3)
                            probes.append(row)
                    # Skip missed periods instead of issuing bursts.
                    scheduled = max(scheduled + .75, time.monotonic() + .10)
                submitted = [f.result() for f in futures]
            elapsed = time.monotonic() - start
            by_app = dict(zip(APPS, submitted))
            records = [row for rows in by_app.values() for row in rows]
            outcomes = dict(Counter(row["outcome"] for row in records))
            final = control(directory, ROLE, tok, "monitor")
            admission = control(directory, ROLE, tok, "admission")
            drained = (final.get("slots"), final.get("memory_mib"), final.get("failed"),
                       final.get("cancelled"), final.get("timed_out"), admission.get("waiting"),
                       final.get("completed"), admission.get("admitted")) == (
                           8, 512, 0, 0, 0, 0, len(records), len(records))
            after = counters(parent)
            recovery = [control(directory, ROLE, tok, "monitor") for _ in range(3)]
            return {"arm": name, "requested_seconds": seconds, "elapsed_seconds": round(elapsed, 3),
                    "work": work, "polling": polling, "drained": drained and not groups(parent),
                    "outcomes": outcomes, "completed_per_second": round(outcomes.get("completed", 0) / elapsed, 3),
                    "job_latency": distro([r["e2e_ms"] for r in records if r["outcome"] == "completed"]),
                    "job_by_app": by_app, "final_state": final, "final_admission": admission,
                    "control": {op: summarize([r for r in probes if r["operation"] == op])
                                for op in ("monitor", "caps", "admission")},
                    "control_samples": probes, "recovery": summarize(recovery),
                    "authority_process_peaks": {key: max((r.get(key, 0) for r in proc), default=0)
                                                for key in ("rss_kib", "fds", "threads")},
                    "unit_cpu_delta": {k: after["cpu"][k] - before["cpu"][k] for k in after["cpu"]},
                    "unit_memory_events_delta": {k: after["memory_events"][k] - before["memory_events"][k]
                                                 for k in after["memory_events"]},
                    "unit_mem_peak_cumulative_bytes": after["mem_peak_bytes"]}
        finally:
            service.stdin.close()
            try:
                if service.wait(timeout=18) != 0:
                    raise RuntimeError("strict authority did not drain cleanly")
            except subprocess.TimeoutExpired:
                service.kill()
                service.wait(timeout=5)
                raise
            if groups(parent):
                raise RuntimeError("strict worker groups remained after shutdown")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bins", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--seconds", choices=(5, 15, 30), default=15, type=int)
    args = parser.parse_args()
    parent = delegated_parent()
    with tempfile.TemporaryDirectory(prefix="chronos-monitor-input-") as work:
        fixture = Path(work) / "input.csv"
        fixture.write_bytes(b"a,b\n1,2\n")
        runs = [arm(parent, args.bins, fixture, "idle", False, True, 5)]
        for label in ["off-1", "on-1", "on-2", "off-2"]:
            runs.append(arm(parent, args.bins, fixture, label, True, label.startswith("on"), args.seconds))
    result = {"revision": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
              "kernel": subprocess.check_output(["uname", "-r"], text=True).strip(),
              "measurement_scope": "strict release; four ordinary one-in-flight CSV clients; no saturation of global listener cap",
              "runs": runs}
    args.output.write_text(json.dumps(result, indent=2) + "\n")
    for row in runs:
        print(json.dumps({k: row[k] for k in ("arm", "completed_per_second", "job_latency",
                                             "control", "final_admission", "drained")}))
    if any(not row["drained"] or row["outcomes"].get("unknown", 0)
           or row["recovery"]["outcomes"] != {"ok": 3}
           or (row["work"] and not row["outcomes"].get("completed"))
           or (row["polling"] and not row["control_samples"]) for row in runs):
        raise SystemExit("strict benchmark did not reconcile job, probe, and recovery evidence")


if __name__ == "__main__":
    main()
