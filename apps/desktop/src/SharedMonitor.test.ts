import { expect, it, vi } from "vitest";
import { observationIsStale, observationNow } from "./SharedMonitor";

it("measures monitor freshness independently of wall-clock jumps", () => {
  let elapsed = 0;
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.stubGlobal("performance", { now: () => elapsed });
  try {
    vi.setSystemTime(10_000);
    const received = observationNow();
    vi.setSystemTime(1_000_000);
    elapsed = 6_000;
    expect(observationIsStale(observationNow(), received)).toBe(false);
    vi.setSystemTime(1_000);
    elapsed = 6_001;
    expect(observationIsStale(observationNow(), received)).toBe(true);
  } finally {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
