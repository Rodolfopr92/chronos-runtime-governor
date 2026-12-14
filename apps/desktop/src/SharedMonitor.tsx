import { invoke, isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";

interface SharedSnapshot {
  availableSlots: number;
  availableMemoryMib: number;
  completed: number;
  failed: number;
  cancelled: number;
  timedOut: number;
  applications: { name: string; availableSlots: number; availableMemoryMib: number; sessionActive: boolean }[];
}

export default function SharedMonitor() {
  const native = isTauri();
  const [enabled, setEnabled] = useState(false);
  const [snapshot, setSnapshot] = useState<SharedSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const inFlight = useRef(false);
  const generation = useRef(0);

  const refresh = useCallback(async (epoch: number) => {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const value = await invoke<SharedSnapshot>("shared_service_snapshot");
      if (generation.current === epoch) { setSnapshot(value); setError(null); }
    } catch {
      if (generation.current === epoch) {
        setSnapshot(null);
        setError("Shared service unavailable or monitor not authorized.");
      }
    } finally { inFlight.current = false; }
  }, []);

  useEffect(() => {
    if (!native || !enabled) return;
    const epoch = ++generation.current;
    void refresh(epoch);
    const timer = window.setInterval(() => void refresh(epoch), 2000);
    return () => { ++generation.current; window.clearInterval(timer); };
  }, [enabled, native, refresh]);

  return (
    <section className="panel thesis" aria-label="Shared service monitor">
      <strong>Shared native authority · read-only</strong>
      <span>Separate from the local workload laboratory. Admission estimates, not measured memory.</span>
      {native ? (
        <button type="button" onClick={() => {
          setSnapshot(null); setError(null); setEnabled(!enabled);
        }}>{enabled ? "Disconnect monitor" : "Connect shared service monitor"}</button>
      ) : <span>Unavailable in browser simulation.</span>}
      {enabled && !snapshot && !error && <span role="status">Waiting for shared service…</span>}
      {enabled && error && <span role="alert">{error}</span>}
      {enabled && snapshot && (
        <div>
          <p>{snapshot.availableSlots} global slots · {snapshot.availableMemoryMib} MiB admission capacity</p>
          <p>{snapshot.completed} completed · {snapshot.failed} failed · {snapshot.cancelled} cancelled · {snapshot.timedOut} timed out</p>
          {snapshot.applications.map(app => (
            <p key={app.name}>{app.name}: {app.availableSlots} effective slots, {app.availableMemoryMib} MiB effective capacity · {app.sessionActive ? "session active" : "no active session"}</p>
          ))}
        </div>
      )}
    </section>
  );
}
