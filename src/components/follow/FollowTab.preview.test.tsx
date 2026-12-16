import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());

import { ChooseGameScreen, resetLaunchesPreparingForTests } from "../ChooseGameScreen";
import { defaultSettings, makeAccount, setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { clearFollowPreviewCache, PREVIEW_DEBOUNCE_MS } from "./followPreviews";
import { clearGameIdentityCache } from "../../hooks/useGameIdentity";
import { FOLLOW_RECENTS_KEY, loadFollowRecents } from "./followRecents";
import type { StoreValue } from "../../store";

const ACCOUNT_A = makeAccount({ UserID: 1001, Username: "alpha" });
const ACCOUNT_B = makeAccount({ UserID: 1002, Username: "bravo" });

type Handler = (cmd: string, args: Record<string, unknown>) => unknown;

/** O backend da aba: jogador 42 "Builderman" e o link do Jailbreak. */
function backend(overrides: Partial<Record<string, Handler>> = {}) {
  const base: Record<string, Handler> = {
    lookup_user: (_c, a) => {
      if (String(a.username).toLowerCase() !== "builderman") throw `User '${String(a.username)}' not found`;
      return { id: 42, name: "Builderman", displayName: "Builder Man" };
    },
    get_presence: () => [
      { userId: 42, userPresenceType: 2, lastLocation: "Jailbreak", placeId: 111, rootPlaceId: 606849621, gameId: "job-x" },
    ],
    batched_get_avatar_headshots: () => [{ targetId: 42, imageUrl: "https://img/avatar-42.png" }],
    batched_get_game_info: (_c, a) => ({
      placeId: Number(a.placeId),
      universeId: 1,
      name: Number(a.placeId) === 606849621 ? "Jailbreak" : "Some Game",
      iconUrl: `https://img/game-${String(a.placeId)}.png`,
    }),
    resolve_join_link: (_c, a) => {
      const link = String(a.link);
      if (link.includes("privateServerLinkCode")) {
        return { kind: "private", placeId: 606849621, jobId: "", accessCode: "", linkCode: "98765", launchData: "", inviterId: null, note: null };
      }
      if (link.includes("/games/")) {
        return { kind: "place", placeId: 606849621, jobId: "", accessCode: "", linkCode: "", launchData: "", inviterId: null, note: null };
      }
      throw "Link not recognized. Paste a Roblox game, invite or private server link.";
    },
  };
  const all = { ...base, ...overrides };
  return (cmd: string, args?: unknown) => all[cmd]?.(cmd, (args ?? {}) as Record<string, unknown>);
}

async function renderTab(selected = [ACCOUNT_A, ACCOUNT_B], byFollowing = true): Promise<StoreValue> {
  const settings = defaultSettings();
  const store = setStore({
    accounts: [ACCOUNT_A, ACCOUNT_B],
    selectedIds: new Set(selected.map((a) => a.UserID)),
    selectedAccounts: selected,
    settings: { ...settings, General: { ...settings.General, JoinFriendsByFollowing: byFollowing ? "true" : "false" } },
  });
  render(<ChooseGameScreen />);
  await userEvent.click(screen.getAllByRole("button", { name: "Follow" })[0]);
  return store;
}

const userField = () => screen.getByPlaceholderText("e.g. Builderman") as HTMLInputElement;
const linkField = () => screen.getByPlaceholderText(/ExperienceInvite/) as HTMLInputElement;
const calls = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd).length;

