export type WorkloadClass = "heavy" | "ingest";
export type JobState = "queued" | "running" | "completed" | "failed" | "cancelled" | "timed_out";

export interface WorkloadRequest {
  label: string;
  class: WorkloadClass;
  durationMs: number;
  memoryHintMb: number;
  fail: boolean;
}

export interface JobSnapshot {
  id: string;
  label: string;
  class: WorkloadClass;
  state: JobState;
  memoryHintMb: number;
  queuedAt: string;
  startedAt: string | null;
  finishedAt: string | null;
  waitMs: number | null;
  runMs: number | null;
  error: string | null;
}

export interface PoolSnapshot {
  class: WorkloadClass;
  capacity: number;
  available: number;
  running: number;
  queued: number;
  waitTimeoutMs: number;
}

export interface GovernorSnapshot {
  capturedAt: string;
  heavy: PoolSnapshot;
  ingest: PoolSnapshot;
  jobs: JobSnapshot[];
  totalCompleted: number;
  totalFailed: number;
  totalCancelled: number;
  totalTimedOut: number;
}

export interface SystemSnapshot {
  sampledAt: string;
  totalRamBytes: number;
  usedRamBytes: number;
  processRamBytes: number;
  cpuLoadPct: number;
  processCpuPct: number;
}

export interface DatabaseHealth {
  storageLabel: string;
  dbSizeBytes: number;
  walSizeBytes: number;
  integrityOk: boolean;
  integrityMessage: string;
  freelistPages: number;
  pageCount: number;
  tableCount: number;
  totalRows: number;
}

export interface VaultHealth {
  storageLabel: string;
  totalParquetBytes: number;
  parquetFileCount: number;
  oldestFileDate: string | null;
  newestFileDate: string | null;
}

export interface HealthSnapshot {
  capturedAt: string;
  database: DatabaseHealth;
  vault: VaultHealth;
}

export interface BenchmarkResult {
  jobId: string;
  iterations: number;
  totalElapsedMs: number;
  meanElapsedUs: number;
  minElapsedUs: number;
  maxElapsedUs: number;
}
