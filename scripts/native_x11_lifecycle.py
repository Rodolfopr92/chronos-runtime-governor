"""Evidence helpers for the native lifecycle suites (no production shortcuts)."""
import re
from pathlib import Path
import subprocess
import time

TRACE = re.compile(r"^CHRONOS_NATIVE_TRACE elapsed_us=(\d+) phase=([a-z_]+)$")
MARKERS = {
    "CHRONOS shutdown drained",
    "CHRONOS shutdown incomplete; retry close after work stops",
    "CHRONOS_QA_WORKER_RETURNED",
    "CHRONOS_QA_QUEUED_EXECUTED",
    "CHRONOS_QA_ACTIVE_AND_QUEUED",
}


def xprop(*args):
    return subprocess.run(["xprop", *args], capture_output=True, text=True, timeout=3).stdout


def until(predicate, timeout, label):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(.05)
    raise AssertionError(f"deadline waiting for {label}")


def trace(path):
    return path.read_text(errors="replace") if path.exists() else ""


def has_phase(path, phase):
    return any(m[2] == phase for m in map(TRACE.fullmatch, trace(path).splitlines()) if m)


def assert_protocol_shutdown(path, minimum_closes=1):
    events = [m[2] for m in map(TRACE.fullmatch, trace(path).splitlines()) if m]
    if events.count("window_close_delivered") < minimum_closes:
        raise AssertionError("native close protocol delivery was not observed")
    required = iter(("webview_load_finished", "window_close_delivered", "governor_drain_started",
                     "governor_drain_complete", "app_exit_called", "event_loop_exit"))
    target = next(required, None)
    for phase in events:
        if phase == target:
            target = next(required, None)
    if target is not None:
        raise AssertionError(f"out-of-order or missing native lifecycle phase: {target}")


def report(path):
    for line in trace(path).splitlines():
        if TRACE.fullmatch(line) or line in MARKERS:
            print(line, flush=True)


class Display:
    def __init__(self, wm):
        self.wm = wm
        self.started = time.monotonic_ns()

    def note(self, phase):
        print(f"CHRONOS_X11_TRACE elapsed_us={(time.monotonic_ns()-self.started)//1000} phase={phase}",
              flush=True)

    def wait_for_wm(self):
        def ready():
            if self.wm.poll() is not None:
                raise AssertionError("openbox exited before publishing readiness")
            candidate = re.search(r"0x[0-9a-f]+", xprop("-root", "_NET_SUPPORTING_WM_CHECK"))
            return (candidate and int(candidate[0], 16)
                    and '"Openbox"' in xprop("-id", candidate[0], "_NET_WM_NAME")
                    and "_NET_CLOSE_WINDOW" in xprop("-root", "_NET_SUPPORTED"))
        until(ready, 10, "Openbox readiness and close-protocol support")
        self.note("wm_close_protocol_ready")

    def window(self, app, path, timeout):
        def mapped():
            if app.poll() is not None:
                raise AssertionError("desktop exited before map and WebView readiness")
            found = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid),
                 "--name", "CHRONOS Runtime Governor"],
                capture_output=True, text=True, timeout=3,
            )
            windows = [int(row) for row in found.stdout.splitlines() if row.isdecimal()]
            clients = {int(x, 16) for x in re.findall("0x[0-9a-f]+", xprop("-root", "_NET_CLIENT_LIST"))}
            both = clients.intersection(windows)
            return next(iter(both)) if len(both) == 1 and has_phase(path, "webview_load_finished") else None
        value = until(mapped, timeout, "mapped managed native window and completed WebView load")
        self.note("managed_window_and_webview_ready")
        return value

    def request_close(self, window):
        # Ask Openbox to close the specific managed window. This is the window
        # manager's normal close protocol, not a key broadcast or process signal.
        subprocess.run(["wmctrl", "-ic", hex(window)], check=True, timeout=5)
        self.note("targeted_wm_close_sent")

    def diagnostic(self, app, path):
        report(path)
        print(f"native_status={app.poll()} wm_status={self.wm.poll()}", flush=True)
        try:
            for line in xprop("-root", "_NET_SUPPORTING_WM_CHECK",
                              "_NET_CLIENT_LIST", "_NET_ACTIVE_WINDOW").splitlines():
                print(line[:256], flush=True)
            if app.poll() is None:
                root = Path(f"/proc/{app.pid}")
                children = root / "task" / str(app.pid) / "children"
                print("native child count:", len(children.read_text().split()))
                from collections import Counter
                states = Counter()
                for task in (root / "task").iterdir():
                    try:
                        raw = (task / "stat").read_text()
                        state = raw.rsplit(")", 1)[-1].split()[0]
                        if state in "RSDZTtWXxPI":
                            states[state] += 1
                    except (OSError, IndexError):
                        continue
                print("native thread states:", dict(states))
        except (OSError, subprocess.SubprocessError):
            print("bounded X11 diagnostics unavailable")