async function typeAndLeave(text: string) {
  await userEvent.type(userField(), text);
  await userEvent.tab();
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  resetLaunchesPreparingForTests();
  clearFollowPreviewCache();
  clearGameIdentityCache();
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("Follow tab — layout", () => {
  it("puts Join link and Follow a Player in one grid, with the batch tools as a footer row", async () => {
    setInvokeHandler(backend());
    await renderTab();
    const grid = screen.getByTestId("follow-join-link").parentElement!;
    expect(grid).toHaveClass("fw-grid");
    expect(within(grid).getByTestId("follow-player")).toBeInTheDocument();
    const tools = screen.getByRole("heading", { name: "Other Batch Tools" }).closest("section")!;
    expect(tools).toHaveClass("fw-tools-bar");
    expect(grid.contains(tools)).toBe(false);
  });
});

describe("Follow tab — player preview", () => {
  it("shows avatar, names and the game the player is in after leaving the field", async () => {
    setInvokeHandler(backend());
    const store = await renderTab();
    await typeAndLeave("Builderman");

    const card = await screen.findByTestId("follow-player-preview");
    await waitFor(() => expect(card).toHaveTextContent("In game: Jailbreak"));
    expect(card).toHaveTextContent("Builder Man");
    expect(card).toHaveTextContent("@Builderman");
    expect(card.querySelector("img")).toHaveAttribute("src", "https://img/avatar-42.png");
    // Presença lida com a primeira conta selecionada (o cookie dela dá o Job ID).
    expect(invokeMock).toHaveBeenCalledWith("get_presence", { userIds: [42], viewerUserId: 1001 });
    // Prévia não lança nada.
    expect(store.launchMultiple).not.toHaveBeenCalled();
    expect(store.joinServer).not.toHaveBeenCalled();
  });

  it("asks only once the typing stops", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    setInvokeHandler(backend());
    await renderTab();
    await user.type(userField(), "Builderman");
    expect(calls("lookup_user")).toBe(0);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(PREVIEW_DEBOUNCE_MS + 50);
    });
    await waitFor(() => expect(calls("lookup_user")).toBe(1));
    expect(invokeMock).toHaveBeenCalledWith("lookup_user", { username: "Builderman" });
  });

  it.each([
    [{ userPresenceType: 0 }, "Offline", "Follow will offer to wait"],
    [{ userPresenceType: 1 }, "Online", "Follow will offer to wait"],
    [{ userPresenceType: 2, placeId: null, rootPlaceId: null }, "Their game is hidden", null],
  ])("tells %o apart before Follow", async (presence, status, hint) => {
    setInvokeHandler(backend({ get_presence: () => [{ userId: 42, ...presence }] }));
    await renderTab();
    await typeAndLeave("Builderman");
    const card = await screen.findByTestId("follow-player-preview");
    await waitFor(() => expect(card).toHaveTextContent(status));
    if (hint) expect(card).toHaveTextContent(hint);
  });

  it("warns that a hidden server needs a public one when joining through the player's profile is off", async () => {
    setInvokeHandler(backend({ get_presence: () => [{ userId: 42, userPresenceType: 2, lastLocation: "Jailbreak", rootPlaceId: 606849621, gameId: null }] }));
    await renderTab([ACCOUNT_A, ACCOUNT_B], false);
    await typeAndLeave("Builderman");
    expect(await screen.findByText(/Their server is hidden: you'll be asked/)).toBeInTheDocument();
  });

  it("says plainly when nobody has that username", async () => {
    setInvokeHandler(backend());
    await renderTab();
    await typeAndLeave("nobody_here_123");
    expect(await screen.findByText(/No Roblox player is called “nobody_here_123”/)).toBeInTheDocument();
    expect(calls("get_presence")).toBe(0);
  });

  it("does not repeat the lookup when the name did not change, and refreshes on Check again", async () => {
    setInvokeHandler(backend());
    await renderTab();
    await typeAndLeave("Builderman");
    await screen.findByText("In game: Jailbreak");
    await userEvent.click(userField());
    await userEvent.tab();
    expect(calls("get_presence")).toBe(1);

    await userEvent.click(screen.getByRole("button", { name: "Check again" }));
    await waitFor(() => expect(calls("get_presence")).toBe(2));
    // O id do nome fica guardado: só a presença volta à rede.
    expect(calls("lookup_user")).toBe(1);
  });

  it("Follow still launches the same way and remembers the player", async () => {
    setInvokeHandler(backend());
    const store = await renderTab();
    await userEvent.type(userField(), "Builderman");
    const buttons = screen.getAllByRole("button", { name: "Follow" });
    await userEvent.click(buttons[buttons.length - 1]);

    await waitFor(() =>
      expect(store.launchMultiple).toHaveBeenCalledWith(
        [1001, 1002],
        expect.objectContaining({ placeId: "606849621", jobId: "", followUserId: 42 })
      )
    );
    expect(loadFollowRecents().players).toEqual([
      expect.objectContaining({ userId: 42, username: "Builderman", displayName: "Builder Man" }),
    ]);
  });
});

