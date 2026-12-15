#!/usr/bin/env python3
"""Ordinary mixed parsing through real strict workers, with deterministic admission pressure."""
import argparse
from contextlib import ExitStack
from io import BytesIO
from pathlib import Path
import json
import os
import select
import shlex
import subprocess
import tempfile
import time
import zipfile

from test_strict_worker_recovery import BINS, CSV, MAIL, job, monitor, session, until
from test_native_craft_soak import delegated_parent, telemetry


def office_fixture(kind="docx", part_text="<fixture/>"):
    main, content = {
        "docx": ("word/document.xml", "wordprocessingml.document.main"),
        "xlsx": ("xl/workbook.xml", "spreadsheetml.sheet.main"),
        "pptx": ("ppt/presentation.xml", "presentationml.presentation.main"),
    }[kind]
    parts = {
        "[Content_Types].xml": (
            "<Types xmlns='http://schemas.openxmlformats.org/package/2006/content-types'>"
            f"<Override PartName='/{main}' ContentType="
            f"'application/vnd.openxmlformats-officedocument.{content}+xml'/>"
            "</Types>"
        ),
        main: part_text,
    }
    blob = BytesIO()
    with zipfile.ZipFile(blob, "w", zipfile.ZIP_DEFLATED) as package:
        for name, body in parts.items():
            package.writestr(name, body)
    return blob.getvalue(), sum(len(body) for body in parts.values())


def submit(stack, directory, app, operation, payload, *, with_socket=False):
    import socket
    sock = stack.enter_context(socket.socket(socket.AF_UNIX))
    sock.settimeout(6)
    sock.connect(str(directory / "service.sock"))
    token = (directory / f"{app}.token").read_text().strip()
    sock.sendall(f"CHRONOS/2 {app} {token} {operation} {len(payload)}\n".encode())
    reader = stack.enter_context(sock.makefile("rb"))
    assert reader.readline(256) == b"READY\n"
    sock.sendall(payload)
    return (sock, reader) if with_socket else reader


