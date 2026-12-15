#!/usr/bin/env python3
"""Run under xvfb-run; use a real X11 window and the WM close protocol."""
import os
import re
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def xprop(*args):
    return subprocess.run(["xprop", *args], capture_output=True, text=True, timeout=3).stdout


def wait_for_wm(wm):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        assert wm.poll() is None, "openbox exited before its readiness property appeared"
        candidate = re.search(r"0x[0-9a-f]+", xprop("-root", "_NET_SUPPORTING_WM_CHECK"))
        if candidate and int(candidate[0], 16):
            if "_NET_WM_NAME(UTF8_STRING)" in xprop("-id", candidate[0], "_NET_WM_NAME"):
                return
        time.sleep(0.1)
    raise RuntimeError("X11 window manager did not publish readiness")


def diagnostics(app, wm):
    # Keep numeric window metadata only. No titles, command lines or env values.
    print(f"x11 smoke: application_status={app.poll() if app else None} wm_status={wm.poll()}")
    for line in xprop("-root", "_NET_SUPPORTING_WM_CHECK", "_NET_CLIENT_LIST").splitlines():
        print(line[:256])
    if app and app.poll() is None:
        path = Path(f"/proc/{app.pid}/task/{app.pid}/children")
        print("native child count:", len(path.read_text().split()) if path.exists() else "unavailable")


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
            wait_for_wm(wm)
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
        except Exception:
            try:
                diagnostics(app, wm)
            except (OSError, subprocess.SubprocessError):
                print("bounded X11 diagnostics unavailable")
            raise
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
