#!/usr/bin/env python3
"""Observe the real Tauri panel with WebKitWebDriver and a strict test authority."""
from contextlib import contextmanager, ExitStack
import http.client
import json
import os
import re
from pathlib import Path
import select
import signal
import subprocess
import tempfile
import time
from urllib.error import HTTPError, URLError
from urllib.request import Request, build_opener, ProxyHandler

from test_strict_worker_recovery import BINS, CSV, job, monitor, session, until
from test_strict_fifo_contention import thaw

ROOT = Path(__file__).resolve().parents[1]
OPEN = build_opener(ProxyHandler({}))
PANEL = "section[aria-label='Shared service monitor']"
ELEMENT = "element-6066-11e4-a52e-4f735466cecf"


def driver_request(method, path, payload=None, *, timeout=25):
    body = json.dumps(payload).encode() if payload is not None else None
    request = Request("http://127.0.0.1:4444" + path, data=body, method=method,
                      headers={"Content-Type": "application/json"})
    with OPEN.open(request, timeout=timeout) as result:
        return json.loads(result.read())["value"]


def wait_for_driver(driver):
    # tauri-driver can accept TCP connections before WebKitWebDriver has
    # bound its backend port. Only retry the read-only readiness request.
    deadline = time.monotonic() + 10
    last = "backend not ready"
    while (remaining := deadline - time.monotonic()) > 0:
        if (status := driver.poll()) is not None:
            raise RuntimeError(f"tauri-driver exited during startup (status {status})")
        try:
            if driver_request("GET", "/status", timeout=min(0.5, remaining))["ready"]:
                return
        except HTTPError as error:
            raise RuntimeError(f"WebDriver status returned HTTP {error.code}") from error
        except (URLError, http.client.RemoteDisconnected, ConnectionError, TimeoutError) as error:
            last = type(error).__name__
        time.sleep(min(0.05, max(0, deadline - time.monotonic())))
    raise RuntimeError(f"WebDriver readiness deadline expired: {last}")


def panel_status(route, *expected, seconds=15):
    def read():
        try:
            key = driver_request("POST", route + "/element",
                                 {"using": "css selector", "value": PANEL})[ELEMENT]
        except HTTPError as error:
            if error.code == 404:
                return None
            raise
        body = driver_request("GET", f"{route}/element/{key}/text")
        return key if all(label in body for label in expected) else None
    try:
        return until(read, seconds=seconds)
    except AssertionError as error:
        raise AssertionError(f"monitor did not render expected labels: {expected!r}") from error


