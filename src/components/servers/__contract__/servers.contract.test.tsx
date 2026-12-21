/**
 * B11 contract: public servers by scan, regions/access, private servers and the
 * game page, as the user and the backend see them
 * (docs/gpl-rewrite/specs/B11-server-list.md, §3.3, §6.5, §7, §8). Real
 * components with the shared store/IPC doubles; launches go through a
 * `launchAll` double, the only launch path these screens may use.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import {
  ServersTab,
  dedupeRows,
  fitScore,
  hasRoomFor,
  matchesRegion,
  rankRows,
  serversCacheKey,
  type ServerRow,
} from "../ServersTab";
import { PrivateServersSection, accountsWithAccess, groupPrivateServers, privateServerKey } from "../PrivateServersSection";
import { GamePage, ratingPercent, type GamePageData } from "../GamePage";
import { makeAccount, setStore } from "../../../test-utils/renderWithStore";
import { emitTauriEvent, invokeMock, listenMock, resetTauriMocks, setInvokeHandler, type InvokeArgs } from "../../../test-utils/tauriMocks";
import { clearGameIdentityCache } from "../../../hooks/useGameIdentity";
import type { PrivateServer, ServerRegion } from "../../../types";

const ALPHA = makeAccount({ UserID: 1001, Username: "alpha" });
const BRAVO = makeAccount({ UserID: 1002, Username: "bravo" });
const PLACE = 606849621;

const launchAll = vi.fn(async (..._args: unknown[]) => ({ ok: true }));
const setPlaceId = vi.fn();
let extra: (cmd: string, args: InvokeArgs) => unknown = () => undefined;

/** Last item of a list (the app's TS lib has no `Array.prototype.at`). */
function last<T>(list: T[]): T | undefined {
  return list[list.length - 1];
}

function calls(cmd: string) {
  return invokeMock.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1] as Record<string, unknown>);
}

function row(id: string, playing: number, maxPlayers = 10): ServerRow {
  return { id, playing, maxPlayers, ping: 50 };
}

function region(jobId: string, countryCode: string, extraFields: Partial<ServerRegion> = {}): ServerRegion {
  return {
    jobId,
    label: `City, ${countryCode}`,
    region: { ip: "1.1.1.1", city: "City", region: "", country: countryCode, countryCode } as ServerRegion["region"],
    error: null,
    ...extraFields,
  };
}

function scan(scanId: number, servers: ServerRow[], done = true, fields: Record<string, unknown> = {}) {
  emitTauriEvent("server-scan", {
    scanId,
    placeId: PLACE,
    servers,
    scanned: servers.length,
    fitting: servers.filter((s) => hasRoomFor(s, 2)).length,
    done,
    stoppedAtLimit: false,
    error: null,
    ...fields,
  });
}

function store(overrides: Parameters<typeof setStore>[0] = {}) {
  return setStore({
    accounts: [ALPHA, BRAVO],
    selectedIds: new Set([1001, 1002]),
    selectedAccounts: [ALPHA, BRAVO],
    serverPreference: "bestfit",
    serverScanPages: 30,
    ...overrides,
  });
}

beforeEach(() => {
  resetTauriMocks();
  clearGameIdentityCache();
  localStorage.clear();
  launchAll.mockClear();
  setPlaceId.mockClear();
  extra = () => undefined;
  setInvokeHandler((cmd, args) => {
    const handled = extra(cmd, args);
    if (handled !== undefined) return handled;
    if (cmd === "start_server_scan") return 1;
    if (cmd === "get_online_friends_for_accounts") return [];
    return null;
  });
});

afterEach(cleanup);

