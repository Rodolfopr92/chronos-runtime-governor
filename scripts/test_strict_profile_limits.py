#!/usr/bin/env python3
"""Exercise unmodified production limits with finite, sandboxed test-only workers."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import platform
import re
import select
import socket
import subprocess
import tempfile
import threading
import time

from test_strict_worker_recovery import MAIL, job, monitor, session, until

REVISION = "2582be950ed62a62da9264cb58723842b0152beb"
LIMIT = 8 * 1024 * 1024
RUST_FIXTURE = Path(__file__).resolve().parents[1] / "integrations/craft/fixtures/strict_resource_faults.rs"


def modify(path, replacements):
    source = path.read_text()
    for old, new in replacements:
        if source.count(old) != 1 or new in source:
            raise SystemExit(f"unexpected fixture overlay anchor in {path.name}")
        source = source.replace(old, new)
    path.write_text(source)


def overlay(root):
    src = root / "integrations/craft/src"
    worker = src / "bin/chronos-craft-worker.rs"
    modify(worker, [
        ("//! Single-process worker. No network, child process or filesystem path API.\n",
         "//! Test-only worker overlay; the production worker is not changed.\n"
         '#[cfg(target_os = "linux")]\nmod qa_resource;\n'),
        ('    if mode == "probe" {',
         '    if qa_resource::child(mode) { return Ok(()); }\n    if mode == "probe" {'),
        ('    let file = File::open("/proc/self/fd/0")?;',
         '    if mode == "csv" && qa_resource::exercise(File::open("/proc/self/fd/0")?)? { return Ok(()); }\n'
         '    let file = File::open("/proc/self/fd/0")?;'),
    ])
    (worker.parent / "qa_resource").mkdir()
    # Keep Cargo from treating the helper as a separate binary target.
    (worker.parent / "qa_resource/mod.rs").write_text(RUST_FIXTURE.read_text())
    modify(src / "isolated.rs", [
        ('    let start = Instant::now();\n    loop {',
         '    let start = Instant::now();\n'
         '    if std::env::var_os("CHRONOS_QA_DELAYED_OBSERVATION").is_some_and(|p| std::fs::remove_file(p).is_ok()) {\n'
         '        loop {\n'
         '            if let Some(status) = child.0.as_mut().unwrap().try_wait().expect("fixture wait") {\n'
         '                assert!(status.success(), "fixture must exit successfully");\n'
         '                eprintln!("QARES successful-exit {}", start.elapsed().as_micros());\n'
         '                break;\n'
         '            }\n'
         '            assert!(start.elapsed() < Duration::from_secs(14), "fixture observation watchdog");\n'
         '            std::thread::sleep(Duration::from_millis(5));\n'
         '        }\n'
         '    }\n    loop {'),

        ('.stderr(Stdio::null())', '.stderr(Stdio::inherit())'),
        ('        if let Some(group) = &group\n            && group\n'
         '                .cpu_usage_usec()\n'
         '                .map_err(|_| failed("worker CPU accounting unavailable"))?\n'
         '                >= profile.cpu_time_ms * 1000\n        {\n'
         '            return Err(ChronosError::WorkerCpuBudgetExceeded);\n        }',
         '        if let Some(group) = &group {\n'
         '            let usage = group.cpu_usage_usec()\n'
         '                .map_err(|_| failed("worker CPU accounting unavailable"))?;\n'
         '            if usage >= profile.cpu_time_ms * 1000 {\n'
         '                eprintln!("QARES trigger cpu {} {}", start.elapsed().as_micros(), usage);\n'
         '                return Err(ChronosError::WorkerCpuBudgetExceeded);\n'
         '            }\n        }'),
        ('        if start.elapsed() >= wall_time {\n',
         '        if start.elapsed() >= wall_time {\n'
         '            eprintln!("QARES trigger wall {} 0", start.elapsed().as_micros());\n'),
        ('            if !status.success() {\n',
         '            if !status.success() {\n'
         '                use std::os::unix::process::ExitStatusExt;\n'
         '                eprintln!("QARES exit {} {} {} {}", start.elapsed().as_micros(),\n'
         '                    status.code().unwrap_or(-1), status.signal().unwrap_or(-1), output.metadata().map(|m| m.len()).unwrap_or(u64::MAX));\n'),
    ])
    modify(src / "cgroup.rs", [
        ('                    let removal = fs::remove_dir(&self.path);',
         '                    let raw = |name| fs::read_to_string(self.path.join(name))\n'
         '                        .unwrap_or_else(|_| "unavailable".into()).replace(\'\\n\', ",");\n'
         '                    eprintln!("QARES group {}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",\n'
         '                        self.created.elapsed().as_micros(), raw("memory.events.local"),\n'
         '                        raw("cpu.stat"), raw("pids.events.local"), raw("pids.events"),\n'
         '                        raw("memory.peak"), raw("cgroup.events"), raw("memory.max"),\n'
         '                        raw("memory.swap.max"), raw("memory.oom.group"), raw("pids.max"), raw("cpu.max"));\n'
         '                    let removal = fs::remove_dir(&self.path);'),
    ])


def counters(value):
    result = {}
    for record in value.strip(",").split(","):
        key, sep, item = record.partition(" ")
        if sep:
            result[key] = int(item)
    return result


def parse(log):
    groups = re.findall(r"^QARES group (.*)$", log, flags=re.MULTILINE)
    assert len(groups) == 1, log
    duration, oom, cpu, pids_local, pids, peak, lifecycle, mem, swap, oom_group, max_tasks, bandwidth = groups[0].split("|")
    c = {"group_age_at_drain_observation_us": int(duration),
         "memory_local": counters(oom), "cpu": counters(cpu), "pids_local": counters(pids_local),
         "pids": counters(pids), "memory_peak_bytes": int(peak.strip(",")), "events": counters(lifecycle)}
    caps = dict(zip(("memory_max_bytes", "memory_swap_max_bytes", "memory_oom_group", "max_tasks"),
                    [int(value.strip(",")) for value in (mem, swap, oom_group, max_tasks)]))
    caps["cpu_max_usec_period_usec"] = [int(x) for x in bandwidth.strip(",").split()]
    assert caps == {"memory_max_bytes": 160 * 1024 * 1024, "memory_swap_max_bytes": 0,
                    "memory_oom_group": 1, "max_tasks": 16, "cpu_max_usec_period_usec": [100000, 100000]}, caps
    c["kernel_readback"] = caps
    assert c["events"].get("populated") == 0, c
    trigger = re.search(r"^QARES trigger (\w+) (\d+) (\d+)$", log, flags=re.MULTILINE)
    rawexit = re.search(r"^QARES exit (\d+) (-?\d+) (-?\d+) (\d+)$", log, flags=re.MULTILINE)
    if trigger:
        c["supervisor_trigger"] = {"kind": trigger[1], "elapsed_us": int(trigger[2]), "cpu_at_check_us": int(trigger[3])}
    if rawexit:
        c["worker_wrapper_exit"] = dict(zip(("elapsed_us", "status", "signal", "output_bytes"),
                                            map(int, rawexit.groups())))
    return c


def fault_request(stack, runtime, credential, mode, version, operation="csv"):
    body = f"CHRONOS-RND:{mode}".encode()
    stream = stack.enter_context(socket.socket(socket.AF_UNIX))
    stream.settimeout(17)
    stream.connect(str(runtime / "service.sock"))
    response = stack.enter_context(stream.makefile("rb"))
    stream.sendall(f"CHRONOS/{version} gridcraft {credential} {operation} {len(body)}\n".encode())
    if version == 2:
        assert response.readline(256) == b"READY\n"
    stream.sendall(body)
    return response


def run(service, worker, dest):
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    if parent.name != "chronos-ci-sandbox.service" or not (parent / "cgroup.controllers").is_file():
        raise SystemExit("requires the dedicated delegated CHRONOS test unit")
    if len(os.sched_getaffinity(0)) < 2:
        raise SystemExit("requires >=2 runnable CPUs to verify production CPU throttling")
    assert os.sysconf("SC_CLK_TCK") == 100, "CPU fixture assumes 100 user ticks per second"
    found = []
    expected_cap = (8, 512)
    with tempfile.TemporaryDirectory(prefix="chr-lim-") as tmp:
        directory = Path(tmp)
        delayed_observation = directory / "observe-on-exit"
        with tempfile.TemporaryFile() as diagnostic:
            daemon = subprocess.Popen(
                [service, directory, worker, parent, "gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor"],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                env={**os.environ, "CHRONOS_QA_DELAYED_OBSERVATION": str(delayed_observation)},
            )

            def collect():
                # Worker RLIMIT_FSIZE applies to every regular fd, not just stdout.
                # Receiver, not the constrained worker, writes this bounded evidence file.
                saved = 0
                with daemon.stderr:
                    while chunk := os.read(daemon.stderr.fileno(), 4096):
                        kept = chunk[:max(0, 256 * 1024 - saved)]
                        if kept:
                            diagnostic.write(kept)
                            diagnostic.flush()
                            saved += len(kept)

            reader = threading.Thread(target=collect, daemon=True)
            reader.start()

            def drained_log(offset):
                def found_group():
                    data = os.pread(diagnostic.fileno(), 32768, offset)
                    return data if re.search(rb"(?m)^QARES group [^\n]+\n", data) else None
                return until(found_group, seconds=4).decode("utf-8", errors="replace")

            try:
                assert select.select([daemon.stdout], [], [], 12)[0], "startup timeout"
                ready = daemon.stdout.readline(256)
                assert ready.startswith(b"READY "), ready
                runtime = Path(ready.removeprefix(b"READY ").decode().strip())
                credential = (runtime / "gridcraft.token").read_text().strip()
                drained_log(0)  # Startup sandbox probe, before capturing workload evidence.
                # Reject before upload; send only the bounded header, never the over-limit body.
                assert monitor(runtime, "monitor") == (*expected_cap, 0, 0, 0, 0)
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(3)
                    s.connect(str(runtime / "service.sock"))
                    s.sendall(f"CHRONOS/2 gridcraft {credential} csv {LIMIT + 1}\n".encode())
                    with s.makefile("rb") as response:
                        assert response.readline(256) == b"ERR size\n"
                        assert response.readline(1) == b""
                assert monitor(runtime, "admission")[:5] == (0, 0, 0, 0, 0)
                cases = [("oom!", False), ("addr", False), ("cpu!", True), ("pids", False),
                         ("wall", True), ("wall", False), ("out!", False), ("over", True), ("late", True)]
                for index, (mode, detailed) in enumerate(cases):
                    offset = os.fstat(diagnostic.fileno()).st_size
                    start = time.monotonic_ns()
                    if mode in ("over", "late"):
                        delayed_observation.touch(exist_ok=False)
                    with ExitStack() as stack:
                        version = 1 if mode == "out!" else 2
                        operation = "csv-limits" if detailed else "csv"
                        failed = fault_request(stack, runtime, credential, mode, version, operation)
                        ident = job(failed)
                        admitted_at = time.monotonic_ns()
                        code = {"cpu!": b"worker-cpu-budget", "wall": b"worker-wall-deadline",
                                "over": b"worker-cpu-budget", "late": b"worker-wall-deadline"}[mode] if detailed else b"execution"
                        expected_terminal = [b"FAILED", ident] + ([code] if version == 2 else [])
                        assert failed.readline(256).split() == expected_terminal
                        assert failed.readline(1) == b""
                    terminal_at = time.monotonic_ns()
                    assert monitor(runtime, "monitor") == (*expected_cap, index, index + 1, 0, 0)
                    assert not list(parent.glob("chronos-*")), "worker group survived terminal"
                    cap_at = time.monotonic_ns()
                    log = drained_log(offset)
                    peer_offset = os.fstat(diagnostic.fileno()).st_size
                    assert f"QARES worker {mode}\n" in log, log
                    assert "QARES worker unexpected-natural-finish" not in log
                    row = parse(log)
                    if mode == "oom!":
                        assert row["memory_local"]["oom"] > 0 and row["memory_local"]["oom_kill"] > 0, row
                    elif mode == "addr":
                        assert "QARES worker address-space-max-134217728" in log, log
                        assert "QARES worker address-space-allocation-denied" in log, log
                        assert row["memory_local"]["oom_kill"] == 0, row
                    elif mode == "cpu!":
                        assert row["supervisor_trigger"]["kind"] == "cpu", row
                        assert log.count("QARES worker cpu-child-start\n") == 2, log
                        assert row["cpu"]["nr_throttled"] > 0 and row["cpu"]["throttled_usec"] > 0, row
                        row["cpu_budget_overshoot_us"] = row["cpu"]["usage_usec"] - 5_000_000
                        assert row["cpu_budget_overshoot_us"] >= 0, row
                    elif mode == "pids":
                        assert "QARES worker task-create-eagain" in log and row["pids"]["max"] > 0, row
                    elif mode == "wall":
                        assert row["supervisor_trigger"]["kind"] == "wall", row
                        assert row["supervisor_trigger"]["elapsed_us"] >= 10_000_000, row
                    elif mode in ("over", "late"):
                        assert not delayed_observation.exists()
                        exited = re.search(r"(?m)^QARES successful-exit ([0-9]+)$", log)
                        assert exited and "supervisor_trigger" not in row, log
                        row["successful_exit_observation_us"] = int(exited[1])
                        if mode == "over":
                            assert row["successful_exit_observation_us"] < 10_000_000, row
                            row["cpu_budget_overshoot_us"] = row["cpu"]["usage_usec"] - 5_000_000
                            assert row["cpu_budget_overshoot_us"] >= 0, row
                        else:
                            assert row["successful_exit_observation_us"] >= 10_000_000, row
                            assert row["cpu"]["usage_usec"] < 5_000_000, row
                    elif mode == "out!":
                        assert "QARES worker attempt-output-1025" in log and "QARES worker output-cap-absent" not in log, log
                        assert row["worker_wrapper_exit"]["output_bytes"] == 1024, row
                    with ExitStack() as stack:
                        _, peer = session(stack, runtime, "mailcraft", "mail", MAIL)
                        peer_id = job(peer)
                        assert peer.readline(256).strip() == b"OK " + peer_id + f" mail {len(MAIL)} 1 5 0 0".encode()
                        assert peer.readline(1) == b""
                    assert monitor(runtime, "monitor") == (*expected_cap, index + 1, index + 1, 0, 0)
                    drained_log(peer_offset)
                    found.append({"fixture": mode, "protocol": version,
                                  "request_operation": operation,
                                  "expected_and_observed_status": f"FAILED {code.decode()}" if version == 2 else "FAILED",
                                  "submission_to_job_us": (admitted_at - start) // 1000,
                                  "job_to_terminal_us": (terminal_at - admitted_at) // 1000,
                                  "job_to_observed_reservation_recovery_us": (cap_at - admitted_at) // 1000,
                                  "same_authority_peer_completed": True, **row})
            except BaseException:
                print(os.pread(diagnostic.fileno(), 131072, 0).decode("utf-8", errors="replace"))
                raise
            finally:
                daemon.stdin.close()
                try:
                    assert daemon.wait(timeout=20) == 0
                except subprocess.TimeoutExpired:
                    daemon.kill()
                    daemon.wait()
                    raise
                reader.join(timeout=5)
                assert not reader.is_alive(), "diagnostic pipe did not drain"
                if daemon.returncode != 0:
                    print(os.pread(diagnostic.fileno(), 131072, 0).decode("utf-8", errors="replace"))
            assert not list(parent.glob("chronos-*"))
    report = {"revision": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
              "historical_overlay_anchor_revision": REVISION, "kernel": platform.release(),
              "scope": "strict test-only authority/worker archive; production policy unchanged",
              "over_limit_input_rejected_before_upload": True, "trials": found}
    data = json.dumps(report, indent=2) + "\n"
    dest.write_text(data)
    print(data, end="")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="action", required=True)
    sub.add_parser("prepare-overlay").add_argument("archive", type=Path)
    cmd = sub.add_parser("run")
    for name in ("service", "worker", "report"):
        cmd.add_argument(name, type=Path)
    args = p.parse_args()
    if args.action == "prepare-overlay":
        overlay(args.archive)
    else:
        run(args.service.resolve(strict=True), args.worker.resolve(strict=True), args.report)


if __name__ == "__main__":
    main()
