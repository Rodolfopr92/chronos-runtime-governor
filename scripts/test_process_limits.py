#!/usr/bin/env python3
"""Ordinary Linux RLIMIT verification on two bounded, disposable children."""
import json
import signal
import subprocess
import sys
import time

PRLIMIT = "/usr/bin/prlimit"
MEMORY_BYTES = 128 * 1024 * 1024


def main():
    started = time.monotonic()
    # The regular private mapping is bounded and never touched. Kernel address
    # space rejection, not resident-memory pressure or a delegated cgroup test.
    memory = subprocess.run(
        [PRLIMIT, f"--as={MEMORY_BYTES}:{MEMORY_BYTES}", "--", sys.executable, "-c",
         "import errno,mmap;\n"
         "try: mmap.mmap(-1, 144*1024*1024)\n"
         "except OSError as exc: assert exc.errno == errno.ENOMEM; print('ENOMEM')\n"
         "else: raise SystemExit('address-space allocation unexpectedly succeeded')"],
        capture_output=True, text=True, timeout=5, check=True,
    )
    assert memory.stdout.strip() == "ENOMEM"
    elapsed = time.monotonic()
    # A named child limits itself to one CPU second; the loop has its own
    # independent monotonic CPU deadline and the caller has a wall watchdog.
    cpu = subprocess.run(
        [PRLIMIT, "--cpu=1:1", "--core=0:0", "--", sys.executable, "-c",
         "import time\n"
         "until=time.process_time()+1.5\n"
         "while time.process_time()<until: pass\n"
         "raise SystemExit('CPU limit did not terminate the child')"],
        capture_output=True, text=True, timeout=8,
    )
    assert cpu.returncode == -signal.SIGKILL, cpu.returncode
    print(json.dumps({
        "execution_path": "per-process Linux prlimit only",
        "address_space_bytes": MEMORY_BYTES,
        "address_space_result": "ENOMEM",
        "address_space_wall_ms": round((elapsed - started) * 1000, 2),
        "cpu_seconds_limit": 1,
        "cpu_child_signal": "SIGKILL",
        "cpu_wall_ms": round((time.monotonic() - elapsed) * 1000, 2),
        "status": "PASS",
    }, sort_keys=True))


if __name__ == "__main__":
    main()
