#!/usr/bin/env python3
"""Operational failure of one disposable trusted test child; never a live worker."""
from contextlib import ExitStack
import argparse
import os
from pathlib import Path
import re
import select
import shlex
import signal
import socket
import subprocess
import tempfile
import threading
from concurrent.futures import ThreadPoolExecutor
import time

ROOT = Path(__file__).resolve().parents[1]
BINS = ROOT / "integrations/craft/target/debug"
CSV = b"a,b\n1,2\n"
MAIL = b"Content-Type: text/plain\r\n\r\nhello"


def until(fn, seconds=4):
    over = time.monotonic() + seconds
    while time.monotonic() < over:
        result = fn()
        if result:
            return result
        time.sleep(.01)
    raise AssertionError("controlled strict fixture deadline")


def session(stack, directory, role, action, body=b"", *, version=1):
    stream = stack.enter_context(socket.socket(socket.AF_UNIX))
    stream.settimeout(6)
    stream.connect(str(directory / "service.sock"))
    token = (directory / f"{role}.token").read_text().strip()
    stream.sendall(f"CHRONOS/{version} {role} {token} {action} {len(body)}\n".encode() + body)
    return stream, stack.enter_context(stream.makefile("rb"))


def monitor(directory, action):
    with ExitStack() as stack:
        _, reader = session(stack, directory, "chronos-monitor", action, version=2)
        line = reader.readline(256).split()
        assert line[:2] == [{"monitor": b"STATE", "admission": b"ADMISSION"}[action], b"2"], line
        if action == "monitor":
            while reader.readline(256) != b"END\n":
                if not reader.peek(1):
                    raise AssertionError("incomplete monitor response")
        return tuple(map(int, line[2:]))


def open_group(stack, parent, marker):
    def read_marker():
        if not marker.exists():
            return None
        words = marker.read_text().split()
        return words if len(words) == 3 else None

    group, process, descendant = until(read_marker)
    group = Path(group)
    assert group.parent == parent and re.fullmatch(r"chronos-[0-9a-f]{32}", group.name)
    pids = [int(process), int(descendant)]
    assert all(pid > 1 for pid in pids) and len(set(pids)) == 2
    assert set(pids).issubset(map(int, (group / "cgroup.procs").read_text().split()))
    pidfds = [os.pidfd_open(pid) for pid in pids]
    for fd in pidfds:
        stack.callback(os.close, fd)
    return group, pidfds


def gone(group):
    try:
        return "populated 0" in (group / "cgroup.events").read_text()
    except FileNotFoundError:
        return True


def job(reader):
    start, ident = reader.readline(256).split()
    assert start == b"JOB" and re.fullmatch(rb"[0-9a-f-]{36}", ident)
    return ident