@contextmanager
def authority(root, cgroup):
    authority = subprocess.Popen(
        [BINS / "chronos-craft-service", root, Path(os.environ["CHRONOS_MONITOR_FIXTURE_WORKER"]),
         cgroup, "gridcraft:csv", "queue-holder:csv", "queue-peer:csv", "chronos-monitor:monitor"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    )
    try:
        assert select.select([authority.stdout], [], [], 10)[0], "strict service startup timeout"
        ready = authority.stdout.readline(256).decode().strip()
        assert ready.startswith("READY "), ready
        generation = Path(ready.removeprefix("READY "))
        assert generation.parent == root
        yield authority, generation
    finally:
        authority.stdin.close()
        try:
            assert authority.wait(timeout=15) == 0
        except subprocess.TimeoutExpired:
            authority.kill()
            authority.wait()
            raise
        assert not list(cgroup.glob("chronos-*"))
        assert not (root / "current").exists()


def profile(generation):
    with ExitStack() as stack:
        _, reader = session(stack, generation, "gridcraft", "csv", CSV)
        start, ident = reader.readline(256).split()
        assert start == b"JOB"
        assert reader.readline(256).strip() == b"OK " + ident + b" csv 8 2 2 44"



def connect_and_observe_queue(route, started):
    """Observe the normal UI click/render path in one WebDriver operation."""
    # Budget inside the real admission deadline; do not extend service policy.
    budget = max(0, min(1.55, started + 1.65 - time.monotonic()))
    assert budget >= .15, "queue observation budget exhausted before connecting"
    script = """
        const [selector, expected, budget, done] = arguments;
        const panel = document.querySelector(selector);
        if (!panel) { done({clicked: false, labels: []}); return; }
        const button = Array.from(panel.querySelectorAll("button"))
            .find(node => node.textContent.trim() === "Connect shared service monitor");
        if (!button) { done({clicked: false, labels: []}); return; }
        let timer, finished = false;
        const labels = () => expected.filter(value => panel.innerText.includes(value));
        const finish = () => {
            if (finished) return;
            finished = true;
            observer.disconnect();
            clearTimeout(timer);
            done({clicked: true, labels: labels()});
        };
        const observer = new MutationObserver(() => {
            if (labels().length === expected.length) finish();
        });
        observer.observe(panel, {subtree: true, childList: true, characterData: true});
        timer = setTimeout(finish, budget);
        button.click();
    """
    expected = ["6 global slots", "1 completed", "1 waiting for admission"]
    observation = driver_request("POST", route + "/execute/async",
                                 {"script": script, "args": [PANEL, expected, int(budget * 1000)]},
                                 timeout=budget + .25)
    return observation, expected


def verify_live_queue(route, generation, cgroup):
    # Holder delays are compiled only into the disposable fixture binary.
    # The authority, cgroup policy, and WebView are production builds.
    with ExitStack() as stack:
        seen = set()
        held = []
        for app, body in [("gridcraft", b"X,b\n1,2\n"), ("queue-holder", b"Y,b\n1,2\n")]:
            _, reader = session(stack, generation, app, "csv", body)
            ident = job(reader)
            group, = until(lambda: set(cgroup.glob("chronos-*")) - seen, seconds=.8)
            assert group.parent == cgroup and re.fullmatch(r"chronos-[0-9a-f]{32}", group.name)
            seen.add(group)
            until(lambda: "populated 1" in (group / "cgroup.events").read_text(), seconds=.6)
            stack.callback(thaw, group)
            (group / "cgroup.freeze").write_text("1")
            until(lambda: "frozen 1" in (group / "cgroup.events").read_text(), seconds=.6)
            held.append((group, reader, ident))
        # These holders deliberately sleep three seconds in the test overlay.
        # Thawing both once the UI sees the queue need not free capacity inside
        # the real two-second admission deadline. Stop one disposable holder
        # and keep the other frozen until the queued request has been admitted.
        panel_status(route, "Connect shared service monitor")
        before = monitor(generation, "admission")
        started = time.monotonic()
        _, queued = session(stack, generation, "queue-peer", "csv", CSV)
        until(lambda: monitor(generation, "admission")[0] == 1, seconds=.5)
        pending = time.monotonic()
        # The production panel refreshes every two seconds, the same window
        # as admission. Connect while a real request is queued so the initial
        # refresh observes it immediately, independent of the timer phase.
        observation, expected = connect_and_observe_queue(route, started)
        if observation != {"clicked": True, "labels": expected}:
            admission = monitor(generation, "admission")
            state = monitor(generation, "monitor")
            raise AssertionError(
                f"live queue not rendered: observation={observation!r}; "
                f"elapsed_ms={(time.monotonic()-started)*1e3:.1f}; "
                f"waiting={admission[0]} timeouts_delta={admission[3]-before[3]} state={state!r}"
            )
        print("native_monitor authorized_connection=1 read_only_denial=1 live_counter=1", flush=True)
        observed = time.monotonic()
        stopped_group, stopped_reader, stopped_id = held[0]
        survivor_group, survivor_reader, survivor_id = held[1]
        (stopped_group / "cgroup.kill").write_text("1")
        released = time.monotonic()
        assert stopped_reader.readline(256).split() == [b"FAILED", stopped_id]
        frame = queued.readline(256).split()
        admission = monitor(generation, "admission")
        kind = "job" if frame[:1] == [b"JOB"] else "other"
        if frame in ([b"ERR", b"busy"], [b"ERR", b"timeout"], [b"ERR", b"admission-timeout"]):
            kind = "-".join(part.decode("ascii") for part in frame)
        print(f"native_monitor queue_frame={kind} pending_ms={(pending-started)*1e3:.1f} "
              f"visible_ms={(observed-started)*1e3:.1f} release_ms={(released-started)*1e3:.1f} "
              f"reply_ms={(time.monotonic()-started)*1e3:.1f} "
              f"admission_timeouts_delta={admission[3]-before[3]}", flush=True)
        assert len(frame) == 2 and frame[0] == b"JOB" and re.fullmatch(rb"[0-9a-f-]{36}", frame[1])
        queued_id = frame[1]
        assert not stopped_group.exists(), "fixture capacity released before its group was cleared"
        assert queued.readline(256).strip() == b"OK " + queued_id + b" csv 8 2 2 44"
        thaw(survivor_group)
        assert survivor_reader.readline(256).strip() == b"OK " + survivor_id + b" csv 8 2 2 44"
        panel_status(route, "0 waiting for admission")
        panel_status(route, "3 completed")
        assert monitor(generation, "monitor") == (8, 512, 3, 1, 0, 0)
        assert monitor(generation, "admission")[:5] == (0, before[1] + 1, *before[2:5])
        assert not list(cgroup.glob("chronos-*"))


def verify_stale_recovery(route, service):
    # Pause only this disposable authority to stall a real monitor poll.
    # There are no running jobs here, and SIGCONT is unconditional.
    assert service.poll() is None
    service.send_signal(signal.SIGSTOP)
    try:
        panel_status(route, "Stale observation", "3 completed",
                     "Shared service unavailable or monitor not authorized.")
    finally:
        service.send_signal(signal.SIGCONT)
    panel_status(route, "Recent observation", "3 completed")

def main():
    cgroup = Path(os.environ["CHRONOS_CGROUP_PARENT"]).resolve(strict=True)
    assert cgroup.name == "chronos-ci-sandbox.service"
    assert (cgroup / "cgroup.controllers").is_file()
    timestamp = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="chronos-gui-") as tmp, ExitStack() as first:
        xdg = Path(tmp)
        service_root = xdg / "chronos-craft"
        service_root.mkdir(mode=0o700)
        first_service, first_generation = first.enter_context(authority(service_root, cgroup))
        with ExitStack() as capability:
            _, response = session(capability, first_generation, "chronos-monitor", "csv", version=2)
            assert response.readline(256) == b"ERR operation\n"
        first_token = (first_generation / "chronos-monitor.token").read_bytes()
        env = {**os.environ, "XDG_RUNTIME_DIR": str(xdg), "XDG_DATA_HOME": str(xdg / "data"),
               "XDG_CONFIG_HOME": str(xdg / "config"), "GDK_BACKEND": "x11"}
        driver = subprocess.Popen(["tauri-driver"], env=env)
        route = None
        try:
            wait_for_driver(driver)
            value = driver_request("POST", "/session", {"capabilities": {"alwaysMatch": {
                "browserName": "wry", "tauri:options": {"application": str(ROOT / "target/debug/chronos-desktop")}
            }}})
            route = "/session/" + value["sessionId"]
            panel_status(route, "Connect shared service monitor")
            profile(first_generation)
            assert monitor(first_generation, "monitor") == (8, 512, 1, 0, 0, 0)
            verify_live_queue(route, first_generation, cgroup)
            print("native_monitor queue_visible=1 queued_job_completed=1 capacity_recovered=1", flush=True)
            verify_stale_recovery(route, first_service)
            print("native_monitor stale=1 resume=1", flush=True)
            first.close()
            assert first_service.returncode == 0
            panel_status(route, "Shared service unavailable or monitor not authorized.")
            print("native_monitor outage=1", flush=True)
            with authority(service_root, cgroup) as (replacement, generation):
                assert generation != first_generation
                assert (generation / "chronos-monitor.token").read_bytes() != first_token
                panel_status(route, "Authority restarted; counters belong to the new session.")
                panel_status(route, "0 completed")
                print("native_monitor new_generation=1 rotated_credentials=1 reset=1", flush=True)
                driver_request("DELETE", route)
                route = None
                assert replacement.poll() is None
                profile(generation)
                assert monitor(generation, "monitor") == (8, 512, 1, 0, 0, 0)
            print(f"native_monitor live_counts=1 queue=1 stale=1 outage=1 rotated=1 reset=1 "
                  f"authority_survives_desktop=1 elapsed_seconds={time.monotonic()-timestamp:.3f}")
        finally:
            try:
                if route is not None:
                    driver_request("DELETE", route)
            finally:
                driver.terminate()
                try:
                    driver.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    driver.kill()
                    driver.wait()


if __name__ == "__main__":
    main()
