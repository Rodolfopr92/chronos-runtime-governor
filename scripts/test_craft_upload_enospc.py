#!/usr/bin/env python3
"""Real tmpfs ENOSPC during strict service upload, with no replay."""
from contextlib import ExitStack
import errno
import os
from pathlib import Path
import select
import socket
import subprocess
import tempfile

from test_strict_worker_recovery import BINS, CSV, MAIL, monitor, session, until

CAPACITY = 4 * 1024 * 1024


def fixture_mount():
    path = Path(os.environ["CHRONOS_UPLOAD_FULL_MOUNT"]).resolve(strict=True)
    info = subprocess.check_output(
        ["findmnt", "-nro", "SOURCE,FSTYPE", "--mountpoint", path], text=True
    ).strip()
    blocks = os.statvfs(path)
    assert info == "chronos-upload-enospc tmpfs", info
    assert blocks.f_blocks * blocks.f_frsize == CAPACITY
    assert not list(path.iterdir())
    return path


def main():
    parent = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    assert parent.name == "chronos-ci-sandbox.service" and (parent / "cgroup.controllers").is_file()
    mount = fixture_mount()
    with tempfile.TemporaryDirectory(prefix="chronos-capacity-") as scratch, ExitStack() as stack:
        runtime = Path(scratch)
        log = stack.enter_context(tempfile.TemporaryFile(dir=runtime))
        original = runtime / "original.csv"
        original.write_bytes(CSV)
        original.chmod(0o400)
        def identity():
            st = original.stat()
            return (st.st_dev, st.st_ino, st.st_size, st.st_mode, st.st_mtime_ns)
        before_input = identity()
        daemon = subprocess.Popen(
            [BINS / "chronos-craft-service", runtime, BINS / "chronos-craft-worker", parent,
             "gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor"],
            env={**os.environ, "TMPDIR": str(mount)},
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log,
        )
        filler = mount / "bounded-filler"
        try:
            assert select.select([daemon.stdout], [], [], 10)[0], "strict service startup timeout"
            ready = daemon.stdout.readline(256).decode().strip()
            assert ready.startswith("READY "), ready
            directory = Path(ready.removeprefix("READY "))
            assert directory.parent == runtime
            with ExitStack() as before_stack:
                _, reader = session(before_stack, directory, "mailcraft", "mail", MAIL)
                ident = reader.readline(256).strip().removeprefix(b"JOB ")
                assert reader.readline(256).startswith(b"OK " + ident + b" mail ")
            before = monitor(directory, "monitor")
            admission = monitor(directory, "admission")
            assert before == (8, 512, 1, 0, 0, 0)
            written = 0
            with filler.open("xb", buffering=0) as stream:
                block = bytes(4096)
                for _ in range(CAPACITY // len(block) + 1):
                    try:
                        assert stream.write(block) == len(block)
                        written += len(block)
                    except OSError as error:
                        assert error.errno == errno.ENOSPC, error
                        break
                else:
                    raise AssertionError("bounded mount did not produce ENOSPC")
            # No admission follows the staged-upload failure. No replay.
            body = CSV * 2048
            client = stack.enter_context(socket.socket(socket.AF_UNIX))
            client.settimeout(5)
            client.connect(str(directory / "service.sock"))
            token = (directory / "gridcraft.token").read_text().strip()
            client.sendall(f"CHRONOS/2 gridcraft {token} csv {len(body)}\n".encode())
            reader = stack.enter_context(client.makefile("rb"))
            assert reader.readline(256) == b"READY\n"
            try:
                # One chunk is enough to trigger the filesystem write; do not
                # send a second chunk into a socket the server may have closed.
                client.sendall(body[:4096])
                result = reader.readline(256)
            except ConnectionResetError:
                result = b""
            assert result == b"ERR storage-full\n", result
            assert monitor(directory, "monitor") == before
            assert monitor(directory, "admission") == admission
            assert daemon.poll() is None
            assert not list(parent.glob("chronos-*"))
            page = os.statvfs(mount).f_frsize
            assert page == 4096 and len(CSV) < page
            # A multi-chunk V2 upload with exactly one free page: its first
            # page can be staged; the rest must hit a real quota limit.
            os.truncate(filler, written - page)
            assert os.statvfs(mount).f_bavail == 1
            with socket.socket(socket.AF_UNIX) as peer:
                peer.settimeout(5)
                peer.connect(str(directory / "service.sock"))
                peer.sendall(f"CHRONOS/2 gridcraft {token} csv {len(body)}\n".encode())
                with peer.makefile("rb") as reply:
                    assert reply.readline(256) == b"READY\n"
                    peer.sendall(body[:page])
                    until(lambda: os.statvfs(mount).f_bavail == 0, seconds=1)
                    try:
                        peer.sendall(body[page:2 * page])
                    except (BrokenPipeError, ConnectionResetError):
                        # The SDK socketpair regression independently checks
                        # this exact write race. Read the server frame regardless.
                        pass
                    assert reply.readline(256) == b"ERR storage-full\n"
            assert monitor(directory, "monitor") == before
            assert monitor(directory, "admission") == admission
            assert os.statvfs(mount).f_bavail == 1
            print("strict_storage multichunk=storage-full first_page_written=1 admissions=0")

            for pages, phase in [(1, "worker-input-copy"), (2, "worker-output-write")]:
                os.truncate(filler, written - pages * page)
                assert os.statvfs(mount).f_bavail == pages
                offset = os.fstat(log.fileno()).st_size
                with socket.socket(socket.AF_UNIX) as peer:
                    peer.settimeout(5)
                    peer.connect(str(directory / "service.sock"))
                    peer.sendall(f"CHRONOS/2 gridcraft {token} csv {len(CSV)}\n".encode())
                    with peer.makefile("rb") as reply:
                        assert reply.readline(256) == b"READY\n"
                        peer.sendall(original.read_bytes())
                        job = reply.readline(256).strip().split()
                        assert len(job) == 2 and job[0] == b"JOB", job
                        assert reply.readline(256).strip() == b"FAILED " + job[1] + b" execution"
                assert monitor(directory, "monitor") == (8, 512, 1, pages, 0, 0)
                assert os.statvfs(mount).f_bavail == pages
                assert daemon.poll() is None and not list(parent.glob("chronos-*"))
                diagnostics = os.pread(log.fileno(), 65536, offset).splitlines()
                expected = f"chronos-worker-storage stage={phase} errno=ENOSPC".encode()
                assert [line for line in diagnostics if line.startswith(b"chronos-worker-storage ")] == [expected], diagnostics
                assert identity() == before_input and original.read_bytes() == CSV
                print(f"strict_storage phase={phase} errno=ENOSPC free_pages={pages} terminal=execution")
            filler.unlink()
            assert not list(mount.iterdir()), "staging name leaked"
            with ExitStack() as next_stack:
                _, reader = session(next_stack, directory, "gridcraft", "csv", CSV)
                ident = reader.readline(256).strip().removeprefix(b"JOB ")
                assert reader.readline(256).strip() == b"OK " + ident + b" csv 8 2 2 44"
            assert monitor(directory, "monitor") == (8, 512, 2, 2, 0, 0)
            print(f"strict_upload_enospc fixture_bytes={written} errno={errno.ENOSPC} "
                  "terminal=storage-full "
                  "admissions_during_failure=0 fresh_success=1")
        finally:
            filler.unlink(missing_ok=True)
            daemon.stdin.close()
            try:
                assert daemon.wait(timeout=15) == 0
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait()
                raise
            assert not (runtime / "current").exists()
            assert not list(parent.glob("chronos-*"))


if __name__ == "__main__":
    main()
