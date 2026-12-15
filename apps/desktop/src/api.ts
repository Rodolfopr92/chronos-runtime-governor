import { invoke, isTauri } from "@tauri-apps/api/core";
import type {
  BenchmarkResult,
  GovernorSnapshot,
  JobSnapshot,
  HealthSnapshot,
  SystemSnapshot,
  WorkloadClass,
  WorkloadRequest,
} from "./types";

export interface ChronosApi {
  runtime: "native" | "browser-simulation";
  governorSnapshot(): Promise<GovernorSnapshot>;
  systemSnapshot(): Promise<SystemSnapshot>;
  healthSnapshot(record?: boolean): Promise<HealthSnapshot>;
  launch(request: WorkloadRequest): Promise<string>;
  cancel(jobId: string): Promise<void>;
  benchmark(iterations?: number): Promise<BenchmarkResult>;
  optimize(): Promise<void>;
  checkpoint(): Promise<void>;
}

const nativeApi: ChronosApi = {
  runtime: "native",
  governorSnapshot: () => invoke("governor_snapshot"),
  systemSnapshot: () => invoke("system_snapshot"),
  healthSnapshot: (record = false) => invoke(record ? "record_health_snapshot" : "health_snapshot"),
  launch: (request) => invoke("launch_demo_workload", { request }),
  cancel: (jobId) => invoke("cancel_job", { jobId }),
  benchmark: (iterations = 50) => invoke("database_benchmark", { iterations }),
  optimize: () => invoke("optimize_database"),
  checkpoint: () => invoke("checkpoint_wal"),
};

export class BrowserSimulation implements ChronosApi {
  runtime = "browser-simulation" as const;
  private jobs: JobSnapshot[] = [];
  private requests = new Map<string, WorkloadRequest>();
  private timing = new Map<string, { queued: number; started: number | null }>();
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private waiters = new Map<string, (job: JobSnapshot) => void>();
  private completed = 4;
  private failed = 0;
  private cancelled = 0;
  private timedOut = 0;

  private policy(className: WorkloadClass) {
    return className === "heavy" ? { capacity: 1, timeout: 30_000 } : { capacity: 2, timeout: 60_000 };
  }

  async governorSnapshot(): Promise<GovernorSnapshot> {
    const pool = (className: WorkloadClass) => {
      const { capacity, timeout } = this.policy(className);
      const running = this.jobs.filter((job) => job.class === className && job.state === "running").length;
      const queued = this.jobs.filter((job) => job.class === className && job.state === "queued").length;
      return { class: className, capacity, available: capacity - running, running, queued, waitTimeoutMs: timeout };
    };
    return {
      capturedAt: new Date().toISOString(),
      heavy: pool("heavy"),
      ingest: pool("ingest"),
      jobs: this.jobs.map((job) => ({ ...job })).reverse(),
      totalCompleted: this.completed,
      totalFailed: this.failed,
      totalCancelled: this.cancelled,
      totalTimedOut: this.timedOut,
    };
  }

  async launch(request: WorkloadRequest): Promise<string> {
    if (this.requests.size >= 256) throw new Error("governor active job limit reached");
    if (new TextEncoder().encode(request.label).length > 256 || !Number.isSafeInteger(request.durationMs) || request.durationMs < 0 || request.durationMs > 60_000) {
      throw new Error("demo request exceeds label or duration limit");
    }
    const id = crypto.randomUUID();
    const job: JobSnapshot = {
      id, label: request.label, class: request.class, state: "queued",
      memoryHintMb: request.memoryHintMb, queuedAt: new Date().toISOString(),
      startedAt: null, finishedAt: null, waitMs: null, runMs: null, error: null,
    };
    this.jobs.push(job);
    this.timing.set(id, { queued: performance.now(), started: null });
    this.requests.set(id, { ...request });
    this.timers.set(id, setTimeout(() => {
      if (job.state === "queued") this.finish(job, "timed_out", "queue timeout");
    }, this.policy(job.class).timeout));
    this.pump(job.class);
    return id;
  }

  private clearTimer(id: string) {
    const timer = this.timers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    this.timers.delete(id);
  }