describe("pure server helpers", () => {
  it("decides room for the whole batch", () => {
    expect(hasRoomFor(row("a", 8), 2)).toBe(true);
    expect(hasRoomFor(row("a", 9), 2)).toBe(false);
    expect(hasRoomFor(row("a", 9), 0)).toBe(true);
    expect(hasRoomFor(row("a", 0, 0), 1)).toBe(false);
  });

  it("keeps servers without a known region when filtering", () => {
    const regions = new Map([
      ["br", region("br", "BR")],
      ["us", region("us", "US")],
      ["none", { ...region("none", "X"), region: null }],
    ]);
    expect(matchesRegion(row("br", 1), regions, " br ")).toBe(true);
    expect(matchesRegion(row("us", 1), regions, "BR")).toBe(false);
    expect(matchesRegion(row("unknown", 1), regions, "BR")).toBe(true);
    expect(matchesRegion(row("none", 1), regions, "BR")).toBe(true);
    expect(matchesRegion(row("us", 1), regions, "")).toBe(true);
  });

  it("ranks by fit: one spare seat is ideal, then fuller, then who takes the most, broken servers last", () => {
    expect(fitScore(row("a", 7), 2)).toEqual([0, 0, 1]);
    expect(fitScore(row("a", 5), 2)).toEqual([0, 2, 3]);
    expect(fitScore(row("a", 9), 2)).toEqual([1, -1, -9]);
    expect(fitScore(row("a", 0, 0), 2)).toEqual([2, 0, 0]);
    const ranked = rankRows(
      [row("empty", 0), row("dup", 7), row("ideal", 7), row("full", 9), row("dup", 1), row("", 1), row("tight", 8)],
      2
    );
    expect(ranked.map((r) => r.id)).toEqual(["dup", "ideal", "tight", "empty", "full"]);
    expect(dedupeRows([row("a", 1), row("a", 2), row("", 3)]).map((r) => r.playing)).toEqual([1]);
  });

  it("keys the scan cache by everything that changes the scan", () => {
    expect(serversCacheKey(PLACE, "bestfit", 0, 30)).toBe(`${PLACE}|bestfit|1|30`);
    expect(serversCacheKey(1, "random", 3, 5)).toBe("1|random|3|5");
  });

  it("rates games from votes", () => {
    expect(ratingPercent(90, 10)).toBe(90);
    expect(ratingPercent(2, 1)).toBe(67);
    expect(ratingPercent(0, 0)).toBeNull();
    expect(ratingPercent(null, 5)).toBeNull();
  });
});

describe("private server grouping", () => {
  const vip = (fields: Partial<PrivateServer>): PrivateServer => ({
    id: null,
    name: "S",
    vipServerId: null,
    accessCode: null,
    maxPlayers: 10,
    playing: 1,
    owner: null,
    ...fields,
  });

  it("identifies a server by VIP id, then access code, then job and name", () => {
    expect(privateServerKey(vip({ vipServerId: 5, accessCode: "x" }))).toBe("vip:5");
    expect(privateServerKey(vip({ accessCode: "abc" }))).toBe("code:abc");
    expect(privateServerKey(vip({ id: "j", name: "N" }))).toBe("job:j:N");
    expect(privateServerKey(vip({ name: null }))).toBe("job::");
  });

  it("lists each server once with every selected account that sees it, preferring a copy with a join code", () => {
    const entries = new Map([
      [1002, { servers: [vip({ vipServerId: 7, name: "Shared" }), vip({ vipServerId: 8, name: "Only B" })] }],
      [1001, { servers: [vip({ vipServerId: 7, name: "Shared", accessCode: "CODE" })] }],
    ]);
    const groups = groupPrivateServers(entries, [1001, 1002]);
    expect(groups.map((g) => [g.key, g.holders])).toEqual([
      ["vip:7", [1001, 1002]],
      ["vip:8", [1002]],
    ]);
    expect(groups[0].server.accessCode).toBe("CODE");
    expect(accountsWithAccess("vip:8", entries, [1001, 1002])).toEqual([1002]);
  });
});

