#!/usr/bin/env python3
"""Summarize a matched strict A/B run without pooling quantiles across runs."""
import json
from pathlib import Path
import sys

BASELINE = "7060068a5b176e5fa88baf9af05f3c3fa7ba9071"
ORDER = ("A1", "B1", "B2", "A2")


def summarize(root):
    baseline = (root / "baseline.sha").read_text().strip()
    candidate = (root / "candidate.sha").read_text().strip()
    assert baseline == BASELINE and baseline != candidate and len(candidate) == 40
    runs = {}
    for arm in ORDER:
        raw = json.loads((root / f"{arm}.json").read_text())
        assert raw["status"] == "PASS" and raw["git_head"] == candidate
        assert raw["target_duration_seconds"] == 30 and raw["phase_trace_opt_in"] is True
        assert raw["completion_notify_marker"] == int(arm.startswith("B")), (arm, "notify marker")
        proc = [sample["authority_process"] for sample in raw["samples"]]
        assert len(proc) >= 2
        sampled_cpu = (proc[-1]["sampled_cpu_ticks"] - proc[0]["sampled_cpu_ticks"]) / raw["clock_ticks_per_second"]
        assert sampled_cpu >= 0
        runs[arm] = {
            "binary_commit": candidate if arm.startswith("B") else baseline,
            "notify": arm.startswith("B"),
            "elapsed_seconds": raw["elapsed_seconds"],
            "per_app": raw["per_app"],
            "authority_phases_ms": raw["authority_phases_ms"],
            "authority_sampled_cpu_seconds": sampled_cpu,
            "authority_sampled_peaks": {
                k: max(p[k] for p in proc)
                for k in ("fds", "rss_kib", "threads")
            },
            "main_thread_sampled_context_switch_delta": {
                k: proc[-1][k] - proc[0][k]
                for k in ("voluntary_ctxt_switches", "nonvoluntary_ctxt_switches")
            },
            "worker_groups": raw["worker_groups"],
            "authority_exit": raw["authority_exit"],
            "remaining_worker_groups": raw["remaining_worker_groups"],
            "remaining_runtime_files": raw["remaining_runtime_files"],
            "remaining_staging_entries": raw["remaining_visible_staging_entries"],
        }
    result = {
        "baseline": baseline, "candidate": candidate, "order": ORDER, "runs": runs,
        "interpretation": [
            "Matched closed-loop workload using the same two pinned release CLI binaries.",
            "Authority and worker use each arm's exact source. Harness git_head is candidate for all runs.",
            "Both arms trace; A must emit zero notify markers and B exactly one.",
            "Authority CPU delta covers first to last process samples, not full lifetime.",
            "Context-switch counters are for the authority main thread only, not all session threads.",
            "Reported percentiles are per trial; this four-trial experiment does not estimate population variance.",
        ],
    }
    (root / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


if __name__ == "__main__":
    print(json.dumps(summarize(Path(sys.argv[1])), indent=2))
