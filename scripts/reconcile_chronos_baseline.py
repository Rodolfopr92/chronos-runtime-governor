#!/usr/bin/env python3
"""Verify the preserved baseline ZIP and strip large per-job/sample arrays."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys
from zipfile import ZipFile

REV = "2582be950ed62a62da9264cb58723842b0152beb"
DIGEST = "dfa784a10791dcdace590a2965116a7797f4834fd830b37afed09389f17a2c81"
TIERS = (5, 30, 120, 600)
LIMIT = 4 * 1024 * 1024

def check(condition, message):
    if not condition:
        raise ValueError(message)

def summarize(path):
    check(path.stat().st_size <= LIMIT, "unexpected archive size")
    check(hashlib.sha256(path.read_bytes()).hexdigest() == DIGEST, "archive digest mismatch")
    with ZipFile(path) as archive:
        expected = {"lost-terminal.json", *(f"soak-{sec}.json" for sec in TIERS)}
        check(set(archive.namelist()) == expected and len(archive.namelist()) == len(expected),
              "unexpected archive members")
        check(all(x.file_size <= LIMIT for x in archive.infolist()), "oversized evidence member")
        lost = json.loads(archive.read("lost-terminal.json"))
        check(lost["revision"] == REV and len(lost["trials"]) == 2, "lost-reply evidence mismatch")
        check({row["client"] for row in lost["trials"]} == {"gridcraft", "mailcraft"}, "missing pilot")
        for row in lost["trials"]:
            check(row["status"] == "PASS" and row["peer"] != row["client"]
                  and all(row[k] == 1 for k in ("submission_attempts_before_peer",
                          "finished_before_losing_reply", "admitted_before_peer", "peer_successes"))
                  and row["duplicate_executions_observed"] == row["worker_groups_after_shutdown"] == 0,
                  "lost reply trial did not reconcile")
        tiers = []
        for sec in TIERS:
            row = json.loads(archive.read(f"soak-{sec}.json"))
            check(row["git_head"] == REV and row["status"] == "PASS"
                  and row["target_duration_seconds"] == sec, "wrong tier or revision")
            jobs = row.pop("jobs")
            samples = row.pop("samples")
            counts = Counter(x["app"] for x in jobs)
            n = len(jobs)
            a0, a1 = row["admission_before"], row["admission_after"]
            s0, s1 = row["state_before"], row["state_after"]
            check(all(x["outcome"] == "completed" for x in jobs)
                  and len({x["job_id"] for x in jobs}) == n and row["totals"] == {"completed": n}
                  and counts == row["submitted_by_app"]
                  and counts == {app: vals["success_count"] for app, vals in row["per_app"].items()}
                  and n == a1["admitted"] - a0["admitted"] == s1["completed"] - s0["completed"]
                  == row["worker_groups"]["observations"], "execution and authority totals differ")
            check(a1["waiting"] == row["unclassified_submissions"] == row["authority_exit"] == 0
                  and all(a0[k] == a1[k] for k in ("rejected", "timed_out", "abandoned"))
                  and all(s0[k] == s1[k] for k in ("slots", "memory_mib", "failed", "cancelled", "timed_out"))
                  and not any(row[k] for k in ("remaining_worker_groups", "remaining_runtime_files",
                                              "remaining_visible_staging_entries")), "unclean run or shutdown")
            # Keep compact comparable fields. Do not archive individual IDs or sample streams.
            tiers.append({"seconds": sec, "completed": n, "elapsed_seconds": row["elapsed_seconds"],
                          "by_app": dict(counts), "admission": a1, "state_after": s1,
                          "worker_groups": row["worker_groups"],
                          "runner": [row["kernel_release"], row["machine"]],
                          "process_peak_rss_kib": max(x["authority_process"]["rss_kib"] for x in samples),
                          "latency_ms": {app: {"e2e": a["end_to_end"], "submit_to_job": a["submit_to_cli_job_observed"]}
                                         for app, a in row["per_app"].items()}})
        return {"revision": REV, "zip_sha256": DIGEST, "artifact_id": 16833862422,
                "workflow_runs": {"ordinary": 49439384990, "strict_pilots": 49439383087},
                "total_completed": sum(x["completed"] for x in tiers), "tiers": tiers, "lost_terminal": lost}

if __name__ == "__main__":
    print(json.dumps(summarize(Path(sys.argv[1])), sort_keys=True, indent=2))
