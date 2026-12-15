#!/usr/bin/env python3
"""Controlled Linux comparison of direct Craft examples and shared strict service.

Synthetic input only. Run inside the dedicated delegated CI service.
Client timings include process startup/upload; group counters are charged
memory and kernel CPU, not RSS. No cross-machine performance claims.
"""
import base64
import concurrent.futures
import json
import math
import os
from pathlib import Path
import re
import socket
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BINS = ROOT / "integrations/craft/target/debug"
ROUNDS = 8


def run(executable, args):
    started = time.monotonic_ns()
    result = subprocess.run([str(executable), *map(str, args)], capture_output=True,
                            text=True, timeout=30, check=True)
    return (time.monotonic_ns() - started) / 1e6, result.stdout


def distribution(values):
    ordered = sorted(values)
    return {"n": len(values), "median_ms": round(statistics.median(values), 3),
            "p95_ms": round(ordered[math.ceil(.95 * len(values)) - 1], 3),
            "p99_ms": round(ordered[math.ceil(.99 * len(values)) - 1], 3),
            "max_ms": round(max(values), 3)}


def admission(directory):
    token = (directory / "chronos-monitor.token").read_text()
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(3)
        stream.connect(str(directory / "service.sock"))
        stream.sendall(f"CHRONOS/2 chronos-monitor {token} admission 0\n".encode())
        with stream.makefile("rb") as reader:
            words = reader.readline(256).decode().split()
    assert words[:2] == ["ADMISSION", "2"] and len(words) == 9, words
    return dict(zip(["waiting", "admitted", "rejected", "timed_out", "abandoned", "peak_waiting", "max_wait_usec"],
                    map(int, words[2:])))


def main():
    parent_cgroup = os.environ["CHRONOS_CGROUP_PARENT"]
    with tempfile.TemporaryDirectory() as tmp:
        parent = Path(tmp)
        parent.chmod(0o700)
        csv = parent / "many.csv"
        csv.write_bytes(b"id,value,note\n" + b'1,12.5,"quoted, field"\n' * 99_999)
        mail = parent / "attachment.eml"
        mail.write_bytes(
            b"Content-Type: application/octet-stream\r\n"
            b"Content-Disposition: attachment; filename=synthetic.bin\r\n"
            b"Content-Transfer-Encoding: base64\r\n\r\n"
            + base64.encodebytes(b"a" * (4 * 1024 * 1024)).replace(b"\n", b"\r\n")
        )
        workloads = [("gridcraft", "csv", csv), ("mailcraft", "mail", mail),
                     ("indexer", "csv", csv)]
        direct = {}
        for op, example, source in [("csv", "profile", csv), ("mail", "mail_profile", mail)]:
            direct[op] = distribution([run(BINS / "examples" / example, [source])[0]
                                       for _ in range(ROUNDS)])
        with tempfile.TemporaryFile(mode="w+b") as diagnostics:
            with subprocess.Popen(
                [str(BINS / "chronos-craft-service"), str(parent),
                 str(BINS / "chronos-craft-worker"), parent_cgroup,
                 "gridcraft:csv", "mailcraft:mail", "indexer:csv", "chronos-monitor:monitor"],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=diagnostics,
                text=True, env={**os.environ, "CHRONOS_RESOURCE_TELEMETRY": "1"},
            ) as daemon:
                try:
                    ready = daemon.stdout.readline().strip()
                    assert ready.startswith("READY "), ready
                    directory = Path(ready.removeprefix("READY "))
                    offset = os.fstat(diagnostics.fileno()).st_size
                    before = admission(directory)

                    def sample(item):
                        app, op, source = item
                        values = []
                        for _ in range(ROUNDS):
                            elapsed, out = run(BINS / "chronos-craft-client",
                                               [directory, app, op, source])
                            assert out.startswith("JOB ") and "\nOK " in out, out
                            values.append(elapsed)
                        return app, distribution(values)

                    started = time.monotonic()
                    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as executor:
                        mixed = dict(executor.map(sample, workloads))
                    batch_ms = (time.monotonic() - started) * 1000
                    after = admission(directory)
                    assert after["waiting"] == 0
                    assert after["admitted"] - before["admitted"] == ROUNDS * 3
                    assert after["timed_out"] == before["timed_out"]
                    diagnostics.seek(offset)
                    lines = diagnostics.read().decode().splitlines()
                    rows = [line for line in lines if line.startswith("CHRONOS_RESOURCE ")]
                    assert len(rows) == ROUNDS * 3, len(rows)
                    assert all("ResourceObservation" in line for line in rows), rows
                    peaks = [int(x) for line in rows for x in
                             re.findall(r"memory_peak_bytes: Some\((\d+)\)", line)]
                    cpu = [int(x) for line in rows for x in re.findall(r"cpu_usec: (\d+)", line)]
                    assert len(cpu) == len(rows)
                    assert all(x <= 160 * 1024 * 1024 for x in peaks), peaks
                    print(json.dumps({
                        "profile": "debug", "rounds_per_app": ROUNDS,
                        "direct_sequential_fresh_process": direct,
                        "shared_concurrent_fresh_client": mixed,
                        "shared_batch_wall_ms": round(batch_ms, 3),
                        "admission_before": before, "admission_after": after,
                        "kernel_observations": len(rows),
                        "max_charged_memory_bytes": max(peaks) if peaks else None,
                        "cpu_usec_total": sum(cpu),
                        "notes": "Different concurrency and isolation; not a controlled estimate of pure scheduler overhead. p95/p99 with n=8 are sample maxima.",
                    }, indent=2))
                    for row in rows:
                        print(row)
                finally:
                    daemon.stdin.close()
                    try:
                        assert daemon.wait(timeout=20) == 0
                    except subprocess.TimeoutExpired:
                        daemon.kill()
                        daemon.wait()
                        raise


if __name__ == "__main__":
    main()