def exercise(parent, failed_app, peer_app, operation, peer_op, pilot=None, queued_pilot=None, race_pilot=None, admitted_exit_pilot=None):
    with tempfile.TemporaryDirectory(prefix="chronos-strict-recovery-") as scratch, ExitStack() as stack:
        base = Path(scratch)
        runtime = base / "runtime"
        runtime.mkdir(mode=0o700)
        fixture = base / "worker"
        actual = shlex.quote(str(BINS / "chronos-craft-worker"))
        state = shlex.quote(str(base))
        operations = f'[ "$4" = {operation} ]'
        if admitted_exit_pilot:
            operations = f'( {operations} || [ "$4" = {peer_op} ] )'
        fixture.write_text(
            "#!/bin/sh\nset -eu\n"
            f'if [ "$1" = --join-cgroup ] && {operations} && [ ! -e {state}/allow-native ]; then\n'
            f"  if /usr/bin/mkdir {state}/first 2>/dev/null; then marker={state}/first; "
            f"elif /usr/bin/mkdir {state}/second 2>/dev/null; then marker={state}/second; "
            f"else /usr/bin/mkdir {state}/third; marker={state}/third; fi\n"
            '  printf "%s" "$$" > "$2/cgroup.procs"\n'
            '  /usr/bin/sleep 30 & child=$!\n'
            '  printf "%s %s %s\\n" "$2" "$$" "$child" > "$marker/ready"\n'
            '  wait "$child"\n'
            "fi\n"
            f'exec {actual} "$1" "$2" {actual} "$4"\n'
        )
        fixture.chmod(0o700)
        daemon = subprocess.Popen(
            [str(BINS / "chronos-craft-service"), str(runtime), str(fixture), str(parent),
             f"{failed_app}:{operation}", f"{peer_app}:{peer_op}",
             f"qa-blocker:{operation}", "chronos-monitor:monitor"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )
        try:
            assert select.select([daemon.stdout], [], [], 10)[0], "strict service startup timeout"
            ready = daemon.stdout.readline(256).decode().strip()
            assert ready.startswith("READY "), "strict service did not publish readiness"
            directory = Path(ready.removeprefix("READY "))
            assert directory.parent == runtime
            body = CSV if operation == "csv" else MAIL
            if pilot:
                verify_pilot(stack, parent, base, runtime, directory, pilot, operation, body)
                return
            first_stream, first = session(stack, directory, failed_app, operation, body)
            failed_job = job(first)
            failing_group, failed_fds = open_group(stack, parent, base / "first/ready")
            pending_blocker, second = session(stack, directory, "qa-blocker", operation, body)
            blocker_job = job(second)
            blocker_group, _ = open_group(stack, parent, base / "second/ready")
            assert monitor(directory, "monitor")[:2] == (6, 128)
            if admitted_exit_pilot:
                return admitted_then_exit(stack, parent, base, runtime, directory, admitted_exit_pilot,
                                          peer_app, peer_op, first_stream, first, failed_job, failing_group,
                                          pending_blocker, second, blocker_job, blocker_group)
            if race_pilot:
                return race_release_and_exit(parent, base, runtime, directory, race_pilot, peer_app,
                                             peer_op, failed_fds[0], first, failed_job,
                                             pending_blocker, second, blocker_job)
            if queued_pilot:
                payload = base / "queued-pilot"
                payload.write_bytes(MAIL if peer_op == "mail" else CSV)
                env = os.environ.copy()
                env.pop("CHRONOS_PILOT_VERIFY_CANCEL", None)
                queued_at = time.monotonic()
                with subprocess.Popen([queued_pilot, "chronos-profile", runtime, payload],
                                      env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as queued:
                    try:
                        until(lambda: monitor(directory, "admission")[0] == 1, seconds=1.4)
                        queued.kill()
                        out, err = queued.communicate(timeout=3)
                        assert queued.returncode < 0 and not out and not err, (out, err)
                        until(lambda: monitor(directory, "admission")[4] == 1, seconds=1)
                    finally:
                        if queued.poll() is None:
                            queued.kill()
                            queued.communicate()
                waiting, admitted, rejected, timed_out, abandoned, *_ = monitor(directory, "admission")
                assert (waiting, admitted, rejected) == (0, 2, 0)
                assert (timed_out, abandoned) == (0, 1)
                assert monitor(directory, "monitor") == (6, 128, 0, 0, 0, 0)
                assert not gone(failing_group) and not gone(blocker_group)
                print(f"{peer_app} disconnected while queued: timeouts={timed_out}, abandoned={abandoned}; no admission", flush=True)
            peer_stream, peer = session(stack, directory, peer_app, peer_op, MAIL if peer_op == "mail" else CSV)
            if queued_pilot:
                # Preserve a genuine half-close; the peer will still read its result.
                peer_stream.shutdown(socket.SHUT_WR)
            until(lambda: monitor(directory, "admission")[0] == 1, seconds=1.4)
            assert not gone(failing_group) and not gone(blocker_group)
            signal.pidfd_send_signal(failed_fds[0], signal.SIGKILL)
            assert first.readline(256).split() == [b"FAILED", failed_job]
            assert first.readline(1) == b"", "duplicate terminal data"
            peer_job = job(peer)
            if queued_pilot:
                assert time.monotonic() - queued_at < 2, "capacity did not recover before original deadline"
                assert monitor(directory, "admission")[:5] == (0, 3, 0, 0, 1)
            assert gone(failing_group) and not gone(blocker_group)
            assert len(select.select(failed_fds, [], [], 0)[0]) == 2
            expected = (b"csv 8 2 2 44" if peer_op == "csv"
                        else f"mail {len(MAIL)} 1 5 0 0".encode())
            assert peer.readline(256).strip() == b"OK " + peer_job + b" " + expected
            assert peer.readline(1) == b"", "duplicate terminal data"
            pending_blocker.sendall(b"C")
            assert second.readline(256).split() == [b"CANCELLED", blocker_job]
            until(lambda: monitor(directory, "monitor")[:2] == (8, 512))
            assert monitor(directory, "monitor")[2:] == (1, 1, 1, 0)
            assert monitor(directory, "admission")[0] == 0
            assert gone(blocker_group)
            print(f"{failed_app} fixture child died; {peer_app} passed on the same strict authority", flush=True)
        finally:
            daemon.stdin.close()
            try:
                assert daemon.wait(timeout=15) == 0
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
                raise
            assert not (runtime / "current").exists(), "discovery survived clean stop"
            assert not list(parent.glob("chronos-*")), "worker cgroup survived clean stop"



def verify_pilot(stack, parent, base, runtime, directory, pilot, operation, body):
    document = base / ("synthetic.csv" if operation == "csv" else "synthetic.eml")
    document.write_bytes(body)
    command = [str(pilot), "chronos-profile", str(runtime), str(document)]
    env = {key: value for key, value in os.environ.items() if key != "CHRONOS_PILOT_VERIFY_CANCEL"}
    client = subprocess.Popen(
        command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        env={**env, "CHRONOS_PILOT_VERIFY_CANCEL": "1"},
    )
    try:
        assert select.select([client.stdout], [], [], 4)[0], "pilot admission deadline"
        ident = job(client.stdout)
        group, fds = open_group(stack, parent, base / "first/ready")
        assert monitor(directory, "monitor")[:2] == (7, 320)
        before = monitor(directory, "admission")
        assert before[:5] == (0, 1, 0, 0, 0), before
        busy = subprocess.run(command, capture_output=True, timeout=4, env=env)
        assert busy.returncode != 0 and b"Busy" in busy.stderr and b"JOB " not in busy.stdout
        assert monitor(directory, "admission") == before
        requested = time.monotonic()
        stdout, stderr = client.communicate(input=b"CANCEL\n", timeout=7)
        observed = time.monotonic()
        assert client.returncode == 0, stderr
        assert stdout.splitlines() == [b"CANCEL_REQUESTED Sent", b"CANCELLED " + ident], stdout
        assert gone(group) and len(select.select(fds, [], [], 0)[0]) == 2
        until(lambda: monitor(directory, "monitor")[:2] == (8, 512))
        # Snapshot before the test harness requests any explicit retry.
        # A wire grant is counted even though this accepted job was cancelled.
        assert monitor(directory, "admission") == before
        assert monitor(directory, "monitor") == (8, 512, 0, 0, 1, 0)
        assert not list(parent.glob("chronos-*")), "worker group survived cancellation"
        assert document.read_bytes() == body, "caller input changed"
        (base / "allow-native").touch()
        retry = subprocess.run(command, capture_output=True, timeout=7, env=env, check=True)
        lines = retry.stdout.splitlines()
        assert len(lines) == 2 and lines[0].startswith(b"JOB ")
        retry_id = lines[0][4:]
        expected = b"csv 2 2" if operation == "csv" else b"mail 1 0"
        assert retry_id != ident and lines[1] == b"OK " + retry_id + b" " + expected
        assert monitor(directory, "monitor") == (8, 512, 1, 0, 1, 0)
        assert monitor(directory, "admission")[:5] == (0, 2, 0, 0, 0)
        print(f"{pilot.name}: active cancellation acknowledged; Busy observed; one explicit retry succeeded; "
              f"client_cancel_to_exit_ms={(observed-requested)*1000:.3f}",
              flush=True)
    finally:
        if client.poll() is None:
            client.kill()
            client.communicate()

def race_release_and_exit(parent, base, runtime, directory, pilot, role, operation,
                          failed_fd, first, failed_id, blocker, second, blocker_id):
    body = MAIL if operation == "mail" else CSV
    document = base / "race-input"
    document.write_bytes(body)
    env = os.environ.copy()
    env.pop("CHRONOS_PILOT_VERIFY_CANCEL", None)
    with subprocess.Popen([pilot, "chronos-profile", runtime, document], env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as client:
        try:
            until(lambda: monitor(directory, "admission")[:5] == (1, 2, 0, 0, 0), seconds=1.4)
            gate = threading.Barrier(2)

            def trigger(action):
                gate.wait(timeout=2)
                action()

            # Neither trigger waits for the other's system call or observation.
            # The first worker is disposed using its previously verified pidfd.
            with ThreadPoolExecutor(max_workers=2) as pool:
                release = pool.submit(trigger, lambda: signal.pidfd_send_signal(failed_fd, signal.SIGKILL))
                disconnect = pool.submit(trigger, client.kill)
                release.result(timeout=3)
                disconnect.result(timeout=3)
            out, err = client.communicate(timeout=5)
            assert client.returncode in (-signal.SIGKILL, 0), (out, err, client.returncode)
            assert first.readline(256).split() == [b"FAILED", failed_id]
            assert first.readline(1) == b"", "duplicate blocker terminal"
        finally:
            if client.poll() is None:
                client.kill()
                client.communicate()

    blocker.sendall(b"C")
    assert second.readline(256).split() == [b"CANCELLED", blocker_id]
    until(lambda: monitor(directory, "monitor")[:2] == (8, 512), seconds=8)
    waiting, admitted, rejected, timeout, abandoned, *_ = monitor(directory, "admission")
    slots, memory, completed, failed, cancelled, terminal_timeout = monitor(directory, "monitor")
    assert (waiting, rejected, timeout, failed, terminal_timeout) == (0, 0, 0, 1, 0)
    assert slots == 8 and memory == 512
    observed = (admitted, abandoned, completed, cancelled)
    valid = {(2, 1, 0, 1): "abandoned-before-admission",
             (3, 0, 0, 2): "admitted-then-cancelled",
             (3, 0, 1, 1): "admitted-and-completed"}
    assert observed in valid, observed
    if client.returncode == 0:
        assert valid[observed] == "admitted-and-completed"
        lines = out.splitlines()
        assert len(lines) == 2 and lines[0].startswith(b"JOB ") and not err
        expected = b"csv 2 2" if operation == "csv" else b"mail 1 0"
        assert lines[1] == b"OK " + lines[0][4:] + b" " + expected
    assert not list(parent.glob("chronos-*")), "worker group survived race drain"

    # Distinct input, not a replay of a possibly completed submission.
    fresh = base / "fresh-input"
    fresh.write_bytes(b"a,b\n1,2\n3,4\n" if operation == "csv" else
                      b"Content-Type: text/plain\r\n\r\nDistinct body")
    followup = subprocess.run([pilot, "chronos-profile", runtime, fresh], env=env,
                              capture_output=True, check=True, timeout=8)
    lines = followup.stdout.splitlines()
    expected = b"csv 3 2" if operation == "csv" else b"mail 1 0"
    assert len(lines) == 2 and lines[0].startswith(b"JOB ")
    assert lines[1] == b"OK " + lines[0][4:] + b" " + expected
    assert monitor(directory, "admission")[:5] == (0, admitted + 1, 0, 0, abandoned)
    assert monitor(directory, "monitor") == (8, 512, completed + 1, 1, cancelled, 0)
    print(f"release-vs-exit {role}: {valid[observed]}; distinct input recovered", flush=True)


def admitted_then_exit(stack, parent, base, runtime, directory, pilot, role, operation,
                       first_stream, first, first_id, first_group,
                       second_stream, second, second_id, second_group):
    body = MAIL if operation == "mail" else CSV
    document = base / "admitted-exit-source"
    document.write_bytes(body)
    env = {k: v for k, v in os.environ.items() if k != "CHRONOS_PILOT_VERIFY_CANCEL"}
    with subprocess.Popen([pilot, "chronos-profile", runtime, document], env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as client:
        try:
            until(lambda: monitor(directory, "admission")[:5] == (1, 2, 0, 0, 0), seconds=1.4)
            # A normal client cancellation frees the held work. Wait for the
            # exact accepted job and its bounded fixture group before exit.
            first_stream.sendall(b"C")
            assert first.readline(256).split() == [b"CANCELLED", first_id]
            assert first.readline(1) == b"", "duplicate first terminal response"
            assert select.select([client.stdout], [], [], 4)[0], "queued pilot did not receive JOB"
            accepted = job(client.stdout)
            assert len({first_id, second_id, accepted}) == 3
            group, fds = open_group(stack, parent, base / "third/ready")
            assert gone(first_group) and not gone(second_group)
            assert monitor(directory, "admission")[:5] == (0, 3, 0, 0, 0)
            assert monitor(directory, "monitor") == (6, 128, 0, 0, 1, 0)
            client.terminate()
            stdout, stderr = client.communicate(timeout=5)
            assert client.returncode == -signal.SIGTERM and not stdout and not stderr
        finally:
            if client.poll() is None:
                client.kill()
                client.communicate()
    until(lambda: monitor(directory, "monitor") == (7, 320, 0, 0, 2, 0), seconds=7)
    assert not group.exists() and len(select.select(fds, [], [], 0)[0]) == 2
    assert monitor(directory, "admission")[:5] == (0, 3, 0, 0, 0)
    second_stream.sendall(b"C")
    assert second.readline(256).split() == [b"CANCELLED", second_id]
    assert second.readline(1) == b"", "duplicate second terminal response"
    until(lambda: monitor(directory, "monitor") == (8, 512, 0, 0, 3, 0))
    assert not list(parent.glob("chronos-*"))
    assert document.read_bytes() == body
    print(f"{role}: queued -> registered and running -> client exit -> one cancellation; no replay observed",
          flush=True)


def main():
    global BINS
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pilots", nargs=2, type=Path, metavar=("GRIDCRAFT", "MAILCRAFT"))
    parser.add_argument("--queued-pilots", nargs=2, type=Path, metavar=("GRIDCRAFT", "MAILCRAFT"))
    parser.add_argument("--race-pilots", nargs=2, type=Path, metavar=("GRIDCRAFT", "MAILCRAFT"))
    parser.add_argument("--admitted-exit-pilots", nargs=2, type=Path, metavar=("GRIDCRAFT", "MAILCRAFT"))
    parser.add_argument("--bins", type=Path, help="test-only binary directory; defaults to debug")
    args = parser.parse_args()
    if args.bins:
        BINS = args.bins.resolve(strict=True)
    if args.admitted_exit_pilots and (args.race_pilots or args.pilots or args.queued_pilots):
        parser.error("--admitted-exit-pilots must run alone")
    if args.race_pilots and (args.pilots or args.queued_pilots):
        parser.error("--race-pilots cannot be combined with other pilot modes")
    if args.pilots and args.queued_pilots:
        parser.error("--pilots and --queued-pilots are mutually exclusive")
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    if parent.name != "chronos-ci-sandbox.service" or not (parent / "cgroup.controllers").is_file():
        raise SystemExit("requires the dedicated delegated CHRONOS test unit")
    if args.pilots:
        exercise(parent, "gridcraft", "mailcraft", "csv", "mail", args.pilots[0].resolve(strict=True))
        exercise(parent, "mailcraft", "gridcraft", "mail", "csv", args.pilots[1].resolve(strict=True))
    elif args.admitted_exit_pilots:
        exercise(parent, "gridcraft", "mailcraft", "csv", "mail",
                 admitted_exit_pilot=args.admitted_exit_pilots[1].resolve(strict=True))
        exercise(parent, "mailcraft", "gridcraft", "mail", "csv",
                 admitted_exit_pilot=args.admitted_exit_pilots[0].resolve(strict=True))
    elif args.race_pilots:
        for _ in range(4):
            exercise(parent, "gridcraft", "mailcraft", "csv", "mail", race_pilot=args.race_pilots[1].resolve(strict=True))
            exercise(parent, "mailcraft", "gridcraft", "mail", "csv", race_pilot=args.race_pilots[0].resolve(strict=True))
    elif args.queued_pilots:
        exercise(parent, "gridcraft", "mailcraft", "csv", "mail", queued_pilot=args.queued_pilots[1].resolve(strict=True))
        exercise(parent, "mailcraft", "gridcraft", "mail", "csv", queued_pilot=args.queued_pilots[0].resolve(strict=True))
    else:
        exercise(parent, "gridcraft", "mailcraft", "csv", "mail")
        exercise(parent, "mailcraft", "gridcraft", "mail", "csv")


if __name__ == "__main__":
    main()
