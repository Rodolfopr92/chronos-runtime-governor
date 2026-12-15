#!/usr/bin/env python3
"""Bounded CSV/MIME load through pinned real CLIs and one strict authority."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import re
import selectors
import socket
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
BINS = ROOT / "integrations/craft/target/debug"
ADMISSION = "waiting admitted rejected timed_out abandoned peak_waiting max_wait_usec".split()
STATE = "slots memory_mib completed failed cancelled timed_out".split()


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def delegated_parent():
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    membership = Path("/proc/self/cgroup").read_text().strip()
    require(
        parent.name == "chronos-ci-sandbox.service"
        and parent.is_relative_to("/sys/fs/cgroup")
        and membership == "0::/" + str((parent / "supervisor").relative_to("/sys/fs/cgroup"))
        and {"cpu", "memory", "pids"} <= set((parent / "cgroup.subtree_control").read_text().split()),
        "requires the dedicated delegated chronos-ci-sandbox unit; no trusted fallback",
    )
    require(not groups(parent), "unexpected initial worker groups in the dedicated unit")
    return parent


def groups(parent):
    return sorted(p.name for p in parent.glob("chronos-*") if p.is_dir())


def metrics(directory, command, prefix, fields):
    token = (directory / "chronos-monitor.token").read_text()
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(3)
        client.connect(str(directory / "service.sock"))
        client.sendall(f"CHRONOS/2 chronos-monitor {token} {command} 0\n".encode())
        with client.makefile("rb") as reply:
            words = reply.readline(192).decode().split()
            require(words[:2] == [prefix, "2"] and len(words) == len(fields) + 2,
                    "invalid read-only monitor response")
            result = dict(zip(fields, map(int, words[2:])))
            if command == "monitor":
                apps = {}
                for _ in range(3):
                    row = reply.readline(192).decode().split()
                    if row == ["END"]:
                        break
                    require(len(row) == 5 and row[0] == "APP", "invalid monitor app row")
                    apps[row[1]] = list(map(int, row[2:]))
                else:
                    raise RuntimeError("monitor response missing END")
                require(set(apps) == {"gridcraft", "mailcraft"}, "unexpected monitor app set")
                result["apps"] = apps
            return result


def distro(values):
    if not values:
        return None
    values = sorted(values)
    result = {f"p{p}_ms": round(values[math.ceil(len(values) * p / 100) - 1], 3)
              for p in (50, 95, 99)}
    return {**result, "max_ms": round(values[-1], 3), "n": len(values)}


def one_job(exe, parent, fixture, expected):
    start = time.monotonic()
    accepted = None
    lines = []
    buffers = {0: b"", 1: b""}
    try:
        with subprocess.Popen(
            [exe, "chronos-profile", str(parent), str(fixture)],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        ) as child, selectors.DefaultSelector() as io:
            io.register(child.stdout, selectors.EVENT_READ, 0)
            io.register(child.stderr, selectors.EVENT_READ, 1)
            try:
                while io.get_map():
                    remaining = start + 25 - time.monotonic()
                    if remaining <= 0:
                        return {"outcome": "unknown", "reason": "CLI watchdog expired"}
                    for key, _ in io.select(remaining):
                        chunk = os.read(key.fd, 1024)
                        if not chunk:
                            io.unregister(key.fileobj)
                            continue
                        buffers[key.data] += chunk
                        require(len(buffers[key.data]) <= 4096, "unexpected CLI output size")
                        if key.data == 0:
                            while b"\n" in buffers[0]:
                                line, buffers[0] = buffers[0].split(b"\n", 1)
                                lines.append(line)
                                require(len(lines) <= 2, "unexpected extra CLI output")
                                if len(lines) == 1 and line.startswith(b"JOB "):
                                    accepted = time.monotonic()
                status = child.wait(timeout=max(.001, start + 25 - time.monotonic()))
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        return {"outcome": "unknown", "reason": "CLI watchdog expired"}
    elapsed = (time.monotonic() - start) * 1000
    if status:
        # The pilot does not expose typed runtime failure/cancellation. Do not
        # guess a terminal result from its generic nonzero exit or replay it.
        return {"outcome": "unknown", "reason": "CLI returned no validated terminal result"}
    require(accepted is not None and not buffers[0] and len(lines) == 2,
            "missing acceptance or terminal CLI response")
    job_id = str(uuid.UUID(lines[0][4:].decode()))
    require(lines[1] == f"OK {job_id} {expected}".encode(), "incorrect fixture result")
    return {"outcome": "completed", "job_id": job_id,
            "submit_to_job_ms": (accepted - start) * 1000, "end_to_end_ms": elapsed}


def proc_sample(pid):
    base = Path("/proc") / str(pid)
    out = {"fds": len(list((base / "fd").iterdir()))}
    stat_fields = (base / "stat").read_text().rsplit(")", 1)[1].split()
    out["sampled_cpu_ticks"] = int(stat_fields[11]) + int(stat_fields[12])
    for line in (base / "status").read_text().splitlines():
        label, _, value = line.partition(":")
        if label in {"VmRSS", "Threads"}:
            out[{"VmRSS": "rss_kib", "Threads": "threads"}[label]] = int(value.split()[0])
        if label in {"voluntary_ctxt_switches", "nonvoluntary_ctxt_switches"}:
            out[label] = int(value)
    return out


def key_values(path):
    return {k: int(v) for k, v in (line.split() for line in path.read_text().splitlines())}


def total_or_null(rows, field):
    if not rows or any(field not in row for row in rows):
        return None
    return sum(row[field] for row in rows)


def telemetry(lines):
    rows = []
    for line in lines:
        if not line.startswith("CHRONOS_RESOURCE "):
            continue
        require("ResourceObservation {" in line, "worker-group telemetry unavailable")
        rows.append({key: int(value) for key, value in re.findall(
            r"(\w+): (?:Some\()?(\d+)", line)})
    return rows


def section(elapsed, seconds):
    """Same normalized 5-window mix for every progressive duration."""
    return ("steady", "burst", "grid-heavy", "mail-heavy", "idle")[
        min(4, int(5 * elapsed / seconds))]


def soak(options, report):
    try:
        cgroup = delegated_parent()
    except (KeyError, OSError, RuntimeError) as error:
        report["status"] = "BLOCKED"
        report["blocker"] = "strict dedicated cgroup prerequisites unavailable"
        raise RuntimeError(report["blocker"]) from error
    samples, outcomes, ids = [], [], set()
    submitted = Counter()
    report["submitted_by_app"] = submitted
    report["dedicated_unit_cpu_stat_before"] = key_values(cgroup / "cpu.stat")
    report["dedicated_unit_memory_events_before"] = key_values(cgroup / "memory.events")
    report.update(execution_path="strict cgroup v2 plus Bubblewrap; actual CLI processes",
                  target_duration_seconds=options.seconds, jobs=outcomes, samples=samples)
    with (tempfile.TemporaryDirectory() as tmp,
          tempfile.TemporaryFile() as stdout,
          tempfile.TemporaryFile() as diagnostics):
        parent = Path(tmp)
        staging = parent / "staging"
        staging.mkdir(mode=0o700)
        csv = parent / "sample.csv"
        csv.write_bytes(b"a,b,c\n" + b"1,2,3\n" * 30_000)
        mail = parent / "sample.eml"
        mail.write_bytes(
            b"MIME-Version: 1.0\r\nContent-Type: application/octet-stream\r\n"
            b"Content-Disposition: attachment; filename=sample.bin\r\n"
            b"Content-Transfer-Encoding: base64\r\n\r\n" + b"YWJj\r\n" * 20000
        )
        commands = {"gridcraft": (options.grid_cli, csv, "csv 30001 3"),
                    "mailcraft": (options.mail_cli, mail, "mail 1 1")}
        offset = 0
        failure = None
        with subprocess.Popen(
            [str(options.bins / "chronos-craft-service"), str(parent), str(options.bins / "chronos-craft-worker"),
             str(cgroup), "gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor"],
            stdin=subprocess.PIPE, stdout=stdout, stderr=diagnostics,
            env={**os.environ, "CHRONOS_RESOURCE_TELEMETRY": "1", "TMPDIR": str(staging)},
        ) as daemon:
            try:
                deadline = time.monotonic() + 15
                while not (parent / "current").is_file():
                    require(daemon.poll() is None and time.monotonic() < deadline,
                            "strict authority startup/watchdog failed")
                    time.sleep(.025)
                directory = parent / (parent / "current").read_text().strip()
                ready_lines = b""
                while f"READY {directory}\n".encode() not in ready_lines:
                    require(daemon.poll() is None and time.monotonic() < deadline,
                            "strict authority never published READY")
                    ready_lines = os.pread(stdout.fileno(), 4096, 0)
                    time.sleep(.025)
                offset = os.fstat(diagnostics.fileno()).st_size
                before = metrics(directory, "admission", "ADMISSION", ADMISSION)
                state_before = metrics(directory, "monitor", "STATE", STATE)
                report.update(admission_before=before, state_before=state_before)
                launched = time.monotonic()
                submit_after = dict.fromkeys(commands, launched)
                inflight = {}
                next_sample = launched
                stop_submitting = False
                with ThreadPoolExecutor(max_workers=2) as pool:
                    while time.monotonic() - launched < options.seconds or inflight:
                        now = time.monotonic()
                        elapsed = min(options.seconds, now - launched)
                        profile = section(elapsed, options.seconds)
                        for app, (future, submitted_in) in list(inflight.items()):
                            if not future.done():
                                continue
                            del inflight[app]
                            try:
                                record = future.result()
                            except (RuntimeError, ValueError, OSError):
                                record = {"outcome": "unknown", "reason": "harness or CLI output check failed"}
                            record.update(app=app, workload_window=submitted_in)
                            if record["outcome"] == "completed":
                                if record["job_id"] in ids:
                                    record["outcome"] = "duplicate"
                                ids.add(record.pop("job_id"))
                            if record["outcome"] != "completed":
                                stop_submitting = True
                            outcomes.append(record)
                        if not stop_submitting and elapsed < options.seconds and profile != "idle":
                            for app, (exe, fixture, expected) in commands.items():
                                if app in inflight or now < submit_after[app]:
                                    continue
                                gap = .25
                                if profile == "burst":
                                    gap = .05
                                elif profile in {"grid-heavy", "mail-heavy"}:
                                    gap = .05 if profile.startswith(app[:4]) else .7
                                inflight[app] = (pool.submit(one_job, exe, parent, fixture, expected),
                                                 profile)
                                submitted[app] += 1
                                submit_after[app] = now + gap
                        if now >= next_sample:
                            samples.append({
                                "elapsed_ms": round(elapsed * 1000),
                                "profile": profile,
                                "authority_process": proc_sample(daemon.pid),
                                "admission": metrics(directory, "admission", "ADMISSION", ADMISSION),
                                "worker_group_count": len(groups(cgroup)),
                                "dedicated_unit_pids": int((cgroup / "pids.current").read_text()),
                                "dedicated_unit_memory_bytes": int((cgroup / "memory.current").read_text()),
                            })
                            next_sample = now + .25
                        if stop_submitting and not inflight:
                            break
                        time.sleep(.01)
                report["elapsed_seconds"] = round(time.monotonic() - launched, 3)
                after = metrics(directory, "admission", "ADMISSION", ADMISSION)
                state_after = metrics(directory, "monitor", "STATE", STATE)
                report.update(admission_after=after, state_after=state_after)
                report["totals"] = dict(Counter(row["outcome"] for row in outcomes))
                report["per_app"] = {}
                for app in commands:
                    rows = [r for r in outcomes if r["app"] == app and r["outcome"] == "completed"]
                    report["per_app"][app] = {
                        "success_count": len(rows),
                        "successes_per_wall_second": round(len(rows) / report["elapsed_seconds"], 3),
                        "outcomes_by_window": dict(Counter(r["workload_window"] for r in rows)),
                        "submit_to_cli_job_observed": distro([r["submit_to_job_ms"] for r in rows]),
                        "end_to_end": distro([r["end_to_end_ms"] for r in rows]),
                    }
                count = len(outcomes)
                require(all(report["per_app"][app]["success_count"] > 0 for app in commands),
                        "no successful observation for one or more CLIs")
                require(len(ids) == count == sum(submitted.values())
                        and report["totals"] == {"completed": count},
                        "unexplained, duplicate, or lost terminal outcome; never retried")
                require(after["waiting"] == 0 and after["admitted"] - before["admitted"] == count
                        and all(after[k] == before[k] for k in ("rejected", "timed_out", "abandoned")),
                        "admission counters did not reconcile")
                require(state_after["completed"] - state_before["completed"] == count
                        and all(state_after[k] == state_before[k]
                                for k in ("slots", "memory_mib", "failed", "cancelled", "timed_out", "apps")),
                        "terminal/capacity counters did not reconcile")
            except Exception as error:
                # Keep the original failure while still collecting shutdown
                # observations and generating a sanitized evidence artifact.
                failure = error
                report["failure"] = str(error) if type(error) is RuntimeError else type(error).__name__
            finally:
                daemon.stdin.close()
                try:
                    report["authority_exit"] = daemon.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    daemon.kill()
                    report["authority_exit"] = daemon.wait(timeout=5)
                    report["shutdown_watchdog"] = True
        report["remaining_worker_groups"] = groups(cgroup)
        report["remaining_runtime_files"] = sorted(
            p.name for p in parent.iterdir() if p.name not in {"sample.csv", "sample.eml", "authority.lock", "staging"})
        report["remaining_visible_staging_entries"] = sorted(p.name for p in staging.iterdir())
        diagnostics.seek(0)
        diagnostic_bytes = diagnostics.read()
        lines = diagnostic_bytes[offset:].decode().splitlines()
        rows = telemetry(lines)
        report["completion_notify_marker"] = diagnostic_bytes.splitlines().count(b"CHRONOS_NOTIFY_MODE eventfd")
        report["clock_ticks_per_second"] = os.sysconf("SC_CLK_TCK")
        phases = {op: [] for op in ("csv", "mail")}
        for line in lines:
            if line.startswith("CHRONOS_PHASE_US "):
                _, operation, *values = line.split()
                sample = tuple(int(value) for value in values)
                require(operation in phases and len(sample) == 6 and min(sample) >= 0,
                        "invalid phase trace")
                phases[operation].append(sample)
        phase_names = ("authenticated_request_header", "staging_upload", "submit_fair", "admit_to_wait_ready",
                       "wait_ready_to_session_observed", "observed_to_terminal_write")
        report["authority_phases_ms"] = {
            op: {"samples": len(samples), **{
                name: distro([sample[i] / 1000 for sample in samples])
                for i, name in enumerate(phase_names)}}
            for op, samples in phases.items() if samples}
        nested = {op: [] for op in ("csv", "mail")}
        worker_names = ("private_copy_and_output_setup", "cgroup_create",
                        "launcher_create", "spawn_return_to_exit_observation",
                        "descendant_drain_final_accounting_removal")
        for line in lines:
            if line.startswith("CHRONOS_WORKER_PHASE_US "):
                _, operation, *values = line.split()
                sample = tuple(map(int, values))
                require(operation in nested and len(sample) == len(worker_names)
                        and min(sample) >= 0, "invalid worker phase trace")
                nested[operation].append(sample)
        report["worker_phases_ms"] = {
            op: {"samples": len(samples), **{
                name: distro([sample[i] / 1000 for sample in samples])
                for i, name in enumerate(worker_names)}}
            for op, samples in nested.items() if samples}
        report["phase_trace_opt_in"] = os.environ.get("CHRONOS_CRAFT_PHASE_TRACE") == "1"
        if failure is None:
            if report["phase_trace_opt_in"]:
                require(all(phases.values()) and sum(map(len, phases.values())) == len(ids),
                        "authority traces did not reconcile to successful CLI jobs")
                require(all(nested.values()) and sum(map(len, nested.values())) == len(ids),
                        "worker traces did not reconcile to successful CLI jobs")
            else:
                require(not any(phases.values()) and not any(nested.values()), "authority tracing unexpectedly enabled")
        report["worker_groups"] = {
            "observations": len(rows),
            "peak_charged_memory_bytes": max((r["memory_peak_bytes"] for r in rows
                                              if "memory_peak_bytes" in r), default=None),
            **{k: total_or_null(rows, k) for k in ("cpu_usec", "cpu_throttled_usec",
                                                  "oom_kills", "cpu_pressure_some_usec",
                                                  "memory_pressure_some_usec")},
        }
        report["unclassified_submissions"] = sum(submitted.values()) - len(outcomes)
        report["dedicated_unit_cpu_stat_after"] = key_values(cgroup / "cpu.stat")
        report["dedicated_unit_memory_events_after"] = key_values(cgroup / "memory.events")
        require(report["authority_exit"] == 0 and not report["remaining_worker_groups"]
                and not report["remaining_runtime_files"] and not report["remaining_visible_staging_entries"],
                "strict shutdown left resources or failed")
        if failure is not None:
            raise failure
        require(len(rows) == len(ids) and all("cpu_usec" in row for row in rows),
                "missing worker-group teardown observations")
        require(report["worker_groups"]["oom_kills"] == 0
                and all(0 < r.get("memory_peak_bytes", 0) <= 160 * 1024 * 1024 for r in rows),
                "missing memory accounting, unexpected OOM, or charged peak exceeds ceiling")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("grid_cli", type=lambda path: Path(path).resolve(strict=True))
    parser.add_argument("mail_cli", type=lambda path: Path(path).resolve(strict=True))
    parser.add_argument("--seconds", type=int, required=True, choices=(5, 30, 120, 600))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--bins", type=lambda p: Path(p).resolve(strict=True), default=BINS)
    options = parser.parse_args()
    report = {"git_head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
              "kernel_release": os.uname().release, "machine": os.uname().machine,
              "limits": ["one in-flight CLI per app", "no intentional cancellation or rejection in this success soak"],
              "interpretation": [
                  "Submit-to-JOB includes process startup, capabilities probe, staging and upload; not exact admission latency.",
                  "Authority RSS is process-only. Worker group charged peaks are not process RSS or an aggregate simultaneous peak.",
                  "Service admission max is a server observation but has no per-job percentiles.",
                  "Two jobs fit the tested policy; this workload cannot establish FIFO ordering under a queued peer. See the contention test.",
                  "Idle samples and dedicated test-unit statistics include the harness and CLI processes where labeled."],
              "status": "FAIL"}
    try:
        soak(options, report)
        report["status"] = "PASS"
    finally:
        options.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
