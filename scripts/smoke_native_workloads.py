#!/usr/bin/env python3
"""Real X11 active/queued close, deadline and restart via standard WM close."""
import os
from pathlib import Path
import subprocess
import tempfile

from native_x11_lifecycle import Display, assert_protocol_shutdown, has_phase, report, trace, until

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/debug/chronos-desktop"


def exercise(display, env, directory, mode):
    output = directory / f"{mode}.log"
    with output.open("w") as log, subprocess.Popen(
        [str(BINARY)], env={**env, "CHRONOS_VERIFY_DESKTOP": mode},
        stdout=log, stderr=subprocess.STDOUT,
    ) as app:
        try:
            display.note("workload_process_started")
            win = display.window(app, output, 25)
            if mode != "restart":
                until(lambda: "CHRONOS_QA_ACTIVE_AND_QUEUED" in trace(output), 8, "running and queued jobs")
                # Two genuine close notifications while work is owned.
                display.request_close(win)
                until(lambda: has_phase(output, "governor_drain_started"), 4, "accepted close request")
                display.request_close(win)
            else:
                display.request_close(win)
            if mode == "deadline":
                until(lambda: has_phase(output, "governor_drain_incomplete"), 7, "bounded shutdown timeout")
                if app.poll() is not None:
                    raise AssertionError("app exited with a live blocked worker")
                until(lambda: "CHRONOS_QA_WORKER_RETURNED" in trace(output), 6, "worker return")
                display.request_close(win)
            if app.wait(timeout=12) != 0:
                raise AssertionError("native application returned nonzero exit code")
            evidence = trace(output)
            assert_protocol_shutdown(output, minimum_closes=2 if mode != "restart" else 1)
            if (evidence.count("CHRONOS shutdown drained") != 1 or
                    "CHRONOS_QA_QUEUED_EXECUTED" in evidence):
                raise AssertionError("unexpected native workload shutdown lifecycle")
            if mode != "restart" and evidence.index("CHRONOS_QA_WORKER_RETURNED") > evidence.index("CHRONOS shutdown drained"):
                raise AssertionError("drain released ownership before worker returned")
            print(f"Native X11 fixture: {mode} passed", flush=True)
            report(output)
        except Exception:
            display.diagnostic(app, output)
            raise
        finally:
            if app.poll() is None:
                app.kill()
                app.wait(timeout=5)


def main():
    with tempfile.TemporaryDirectory(prefix="chronos-native-ui-") as tmp:
        directory = Path(tmp)
        env = {**os.environ, "GDK_BACKEND": "x11", "CHRONOS_NATIVE_TRACE": "1"}
        for name in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
            path = directory / name
            path.mkdir()
            env[name] = str(path)
        with subprocess.Popen(["openbox"], env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as wm:
            display = Display(wm)
            try:
                display.wait_for_wm()
                for attempt in range(2):
                    suite = directory / str(attempt)
                    suite.mkdir()
                    for mode in ("active", "deadline", "restart"):
                        exercise(display, env, suite, mode)
            finally:
                wm.terminate()
                try:
                    wm.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    wm.kill()
                    wm.wait(timeout=5)


if __name__ == "__main__":
    main()
