/**
 * B11 contract: the Server List dialog as the user and the backend see it —
 * tabs, the paged server list, joining (row, VIP, typed Job ID), the Place ID
 * field, the Games/Favorites/Recent tabs feeding the Servers tab, and what is
 * saved (docs/gpl-rewrite/specs/B11-server-list.md, §5). The real dialog with
 * the shared store/IPC/prompt doubles.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../../hooks/usePrompt", async () => (await import("../../../test-utils/promptMocks")).promptModuleMock());

import { ServerListDialog } from "../ServerListDialog";
import { makeAccount, setStore } from "../../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler, type InvokeArgs } from "../../../test-utils/tauriMocks";
import { confirmWithOptOutMock, promptAnswers, promptMock, resetPromptMocks } from "../../../test-utils/promptMocks";
import { clearGameIdentityCache } from "../../../hooks/useGameIdentity";
import { resetGameListsSyncForTests } from "../gameListsSync";
import { clearServerListSnapshots } from "../ServersTab";

const ALPHA = makeAccount({ UserID: 1001, Username: "alpha", HasCookie: true });
const BRAVO = makeAccount({ UserID: 1002, Username: "bravo" });
const PLACE = 606849621;

type Page = { data: unknown[]; nextPageCursor: string | null };

function server(id: string, playing = 3, extra: Record<string, unknown> = {}) {
  return { id, maxPlayers: 10, playing, playerTokens: [], fps: 59.6, ping: 80, name: null, vipServerId: null, accessCode: null, ...extra };
}

let pages: Record<string, Page> = {};
let extra: (cmd: string, args: InvokeArgs) => unknown = () => undefined;

function calls(cmd: string) {
  return invokeMock.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1] as Record<string, unknown>);
}

function renderDialog(overrides: Parameters<typeof setStore>[0] = {}) {
  const store = setStore({
    accounts: [ALPHA, BRAVO],
    selectedIds: new Set([1001]),
    selectedAccounts: [ALPHA],
    selectedAccount: ALPHA,
    ...overrides,
  });
  render(<ServerListDialog open onClose={vi.fn()} />);
  return store;
}

function tab(name: string) {
  return within(screen.getByRole("group", { name: "Server List" })).getByRole("button", { name });
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  resetGameListsSyncForTests();
  clearGameIdentityCache();
  clearServerListSnapshots();
  localStorage.clear();
  pages = { start: { data: [], nextPageCursor: null } };
  extra = () => undefined;
  setInvokeHandler((cmd, args) => {
    const handled = extra(cmd, args);
    if (handled !== undefined) return handled;
    switch (cmd) {
      case "get_servers":
        return pages[(args?.cursor as string | null) ?? "start"] ?? { data: [], nextPageCursor: null };
      case "get_place_details":
        return [{ placeId: PLACE, universeId: 1, name: "Jailbreak", description: "", sourceName: "", sourceDescription: "", url: "" }];
      case "batched_get_game_info":
        return { placeId: PLACE, universeId: 1, name: "Jailbreak", iconUrl: null };
      case "search_games":
        return {
          sorts: [
            {
              sortId: "top",
              sortDisplayName: "Top Earning",
              games: [{ rootPlaceId: PLACE, universeId: 245683, name: "Jailbreak", playerCount: 1200, totalUpVotes: 90, totalDownVotes: 10 }],
            },
          ],
        };
      default:
        return null;
    }
  });
});

afterEach(cleanup);

describe("Server List — frame and tabs", () => {
  it("is a dialog named Server List with the four tabs in order, Servers first", () => {
    renderDialog();
    expect(screen.getByRole("dialog", { name: "Server List" })).toBeInTheDocument();
    const group = screen.getByRole("group", { name: "Server List" });
    expect(within(group).getAllByRole("button").map((b) => b.textContent?.trim())).toEqual([
      "Servers",
      "Games",
      "Favorites",
      "Recent",
    ]);
    expect(tab("Servers")).toHaveAttribute("aria-pressed", "true");
    expect(tab("Games")).toHaveAttribute("aria-pressed", "false");
  });

  it("renders nothing while closed", () => {
    setStore({ accounts: [ALPHA], selectedAccounts: [ALPHA], selectedAccount: ALPHA });
    render(<ServerListDialog open={false} onClose={vi.fn()} />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows the empty state and asks for a place before loading", async () => {
    const store = renderDialog({ placeId: "" });
    expect(screen.getByText("Type a Place ID, then press Refresh")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(store.addToast).toHaveBeenCalledWith("That Place ID is not valid");
    expect(calls("get_servers")).toEqual([]);
  });
});

describe("Server List — Servers tab", () => {
  it("loads the store's place on open: place details, then every public page", async () => {
    pages = {
      start: { data: [server("job-a", 3), server("job-b", 9)], nextPageCursor: "c2" },
      c2: { data: [server("job-c", 1)], nextPageCursor: null },
    };
    renderDialog({ placeId: String(PLACE) });
    await waitFor(() => expect(screen.getByText("3 servers", { exact: false })).toBeInTheDocument());
    expect(calls("get_place_details")).toEqual([{ placeIds: [PLACE], userId: 1001 }]);
    expect(calls("get_servers")).toEqual([
      { placeId: PLACE, serverType: "Public", cursor: null, userId: 1001 },
      { placeId: PLACE, serverType: "Public", cursor: "c2", userId: 1001 },
    ]);
    expect(screen.getByText("Jailbreak")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Join" }).length).toBeGreaterThanOrEqual(3);
  });

  it("joins a row by its Job ID, a VIP row as `VIP:<accessCode>`, and on double click", async () => {
    pages = { start: { data: [server("job-a"), server("job-vip", 2, { accessCode: "ACC" })], nextPageCursor: null } };
    const store = renderDialog({ placeId: String(PLACE) });
    const table = await screen.findByRole("table");
    await waitFor(() => expect(within(table).getAllByRole("button", { name: "Join" })).toHaveLength(2));
    const joins = within(table).getAllByRole("button", { name: "Join" });

    await userEvent.click(joins[0]);
    await waitFor(() => expect(store.joinServer).toHaveBeenCalledTimes(1));
    expect(store.setJobId).toHaveBeenLastCalledWith("job-a");
    expect(store.setPlaceId).toHaveBeenLastCalledWith(String(PLACE));
    expect((store.joinServer as ReturnType<typeof vi.fn>).mock.calls[0][0]).toBe(1001);

    await userEvent.click(joins[1]);
    await waitFor(() => expect(store.joinServer).toHaveBeenCalledTimes(2));
    expect(store.setJobId).toHaveBeenLastCalledWith("VIP:ACC");

    const rows = within(table).getAllByRole("row");
    fireEvent.doubleClick(rows[rows.length - 2]);
    await waitFor(() => expect(store.joinServer).toHaveBeenCalledTimes(3));
    expect(store.setJobId).toHaveBeenLastCalledWith("job-a");
  });

  it("joins the typed Job ID (trimmed) with the Join button and with Enter", async () => {
    const store = renderDialog({ placeId: String(PLACE) });
    const field = screen.getByPlaceholderText("Job ID or private server link (optional)");
    await userEvent.type(field, "  my-job  ");
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(store.joinServer).toHaveBeenCalledTimes(1));
    expect(store.setJobId).toHaveBeenLastCalledWith("my-job");
  });

  it("asks before joining with an account that is already online", async () => {
    const settings = { General: { WarnOnOnlineJoin: "true" } };
    // 3.3.1: só o que o app rastreia neste PC; nada é perguntado ao Roblox.
    const store = renderDialog({ placeId: String(PLACE), settings, launchedByProgram: new Set([1001]) });
    await userEvent.type(screen.getByPlaceholderText("Job ID or private server link (optional)"), "j{Enter}");
    await waitFor(() => expect(confirmWithOptOutMock).toHaveBeenCalled());
    expect(calls("get_presence")).toEqual([]);
    expect(store.joinServer).not.toHaveBeenCalled();
  });

  it("reads a pasted game link as its place and refuses text without one", async () => {
    const store = renderDialog({ placeId: "" });
    const place = screen.getByPlaceholderText("Type the Place ID");
    fireEvent.change(place, { target: { value: `https://www.roblox.com/games/${PLACE}/Jailbreak?privateServerLinkCode=98765` } });
    expect(place).toHaveValue(String(PLACE));
    fireEvent.change(place, { target: { value: "https://www.roblox.com/share?code=abc&type=Server" } });
    expect(store.addToast).toHaveBeenLastCalledWith(
      "That link has no Place ID. Use the Follow tab to join invite and private server links."
    );
    fireEvent.change(place, { target: { value: "hello there" } });
    expect(store.addToast).toHaveBeenLastCalledWith("Could not find a Place ID in that text. Paste a game link or type the ID.");
    expect(place).toHaveValue(String(PLACE));
  });

  it("loads a row's region through the backend", async () => {
    pages = { start: { data: [server("job-a")], nextPageCursor: null } };
    extra = (cmd) =>
      cmd === "get_server_regions" ? [{ jobId: "job-a", region: null, label: "Ashburn, US", error: null }] : undefined;
    renderDialog({ placeId: String(PLACE) });
    await userEvent.click(await screen.findByRole("button", { name: "Load Region" }));
    expect(await screen.findByText("Ashburn, US")).toBeInTheDocument();
    expect(calls("get_server_regions")).toEqual([{ userId: 1001, placeId: PLACE, jobIds: ["job-a"] }]);
  });

  it("copies a Job ID from the row menu", async () => {
    pages = { start: { data: [server("job-copy")], nextPageCursor: null } };
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const store = renderDialog({ placeId: String(PLACE) });
    const table = await screen.findByRole("table");
    await waitFor(() => expect(within(table).getAllByRole("button", { name: "Join" })).toHaveLength(1));
    const rows = within(table).getAllByRole("row");
    fireEvent.contextMenu(rows[rows.length - 1]);
    const menu = await screen.findByTestId("server-context-menu");
    await userEvent.click(within(menu).getByRole("button", { name: "Copy the Job ID" }));
    expect(writeText).toHaveBeenCalledWith("job-copy");
    expect(store.addToast).toHaveBeenCalledWith("Job ID copied");
    expect(screen.queryByTestId("server-context-menu")).toBeNull();
  });
});

describe("Server List — Games tab", () => {
  it("joins a game with launch_roblox and the exact public-server arguments", async () => {
    const store = renderDialog();
    await userEvent.click(tab("Games"));
    await userEvent.click(await screen.findByRole("button", { name: "Join Game" }));
    await waitFor(() => expect(calls("launch_roblox")).toHaveLength(1));
    expect(calls("launch_roblox")[0]).toEqual({
      userId: 1001,
      placeId: PLACE,
      jobId: "", launchData: "", linkCode: "",
      followUser: false, joinVip: false, shuffleJob: false,
    });
    expect(store.addToast).toHaveBeenCalledWith("Launching game...");
  });

  it("does not launch without exactly one selected account", async () => {
    const store = renderDialog({ selectedAccount: null, selectedAccounts: [ALPHA, BRAVO], selectedIds: new Set([1001, 1002]) });
    await userEvent.click(tab("Games"));
    await userEvent.click(await screen.findByRole("button", { name: "Join Game" }));
    expect(store.addToast).toHaveBeenCalledWith("Pick an account first");
    expect(calls("launch_roblox")).toEqual([]);
  });

  it("searches in the name of the selected account (its id, never a cookie) and opens the clicked game's servers, recording it as recent", async () => {
    const store = renderDialog();
    await userEvent.click(tab("Games"));
    await waitFor(() => expect(calls("search_games")[0]).toEqual({ userId: 1001, keyword: "", start: 0 }));
    await userEvent.click(await screen.findByRole("button", { name: "Jailbreak" }));
    expect(tab("Servers")).toHaveAttribute("aria-pressed", "true");
    expect(store.setPlaceId).toHaveBeenCalledWith(String(PLACE));
    expect(screen.getByPlaceholderText("Type the Place ID")).toHaveValue(String(PLACE));
    await waitFor(() =>
      expect(JSON.parse(localStorage.getItem("ram_recent_games") ?? "[]")[0]).toMatchObject({ placeId: PLACE, name: "Jailbreak" })
    );
    await waitFor(() => expect(calls("get_servers").length).toBeGreaterThan(0));
  });

  it("saves a favorite under the name typed in the prompt, once", async () => {
    promptAnswers.prompt = "  My Jailbreak  ";
    const store = renderDialog();
    await userEvent.click(tab("Games"));
    await userEvent.click(await screen.findByRole("button", { name: "Favorite" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("Now in your favorites"));
    expect(promptMock).toHaveBeenCalledWith("Favorite name:", "Jailbreak");
    const saved = JSON.parse(localStorage.getItem("ram_favorite_games") ?? "[]");
    expect(saved).toEqual([{ placeId: PLACE, name: "My Jailbreak", iconUrl: null, addedAt: expect.any(Number) }]);

    await userEvent.click(screen.getByRole("button", { name: "Favorite" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("This is already a favorite"));
    expect(JSON.parse(localStorage.getItem("ram_favorite_games") ?? "[]")).toHaveLength(1);
  });

  it("saves nothing when the favorite prompt is cancelled", async () => {
    promptAnswers.prompt = null;
    renderDialog();
    await userEvent.click(tab("Games"));
    await userEvent.click(await screen.findByRole("button", { name: "Favorite" }));
    await waitFor(() => expect(promptMock).toHaveBeenCalled());
    expect(localStorage.getItem("ram_favorite_games")).toBeNull();
  });
});

describe("Server List — Favorites and Recent tabs", () => {
  it("shows the empty favorites state", async () => {
    renderDialog();
    await userEvent.click(tab("Favorites"));
    expect(screen.getByText("Nothing in favorites yet")).toBeInTheDocument();
  });

  it("a saved VIP fills the Job ID with its link on the Servers tab and launches nothing", async () => {
    localStorage.setItem(
      "ram_favorite_games",
      JSON.stringify([
        {
          placeId: PLACE,
          name: "Jailbreak",
          iconUrl: null,
          addedAt: 1,
          vipServers: [{ id: "v1", name: "Squad", link: "https://www.roblox.com/share?code=abc&type=Server" }],
        },
      ])
    );
    const store = renderDialog({ placeId: "" });
    await userEvent.click(tab("Favorites"));
    await userEvent.click(screen.getByRole("button", { name: "Jailbreak" }));
    const popover = await screen.findByTestId(`favorite-popover-${PLACE}`);
    await userEvent.click(within(popover).getByRole("button", { name: "Join Squad" }));

    expect(tab("Servers")).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByPlaceholderText("Job ID or private server link (optional)")).toHaveValue(
      "https://www.roblox.com/share?code=abc&type=Server"
    );
    expect(store.setPlaceId).toHaveBeenCalledWith(String(PLACE));
    expect(store.joinServer).not.toHaveBeenCalled();
    expect(calls("launch_roblox")).toEqual([]);
  });

  it("a recent server fills place and Job ID; private ones show only for the accounts that used them", async () => {
    localStorage.setItem(
      "ram_recent_jobs",
      JSON.stringify([
        { kind: "vip", raw: "vip:MINE", placeId: 111, lastUsed: Date.now(), userIds: [1001] },
        { kind: "vip", raw: "vip:OTHER", placeId: 222, lastUsed: Date.now(), userIds: [1002] },
        { kind: "job", raw: "public-job", placeId: 333, lastUsed: Date.now(), userIds: [1002] },
      ])
    );
    const store = renderDialog({ placeId: "" });
    await userEvent.click(tab("Recent"));
    expect(screen.getByRole("heading", { name: "Games" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Servers" })).toBeInTheDocument();
    expect(screen.getByTitle("vip:MINE")).toBeInTheDocument();
    expect(screen.getByTitle("public-job")).toBeInTheDocument();
    expect(screen.queryByTitle("vip:OTHER")).toBeNull();

    await userEvent.click(screen.getByTitle("vip:MINE"));
    expect(tab("Servers")).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByPlaceholderText("Job ID or private server link (optional)")).toHaveValue("vip:MINE");
    expect(screen.getByPlaceholderText("Type the Place ID")).toHaveValue("111");
    expect(store.setPlaceId).toHaveBeenCalledWith("111");
    expect(store.joinServer).not.toHaveBeenCalled();
  });
});
