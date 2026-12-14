import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { chronosApi } from "./api";
import SharedMonitor from "./SharedMonitor";
import type { BenchmarkResult, GovernorSnapshot, HealthSnapshot, JobSnapshot, SystemSnapshot, WorkloadClass } from "./types";

const bytes = (value: number) => value >= 1024 ** 3 ? `${(value / 1024 ** 3).toFixed(2)} GB` : `${(value / 1024 ** 2).toFixed(1)} MB`;
const pct = (value: number) => `${Math.max(0, value).toFixed(1)}%`;

export default function App() {
  const [governor, setGovernor] = useState<GovernorSnapshot | null>(null);
  const [system, setSystem] = useState<SystemSnapshot | null>(null);
  const [health, setHealth] = useState<HealthSnapshot | null>(null);
  const [benchmark, setBenchmark] = useState<BenchmarkResult | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState("Ready. Launch a workload to watch CHRONOS arbitrate the machine.");

  const governorFlight = useRef<Promise<void> | null>(null);
  const systemFlight = useRef<Promise<void> | null>(null);
  const healthFlight = useRef<Promise<void> | null>(null);
  const maintenance = useRef(false);
  const [governorError, setGovernorError] = useState<string | null>(null);
  const [systemError, setSystemError] = useState<string | null>(null);
  const [healthError, setHealthError] = useState<string | null>(null);

  const refreshGovernor = useCallback(() => {
    if (governorFlight.current) return governorFlight.current;
    const pending = chronosApi.governorSnapshot()
      .then((snapshot) => { setGovernor(snapshot); setGovernorError(null); })
      .catch((error: unknown) => { setGovernorError(String(error)); })
      .finally(() => { governorFlight.current = null; });
    governorFlight.current = pending;
    return pending;
  }, []);

  const refreshSystem = useCallback(() => {
    if (systemFlight.current) return systemFlight.current;
    const pending = chronosApi.systemSnapshot()
      .then((snapshot) => { setSystem(snapshot); setSystemError(null); })
      .catch((error: unknown) => { setSystemError(String(error)); })
      .finally(() => { systemFlight.current = null; });
    systemFlight.current = pending;
    return pending;
  }, []);

  const refreshHealth = useCallback(() => {
    if (maintenance.current) return Promise.resolve();
    if (healthFlight.current) return healthFlight.current;
    const pending = chronosApi.healthSnapshot()
      .then((snapshot) => { setHealth(snapshot); setHealthError(null); })
      .catch((error: unknown) => { setHealthError(String(error)); })
      .finally(() => { healthFlight.current = null; });
    healthFlight.current = pending;
    return pending;
  }, []);

  useEffect(() => {
    const tick = () => { void refreshGovernor(); void refreshSystem(); };
    tick();
    void refreshHealth();
    const timer = window.setInterval(tick, 750);
    const slowTimer = window.setInterval(() => void refreshHealth(), 30_000);
    return () => {
      window.clearInterval(timer);
      window.clearInterval(slowTimer);
    };
  }, [refreshGovernor, refreshSystem, refreshHealth]);

  useEffect(() => {
    if (chronosApi.runtime !== "native") return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen("chronos://shutdown-incomplete", () => {
      setNotice("Shutdown is waiting for existing work. New work is closed; retry closing after it stops.");
    }).then((cleanup) => {
      if (disposed) cleanup();
      else unlisten = cleanup;
    }).catch((error: unknown) => {
      if (!disposed) setNotice(String(error));
    });
    return () => { disposed = true; unlisten?.(); };
  }, []);

  const launch = async (className: WorkloadClass, label: string, durationMs: number, memoryHintMb: number, fail = false) => {
    try {
      const id = await chronosApi.launch({ label, class: className, durationMs, memoryHintMb, fail });
      setNotice(`${label} queued as ${id.slice(0, 8)}. The permit pool decides when it may run.`);
      void refreshGovernor();
    } catch (error) {
      setNotice(String(error));
    }
  };

  const performMaintenance = async (label: string, action: () => Promise<void>) => {
    if (maintenance.current) return;
    maintenance.current = true;
    setBusy(label);
    try {
      // Avoid racing an already outstanding diagnostic request.
      await healthFlight.current;
      await action();
      setNotice(`${label} completed.`);
    } catch (error) {
      setNotice(String(error));
    } finally {
      maintenance.current = false;
      setBusy(null);
      void refreshGovernor();
      void refreshSystem();
      await refreshHealth();
    }
  };

  const activeJobs = useMemo(() => governor?.jobs.filter((job) => job.state === "queued" || job.state === "running") ?? [], [governor]);

  return (
    <main className="app-shell">
      <header className="hero">
        <div>
          <div className="eyebrow">RUNTIME CONTROL PLANE · SHOWCASE BUILD</div>
          <h1>CHRONOS</h1>
          <p>Local-first workload governance for analytical and AI systems under memory pressure.</p>
        </div>
        <div className="runtime-chip"><span />{chronosApi.runtime}</div>
      </header>

      <section className="thesis panel">
        <strong>What this proves</strong>
        <span>Typed Rust authority, async concurrency, backpressure, cancellation, health diagnostics, observability, and a frontend that never owns the machine.</span>
      </section>

      <SharedMonitor />

      <section className="pool-grid">
        <PoolCard title="HEAVY" subtitle="DuckDB · solvers · model inference · benchmarks" pool={governor?.heavy} accent="gold" />
        <PoolCard title="INGEST" subtitle="CSV/XLSX · Parquet · batch normalization" pool={governor?.ingest} accent="red" />
        <MetricCard label="HOST CPU" value={system ? pct(system.cpuLoadPct) : "—"} detail={system ? `CHRONOS process ${pct(system.processCpuPct)}` : "sampling"} />
        <MetricCard label="HOST MEMORY" value={system ? bytes(system.usedRamBytes) : "—"} detail={system ? `${bytes(system.totalRamBytes)} installed` : "sampling"} />
      </section>

      <section className="workbench-grid">
        <div className="panel workload-lab">
          <SectionTitle index="01" title="Workload laboratory" copy="Launch controlled pressure. The UI requests work; Rust decides when it runs." />
          <div className="action-grid">
            <ActionButton onClick={() => launch("heavy", "DuckDB analytical scan", 4200, 560)} title="HEAVY SCAN" copy="1 permit · 560 MB hint" />
            <ActionButton onClick={() => launch("ingest", "Parquet ingestion A", 5200, 380)} title="INGEST A" copy="2 permit pool · 380 MB" />
            <ActionButton onClick={() => launch("ingest", "Parquet ingestion B", 4800, 410)} title="INGEST B" copy="Runs beside ingest A" />
            <ActionButton onClick={() => launch("heavy", "Synthetic failure", 1600, 320, true)} title="FAILURE PATH" copy="Proves RAII permit release" danger />
          </div>
          <button className="burst" onClick={() => {
            void launch("heavy", "Heavy burst 1", 3800, 420);
            void launch("heavy", "Heavy burst 2", 2400, 360);
            void launch("ingest", "Ingest burst 1", 3600, 300);
            void launch("ingest", "Ingest burst 2", 3600, 300);
            void launch("ingest", "Ingest burst 3", 2200, 260);
          }}>RUN CONTENTION DEMO</button>
          <p className="notice" role="status">{notice}</p>
          {governorError && <p role="alert">Job telemetry unavailable: {governorError}</p>}
          {systemError && <p role="alert">System telemetry unavailable: {systemError}</p>}
          {system && <small>System sampled: {new Date(system.sampledAt).toLocaleTimeString()}</small>}
        </div>

        <div className="panel architecture-card">
          <SectionTitle index="02" title="Authority boundary" copy="The renderer cannot allocate permits, open SQL, or touch arbitrary paths." />
          <div className="architecture-flow">
            {[
              ["FRONTEND", "Intent · status · cancellation"],
              ["TYPED IPC", "Commands · DTOs · events"],
              ["RUST CORE", "Policy · semaphores · lifecycle"],
              ["MACHINE", "CPU · RAM · database · vault"],
            ].map(([title, copy], index) => <div className="flow-step" key={title}><b>{title}</b><span>{copy}</span>{index < 3 && <i>→</i>}</div>)}
          </div>
          <div className="rule-list">
            <span>HEAVY capacity = 1</span><span>INGEST capacity = 2</span><span>Timeouts are policy</span><span>Cancellation requests stop; permits follow execution</span>
          </div>
        </div>
      </section>

      <section className="panel jobs-panel">
        <SectionTitle index="03" title="Live job ledger" copy={`${activeJobs.length} active · ${governor?.totalCompleted ?? 0} completed · ${governor?.totalFailed ?? 0} failed`} />
        <JobTable jobs={governor?.jobs ?? []} onCancel={async (job) => { try { await chronosApi.cancel(job.id); setNotice(`${job.label}: cancellation requested. Capacity returns when work stops.`); } catch (error) { setNotice(String(error)); } void refreshGovernor(); }} />
      </section>

      <section className="diagnostics-grid">
        <div className="panel">
          <SectionTitle index="04" title="Nest health" copy="Storage diagnostics refresh every 30 seconds; recording is explicit." />
          {health && <>
            <DiagnosticRow label="Database" value={health.database.storageLabel} />
            <DiagnosticRow label="Integrity" value={health.database.integrityOk ? "OK" : health.database.integrityMessage} good={health.database.integrityOk} />
            <DiagnosticRow label="Database size" value={bytes(health.database.dbSizeBytes)} />
            <DiagnosticRow label="Rows / tables" value={`${health.database.totalRows.toLocaleString()} / ${health.database.tableCount}`} />
            <DiagnosticRow label="Vault" value={`${health.vault.parquetFileCount} files · ${bytes(health.vault.totalParquetBytes)}`} />
          </>}
          {health && <small>Last checked: {new Date(health.capturedAt).toLocaleTimeString()}</small>}
          {healthError && <p role="alert">Diagnostics unavailable: {healthError}</p>}
          <div className="maintenance-actions">
            <button disabled={busy !== null} onClick={() => void performMaintenance("record", async () => { setHealth(await chronosApi.healthSnapshot(true)); })}>RECORD SNAPSHOT</button>
            <button disabled={busy !== null} onClick={() => void performMaintenance("checkpoint", () => chronosApi.checkpoint())}>WAL CHECKPOINT</button>
            <button disabled={busy !== null} onClick={() => void performMaintenance("optimize", () => chronosApi.optimize())}>OPTIMIZE</button>
          </div>
          {busy && <small className="busy">{busy.toUpperCase()} IN PROGRESS</small>}
        </div>

        <div className="panel">
          <SectionTitle index="05" title="Performance proof" copy="The benchmark itself enters the HEAVY pool and is visible in the ledger." />
          <div className="performance-stats">
            <MetricCard label="PROCESS RSS" value={system ? bytes(system.processRamBytes) : "—"} detail="Sampled outside command polling" />
            <MetricCard label="HEAVY AVAILABILITY" value={governor ? `${governor.heavy.available}/${governor.heavy.capacity}` : "—"} detail="Real semaphore state" />
          </div>
          <button className="benchmark" disabled={busy !== null} onClick={() => void performMaintenance("benchmark", async () => { setBenchmark(await chronosApi.benchmark(50)); })}>RUN 50× SQLITE BENCHMARK</button>
          {benchmark && <div className="benchmark-result"><b>{benchmark.meanElapsedUs} µs mean</b><span>{benchmark.minElapsedUs}–{benchmark.maxElapsedUs} µs range · {benchmark.totalElapsedMs} ms total</span></div>}
        </div>
      </section>

      <footer><span>CHRONOS v0.1.0</span><span>Standalone engineering showcase by Rodolfo P. Rodrigues</span></footer>
    </main>
  );
}

