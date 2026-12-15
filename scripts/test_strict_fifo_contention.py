#!/usr/bin/env python3
"""Equal-profile four-identity FIFO check inside the delegated strict CI unit."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import time

from test_strict_worker_recovery import BINS, job, monitor, session, until

ANCHOR = '    let file = File::open("/proc/self/fd/0")?;'
OVERLAY = '''    // Disposable fixture: wait within the ordinary sandbox, then run the parser.
    use std::io::{Read, Seek};
    let mut file = File::open("/proc/self/fd/0")?;
    let mut first = [0u8; 1];
    if file.read(&mut first)? == 1 {
        let millis = match first[0] { b'X' => 3000, b'Y' => 3000, b'Z' => 400, _ => 0 };
        std::thread::sleep(std::time::Duration::from_millis(millis));
    }
    file.rewind()?;'''

def attempt(runtime, parent, names, records):
    a, b, c, d = names
    with ExitStack() as stack:
        def submit(name, initial):
            return session(stack, runtime, name, "csv", initial + b",b\n1,2\n")[1]
        def finish(reader, ident):
            assert reader.readline(256).strip() == b"OK " + ident + b" csv 8 2 2 44"
            assert reader.readline(1) == b"", "duplicate terminal reply"
        def groups():
            return set(parent.glob("chronos-*"))
        before = monitor(runtime, "admission")[1]
        first = submit(a, b"X")
        first_job = job(first)
        first_group, = until(lambda: groups() if len(groups()) == 1 else None, seconds=.7)
        second = submit(b, b"Y")
        second_job = job(second)
        second_group, = until(lambda: groups() - {first_group}, seconds=.7)
        try:
            # Freeze only these two disposable groups. The cgroup remains charged
            # to its existing reservation. Thaw both even if an assertion fails.
            for group in [first_group, second_group]:
                assert group.parent == parent and re.fullmatch(r"chronos-[0-9a-f]{32}", group.name)
                until(lambda: "populated 1" in (group / "cgroup.events").read_text(), seconds=.4)
                stack.callback(thaw, group)
                (group / "cgroup.freeze").write_text("1")
                until(lambda: "frozen 1" in (group / "cgroup.events").read_text(), seconds=.4)
            queued_first_time = time.monotonic()
            q1 = submit(c, b"Z")
            until(lambda: monitor(runtime, "admission")[0] == 1, seconds=.4)
            queued_second_time = time.monotonic()
            q2 = submit(d, b"Z")
            until(lambda: monitor(runtime, "admission")[0] == 2, seconds=.4)
            assert monitor(runtime, "monitor")[:2] == (6, 128)
            saturated_since = time.monotonic()
            samples = 0
            # Maintain a deliberate queue-depth-two plateau on slower runners.
            # Neither the original 15% floor nor service deadline is relaxed.
            while time.monotonic() - saturated_since < .85:
                assert monitor(runtime, "admission")[0] == 2, "queue drained while held"
                samples += 1
                time.sleep(.04)
            saturated_ms = (time.monotonic() - saturated_since) * 1000
            assert samples >= 5
            # Stop one fixture cgroup to release its capacity: cleanup must
            # complete before a queued peer appears. A frozen group can be killed.
            (first_group / "cgroup.kill").write_text("1")
            assert first.readline(256).split() == [b"FAILED", first_job]
            winner = job(q1)
            first_wait = time.monotonic() - queued_first_time
            assert not select.select([q2], [], [], 0)[0], "later waiter bypassed the FIFO head"
            assert first_group not in groups()
            finish(q1, winner)
            follower = job(q2)
            second_wait = time.monotonic() - queued_second_time
            finish(q2, follower)
            thaw(second_group)
            finish(second, second_job)
            assert len({first_job, second_job, winner, follower}) == 4
            assert monitor(runtime, "admission")[1] == before + 4
            assert monitor(runtime, "monitor")[:2] == (8, 512)
            assert not groups()
            records.append({"fifo_order": [c, d], "queue_depth_two_samples": samples,
                            "queue_depth_two_ms": round(saturated_ms, 2), "submit_to_job_ms": [round(first_wait*1000, 2),
                                                                       round(second_wait*1000, 2)]})
        finally:
            thaw(first_group)
            thaw(second_group)

def thaw(group):
    try:
        with (group / "cgroup.freeze").open("w") as f:
            f.write("0")
    except FileNotFoundError:
        pass

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("worker", type=Path)
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--seconds", type=int, choices=[5, 30, 120, 600], default=5)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.prepare:
        src = args.worker / "integrations/craft/src/bin/chronos-craft-worker.rs"
        old = src.read_text()
        assert old.count(ANCHOR) == 1
        src.write_text(old.replace(ANCHOR, OVERLAY))
        return
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    assert parent.name == "chronos-ci-sandbox.service" and (parent / "cgroup.controllers").is_file()
    records = []
    with tempfile.TemporaryDirectory(prefix="chronos-fifo-") as directory:
        names = ["grid-a", "mail-a", "grid-b", "mail-b"]
        daemon = subprocess.Popen([BINS / "chronos-craft-service", directory, args.worker, parent,
                                   *[name + ":csv" for name in names], "chronos-monitor:monitor"],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        try:
            assert select.select([daemon.stdout], [], [], 10)[0], "strict startup timeout"
            ready = daemon.stdout.readline(256).decode().strip()
            assert ready.startswith("READY "), ready
            runtime = Path(ready.removeprefix("READY "))
            start = time.monotonic()
            while time.monotonic() - start < args.seconds:
                shift = len(records) % 4
                attempt(runtime, parent, names[shift:] + names[:shift], records)
            elapsed = time.monotonic() - start
            count = len(records)
            saturation_fraction = sum(r["queue_depth_two_ms"] for r in records) / (elapsed * 1000)
            assert monitor(runtime, "monitor") == (8, 512, 3*count, count, 0, 0)
            waiting, admitted, rejected, timed_out, abandoned, peak, maximum = monitor(runtime, "admission")
            assert (waiting, admitted, rejected, timed_out, abandoned, peak) == (0, 4*count, 0, 0, 0, 2)
        finally:
            daemon.stdin.close()
            try:
                assert daemon.wait(timeout=15) == 0
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
                raise
    result = {"revision": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
              "seconds_requested": args.seconds, "elapsed_seconds": elapsed, "rounds": records,
              "counter": {"admitted": admitted, "completed": 3*count, "intentional_failures": count,
                          "peak_waiting": peak, "max_wait_us_reported": maximum},
              "queue_depth_two_fraction": saturation_fraction,
              "slots_recovered": 8, "worker_cgroups_remaining": len(list(parent.glob("chronos-*")))}
    assert result["worker_cgroups_remaining"] == 0
    report = json.dumps(result, indent=2) + "\n"
    args.output.write_text(report)
    print(report, end="")
    assert saturation_fraction >= .15, saturation_fraction

if __name__ == "__main__":
    main()
