/**
 * B11 contract: the two shared hooks of the batch — `useGameIdentity` (name and
 * icon of a place, cached) and `useJoinOnlineWarning` (the "already online"
 * check before joining) — through their public exports and IPC only
 * (docs/gpl-rewrite/specs/B11-server-list.md, §3.4, §4.1, §4.2).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, renderHook } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());

import { clearGameIdentityCache, loadGameIdentity, useGameIdentity } from "../useGameIdentity";
import { presenceLabelKey, useJoinOnlineWarning } from "../useJoinOnlineWarning";
import { defaultSettings, makeAccount, setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler, type InvokeArgs } from "../../test-utils/tauriMocks";
import { confirmWithOptOutMock, promptAnswers, resetPromptMocks } from "../../test-utils/promptMocks";

const PLACE = 606849621;
let extra: (cmd: string, args: InvokeArgs) => unknown = () => undefined;

function calls(cmd: string) {
  return invokeMock.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1] as Record<string, unknown>);
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  clearGameIdentityCache();
  localStorage.clear();
  extra = () => undefined;
  setInvokeHandler((cmd, args) => extra(cmd, args));
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("useGameIdentity", () => {
  it("has no identity without a plausible place, and asks nothing", () => {
    for (const input of [null, undefined, "", "abc", 0, -3, 1.5]) {
      const { result, unmount } = renderHook(() => useGameIdentity(input as string | number | null));
      expect(result.current).toBeNull();
      unmount();
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("waits 400 ms of a stable place, asks once, then serves the cache synchronously", async () => {
    vi.useFakeTimers();
    extra = (cmd) => (cmd === "batched_get_game_info" ? { placeId: PLACE, universeId: 1, name: " Jailbreak ", iconUrl: "https://i/1" } : undefined);
    const first = renderHook(() => useGameIdentity(`https://www.roblox.com/games/${PLACE}/Jailbreak`, 42));
    expect(first.result.current).toEqual({ placeId: PLACE, name: null, iconUrl: null, loading: true });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(399);
    });
    expect(calls("batched_get_game_info")).toEqual([]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(calls("batched_get_game_info")).toEqual([{ placeId: PLACE, userId: 42 }]);
    expect(first.result.current).toEqual({ placeId: PLACE, name: "Jailbreak", iconUrl: "https://i/1", loading: false });

    const second = renderHook(() => useGameIdentity(PLACE));
    expect(second.result.current).toEqual({ placeId: PLACE, name: "Jailbreak", iconUrl: "https://i/1", loading: false });
    expect(calls("batched_get_game_info")).toHaveLength(1);
  });

  it("shares one request per place and never rejects", async () => {
    let release: (v: unknown) => void = () => {};
    extra = (cmd) => (cmd === "batched_get_game_info" ? new Promise((r) => (release = r)) : undefined);
    const a = loadGameIdentity(PLACE);
    const b = loadGameIdentity(PLACE, 9);
    release({ placeId: PLACE, universeId: 1, name: "", iconUrl: "" });
    await expect(a).resolves.toEqual({ placeId: PLACE, name: null, iconUrl: null, loading: false });
    await expect(b).resolves.toEqual({ placeId: PLACE, name: null, iconUrl: null, loading: false });
    expect(calls("batched_get_game_info")).toHaveLength(1);

    extra = () => {
      throw new Error("offline");
    };
    await expect(loadGameIdentity(777)).resolves.toEqual({ placeId: 777, name: null, iconUrl: null, loading: false });
  });

  it("does not retry a place that found nothing before 30 s", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(1_000_000);
    extra = (cmd) => (cmd === "batched_get_game_info" ? { placeId: PLACE, universeId: 0, name: null, iconUrl: null } : undefined);
    await loadGameIdentity(PLACE);
    vi.setSystemTime(1_000_000 + 29_000);
    await loadGameIdentity(PLACE);
    expect(calls("batched_get_game_info")).toHaveLength(1);
    vi.setSystemTime(1_000_000 + 30_000);
    await loadGameIdentity(PLACE);
    expect(calls("batched_get_game_info")).toHaveLength(2);
  });

  it("shows the favorite's (then the recent's) saved name while the API has not answered", () => {
    localStorage.setItem("ram_favorite_games", JSON.stringify([{ placeId: PLACE, name: "My JB", iconUrl: null, addedAt: 1 }]));
    localStorage.setItem("ram_recent_games", JSON.stringify([{ placeId: 5, name: "Recent five", iconUrl: null, lastPlayed: 1 }, { placeId: 6, name: "6", iconUrl: null, lastPlayed: 1 }]));
    expect(renderHook(() => useGameIdentity(PLACE)).result.current?.name).toBe("My JB");
    expect(renderHook(() => useGameIdentity(5)).result.current?.name).toBe("Recent five");
    expect(renderHook(() => useGameIdentity(6)).result.current?.name).toBeNull();
  });
});

describe("useJoinOnlineWarning", () => {
  const ALPHA = makeAccount({ UserID: 1, Username: "alpha" });
  const BRAVO = makeAccount({ UserID: 2, Username: "bravo" });

  function warn(on = true) {
    const settings = defaultSettings();
    settings.General = { ...settings.General, WarnOnOnlineJoin: on ? "true" : "false" };
    const store = setStore({ accounts: [ALPHA, BRAVO], settings });
    const { result } = renderHook(() => useJoinOnlineWarning());
    return { confirmJoin: result.current, store };
  }

  it("maps presence types to catalog keys", () => {
    expect([0, 1, 2, 3, 9].map(presenceLabelKey)).toEqual(["Offline", "Online", "In Game", "In Studio", "Offline"]);
  });

  it("lets the join through without asking when there is nothing to check or the warning is off", async () => {
    await expect(warn(true).confirmJoin([])).resolves.toBe(true);
    await expect(warn(false).confirmJoin([1, 2])).resolves.toBe(true);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("never asks Roblox (3.3.1): no account known to be playing here means no question and no request", async () => {
    const ids = Array.from({ length: 150 }, (_, i) => i + 1);
    await expect(warn().confirmJoin([...ids, 1])).resolves.toBe(true);
    expect(calls("get_presence")).toHaveLength(0);
    expect(confirmWithOptOutMock).not.toHaveBeenCalled();
  });

  it("asks about an account this PC knows is in a game", async () => {
    promptAnswers.confirmWithOptOut = { confirmed: false, dontShowAgain: false };
    await expect(warn().confirmJoin([1], [1])).resolves.toBe(false);
    expect(confirmWithOptOutMock).toHaveBeenCalledWith(
      "alpha is currently In Game. Joining can disconnect its existing Roblox session. Continue anyway?",
      { confirmLabel: "Join Anyway", cancelLabel: "Cancel", optOutLabel: "Don't show this warning again" }
    );
    expect(calls("get_presence")).toHaveLength(0);
  });

  it("lists several accounts the app knows are playing in one question", async () => {
    promptAnswers.confirmWithOptOut = { confirmed: true, dontShowAgain: false };
    await expect(warn().confirmJoin([1, 2], [1, 2])).resolves.toBe(true);
    expect(confirmWithOptOutMock.mock.calls[0][0]).toBe(
      "2 selected accounts are already online: alpha (In Game), bravo (In Game). Joining can disconnect their existing Roblox sessions. Continue anyway?"
    );
  });

  it("turns the warning off for good when asked", async () => {
    promptAnswers.confirmWithOptOut = { confirmed: true, dontShowAgain: true };
    const { confirmJoin, store } = warn();
    await expect(confirmJoin([1], [1])).resolves.toBe(true);
    expect(calls("update_setting")).toEqual([{ section: "General", key: "WarnOnOnlineJoin", value: "false" }]);
    expect(store.reloadSettings).toHaveBeenCalled();
    expect(store.addToast).toHaveBeenCalledWith("Online-join warning disabled", "info");
  });
});
