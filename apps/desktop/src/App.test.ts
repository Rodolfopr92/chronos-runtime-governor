import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BrowserSimulation } from "./api";
import type { WorkloadRequest } from "./types";

const work = (durationMs: number, className: WorkloadRequest["class"] = "heavy"): WorkloadRequest => ({
  label: "test", class: className, durationMs, memoryHintMb: 1, fail: false,
});

describe("CHRONOS browser simulation contracts", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.clearAllTimers(); vi.useRealTimers(); });

  it("preserves the native pool capacities and FIFO queue", async () => {
    const sim = new BrowserSimulation();
    const a = await sim.launch(work(100));
    const b = await sim.launch(work(100));
    await sim.launch(work(100, "ingest"));
    await sim.launch(work(100, "ingest"));
    await sim.launch(work(100, "ingest"));
    const first = await sim.governorSnapshot();
    expect(first.heavy).toMatchObject({ capacity: 1, running: 1, queued: 1 });
    expect(first.ingest).toMatchObject({ capacity: 2, running: 2, queued: 1 });
    await vi.advanceTimersByTimeAsync(100);
    const next = await sim.governorSnapshot();
    expect(next.jobs.find((job) => job.id === a)?.state).toBe("completed");
    expect(next.jobs.find((job) => job.id === b)?.state).toBe("running");
    expect(first.jobs.find((job) => job.id === a)?.state).toBe("running");
  });

  it("expires queued work and cancels exactly once", async () => {
    const sim = new BrowserSimulation();
    const a = await sim.launch(work(60_000));
    const b = await sim.launch(work(100));
    await vi.advanceTimersByTimeAsync(30_001);
    const timed = await sim.governorSnapshot();
    expect(timed.jobs.find((job) => job.id === b)?.state).toBe("timed_out");
    expect(timed.totalTimedOut).toBe(1);
    await sim.cancel(a);
    await expect(sim.cancel(a)).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(await sim.governorSnapshot()).toMatchObject({ totalCancelled: 1, totalTimedOut: 1, heavy: { available: 1 } });
  });

  it("keeps a benchmark pending until its actual simulated job finishes", async () => {
    const sim = new BrowserSimulation();
    await sim.launch(work(2000));
    let finished = false;
    const benchmark = sim.benchmark().then((result) => { finished = true; return result; });
    await vi.advanceTimersByTimeAsync(1000);
    expect(finished).toBe(false);
    await vi.advanceTimersByTimeAsync(2000);
    const result = await benchmark;
    expect((await sim.governorSnapshot()).jobs.find((job) => job.id === result.jobId)?.state).toBe("completed");
  });

  it("bounds admission and retains active entries during pruning", async () => {
    const sim = new BrowserSimulation();
    const active = await sim.launch(work(60_000));
    for (let i = 0; i < 110; i++) {
      const id = await sim.launch(work(10, "ingest"));
      await sim.cancel(id);
    }
    const snapshot = await sim.governorSnapshot();
    expect(snapshot.jobs).toHaveLength(101);
    expect(snapshot.jobs.find((job) => job.id === active)?.state).toBe("running");
    for (let i = 0; i < 255; i++) await sim.launch(work(10));
    await expect(sim.launch(work(10))).rejects.toThrow("active job limit");
  });
});
