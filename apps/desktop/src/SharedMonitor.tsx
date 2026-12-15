import { invoke, isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";

interface SharedSnapshot {
  generation: string | null;
  admission: { waiting: number; admitted: number; rejected: number; timedOut: number; abandoned: number; peakWaiting: number; maxWaitUsec: number } | null;
  receivedAt: string;
  availableSlots: number;
  availableMemoryMib: number;
  completed: number;
  failed: number;
  cancelled: number;
  timedOut: number;
  applications: { name: string; availableSlots: number; availableMemoryMib: number; sessionActive: boolean }[];
}

export const observationNow = () => performance.now();
export const observationIsStale = (now: number, received: number) => now - received > 6000;

export default function SharedMonitor() {
  const native = isTauri();
  const [supported, setSupported] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [snapshot, setSnapshot] = useState<SharedSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const inFlight = useRef(false);
  const generation = useRef(0);
  const [now, setNow] = useState(observationNow);
  const [restarted, setRestarted] = useState(false);
  const authority = useRef<string | null>(null);
  const received = useRef(0);

  useEffect(() => {
    if (!native) return;
    let disposed = false;
    void invoke<boolean>("shared_service_supported").then(value => {
      if (!disposed) setSupported(value);
    }).catch(() => { if (!disposed) setSupported(false); });
    return () => { disposed = true; };
  }, [native]);

  const refresh = useCallback(async (epoch: number) => {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const value = await invoke<SharedSnapshot>("shared_service_snapshot");
      if (generation.current === epoch) {
        if (authority.current && value.generation !== authority.current) setRestarted(true);
        authority.current = value.generation;
        received.current = observationNow();
        setNow(received.current);
        setSnapshot(value);
        setError(null);
      }
    } catch {
      if (generation.current === epoch) {
        // Keep only the last successfully authorized snapshot, visibly stale.
        // A failed poll never supplies data; explicit disconnect clears it.
        setError("Shared service unavailable or monitor not authorized.");
      }
    } finally { inFlight.current = false; }
  }, []);

  useEffect(() => {
    if (!supported || !enabled) return;
    const epoch = ++generation.current;
    void refresh(epoch);
    const timer = window.setInterval(() => {
      setNow(observationNow());
      void refresh(epoch);
    }, 2000);
    return () => { ++generation.current; window.clearInterval(timer); };
  }, [enabled, supported, refresh]);

  return (
    <section className="panel thesis" aria-label="Shared service monitor">
      <strong>Shared native authority · read-only</strong>
      <span>Separate from the local workload laboratory. Admission estimates, not measured memory.</span>
      {supported ? (
        <button type="button" onClick={() => {
          ++generation.current;
          authority.current = null;
          setRestarted(false);
          setSnapshot(null); setError(null); setEnabled(!enabled);
        }}>{enabled ? "Disconnect monitor" : "Connect shared service monitor"}</button>
      ) : <span>Shared native monitoring requires Linux.</span>}
      {enabled && !snapshot && !error && <span role="status">Waiting for shared service…</span>}
      {enabled && error && <span role="alert">{error}</span>}
      {enabled && snapshot && (
        <div>
          <p>Last received: {new Date(snapshot.receivedAt).toLocaleTimeString()} · {error || observationIsStale(now, received.current) ? "Stale observation" : "Recent observation"}</p>
          {restarted && <p role="status">Authority restarted; counters belong to the new session.</p>}
          <p>{snapshot.availableSlots} global slots · {snapshot.availableMemoryMib} MiB admission capacity</p>
          <p>{snapshot.completed} completed · {snapshot.failed} failed · {snapshot.cancelled} cancelled · {snapshot.timedOut} timed out</p>
          {snapshot.admission ? (
            <p>{snapshot.admission.waiting} waiting for admission · peak {snapshot.admission.peakWaiting} · longest admitted wait {(snapshot.admission.maxWaitUsec / 1000).toFixed(1)} ms · {snapshot.admission.timedOut} admission timeouts</p>
          ) : <p>Admission queue telemetry unavailable.</p>}
          {snapshot.applications.map(app => (
            <p key={app.name}>{app.name}: {app.availableSlots} effective slots, {app.availableMemoryMib} MiB effective capacity · {app.sessionActive ? "session active" : "no active session"}</p>
          ))}
        </div>
      )}
    </section>
  );
}
