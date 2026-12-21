import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", async () => (await import("../test-utils/tauriMocks")).tauriCoreMock());

import { clearRobuxCache, loadRobux, robuxPauseMs, ROBUX_CONCURRENCY } from "./useAccountRobux";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../test-utils/tauriMocks";

function robuxCalls() {
  return invokeMock.mock.calls.filter((call) => call[0] === "get_robux").length;
}

/**
 * Saldo de Robux (21/12/2026): uma conta por vez e uma pausa sorteada de 1–2 s
 * entre uma conta e a próxima — nunca todas juntas do mesmo IP.
 */
describe("useAccountRobux pacing", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    resetTauriMocks();
    clearRobuxCache();
    setInvokeHandler((cmd, args) => (cmd === "get_robux" ? Number((args as { userId: number }).userId) : undefined));
  });

  afterEach(() => {
    clearRobuxCache();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it("the pause between accounts is 1 to 2 s at random", () => {
    expect(robuxPauseMs(0)).toBe(1_000);
    expect(robuxPauseMs(0.5)).toBe(1_500);
    expect(robuxPauseMs(0.999999)).toBeLessThanOrEqual(2_000);
    expect(robuxPauseMs(1)).toBe(2_000);
  });

  it("reads one account at a time", () => {
    expect(ROBUX_CONCURRENCY).toBe(1);
  });

  it("the first account is read at once, the next only after the pause", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.5); // pausa de 1,5 s
    const values = Promise.all([loadRobux(1), loadRobux(2), loadRobux(3)]);

    await vi.advanceTimersByTimeAsync(0);
    expect(robuxCalls()).toBe(1);

    await vi.advanceTimersByTimeAsync(1_499);
    expect(robuxCalls()).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(robuxCalls()).toBe(2);

    await vi.advanceTimersByTimeAsync(1_500);
    expect(robuxCalls()).toBe(3);
    await expect(values).resolves.toEqual([1, 2, 3]);
  });

  it("an account asked right after another finished still waits the pause", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0); // pausa de 1 s
    await loadRobux(1);
    const late = loadRobux(2);
    await vi.advanceTimersByTimeAsync(999);
    expect(robuxCalls()).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(robuxCalls()).toBe(2);
    await expect(late).resolves.toBe(2);
  });

  it("a cached balance does not wait nor ask again", async () => {
    await loadRobux(1);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(await loadRobux(1)).toBe(1);
    expect(robuxCalls()).toBe(1);
  });
});
