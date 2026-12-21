import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args),
  isTauri: () => false,
  convertFileSrc: (p: string) => p,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

import { useFriendServers } from "./useFriendServers";
import { FRIENDS_ROUND_MIN_INTERVAL_MS } from "../friends/friendsData";
import { clearSessionCaches } from "../../utils/sessionCache";

const GAME = { placeId: 100, rootPlaceId: 100 } as never;

function rounds() {
  return invokeMock.mock.calls.filter((c) => c[0] === "get_online_friends_for_accounts").length;
}

beforeEach(() => {
  clearSessionCaches();
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string) => (cmd === "get_online_friends_for_accounts" ? [] : []));
  vi.useFakeTimers({ shouldAdvanceTime: true });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

/**
 * 3.3.1: abrir a página do jogo depois de uma rodada de menos de 2 min (a da aba
 * Friends ou a da própria página) mostra a última lista e não pergunta de novo,
 * como a aba Friends. O Reload continua perguntando na hora.
 */
describe("useFriendServers — the same 2 minute brake as the Friends tab", () => {
  it("asks once, then reuses the list when the page opens again within 2 minutes", async () => {
    const first = renderHook(() => useFriendServers([7, 8], GAME));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    await waitFor(() => expect(first.result.current.loading).toBe(false));
    expect(rounds()).toBe(1);
    first.unmount();

    const again = renderHook(() => useFriendServers([7, 8], GAME));
    expect(again.result.current.loading).toBe(false);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(rounds()).toBe(1);
  });

  it("asks again after the 2 minutes, and when Reload is pressed", async () => {
    const first = renderHook(() => useFriendServers([7, 8], GAME));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    await waitFor(() => expect(first.result.current.loading).toBe(false));
    first.unmount();

    const within = renderHook(() => useFriendServers([7, 8], GAME));
    await act(async () => {
      within.result.current.reload();
      await vi.advanceTimersByTimeAsync(600);
    });
    await waitFor(() => expect(rounds()).toBe(2));
    within.unmount();

    vi.setSystemTime(Date.now() + FRIENDS_ROUND_MIN_INTERVAL_MS + 1_000);
    renderHook(() => useFriendServers([7, 8], GAME));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    await waitFor(() => expect(rounds()).toBe(3));
  });
});
