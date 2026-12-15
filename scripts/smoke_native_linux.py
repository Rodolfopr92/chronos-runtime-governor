#!/usr/bin/env python3
"""Run under xvfb-run; idle close through real Openbox and Tauri."""
import os
from pathlib import Path
import subprocess
import tempfile

from native_x11_lifecycle import Display, assert_protocol_shutdown, report, trace

ROOT = Path(__file__).resolve().parents[1]


def main():
    with tempfile.TemporaryDirectory() as tmp:
        env = {**os.environ, "GDK_BACKEND": "x11", "CHRONOS_NATIVE_TRACE": "1"}
        for name in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
            path = Path(tmp) / name
            path.mkdir()
            env[name] = str(path)
        wm = subprocess.Popen(["openbox"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        display = Display(wm)
        try:
            display.wait_for_wm()
            for iteration in range(3):
                path = Path(tmp) / f"idle-{iteration}.log"
                with path.open("w") as log:
                    app = subprocess.Popen([str(ROOT / "target/debug/chronos-desktop")],
                                           env=env, stdout=log, stderr=subprocess.STDOUT)
                    try:
                        display.note("idle_process_started")
                        window = display.window(app, path, 40)
                        display.request_close(window)
                        if app.wait(timeout=20) != 0:
                            raise RuntimeError("native application returned nonzero exit code")
                        if trace(path).count("CHRONOS shutdown drained") != 1:
                            raise RuntimeError("native close did not drain exactly once")
                        assert_protocol_shutdown(path)
                        display.note("idle_process_exited")
                        report(path)
                    except Exception:
                        display.diagnostic(app, path)
                        raise
                    finally:
                        if app.poll() is None:
                            app.kill()
                            app.wait(timeout=5)
        finally:
            wm.terminate()
            try:
                wm.wait(timeout=5)
            except subprocess.TimeoutExpired:
                wm.kill()
                wm.wait(timeout=5)


if __name__ == "__main__":
    main()
