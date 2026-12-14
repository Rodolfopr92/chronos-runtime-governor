#!/usr/bin/env python3
"""Run two locally overlaid real native Craft CLI builds against one authority.
Execute only inside the dedicated delegated CI test unit, with synthetic files.
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BINS = ROOT / "integrations/craft/target/debug"


def main():
    if len(sys.argv) != 3:
        raise SystemExit("expected gridcraft-cli and mailcraft-cli paths")
    cgroup = os.environ["CHRONOS_CGROUP_PARENT"]
    with tempfile.TemporaryDirectory() as tmp:
        parent = Path(tmp)
        parent.chmod(0o700)
        with subprocess.Popen(
            [str(BINS / "chronos-craft-service"), str(parent),
             str(BINS / "chronos-craft-worker"), cgroup,
             "gridcraft:csv", "mailcraft:mail", "chronos-monitor:monitor"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        ) as daemon:
            try:
                assert daemon.stdout.readline().startswith("READY ")
                csv = parent / "sample.csv"
                eml = parent / "sample.eml"
                csv.write_bytes(b"a,b\n1,2\n")
                eml.write_bytes(b"Content-Type: text/plain\r\n\r\nhello")
                processes = [
                    subprocess.Popen([exe, "chronos-profile", str(parent), str(path)],
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
                    for exe, path in zip(sys.argv[1:], [csv, eml])
                ]
                try:
                    outputs = []
                    for child, expected in zip(processes, ["csv 2 2", "mail 1 0"]):
                        out, err = child.communicate(timeout=30)
                        assert child.returncode == 0, err
                        lines = out.splitlines()
                        assert len(lines) == 2 and lines[0].startswith("JOB "), out
                        job_id = lines[0].split()[1]
                        assert lines[1] == f"OK {job_id} {expected}", out
                        outputs.append(job_id)
                    assert outputs[0] != outputs[1]
                    print("Real GridCraft and MailCraft CLI pilot processes completed through the same authority.")
                finally:
                    for child in processes:
                        if child.poll() is None:
                            child.kill()
                            child.wait()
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