def completed(reader, ident, expected):
    assert reader.readline(256).strip() == b"OK " + ident + b" " + expected
    assert not reader.readline(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bins", type=Path, default=BINS)
    parser.add_argument("--output", required=True, type=Path)
    options = parser.parse_args()
    parent = delegated_parent()
    now = time.monotonic
    times = {}
    with tempfile.TemporaryDirectory(prefix="chronos-office-mixed-") as tmp, ExitStack() as stack:
        base = Path(tmp)
        runtime = base / "runtime"
        runtime.mkdir(mode=0o700)
        worker = base / "gate"
        native = shlex.quote(str(options.bins / "chronos-craft-worker"))
        state = shlex.quote(str(base))
        # This trusted setup gate joins the job cgroup before waiting. It never
        # reads input and always execs the real Bubblewrap launcher to parse.
        worker.write_text(
            "#!/bin/sh\nset -eu\n"
            'if [ "$1" = --join-cgroup ]; then\n'
            '  case "$4" in\n'
            '    ooxml)\n'
            '      printf "%s" "$$" > "$2/cgroup.procs"\n'
            f'      if /usr/bin/mkdir {state}/held 2>/dev/null; then slot=first; else slot=second; fi\n'
            f'      : > {state}/ready-"$slot"\n'
            f'      while [ ! -f {state}/release-"$slot" ]; do /usr/bin/sleep 0.01; done\n'
            '      ;;\n'
            '  esac\n'
            'fi\n'
            f'exec {native} "$1" "$2" {native} "$4"\n'
        )
        worker.chmod(0o700)
        diagnostic = stack.enter_context(tempfile.TemporaryFile())
        elapsed_started = now()
        with subprocess.Popen(
            [str(options.bins / "chronos-craft-service"), str(runtime), str(worker), str(parent),
             "grid:csv", "mail:mail", "office:ooxml", "office-peer:ooxml", "chronos-monitor:monitor"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=diagnostic,
            env={**os.environ, "CHRONOS_RESOURCE_TELEMETRY": "1",
                 "CHRONOS_CRAFT_PHASE_TRACE": "1"},
        ) as daemon:
            try:
                assert select.select([daemon.stdout], [], [], 10)[0]
                ready = daemon.stdout.readline(256).decode().strip()
                assert ready.startswith("READY ")
                directory = Path(ready.removeprefix("READY "))
                assert directory.parent == runtime
                workload_offset = os.fstat(diagnostic.fileno()).st_size
                _, v1 = session(stack, directory, "office", "caps")
                _, v2 = session(stack, directory, "office", "caps", version=2)
                assert v1.readline(256) == b"CAPS 1\n"
                assert v2.readline(256).split() == [b"CAPS", b"2", b"ooxml", b"limit-errors"]
                payload, expanded = office_fixture()
                expected = f"ooxml {len(payload)} 2 {expanded} 1".encode()
                holder = submit(stack, directory, "office", "ooxml", payload)
                held_id = job(holder)
                until(lambda: (base / "ready-first").exists())
                assert monitor(directory, "monitor")[:2] == (7, 192)
                submitted = now()
                head = submit(stack, directory, "office-peer", "ooxml", payload)
                until(lambda: monitor(directory, "admission")[0] == 1, seconds=1.4)
                csv_started = now()
                csv = submit(stack, directory, "grid", "csv", CSV)
                until(lambda: monitor(directory, "admission")[0] == 2, seconds=1.4)
                # CSV fits in the unreserved 192 MiB, but cannot bypass the
                # earlier 320 MiB Office ticket. No JOB acknowledgements yet.
                assert monitor(directory, "admission")[:3] == (2, 1, 0)
                assert not select.select([head, csv], [], [], 0)[0]
                (base / "release-first").touch()
                completed(holder, held_id, expected)
                head_id = job(head)
                times["ooxml_head_submit_to_job_ms"] = (now() - submitted) * 1000
                until(lambda: (base / "ready-second").exists())
                csv_id = job(csv)
                times["csv_behind_ooxml_submit_to_job_ms"] = (now() - csv_started) * 1000
                completed(csv, csv_id, b"csv 8 2 2 44")
                mail = submit(stack, directory, "mail", "mail", MAIL)
                mail_id = job(mail)
                completed(mail, mail_id, f"mail {len(MAIL)} 1 5 0 0".encode())
                (base / "release-second").touch()
                completed(head, head_id, expected)
                assert len({held_id, head_id, csv_id, mail_id}) == 4
                until(lambda: monitor(directory, "monitor") == (8, 512, 4, 0, 0, 0))
                assert monitor(directory, "admission")[:5] == (0, 4, 0, 0, 0)
                for index, kind in enumerate(("xlsx", "pptx"), 2):
                    workbook, size = office_fixture(kind)
                    started = now()
                    req = submit(stack, directory, "office", "ooxml", workbook)
                    identifier = job(req)
                    completed(req, identifier, f"ooxml {len(workbook)} 2 {size} {index}".encode())
                    times[f"{kind}_submit_to_terminal_ms"] = (now() - started) * 1000
                rejected = submit(stack, directory, "office", "ooxml", b"not a package")
                invalid = job(rejected)
                assert rejected.readline(256) == b"FAILED " + invalid + b" execution\n"
                assert not rejected.readline(1)
                assert monitor(directory, "monitor") == (8, 512, 6, 1, 0, 0)
                (base / "release-second").unlink()
                (base / "ready-second").unlink()
                peer, cancel = submit(stack, directory, "office", "ooxml", payload, with_socket=True)
                cancelled = job(cancel)
                until(lambda: (base / "ready-second").exists())
                peer.sendall(b"C")
                assert cancel.readline(256) == b"CANCELLED " + cancelled + b"\n"
                assert not cancel.readline(1)
                assert monitor(directory, "monitor") == (8, 512, 6, 1, 1, 0)
                assert not list(parent.glob("chronos-*"))
            finally:
                for op in ("first", "second"):
                    (base / f"release-{op}").touch()
                daemon.stdin.close()
                try:
                    assert daemon.wait(timeout=15) == 0
                except subprocess.TimeoutExpired:
                    daemon.kill()
                    daemon.wait(timeout=5)
                    raise
        assert not (runtime / "current").exists()
        assert not list(parent.glob("chronos-*"))
        # The authority startup probe uses its own strict cgroup, before READY.
        diagnostic.seek(workload_offset)
        lines = diagnostic.read().decode().splitlines()
        groups = telemetry(lines)
        office = [list(map(int, line.split()[2:])) for line in lines
                  if line.startswith("CHRONOS_WORKER_PHASE_US ooxml ")]
        result = {
            "source": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
            "elapsed_seconds": now() - elapsed_started,
            "completed": 6, "rejected_package_execution_failures": 1, "cancelled": 1, "slots_recovered": 8,
            "available_mib_during_hol_block": 192, "queue_depth_during_hol_block": 2,
            "worker_groups_remaining": 0, "mixed_worker_cgroup_samples": groups,
            "ooxml_worker_samples_us": office,
            "ooxml_worker_sample_fields": [
                "private_copy_and_output_setup", "cgroup_create", "launcher_create",
                "spawn_return_to_exit_observation", "descendant_drain_final_accounting_removal",
            ],
            "client_timings_ms": times,
        }
        options.output.write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result, sort_keys=True), flush=True)
        assert len(groups) == 8, f"expected eight workload groups, got {len(groups)}"
        assert all(group.get("cpu_usec", 0) > 0 for group in groups), "missing positive CPU accounting"
        assert all(0 < group.get("memory_peak_bytes", 0) <= 160 * 1024 * 1024 for group in groups), "missing or out-of-policy memory peak"
        assert len(office) == 4, f"expected four Office success traces, got {len(office)}"


if __name__ == "__main__":
    main()