function SectionTitle({ index, title, copy }: { index: string; title: string; copy: string }) {
  return <div className="section-title"><span>{index}</span><div><h2>{title}</h2><p>{copy}</p></div></div>;
}

function PoolCard({ title, subtitle, pool, accent }: { title: string; subtitle: string; pool: GovernorSnapshot["heavy"] | undefined; accent: string }) {
  const used = pool ? pool.capacity - pool.available : 0;
  const ratio = pool ? used / pool.capacity : 0;
  return <article className={`pool-card ${accent}`}>
    <div><span>{title}</span><b>{pool ? `${pool.available}/${pool.capacity}` : "—"}</b></div>
    <p>{subtitle}</p>
    <div className="meter"><i style={{ width: `${ratio * 100}%` }} /></div>
    <small>{pool?.running ?? 0} running · {pool?.queued ?? 0} queued</small>
  </article>;
}

function MetricCard({ label, value, detail }: { label: string; value: string; detail: string }) {
  return <article className="metric-card"><span>{label}</span><b>{value}</b><small>{detail}</small></article>;
}

function ActionButton({ title, copy, onClick, danger = false }: { title: string; copy: string; onClick: () => void; danger?: boolean }) {
  return <button className={`action-card ${danger ? "danger" : ""}`} onClick={onClick}><b>{title}</b><span>{copy}</span></button>;
}

