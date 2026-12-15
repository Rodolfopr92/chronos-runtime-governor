#!/usr/bin/env python3
"""Workspace-shaped SDK contract, with explicit mock and strict transport modes."""
import argparse
from pathlib import Path
import select
import shlex
import socket
import subprocess
import tempfile

from test_craft_client_lifecycle import authority
from test_native_craft_soak import delegated_parent
from test_strict_office_contention import office_fixture
from test_strict_worker_recovery import BINS, job, monitor, until


def command(cli, mode, runtime, role, doc, expanded):
    return [cli, mode, runtime, role, doc, str(expanded), "2"]


def run(cli, mode, runtime, role, doc, expanded):
    result = subprocess.run(command(cli, mode, runtime, role, doc, expanded),
                            capture_output=True, check=True, timeout=12)
    return result.stdout.decode().splitlines()[-1]


def mock(cli, base, runtime, doc, expanded):
    # This is only a controlled protocol fixture: it does not parse or sandbox.
    assert run(cli, "unavailable", runtime, "workspace", doc, expanded) == "UNAVAILABLE"
    gen = runtime / "chronos-abc123"
    gen.mkdir(mode=0o700)
    (runtime / "current").write_text(gen.name + "\n")
    (gen / "workspace.token").write_text("0" * 64)
    for path in (runtime / "current", gen / "workspace.token"):
        path.chmod(0o600)
    document = doc.read_bytes()
    for mode, declared, terminal in (
        ("unsupported", b"CAPS 2 csv\n", None),
        ("cancel", b"CAPS 2 ooxml\n", b"CANCELLED"),
        ("lost", b"CAPS 2 ooxml\n", None),
        ("profile", b"CAPS 2 ooxml\n", b"OK"),
    ):
        with socket.socket(socket.AF_UNIX) as listener:
            path = gen / "service.sock"
            listener.bind(str(path))
            path.chmod(0o600)
            listener.listen(3)
            listener.settimeout(5)
            with subprocess.Popen(command(cli, mode, runtime, "workspace", doc, expanded),
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE) as child:
                try:
                    for _ in range(2):
                        stream, _ = listener.accept()
                        stream.settimeout(5)
                        with stream, stream.makefile("rb") as wire:
                            assert wire.readline(256).split()[3:] == [b"caps", b"0"]
                            stream.sendall(declared)
                    if mode != "unsupported":
                        stream, _ = listener.accept()
                        stream.settimeout(5)
                        with stream, stream.makefile("rb") as wire:
                            assert wire.readline(256).split()[3:] == [b"ooxml", str(len(document)).encode()]
                            stream.sendall(b"READY\n")
                            assert wire.read(len(document)) == document
                            ident = b"00000000-0000-0000-0000-000000000001"
                            stream.sendall(b"JOB " + ident + b"\n")
                            if terminal == b"CANCELLED":
                                child.stdin.write(b"cancel\n")
                                child.stdin.flush()
                                assert wire.read(1) == b"C"
                                stream.sendall(terminal + b" " + ident + b"\n")
                            elif terminal == b"OK":
                                stream.sendall(b"OK " + ident + f" ooxml {len(document)} 2 {expanded} 1\n".encode())
                    out, err = child.communicate(timeout=6)
                    assert child.returncode == 0, err
                    expected = {"unsupported": b"UNSUPPORTED", "lost": b"OUTCOME_UNKNOWN",
                                "cancel": b"CANCELLED", "profile": b"DOCX_METADATA"}
                    assert out.splitlines()[-1] == expected[mode]
                    assert not select.select([listener], [], [], 0)[0], "unexpected reconnect or replay"
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.communicate()
        path.unlink()
        if mode == "lost":
            # Explicit later invocation uses a distinct package; no old job replay.
            payload, expanded = office_fixture(part_text="<fresh/>")
            doc.write_bytes(payload)
            document = payload
    print("PASS simulated transport: discovery, capability rejection, CANCELLED, loss/no replay, fresh profile")


def strict(cli, base, runtime, doc, expanded):
    parent = delegated_parent()
    assert run(cli, "unavailable", runtime, "workspace", doc, expanded) == "UNAVAILABLE"
    worker = BINS / "chronos-craft-worker"
    with authority(parent, runtime, worker, scopes=("workspace:ooxml", "workspace-csv:csv", "chronos-monitor:monitor")) as directory:
        assert run(cli, "profile", runtime, "workspace", doc, expanded) == "DOCX_METADATA"
        assert run(cli, "unsupported", runtime, "workspace-csv", doc, expanded) == "UNSUPPORTED"
        assert monitor(directory, "monitor") == (8, 512, 1, 0, 0, 0)
    gate = base / "gate"
    gate.write_text(
        "#!/bin/sh\nset -eu\n"
        'if [ "$1" = --join-cgroup ] && [ "$4" = ooxml ]; then\n'
        '  printf "%s" "$$" > "$2/cgroup.procs"\n'
        f'  : > {shlex.quote(str(base / "held"))}\n'
        '  exec /usr/bin/sleep 30\n'
        'fi\n'
        f'exec {shlex.quote(str(worker))} "$1" "$2" {shlex.quote(str(worker))} "$4"\n'
    )
    gate.chmod(0o700)
    with authority(parent, runtime, gate, scopes=("workspace:ooxml", "workspace-csv:csv", "chronos-monitor:monitor")) as directory:
        with subprocess.Popen(command(cli, "cancel", runtime, "workspace", doc, expanded),
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE) as child:
            try:
                assert select.select([child.stdout], [], [], 4)[0]
                job(child.stdout)
                until(lambda: (base / "held").exists())
                out, err = child.communicate(b"cancel\n", timeout=8)
                assert child.returncode == 0, err
                assert out.splitlines() == [b"CANCELLED"]
            finally:
                if child.poll() is None:
                    child.kill()
                    child.communicate()
        assert monitor(directory, "monitor") == (8, 512, 0, 0, 1, 0)
    print("PASS strict delegated authority: actual OOXML inventory, unsupported scope, absent authority, active cancellation")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("mock", "strict"))
    parser.add_argument("cli", type=lambda value: Path(value).resolve(strict=True))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="chronos-consumer-") as tmp:
        base = Path(tmp)
        runtime = base / "r"
        runtime.mkdir(mode=0o700)
        doc = base / "synthetic.docx"
        payload, expanded = office_fixture()
        doc.write_bytes(payload)
        (mock if args.mode == "mock" else strict)(args.cli, base, runtime, doc, expanded)


if __name__ == "__main__":
    main()
