#!/usr/bin/env python3
"""Run under xvfb-run; use a real X11 window and the WM close protocol."""
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def main():
    with tempfile.TemporaryDirectory() as tmp:
        env = os.environ.copy()
        for name in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
            path = Path(tmp) / name
            path.mkdir()
            env[name] = str(path)
        env["GDK_BACKEND"] = "x11"
        wm = subprocess.Popen(["openbox"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        app = None
        log_path = Path(tmp) / "app.log"
        try:
            with log_path.open("w") as log:
                app = subprocess.Popen(
                    [str(ROOT / "target/debug/chronos-desktop")],
                    env=env, stdout=log, stderr=subprocess.STDOUT,
                )
                deadline = time.monotonic() + 40
                window = None
                while time.monotonic() < deadline:
                    if app.poll() is not None:
                        raise RuntimeError("native application exited before window appeared")
                    found = subprocess.run(
                        ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid),
                         "--name", "CHRONOS Runtime Governor"],
                        capture_output=True, text=True,
                    )
                    if found.returncode == 0 and found.stdout.strip():
                        window = found.stdout.splitlines()[0]
                        break
                    time.sleep(0.25)
                if window is None:
                    raise RuntimeError("native window did not appear")
                time.sleep(2)
                subprocess.run(["xdotool", "windowactivate", "--sync", window], check=True, timeout=10)
                subprocess.run(["xdotool", "key", "alt+F4"], check=True, timeout=10)
                if app.wait(timeout=20) != 0:
                    raise RuntimeError("native application returned nonzero exit code")
            if "CHRONOS shutdown drained" not in log_path.read_text(errors="replace"):
                raise RuntimeError("native close did not execute the drain path")
            print("Native X11 window appeared and closed through the governor drain path.")
        finally:
            if app is not None and app.poll() is None:
                app.kill()
                app.wait()
            wm.terminate()
            try:
                wm.wait(timeout=5)
            except subprocess.TimeoutExpired:
                wm.kill()
                wm.wait()
            if log_path.exists():
                print(log_path.read_text(errors="replace"))


if __name__ == "__main__":
    main()