describe("servers by scan (ServersTab)", () => {
  async function renderTab(placeId = String(PLACE), expectScan = true) {
    const st = store();
    const before = calls("start_server_scan").length;
    const view = render(
      <ServersTab userIds={[1001, 1002]} placeId={placeId} setPlaceId={setPlaceId} launchAll={launchAll} onLaunchStarted={vi.fn()} />
    );
    if (expectScan && Number(placeId) > 0) await waitFor(() => expect(calls("start_server_scan")).toHaveLength(before + 1));
    await waitFor(() => expect(listenMock.mock.calls.some((c) => c[0] === "server-scan")).toBe(true));
    return { st, ...view };
  }

  it("starts a scan for the place with the batch size, preference and page budget", async () => {
    await renderTab();
    expect(calls("start_server_scan")[0]).toEqual({ placeId: PLACE, userId: 1001, preference: "bestfit", accounts: 2, maxPages: 30 });
  });

  it("asks for a place when there is none, without scanning", async () => {
    await renderTab("");
    expect(screen.getByText("Enter a Place ID to list its servers, or open a game from the Games tab.")).toBeInTheDocument();
    expect(calls("start_server_scan")).toEqual([]);
  });

  it("shows each scan page ranked for the batch, ignores older scans, and joins through launchAll", async () => {
    await renderTab();
    act(() => scan(2, [row("roomy", 5), row("ideal", 7), row("no-room", 9)], false));
    act(() => scan(1, [row("stale", 1)]));
    const list = await screen.findByRole("list");
    const items = within(list).getAllByRole("listitem");
    expect(items.map((li) => within(li).getByRole("button", { name: "Copy the Job ID" }).textContent)).toEqual([
      "ideal",
      "roomy",
      "no-room",
    ]);
    expect(screen.queryByText("stale")).toBeNull();
    expect(screen.getByText("Still looking...", { exact: false })).toBeInTheDocument();

    const noRoomJoin = within(items[2]).getByRole("button", { name: "Join" });
    expect(noRoomJoin).toBeDisabled();
    expect(noRoomJoin).toHaveAttribute("title", "Not enough room for 2 accounts");

    await userEvent.click(within(items[0]).getByRole("button", { name: "Join" }));
    expect(launchAll).toHaveBeenCalledWith([1001, 1002], PLACE, "ideal", expect.any(Function));
  });

  it("stops the scan when the tab goes away", async () => {
    const { unmount } = await renderTab();
    unmount();
    expect(calls("stop_server_scan")).toHaveLength(1);
  });

  it("checks regions of the next servers and which accounts may join the place", async () => {
    extra = (cmd, args) => {
      if (cmd === "get_server_regions") return (args?.jobIds as string[]).map((id) => region(id, "BR"));
      if (cmd === "check_place_access") return [{ userId: 1002, denied: true, error: "524" }];
      return undefined;
    };
    await renderTab();
    act(() => scan(1, [row("a", 1), row("b", 2)]));
    await userEvent.click(await screen.findByRole("button", { name: "Check servers" }));
    await waitFor(() => expect(calls("check_place_access")).toHaveLength(1));
    expect(calls("get_server_regions")[0]).toEqual({ userId: 1001, placeId: PLACE, jobIds: ["b", "a"] });
    expect(calls("check_place_access")[0]).toEqual({ userIds: [1002], placeId: PLACE, jobId: "b" });
    expect(await screen.findByLabelText("alpha: can join")).toBeInTheDocument();
    expect(screen.getByLabelText("bravo: no permission")).toBeInTheDocument();
    expect(screen.getAllByText("City, BR").length).toBe(2);
  });

  it("reads a pasted game link as its place, and explains text without one", async () => {
    await renderTab("");
    const field = screen.getByRole("textbox", { name: "Place ID" });
    fireEvent.change(field, { target: { value: `https://www.roblox.com/games/${PLACE}/x` } });
    expect(setPlaceId).toHaveBeenLastCalledWith(String(PLACE));
    fireEvent.change(field, { target: { value: "https://www.roblox.com/share?code=x&type=ExperienceInvite" } });
    expect(
      screen.getByText("That link has no Place ID. Use the Follow tab to join invite and private server links.")
    ).toBeInTheDocument();
  });

  // 21/12/2026 (pedir o mínimo à Roblox): a volta não varre sozinha; só o
  // Refresh varre, por trás da lista guardada.
  it("comes back with the last finished scan and refreshes it behind the list only on Refresh", async () => {
    const first = await renderTab();
    act(() => scan(1, [row("kept", 7)]));
    await screen.findByText("kept");
    first.unmount();
    const before = calls("start_server_scan").length;
    await renderTab(String(PLACE), false);
    expect(screen.getByText("kept")).toBeInTheDocument();
    expect(screen.queryByTestId("servers-updating")).toBeNull();
    expect(calls("start_server_scan")).toHaveLength(before);
    fireEvent.click(screen.getByRole("button", { name: /Refresh/i }));
    expect(await screen.findByTestId("servers-updating")).toBeInTheDocument();
    act(() => scan(5, [row("partial", 1)], false));
    expect(screen.getByText("kept")).toBeInTheDocument();
    act(() => scan(5, [row("fresh", 7)], true));
    await screen.findByText("fresh");
    expect(screen.queryByTestId("servers-updating")).toBeNull();
  });
});