describe("Follow tab — link preview", () => {
  it("shows the game and the kind of link as soon as it is pasted", async () => {
    setInvokeHandler(backend());
    const store = await renderTab();
    await userEvent.click(linkField());
    await userEvent.paste("https://www.roblox.com/games/606849621/Jailbreak?privateServerLinkCode=98765");

    const card = await screen.findByTestId("follow-link-preview");
    await waitFor(() => expect(card).toHaveTextContent("Jailbreak"));
    expect(card).toHaveTextContent("VIP / private server");
    expect(card.querySelector("img")).toHaveAttribute("src", "https://img/game-606849621.png");
    expect(store.launchMultiple).not.toHaveBeenCalled();
  });

  it("explains an invalid link inline, without launching", async () => {
    setInvokeHandler(backend());
    const store = await renderTab();
    await userEvent.click(linkField());
    await userEvent.paste("hello there");

    const card = await screen.findByTestId("follow-link-preview");
    await waitFor(() => expect(card).toHaveTextContent("This link can't be joined."));
    expect(card).toHaveTextContent("Link not recognized");
    expect(store.launchMultiple).not.toHaveBeenCalled();
  });
});

describe("Follow tab — recent", () => {
  it("keeps a joined link, fills the field from it and clears on request", async () => {
    setInvokeHandler(backend());
    await renderTab();
    await userEvent.type(linkField(), "https://www.roblox.com/games/606849621");
    await userEvent.click(screen.getByRole("button", { name: "Join" }));

    const list = await screen.findByTestId("follow-recent-links");
    const item = await within(list).findByRole("button", { name: /Jailbreak/ });
    await userEvent.clear(linkField());
    await userEvent.click(item);
    expect(linkField()).toHaveValue("https://www.roblox.com/games/606849621");
    expect(await screen.findByTestId("follow-link-preview")).toBeInTheDocument();

    await userEvent.click(within(list).getByRole("button", { name: "Clear" }));
    expect(screen.queryByTestId("follow-recent-links")).toBeNull();
    expect(loadFollowRecents().links).toEqual([]);
  });

  it("hides a private link from accounts that never used it", async () => {
    localStorage.setItem(
      FOLLOW_RECENTS_KEY,
      JSON.stringify({
        links: [
          { raw: "https://www.roblox.com/games/606849621/x?privateServerLinkCode=98765", kind: "private", placeId: 606849621, userIds: [1001], lastUsed: 1 },
        ],
        players: [],
      })
    );
    setInvokeHandler(backend());
    await renderTab([ACCOUNT_B]);
    expect(screen.queryByTestId("follow-recent-links")).toBeNull();
    cleanup();

    await renderTab([ACCOUNT_A]);
    expect(await screen.findByTestId("follow-recent-links")).toBeInTheDocument();
  });

  it("refills the username from a recent player and previews it", async () => {
    localStorage.setItem(
      FOLLOW_RECENTS_KEY,
      JSON.stringify({ links: [], players: [{ userId: 42, username: "Builderman", displayName: "Builder Man", lastUsed: 1 }] })
    );
    setInvokeHandler(backend());
    const store = await renderTab();
    await userEvent.click(within(screen.getByTestId("follow-recent-players")).getByRole("button", { name: /Builder Man/ }));
    expect(userField()).toHaveValue("Builderman");
    expect(await screen.findByText("In game: Jailbreak")).toBeInTheDocument();
    expect(store.launchMultiple).not.toHaveBeenCalled();
  });
});
