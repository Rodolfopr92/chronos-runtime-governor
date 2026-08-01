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

class BrowserSimulation implements ChronosApi {
  runtime = "browser-simulation" as const;
  private jobs: GovernorSnapshot["jobs"] = [];
  private completed = 4;
  private failed = 0;
  private cancelled = 0;
  private timedOut = 0;

  async governorSnapshot(): Promise<GovernorSnapshot> {
    const pool = (className: WorkloadClass, capacity: number, timeout: number) => {
      const running = this.jobs.filter((job) => job.class === className && job.state === "running").length;
      const queued = this.jobs.filter((job) => job.class === className && job.state === "queued").length;
      return { class: className, capacity, available: Math.max(0, capacity - running), running, queued, waitTimeoutMs: timeout };
    };
    return {
      capturedAt: new Date().toISOString(),
      heavy: pool("heavy", 1, 30_000),
      ingest: pool("ingest", 2, 60_000),
      jobs: [...this.jobs].reverse(),
      totalCompleted: this.completed,
      totalFailed: this.failed,
      totalCancelled: this.cancelled,
      totalTimedOut: this.timedOut,
    };
  }

  async launch(request: WorkloadRequest): Promise<string> {
    const id = crypto.randomUUID();
    const job: JobSnapshot = {
      id,
      label: request.label,
      class: request.class,
      state: "queued",
      memoryHintMb: request.memoryHintMb,
      queuedAt: new Date().toISOString(),
      startedAt: null,
      finishedAt: null,
      waitMs: null,
      runMs: null,
      error: null,
    };
    this.jobs.push(job);
    window.setTimeout(() => {
      const current = this.jobs.find((item) => item.id === id);
      if (!current || current.state !== "queued") return;
      const capacity = request.class === "heavy" ? 1 : 2;
      const running = this.jobs.filter((item) => item.class === request.class && item.state === "running").length;
      if (running >= capacity) {
        window.setTimeout(() => void this.promote(id, request), 250);
      } else {
        void this.promote(id, request);
      }
    }, 50);
    return id;
  }

  private async promote(id: string, request: WorkloadRequest): Promise<void> {
    const job = this.jobs.find((item) => item.id === id);
    if (!job || job.state !== "queued") return;
    const capacity = request.class === "heavy" ? 1 : 2;
    const running = this.jobs.filter((item) => item.class === request.class && item.state === "running").length;
    if (running >= capacity) {
      window.setTimeout(() => void this.promote(id, request), 250);
      return;
    }
    job.state = "running";
    job.startedAt = new Date().toISOString();
    job.waitMs = Date.now() - Date.parse(job.queuedAt);
    window.setTimeout(() => {
      if (job.state !== "running") return;
      job.state = request.fail ? "failed" : "completed";
      job.finishedAt = new Date().toISOString();
      job.runMs = request.durationMs;
      if (request.fail) {
        job.error = "synthetic failure requested";
        this.failed += 1;
      } else {
        this.completed += 1;
      }
    }, request.durationMs);
  }

  async cancel(jobId: string): Promise<void> {
    const job = this.jobs.find((item) => item.id === jobId);
    if (!job) return;
    if (job.state === "queued" || job.state === "running") {
      job.state = "cancelled";
      job.finishedAt = new Date().toISOString();
      job.error = "cancelled by observer";
      this.cancelled += 1;
    }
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
    await this.launch({ label: "SQLite benchmark", class: "heavy", durationMs: 950, memoryHintMb: 64, fail: false });
    await new Promise((resolve) => window.setTimeout(resolve, 1000));
    return { jobId: crypto.randomUUID(), iterations, totalElapsedMs: 12, meanElapsedUs: 237, minElapsedUs: 91, maxElapsedUs: 812 };
  }

  async optimize(): Promise<void> { await new Promise((resolve) => window.setTimeout(resolve, 450)); }
  async checkpoint(): Promise<void> { await new Promise((resolve) => window.setTimeout(resolve, 250)); }
}

export const chronosApi: ChronosApi = isTauri() ? nativeApi : new BrowserSimulation();
