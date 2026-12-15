#!/usr/bin/env python3
"""Exercise real pilot disconnect and explicit rediscovery in the strict CI unit."""
import argparse
from contextlib import ExitStack, contextmanager
import json
import os
from pathlib import Path
import select
import shlex
import subprocess
import tempfile

from test_strict_worker_recovery import BINS, CSV, MAIL, gone, job, monitor, open_group, until


@contextmanager
def authority(parent, runtime, worker, *, scopes=("gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor")):
    command = [
        str(BINS / "chronos-craft-service"), str(runtime), str(worker), str(parent),
        *scopes,
    ]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as daemon:
        try:
            assert select.select([daemon.stdout], [], [], 10)[0], "authority startup timeout"
            banner = daemon.stdout.readline(256).decode().strip()
            assert banner.startswith("READY "), banner
            directory = Path(banner.removeprefix("READY "))
            assert directory.parent == runtime
            yield directory
        finally:
            daemon.stdin.close()
            try:
                assert daemon.wait(timeout=15) == 0
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
                raise
            assert not (runtime / "current").exists()
            assert not list(parent.glob("chronos-*")), "worker group survived authority shutdown"


def normal_run(binary, runtime, document, expected, env):
    client = subprocess.run([binary, "chronos-profile", runtime, document], check=True,
                            capture_output=True, env=env, timeout=15)
    lines = client.stdout.splitlines()
    assert len(lines) == 2, client.stdout
    assert lines[0].startswith(b"JOB "), lines
    ident = lines[0][4:]
    assert lines[1] == b"OK " + ident + b" " + expected, lines
    return ident


