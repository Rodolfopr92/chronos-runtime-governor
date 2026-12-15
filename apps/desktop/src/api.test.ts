import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BrowserSimulation } from "./api";

const workload = { label: "fixture", class: "heavy" as const, durationMs: 60_000, memoryHintMb: 1, fail: false };
let monotonic = 0;

beforeEach(() => {
  monotonic = 0;
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  vi.setSystemTime(100_000);
  vi.stubGlobal("performance", { now: () => monotonic });
  vi.stubGlobal("crypto", { randomUUID: vi.fn().mockReturnValueOnce("a").mockReturnValue("b") });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("browser simulation scheduler", () => {
  it("does not admit a waiter at its exact deadline before its timeout callback runs", async () => {
    const simulation = new BrowserSimulation();
    const running = await simulation.launch(workload);
    const waiting = await simulation.launch(workload);
    monotonic = 30_000;
    await simulation.cancel(running);
    const snapshot = await simulation.governorSnapshot();
    expect(snapshot.jobs.find(job => job.id === waiting)?.state).toBe("timed_out");
    expect(snapshot.heavy.running).toBe(0);
  });

  it("uses monotonic elapsed durations across wall clock changes", async () => {
    const simulation = new BrowserSimulation();
    const running = await simulation.launch(workload);
    const waiting = await simulation.launch(workload);
    vi.setSystemTime(10_000);
    monotonic = 10;
    await simulation.cancel(running);
    vi.setSystemTime(900_000);
    monotonic = 35;
    await simulation.cancel(waiting);
    const snapshot = await simulation.governorSnapshot();
    expect(snapshot.jobs.find(job => job.id === running)?.runMs).toBe(10);
    expect(snapshot.jobs.find(job => job.id === waiting)).toMatchObject({ waitMs: 10, runMs: 25 });
  });
});
