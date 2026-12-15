#!/usr/bin/env python3
"""Linux process-level baseline; synthetic inputs only, no user mail or documents."""
import base64
import json
import os
import shutil
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "integrations" / "craft" / "target"
MIB = 1024 * 1024


def measure(executable, path, time_bin, repeats=3):
    samples = []
    for _ in range(repeats):
        with tempfile.TemporaryDirectory() as tmp:
            rss_file = Path(tmp) / "rss"
            start = time.monotonic()
            result = subprocess.run(
                [time_bin, "-f", "%M", "-o", str(rss_file),
                 str(executable), str(path)],
                capture_output=True, text=True, check=True, timeout=60,
            )
            samples.append({
                "wall_ms": round((time.monotonic() - start) * 1000, 2),
                "peak_rss_kib": int(rss_file.read_text().strip()),
            })
            if "available_slots: 8, available_memory_mb: 512" not in result.stdout:
                raise RuntimeError("example did not restore its reservations")
    return {
        "input_bytes": path.stat().st_size,
        "samples": samples,
        "median_wall_ms": statistics.median(s["wall_ms"] for s in samples),
        "max_peak_rss_kib": max(s["peak_rss_kib"] for s in samples),
    }


def main():
    profile = sys.argv[1] if len(sys.argv) > 1 else "release"
    if profile not in ("debug", "release"):
        raise SystemExit("profile must be debug or release")
    time_bin = shutil.which(os.environ.get("CHRONOS_TIME_BIN", "time"))
    if not time_bin:
        raise SystemExit("GNU time is needed; install it or set CHRONOS_TIME_BIN to its executable")
    target = Path(os.environ.get("CARGO_TARGET_DIR", TARGET))
    bins = target / profile / "examples"
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        many = tmp / "many.csv"
        many.write_bytes(b"id,value,note\n" + b'1,12.5,"quoted, field"\n' * 99_999)
        wide = tmp / "wide.csv"
        wide.write_bytes(b'field\n"' + b'a' * (7 * MIB) + b'"\n')
        mail = tmp / "attachment.eml"
        encoded = base64.encodebytes(b"a" * (4 * MIB)).replace(b"\n", b"\r\n")
        mail.write_bytes(
            b"MIME-Version: 1.0\r\nContent-Type: application/octet-stream\r\n"
            b"Content-Disposition: attachment; filename=synthetic.bin\r\n"
            b"Content-Transfer-Encoding: base64\r\n\r\n" + encoded
        )
        fixtures = ROOT / "integrations" / "craft" / "fixtures"
        cases = [
            ("csv-small", "profile", fixtures / "sample.csv"),
            ("csv-many-records", "profile", many),
            ("csv-large-field", "profile", wide),
            ("mime-small", "mail_profile", fixtures / "sample.eml"),
            ("mime-large-attachment", "mail_profile", mail),
        ]
        report = {
            "build_profile": profile,
            "platform": os.uname().sysname,
            "measurement": "GNU time maximum process RSS; wall time includes startup",
            "cases": {name: measure(bins / exe, path, time_bin) for name, exe, path in cases},
        }
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
