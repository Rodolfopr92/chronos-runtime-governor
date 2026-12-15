#!/usr/bin/env python3
"""CI-only fault injection in a dedicated transient systemd service.

The trusted fixture joins its worker cgroup and holds a CSV job. It never
executes client-provided commands. The real worker handles the startup probe
and MIME request. Only the named test unit is deliberately killed.
"""
import os
from pathlib import Path
import re
import shlex
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
UNIT = "chronos-ci-crash.service"
RUNTIME = Path("/run/chronos-ci-crash")
CGROUP = Path("/sys/fs/cgroup/system.slice") / UNIT
BINS = ROOT / "integrations/craft/target/debug"


def ctl(*args):
    return subprocess.run(
        ["sudo", "systemctl", *args], check=True, capture_output=True, text=True, timeout=30
    ).stdout


def until(fn, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            result = fn()
            if result:
                return result
        except (FileNotFoundError, ConnectionRefusedError, PermissionError):
            pass
        time.sleep(0.05)
    raise AssertionError("timed out waiting for supervised service condition")


def ready(previous=None):
    name = (RUNTIME / "current").read_text().strip()
    if not re.fullmatch(r"chronos-[A-Za-z0-9]{6}", name):
        raise AssertionError("invalid discovery")
    directory = RUNTIME / name
    if directory != previous and (directory / "service.sock").exists():
        return directory
    return None


def request(directory, app, token, operation, body):
    stream = socket.socket(socket.AF_UNIX)
    stream.settimeout(5)
    stream.connect(str(directory / "service.sock"))
    stream.sendall(
        f"CHRONOS/1 {app} {token} {operation} {len(body)}\n".encode() + body
    )
    return stream, stream.makefile("rb")


def populated_group():
    for path in CGROUP.glob("chronos-*"):
        if re.fullmatch(r"chronos-[0-9a-f]{32}", path.name):
            if len((path / "cgroup.procs").read_text().splitlines()) >= 2:
                return path
    return None


def main():
    # Refuse to reuse a unit/runtime directory belonging to any other test.
    state = ctl("show", "-p", "LoadState", "--value", UNIT).strip()
    if state != "not-found" or RUNTIME.exists():
        raise RuntimeError("dedicated crash-test unit is already in use")
    with tempfile.TemporaryDirectory() as tmp:
        fixture = Path(tmp) / "worker"
        actual = shlex.quote(str(BINS / "chronos-craft-worker"))
        fixture.write_text(
            "#!/bin/sh\nset -eu\n"
            'if [ "$1" = --join-cgroup ] && [ "$4" = csv ]; then\n'
            '  printf "%s" "$$" > "$2/cgroup.procs"\n'
            '  sleep 60 & wait\n'
            "fi\n"
            f'exec {actual} "$1" "$2" {actual} "$4"\n'
        )
        fixture.chmod(0o700)
        # The exact CI-only unit matches the delegation script allowlist.
        command = [
            "sudo", "systemd-run", "--unit=" + UNIT, "--collect",
            "--property=User=" + os.environ["USER"],
            "--property=Delegate=yes",
            "--property=KillMode=mixed",
            "--property=TimeoutStopSec=5s",
            "--property=Restart=on-failure",
            "--property=RestartSec=1s",
            "--property=RuntimeDirectory=chronos-ci-crash",
            "--property=RuntimeDirectoryMode=0700",
            "--property=MemoryMax=640M",
            "--property=MemorySwapMax=0",
            "--property=TasksMax=96",
            "--property=CPUQuota=200%",
            "/bin/bash", str(ROOT / "scripts/test_craft_sandbox.sh"),
            "/bin/bash", "-c",
            'exec "$1" "$RUNTIME_DIRECTORY" "$2" "$CHRONOS_CGROUP_PARENT" --supervised gridcraft:csv mailcraft:mail',
            "_", str(BINS / "chronos-craft-service"), str(fixture),
        ]
        subprocess.run(command, check=True, timeout=30)
        try:
            old_dir = until(ready)
            old_token = (old_dir / "gridcraft.token").read_text()
            stream, reader = request(old_dir, "gridcraft", old_token, "csv", b"a,b\n")
            try:
                assert reader.readline().startswith(b"JOB ")
                group = until(populated_group, 4)
                # Crash only this known, dedicated test authority.
                ctl("kill", "--kill-whom=main", "--signal=SIGKILL", UNIT)
                new_dir = until(lambda: ready(old_dir))
                assert not old_dir.exists()
                if group.exists():
                    assert "populated 0" in (group / "cgroup.events").read_text()
                assert (new_dir / "gridcraft.token").read_text() != old_token
                with socket.socket(socket.AF_UNIX) as stale:
                    stale.settimeout(5)
                    stale.connect(str(new_dir / "service.sock"))
                    stale.sendall(f"CHRONOS/1 gridcraft {old_token} csv 0\n".encode())
                    with stale.makefile("rb") as response:
                        assert response.readline() == b"ERR auth\n"
                token = (new_dir / "mailcraft.token").read_text()
                new_stream, new_reader = request(
                    new_dir, "mailcraft", token, "mail",
                    b"Content-Type: text/plain\r\n\r\nhello"
                )
                with new_stream, new_reader:
                    assert new_reader.readline().startswith(b"JOB ")
                    assert new_reader.readline().startswith(b"OK ")
                print("Active fixture worker tree cleaned after authority SIGKILL; replacement service accepted MIME.")
            finally:
                reader.close()
                stream.close()

            before_restart = ctl("show", "-p", "MainPID", "--value", UNIT).strip()
            assert before_restart.isdigit() and int(before_restart) > 0
            grid_token = (new_dir / "gridcraft.token").read_text()
            restart_stream, restart_reader = request(
                new_dir, "gridcraft", grid_token, "csv", b"a,b\n"
            )
            with restart_stream, restart_reader:
                assert restart_reader.readline().startswith(b"JOB ")
                draining_group = until(populated_group, 4)
                contender = subprocess.run(
                    [str(BINS / "chronos-craft-service"), str(RUNTIME), str(fixture),
                     str(CGROUP), "--supervised", "gridcraft:csv", "mailcraft:mail"],
                    stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=4,
                )
                assert contender.returncode != 0, "a second authority became ready"
                assert "authority already running" in contender.stderr, contender.stderr
                assert not contender.stdout, contender.stdout
                assert ready() == new_dir
                assert "populated 1" in (draining_group / "cgroup.events").read_text()
                # systemd runs ordinary graceful stop and starts the replacement
                # only after that stop. The request is deliberately still active.
                ctl("restart", UNIT)
            replacement = until(lambda: ready(new_dir))
            after_restart = ctl("show", "-p", "MainPID", "--value", UNIT).strip()
            assert after_restart.isdigit() and int(after_restart) > 0
            assert before_restart != after_restart
            assert not new_dir.exists()
            if draining_group.exists():
                assert "populated 0" in (draining_group / "cgroup.events").read_text()
            assert not list(CGROUP.glob("chronos-*"))
            token = (replacement / "mailcraft.token").read_text()
            fresh_stream, fresh_reader = request(
                replacement, "mailcraft", token, "mail",
                b"Content-Type: text/plain\r\n\r\nhello"
            )
            with fresh_stream, fresh_reader:
                job = fresh_reader.readline()
                assert job.startswith(b"JOB ")
                response = fresh_reader.readline().split()
                assert response[:3] == [b"OK", job.split()[1], b"mail"], response
                assert response[4:7] == [b"1", b"5", b"0"], response
            print("Singleton rejected a second authority during active work; graceful restart drained the old worker and profiled MIME.")
        finally:
            ctl("stop", UNIT)


if __name__ == "__main__":
    main()