def exercise(parent, active, peer):
    role, operation, binary, body = active
    peer_role, _, peer_binary, peer_body = peer
    with tempfile.TemporaryDirectory(prefix="chronos-client-life-") as tmp, ExitStack() as stack:
        base = Path(tmp)
        runtime = base / "r"
        runtime.mkdir(mode=0o700)
        worker = BINS / "chronos-craft-worker"
        hold = base / "worker"
        marker = base / "ready"
        quoted_worker = shlex.quote(str(worker))
        hold.write_text(
            "#!/bin/sh\nset -eu\n"
            f'if [ "$1" = --join-cgroup ] && [ "$4" = {operation} ]; then\n'
            '  printf "%s" "$$" > "$2/cgroup.procs"\n'
            '  /usr/bin/sleep 30 & descendant=$!\n'
            f'  printf "%s %s %s\\n" "$2" "$$" "$descendant" > {shlex.quote(str(marker))}\n'
            '  wait "$descendant"\n'
            "fi\n"
            f'exec {quoted_worker} "$1" "$2" {quoted_worker} "$4"\n'
        )
        hold.chmod(0o700)
        document = base / role
        document.write_bytes(body)
        peer_fixture = base / peer_role
        peer_fixture.write_bytes(peer_body)
        env = os.environ.copy()
        env.pop("CHRONOS_PILOT_VERIFY_CANCEL", None)

        with authority(parent, runtime, hold) as old:
            credential = (old / f"{role}.token").read_bytes()
            assert len(credential) == 64
            # The existing disposable CLI hook flushes JOB and holds before writing
            # a cancel request; stdin stays open and no cancellation bytes are sent.
            with subprocess.Popen([binary, "chronos-profile", runtime, document],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE,
                                  env={**env, "CHRONOS_PILOT_VERIFY_CANCEL": "1"}) as client:
                try:
                    assert select.select([client.stdout], [], [], 3)[0], "pilot admission timeout"
                    interrupted_id = job(client.stdout)
                    group, pidfds = open_group(stack, parent, marker)
                    assert monitor(old, "monitor") == (7, 320, 0, 0, 0, 0)
                    client.kill()
                    stdout, stderr = client.communicate(timeout=5)
                    assert client.returncode < 0 and not stdout and not stderr
                finally:
                    if client.poll() is None:
                        client.kill()
                        client.communicate()
            assert until(lambda: monitor(old, "monitor") == (8, 512, 0, 0, 1, 0), seconds=8)
            assert monitor(old, "admission")[:5] == (0, 1, 0, 0, 0)
            assert gone(group)
            assert len(select.select(pidfds, [], [], 0)[0]) == 2, "fixture processes did not exit"
            expected = b"mail 1 0" if peer_role == "mailcraft" else b"csv 2 2"
            assert normal_run(peer_binary, runtime, peer_fixture, expected, env) != interrupted_id
            assert monitor(old, "monitor") == (8, 512, 1, 0, 1, 0)
        assert not old.exists(), "old authority directory survived"

        missing = subprocess.run([binary, "chronos-profile", runtime, document],
                                 capture_output=True, env=env, timeout=10)
        assert missing.returncode != 0 and not missing.stdout
        assert b"Chronos transport unavailable" in missing.stderr
        # New generation and explicit CLI invocation; distinct input, not replay.
        document.write_bytes(b"a,b\n1,2\n3,4\n" if role == "gridcraft"
                             else b"Content-Type: text/plain\r\n\r\nnew message")
        with authority(parent, runtime, worker) as new:
            assert new != old
            assert (new / f"{role}.token").read_bytes() != credential
            assert monitor(new, "monitor") == (8, 512, 0, 0, 0, 0)
            expected = b"csv 3 2" if role == "gridcraft" else b"mail 1 0"
            assert normal_run(binary, runtime, document, expected, env) != interrupted_id
            assert monitor(new, "monitor") == (8, 512, 1, 0, 0, 0)
            # Observe governor completion before allowing the pilot to cancel.
            with subprocess.Popen([binary, "chronos-profile", runtime, document],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE,
                                  env={**env, "CHRONOS_PILOT_VERIFY_CANCEL": "1"}) as late:
                try:
                    assert select.select([late.stdout], [], [], 3)[0], "pilot admission timeout"
                    late_id = job(late.stdout)
                    until(lambda: monitor(new, "monitor") == (8, 512, 2, 0, 0, 0),
                          seconds=3)
                    out, err = late.communicate(b"CANCEL\n", timeout=8)
                    assert late.returncode == 0 and not err, (late.returncode, err)
                    lines = out.splitlines()
                    assert len(lines) == 2 and lines[0] in (
                        b"CANCEL_REQUESTED Sent", b"CANCEL_REQUESTED DeliveryUnknown"), lines
                    assert lines[1] == b"OK " + late_id + b" " + expected, lines
                finally:
                    if late.poll() is None:
                        late.kill()
                        late.communicate()
            assert monitor(new, "admission")[:5] == (0, 2, 0, 0, 0)
            assert monitor(new, "monitor") == (8, 512, 2, 0, 0, 0)
        return {"client": role, "status": "PASS", "active_disconnect_cancelled": 1,
                "peer_completions": 1, "rediscovered_completions": 1,
                "completion_won_late_cancel": 1, "authority_generations": 2, "worker_groups_after_shutdown": 0}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gridcraft", type=Path)
    parser.add_argument("mailcraft", type=Path)
    args = parser.parse_args()
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    if parent.name != "chronos-ci-sandbox.service" or not (parent / "cgroup.controllers").is_file():
        raise SystemExit("requires the dedicated delegated CHRONOS test unit")
    grid = ("gridcraft", "csv", args.gridcraft.resolve(strict=True), CSV)
    mail = ("mailcraft", "mail", args.mailcraft.resolve(strict=True), MAIL)
    results = [exercise(parent, grid, mail), exercise(parent, mail, grid)]
    print(json.dumps({"revision": subprocess.check_output(["git", "rev-parse", "HEAD"],
                                                           text=True).strip(),
                      "test": "strict-craft-pilot-active-disconnect-rediscovery",
                      "trials": results}, indent=2))


if __name__ == "__main__":
    main()
