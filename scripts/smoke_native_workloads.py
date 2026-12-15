#!/usr/bin/env python3
"""Real X11 close/retry, using the opt-in native-verification build."""
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/debug/chronos-desktop"


def until(predicate, timeout, label):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.05)
    raise AssertionError(f"deadline waiting for {label}")


def close(window):
    subprocess.run(["xdotool", "windowactivate", "--sync", window], check=True, timeout=5)
    subprocess.run(["xdotool", "key", "--repeat", "2", "--delay", "100", "alt+F4"],
                   check=True, timeout=5)


def exercise(env, directory, mode):
    output = directory / f"{mode}.log"
    with output.open("w") as log, subprocess.Popen(
        [str(BINARY)], env={**env, "CHRONOS_VERIFY_DESKTOP": mode},
        stdout=log, stderr=subprocess.STDOUT,
    ) as app:
        def window():
            if app.poll() is not None:
                raise AssertionError("desktop exited before mapping its window")
            result = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid),
                 "--name", "CHRONOS Runtime Governor"],
                capture_output=True, text=True, timeout=5,
            )
            return result.stdout.splitlines()[0] if result.returncode == 0 else None

        def text():
            return output.read_text(errors="replace")

        try:
            win = until(window, 25, "real X11 window")
            if mode != "restart":
                until(lambda: "CHRONOS_QA_ACTIVE_AND_QUEUED" in text(), 8, "running and queued jobs")
            close(win)
            if mode == "deadline":
                until(lambda: "CHRONOS shutdown incomplete" in text(), 7, "bounded shutdown timeout")
                assert app.poll() is None, "app exited with a live blocked worker"
                until(lambda: "CHRONOS_QA_WORKER_RETURNED" in text(), 6, "worker return")
                close(win)
            assert app.wait(timeout=12) == 0
            evidence = text()
            assert evidence.count("CHRONOS shutdown drained") == 1
            assert "CHRONOS_QA_QUEUED_EXECUTED" not in evidence
            if mode != "restart":
                assert evidence.index("CHRONOS_QA_WORKER_RETURNED") < evidence.index("CHRONOS shutdown drained")
            print(f"Native X11 fixture: {mode} passed", flush=True)
        finally:
            if app.poll() is None:
                app.kill()
                app.wait()
            print(text(), end="")


def main():
    with tempfile.TemporaryDirectory(prefix="chronos-native-ui-") as tmp:
        directory = Path(tmp)
        env = {**os.environ, "GDK_BACKEND": "x11"}
        for name in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
            path = directory / name
            path.mkdir()
            env[name] = str(path)
        with subprocess.Popen(["openbox"], env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as wm:
            try:
                for mode in ("active", "deadline", "restart"):
                    exercise(env, directory, mode)
            finally:
                wm.terminate()
                try:
                    wm.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    wm.kill()
                    wm.wait()


if __name__ == "__main__":
    main()