describe("private servers section", () => {
  const shared: PrivateServer = {
    id: "p1",
    name: "Squad server",
    vipServerId: 77,
    accessCode: "ACCESS",
    maxPlayers: 12,
    playing: 2,
    owner: { id: 1001, name: "alpha" },
  };

  it("starts closed, remembers being opened and reads one account at a time", async () => {
    store();
    extra = (cmd) => (cmd === "get_private_servers" ? { data: [shared], nextPageCursor: null } : undefined);
    const onJoin = vi.fn();
    render(
      <PrivateServersSection
        userIds={[1001, 1002]}
        placeId={PLACE}
        onJoin={onJoin}
        accountName={(id) => (id === 1001 ? "Main" : null)}
      />
    );
    const toggle = screen.getByRole("button", { name: "Private servers" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(calls("get_private_servers")).toEqual([]);

    await userEvent.click(toggle);
    expect(localStorage.getItem("ram_private_servers_open")).toBe("1");
    await waitFor(() => expect(calls("get_private_servers")).toHaveLength(2), { timeout: 2000 });
    expect(calls("get_private_servers")).toEqual([
      { userId: 1001, placeId: PLACE, cursor: null },
      { userId: 1002, placeId: PLACE, cursor: null },
    ]);
    expect(await screen.findByText("Squad server")).toBeInTheDocument();
    expect(screen.getByText("by Main")).toBeInTheDocument();
    expect(screen.getByText("All 2 accounts can join")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Join" }));
    expect(onJoin).toHaveBeenCalledWith(expect.objectContaining({ accessCode: "ACCESS" }), [1001, 1002]);

    await userEvent.click(screen.getByRole("button", { name: /Private servers/ }));
    expect(localStorage.getItem("ram_private_servers_open")).toBe("0");
  });

  it("joins a private server from the scan tab as VIP with only the accounts that see it", async () => {
    localStorage.setItem("ram_private_servers_open", "1");
    extra = (cmd, args) =>
      cmd === "get_private_servers"
        ? { data: (args?.userId as number) === 1002 ? [shared] : [], nextPageCursor: null }
        : undefined;
    store();
    render(<ServersTab userIds={[1001, 1002]} placeId={String(PLACE)} setPlaceId={setPlaceId} launchAll={launchAll} />);
    await userEvent.click(await screen.findByRole("button", { name: "Join with 1" }, { timeout: 2000 }));
    expect(launchAll).toHaveBeenCalledWith([1002], PLACE, "", undefined, { joinVip: true, linkCode: "ACCESS" });
    expect(screen.getByTestId("private-servers-none")).toHaveTextContent("alpha");
  });
});

describe("game page", () => {
  const page: GamePageData = {
    placeId: PLACE,
    universeId: 245683,
    rootPlaceId: PLACE,
    name: "Jailbreak",
    description: "Rob banks.",
    creator: { id: 1, name: "Badimo", kind: "Group", verified: true, url: "https://www.roblox.com/communities/1" },
    playing: 1500,
    visits: 9_000_000,
    favorites: 100,
    maxPlayers: 30,
    genre: "Town and City",
    created: "2017-04-21T00:00:00Z",
    updated: "2026-11-01T00:00:00Z",
    upVotes: 90,
    downVotes: 10,
    iconUrl: null,
    media: [],
    links: [{ kind: "Discord", title: "Our Discord", url: "https://discord.gg/x" }],
    passes: [],
    url: "https://www.roblox.com/games/606849621",
    missing: [],
  };

  function renderPage(placeId = String(PLACE), onPlay = vi.fn()) {
    store({ placeId });
    render(
      <GamePage
        userIds={[1001]}
        placeId={placeId}
        setPlaceId={setPlaceId}
        launchAll={launchAll}
        onPlay={onPlay}
        onRandomServer={vi.fn()}
        onAddFavorite={vi.fn()}
        onPasteLink={vi.fn()}
      />
    );
    return onPlay;
  }

  it("loads the page once per place, plays the root place and opens links through the backend check", async () => {
    extra = (cmd) => (cmd === "get_game_page" ? page : undefined);
    const onPlay = renderPage();
    expect(await screen.findByRole("heading", { name: "Jailbreak" }, { timeout: 2000 })).toBeInTheDocument();
    expect(calls("get_game_page")).toEqual([{ placeId: PLACE, userId: 1001, refresh: false }]);
    expect(screen.getByText("90%")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(onPlay).toHaveBeenCalledWith(PLACE);
    await userEvent.click(screen.getByTestId("game-page-link"));
    expect(calls("game_page_open_link")).toEqual([{ placeId: PLACE, url: "https://discord.gg/x" }]);
    expect(screen.getByText("This game has no game passes.")).toBeInTheDocument();
  });

  it("offers Try again after a failure, asking for a fresh page", async () => {
    let fail = true;
    extra = (cmd) => {
      if (cmd !== "get_game_page") return undefined;
      if (fail) throw new Error("down");
      return page;
    };
    renderPage();
    expect(await screen.findByText("Could not load this game's details.", { exact: false }, { timeout: 2000 })).toBeInTheDocument();
    fail = false;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(last(calls("get_game_page"))).toEqual({ placeId: PLACE, userId: 1001, refresh: true }));
    expect(await screen.findByRole("heading", { name: "Jailbreak" })).toBeInTheDocument();
  });

  it("asks to open a game when there is no place", () => {
    renderPage("");
    expect(screen.getByText("Open a game")).toBeInTheDocument();
    expect(calls("get_game_page")).toEqual([]);
  });
});