function JobTable({ jobs, onCancel }: { jobs: JobSnapshot[]; onCancel: (job: JobSnapshot) => void }) {
  const active = jobs.filter((job) => job.state === "queued" || job.state === "running");
  const terminal = jobs.filter((job) => job.state !== "queued" && job.state !== "running");
  if (!jobs.length) return <div className="empty">No workloads yet. The ledger retains active jobs and up to 100 terminal jobs.</div>;
  return <div className="job-table">
    <div className="job-head"><span>WORKLOAD</span><span>CLASS</span><span>STATE</span><span>WAIT</span><span>RUN</span><span>ACTION</span></div>
    {[...active, ...terminal.slice(0, Math.max(0, 12 - active.length))].map((job) => <div className="job-row" key={job.id}>
      <span><b>{job.label}</b><small>{job.id.slice(0, 8)} · {job.memoryHintMb} MB hint</small></span>
      <span>{job.class.toUpperCase()}</span>
      <span><i className={`state-dot ${job.state}`} />{job.state.replace("_", " ").toUpperCase()}</span>
      <span>{job.waitMs === null ? "—" : `${job.waitMs} ms`}</span>
      <span>{job.runMs === null ? "—" : `${job.runMs} ms`}</span>
      <span>{(job.state === "queued" || job.state === "running") ? <button onClick={() => onCancel(job)}>CANCEL</button> : <small>{job.error ?? "closed"}</small>}</span>
    </div>)}
  </div>;
}

function DiagnosticRow({ label, value, good }: { label: string; value: string; good?: boolean }) {
  return <div className="diagnostic-row"><span>{label}</span><b className={good ? "good" : ""}>{value}</b></div>;
}
