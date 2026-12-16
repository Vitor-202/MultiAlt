/**
 * B11 contract: the Friends tab, the friend card and the "Join by following"
 * switch (docs/gpl-rewrite/specs/B11-server-list.md, §3.4, §4.4, §10). Real
 * components with the shared store/IPC doubles and a `launchAll` double — the
 * only launch path the tab may use.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { FriendsTab, friendTarget, upsertAccountFriends } from "../FriendsTab";
import { JoinByFollowingToggle } from "../JoinByFollowingToggle";
import { resetFriendHoverCachesForTests } from "../FriendHoverCard";
import { defaultSettings, makeAccount, setStore } from "../../../test-utils/renderWithStore";
import { emitTauriEvent, invokeMock, listenMock, resetTauriMocks, setInvokeHandler, type InvokeArgs } from "../../../test-utils/tauriMocks";
import type { AccountFriends, OnlineFriend } from "../../../types";

const ALPHA = makeAccount({ UserID: 1001, Username: "alpha" });
const BRAVO = makeAccount({ UserID: 1002, Username: "bravo" });
const t = (key: string) => key;

function friend(overrides: Partial<OnlineFriend> = {}): OnlineFriend {
  return {
    userId: 7001,
    name: "friendo",
    displayName: "Friendo",
    presenceType: 2,
    lastLocation: "Life Sentence",
    placeId: 222,
    rootPlaceId: 111,
    gameId: "job-sub",
    ...overrides,
  };
}

const launchAll = vi.fn(async (..._args: unknown[]) => ({ ok: true }));
let rows: AccountFriends[] = [];
let extra: (cmd: string, args: InvokeArgs) => unknown = () => undefined;

function calls(cmd: string) {
  return invokeMock.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1] as Record<string, unknown>);
}

function settingsWith(byFollowing: string | null) {
  const settings = defaultSettings();
  if (byFollowing !== null) settings.General = { ...settings.General, JoinFriendsByFollowing: byFollowing };
  return settings;
}

function renderTab(byFollowing: string | null = null, onLaunchStarted = vi.fn()) {
  const store = setStore({
    accounts: [ALPHA, BRAVO],
    selectedIds: new Set([1001, 1002]),
    selectedAccounts: [ALPHA, BRAVO],
    settings: settingsWith(byFollowing),
  });
  render(<FriendsTab userIds={[1001, 1002]} launchAll={launchAll} onLaunchStarted={onLaunchStarted} />);
  return { store, onLaunchStarted };
}

beforeEach(() => {
  resetTauriMocks();
  resetFriendHoverCachesForTests();
  launchAll.mockClear();
  rows = [];
  extra = () => undefined;
  setInvokeHandler((cmd, args) => {
    const handled = extra(cmd, args);
    if (handled !== undefined) return handled;
    if (cmd === "get_online_friends_for_accounts") return rows;
    if (cmd === "batched_get_avatar_headshots") return [];
    return null;
  });
});

afterEach(cleanup);

describe("friend helpers", () => {
  it("joins the friend's own place (not the root) with the Job ID, and explains why not otherwise", () => {
    expect(friendTarget(friend(), t)).toEqual({ joinable: true, placeId: 222, jobId: "job-sub" });
    expect(friendTarget(friend({ placeId: null }), t)).toEqual({ joinable: true, placeId: 111, jobId: "job-sub" });
    expect(friendTarget(friend({ presenceType: 3 }), t)).toEqual({ joinable: false, reason: "In Studio" });
    expect(friendTarget(friend({ presenceType: 1 }), t)).toEqual({ joinable: false, reason: "On the website" });
    expect(friendTarget(friend({ gameId: null }), t)).toEqual({ joinable: false, reason: "Server not visible" });
    expect(friendTarget(friend({ placeId: null, rootPlaceId: null }), t)).toEqual({ joinable: false, reason: "Server not visible" });
  });

  it("keeps the accounts in selection order whatever order the answers come in", () => {
    const a = { userId: 1, friends: [], error: null };
    const b = { userId: 2, friends: [], error: null };
    const c = { userId: 3, friends: [], error: "x" };
    expect(upsertAccountFriends([b], a, [1, 2]).map((r) => r.userId)).toEqual([1, 2]);
    expect(upsertAccountFriends([a, b], { ...a, error: "new" }, [1, 2])).toEqual([{ ...a, error: "new" }, b]);
    expect(upsertAccountFriends([a], c, [1, 2]).map((r) => r.userId)).toEqual([1, 3]);
  });
});

describe("Join by following switch", () => {
  it("is on by default, reads the INI value and saves the change", async () => {
    const store = setStore({ settings: settingsWith(null) });
    render(<JoinByFollowingToggle />);
    const box = screen.getByRole("checkbox", { name: "Join through the player's profile" });
    expect(box).toBeChecked();
    await userEvent.click(box);
    await waitFor(() => expect(store.reloadSettings).toHaveBeenCalled());
    expect(calls("update_setting")).toEqual([{ section: "General", key: "JoinFriendsByFollowing", value: "false" }]);
    cleanup();
    setStore({ settings: settingsWith("false") });
    render(<JoinByFollowingToggle />);
    expect(screen.getByRole("checkbox", { name: /Join through the player.s profile/ })).not.toBeChecked();
  });
});

describe("Friends tab", () => {
  it("lists each account's online friends, joinable ones as buttons and the others with the reason", async () => {
    rows = [
      { userId: 1001, friends: [friend(), friend({ userId: 7002, displayName: "Studio Sam", presenceType: 3 })], error: null },
      { userId: 1002, friends: [], error: null },
    ];
    renderTab();
    const first = await screen.findByTestId("friends-group-1001");
    expect(within(first).getByRole("button", { name: "Join Friendo" })).toBeInTheDocument();
    expect(within(first).getByLabelText("Studio Sam · In Studio")).toBeInTheDocument();
    expect(within(screen.getByTestId("friends-group-1002")).getByText("No friends online")).toBeInTheDocument();
    expect(calls("get_online_friends_for_accounts")[0]).toMatchObject({ userIds: [1001, 1002] });
  });

  it("joins by following the friend when the switch is on (default)", async () => {
    rows = [{ userId: 1001, friends: [friend()], error: null }];
    const { onLaunchStarted } = renderTab();
    await userEvent.click(await screen.findByRole("button", { name: "Join Friendo" }));
    expect(launchAll).toHaveBeenCalledWith([1001, 1002], 222, "", onLaunchStarted, { followUserId: 7001 });
  });

  it("asks for the friend's exact server when the switch is off", async () => {
    rows = [{ userId: 1001, friends: [friend()], error: null }];
    const { onLaunchStarted } = renderTab("false");
    await userEvent.click(await screen.findByRole("button", { name: "Join Friendo" }));
    expect(launchAll).toHaveBeenCalledWith([1001, 1002], 222, "job-sub", onLaunchStarted);
  });

  it("shows each account as soon as its answer arrives, ignoring other requests' events", async () => {
    let resolve: (value: AccountFriends[]) => void = () => {};
    extra = (cmd) => (cmd === "get_online_friends_for_accounts" ? new Promise((r) => (resolve = r)) : undefined);
    renderTab();
    expect(await screen.findByTestId("friends-pending-1001")).toBeInTheDocument();
    await waitFor(() => expect(listenMock.mock.calls.some((c) => c[0] === "friends-online-progress")).toBe(true));
    const requestId = calls("get_online_friends_for_accounts")[0].requestId as number;
    act(() =>
      emitTauriEvent("friends-online-progress", {
        done: 1,
        total: 2,
        requestId: requestId + 100,
        entry: { userId: 1002, friends: [friend({ userId: 9, displayName: "Wrong" })], error: null },
      })
    );
    act(() =>
      emitTauriEvent("friends-online-progress", {
        done: 1,
        total: 2,
        requestId,
        entry: { userId: 1001, friends: [friend()], error: null },
      })
    );
    expect(await screen.findByTestId("friends-group-1001")).toBeInTheDocument();
    expect(screen.getByTestId("friends-pending-1002")).toBeInTheDocument();
    expect(screen.queryByText("Wrong")).toBeNull();
    resolve([
      { userId: 1001, friends: [friend()], error: null },
      { userId: 1002, friends: [], error: null },
    ]);
    expect(await screen.findByTestId("friends-group-1002")).toBeInTheDocument();
  });

  it("opens the friend card with the profile counts and joins a random server of their game", async () => {
    rows = [{ userId: 1001, friends: [friend()], error: null }];
    extra = (cmd) =>
      cmd === "get_user_profile_card"
        ? { userId: 7001, created: "2015-01-02T00:00:00Z", friends: 12, followers: 3400, following: 5 }
        : undefined;
    const { onLaunchStarted } = renderTab();
    const slot = await screen.findByTestId("friend-1001-7001");
    fireEvent.mouseEnter(slot);
    const card = within(await screen.findByTestId("friend-hover-7001", {}, { timeout: 2000 }));
    // Os números do perfil chegam depois do cartão (get_user_profile_card é assíncrono):
    // esperar por eles, senão o teste falha com o PC carregado.
    expect(await card.findByText("12")).toBeInTheDocument();
    expect(calls("get_user_profile_card")).toEqual([{ userId: 7001 }]);
    await userEvent.click(card.getByRole("button", { name: /Random server/ }));
    expect(launchAll).toHaveBeenCalledWith([1001, 1002], 111, "", onLaunchStarted, { preference: "random" });
  });
});