  private pump(className: WorkloadClass) {
    const { capacity, timeout } = this.policy(className);
    let running = this.jobs.filter((job) => job.class === className && job.state === "running").length;
    for (const job of this.jobs) {
      if (running >= capacity) break;
      if (job.class !== className || job.state !== "queued") continue;
      const request = this.requests.get(job.id);
      const timing = this.timing.get(job.id);
      if (!request || !timing) continue;
      const now = performance.now();
      if (now - timing.queued >= timeout) {
        this.finish(job, "timed_out", "queue timeout", false);
        continue;
      }
      this.clearTimer(job.id);
      job.state = "running";
      job.startedAt = new Date().toISOString();
      timing.started = now;
      job.waitMs = Math.floor(now - timing.queued);
      running += 1;
      this.timers.set(job.id, setTimeout(() => {
        this.finish(job, request.fail ? "failed" : "completed", request.fail ? "synthetic failure requested" : null);
      }, request.durationMs));
    }
  }

  private finish(job: JobSnapshot, state: "completed" | "failed" | "cancelled" | "timed_out", error: string | null, pump = true) {
    if (job.state !== "queued" && job.state !== "running") return;
    this.clearTimer(job.id);
    job.state = state;
    job.finishedAt = new Date().toISOString();
    const timing = this.timing.get(job.id);
    if (timing) {
      const now = performance.now();
      job.waitMs ??= Math.floor(now - timing.queued);
      if (timing.started !== null) job.runMs = Math.floor(now - timing.started);
      this.timing.delete(job.id);
    }
    job.error = error;
    this.requests.delete(job.id);
    if (state === "completed") this.completed += 1;
    else if (state === "failed") this.failed += 1;
    else if (state === "cancelled") this.cancelled += 1;
    else this.timedOut += 1;
    this.waiters.get(job.id)?.({ ...job });
    this.waiters.delete(job.id);
    let excess = this.jobs.length - this.requests.size - 100;
    this.jobs = this.jobs.filter((entry) => {
      if (excess > 0 && !this.requests.has(entry.id)) {
        excess -= 1;
        return false;
      }
      return true;
    });
    if (pump) this.pump(job.class);
  }

  async cancel(jobId: string): Promise<void> {
    const job = this.jobs.find((item) => item.id === jobId);
    if (!job || !this.requests.has(jobId)) throw new Error("unknown active job");
    this.finish(job, "cancelled", "cancelled by observer");
  }

  async systemSnapshot(): Promise<SystemSnapshot> {
    const wave = (Math.sin(Date.now() / 1200) + 1) / 2;
    return {
      sampledAt: new Date().toISOString(),
      totalRamBytes: 16 * 1024 ** 3,
      usedRamBytes: (6.2 + wave * 1.4) * 1024 ** 3,
      processRamBytes: (118 + wave * 28) * 1024 ** 2,
      cpuLoadPct: 18 + wave * 34,
      processCpuPct: 3 + wave * 8,
    };
  }

  async healthSnapshot(): Promise<HealthSnapshot> {
    return {
      capturedAt: new Date().toISOString(),
      database: {
        storageLabel: "local://chronos-showcase.db",
        dbSizeBytes: 1_835_008,
        walSizeBytes: 61_832,
        integrityOk: true,
        integrityMessage: "ok",
        freelistPages: 2,
        pageCount: 448,
        tableCount: 4,
        totalRows: 248,
      },
      vault: {
        storageLabel: "local://vault/*.parquet",
        totalParquetBytes: 163_840,
        parquetFileCount: 4,
        oldestFileDate: new Date(Date.now() - 86_400_000 * 3).toISOString(),
        newestFileDate: new Date().toISOString(),
      },
    };
  }

  async benchmark(iterations = 50): Promise<BenchmarkResult> {
    const jobId = await this.launch({ label: "SQLite benchmark", class: "heavy", durationMs: 950, memoryHintMb: 64, fail: false });
    const job = await new Promise<JobSnapshot>((resolve) => this.waiters.set(jobId, resolve));
    if (job.state !== "completed") throw new Error(job.error ?? "benchmark did not complete");
    return { jobId, iterations, totalElapsedMs: 12, meanElapsedUs: 237, minElapsedUs: 91, maxElapsedUs: 812 };
  }

  async optimize(): Promise<void> { await new Promise((resolve) => setTimeout(resolve, 450)); }
  async checkpoint(): Promise<void> { await new Promise((resolve) => setTimeout(resolve, 250)); }
}

export const chronosApi: ChronosApi = isTauri() ? nativeApi : new BrowserSimulation();
