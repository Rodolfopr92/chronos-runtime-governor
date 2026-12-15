#!/usr/bin/env python3
"""Observe the real Tauri panel with WebKitWebDriver and a strict test authority."""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time
from urllib.error import HTTPError, URLError
from urllib.request import Request, build_opener, ProxyHandler

from test_strict_worker_recovery import BINS, CSV, monitor, session, until

ROOT = Path(__file__).resolve().parents[1]
OPEN = build_opener(ProxyHandler({}))
PANEL = "section[aria-label='Shared service monitor']"
ELEMENT = "element-6066-11e4-a52e-4f735466cecf"


def driver_request(method, path, payload=None):
    body = json.dumps(payload).encode() if payload is not None else None
    request = Request("http://127.0.0.1:4444" + path, data=body, method=method,
                      headers={"Content-Type": "application/json"})
    with OPEN.open(request, timeout=25) as result:
        return json.loads(result.read())["value"]


def driver_up():
    try:
        return driver_request("GET", "/status")["ready"]
    except URLError:
        return False


def panel_status(route, expected):
    def read():
        try:
            key = driver_request("POST", route + "/element",
                                 {"using": "css selector", "value": PANEL})[ELEMENT]
        except HTTPError as error:
            if error.code == 404:
                return None
            raise
        return key if expected in driver_request("GET", f"{route}/element/{key}/text") else None
    return until(read, seconds=15)


@contextmanager
def authority(root, cgroup):
    authority = subprocess.Popen(
        [BINS / "chronos-craft-service", root, BINS / "chronos-craft-worker",
         cgroup, "gridcraft:csv", "chronos-monitor:monitor"],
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
            until(driver_up, seconds=10)
            value = driver_request("POST", "/session", {"capabilities": {"alwaysMatch": {
                "browserName": "wry", "tauri:options": {"application": str(ROOT / "target/debug/chronos-desktop")}
            }}})
            route = "/session/" + value["sessionId"]
            panel_status(route, "Connect shared service monitor")
            button = driver_request("POST", route + "/element", {
                "using": "css selector", "value": PANEL + " button",
            })[ELEMENT]
            driver_request("POST", f"{route}/element/{button}/click", {})
            panel_status(route, "8 global slots")
            panel_status(route, "0 completed")
            profile(first_generation)
            panel_status(route, "1 completed")
            assert monitor(first_generation, "monitor") == (8, 512, 1, 0, 0, 0)
            first.close()
            assert first_service.returncode == 0
            panel_status(route, "Shared service unavailable or monitor not authorized.")
            with authority(service_root, cgroup) as (replacement, generation):
                assert generation != first_generation
                assert (generation / "chronos-monitor.token").read_bytes() != first_token
                panel_status(route, "Authority restarted; counters belong to the new session.")
                panel_status(route, "0 completed")
                driver_request("DELETE", route)
                route = None
                assert replacement.poll() is None
                profile(generation)
                assert monitor(generation, "monitor") == (8, 512, 1, 0, 0, 0)
            print(f"native_monitor live_counts=1 outage=1 rotated=1 reset=1 "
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
