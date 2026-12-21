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
import { emitTauriEvent, invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import { promptAnswers, resetPromptMocks } from "../../test-utils/promptMocks";
import type { StoreValue } from "../../store";
import {
  EXPANDED_KEY,
  ZOOM_KEY,
  clampZoom,
  clipRect,
  isPlainPlay,
  launchCall,
  loadExpanded,
  loadZoom,
  noticeNote,
  physicalBounds,
  saveExpanded,
  saveZoom,
  shouldShowWebview,
  stepZoom,
  type RobloxWebNotice,
} from "./robloxWeb";

const ALPHA = makeAccount({ UserID: 1001, Username: "alpha" });
const BRAVO = makeAccount({ UserID: 1002, Username: "bravo" });

function calls(command: string) {
  return invokeMock.mock.calls.filter((c) => c[0] === command).map((c) => c[1] as Record<string, unknown>);
}

async function openWebviewTab(selected = [ALPHA, BRAVO], waitForViewport = true): Promise<StoreValue> {
  const store = setStore({
    accounts: [ALPHA, BRAVO],
    selectedIds: new Set(selected.map((a) => a.UserID)),
    selectedAccounts: selected,
  });
  render(<ChooseGameScreen />);
  await userEvent.click(screen.getByRole("button", { name: /^Webview$/ }));
  if (waitForViewport) await screen.findByTestId("roblox-webview-viewport");
  return store;
}

function notice(payload: RobloxWebNotice) {
  act(() => emitTauriEvent("roblox-web", payload));
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  resetLaunchesPreparingForTests();
  localStorage.clear();
  setInvokeHandler((cmd) => (cmd === "get_presence" ? [] : undefined));
});

afterEach(cleanup);

describe("Choose Game › Webview", () => {
  it("opens roblox.com signed in as the first selected account, with no PRO tag or lock", async () => {
    await openWebviewTab();
    const tab = screen.getByRole("button", { name: "Webview" });
    // Free in both builds since 03/12/2026 (owner): no PRO tag.
    expect(within(tab).queryByTestId("pro-badge")).toBeNull();
    expect(screen.queryByTestId("pro-locked-webview")).toBeNull();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    const [open] = calls("roblox_web_open");
    expect(open.userId).toBe(1001);
    expect(open.bounds).toEqual(expect.objectContaining({ x: expect.any(Number), width: expect.any(Number) }));
    expect(screen.getByText("Signed in as alpha")).toBeInTheDocument();
  });

  it("reopens for the new first account when the selection changes, without closing the tab", async () => {
    setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1001, 1002]), selectedAccounts: [ALPHA, BRAVO] });
    const { rerender } = render(<ChooseGameScreen />);
    await userEvent.click(screen.getByRole("button", { name: /^Webview$/ }));
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    // A primeira conta saiu do lote: a segunda vira a do site. O backend
    // destrói o webview de alpha e cria outro (roblox_web_open com outra conta).
    setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1002]), selectedAccounts: [BRAVO] });
    rerender(<ChooseGameScreen />);
    await waitFor(() => expect(calls("roblox_web_open").map((c) => c.userId)).toEqual([1001, 1002]));
    expect(screen.getByText("Signed in as bravo")).toBeInTheDocument();
    expect(calls("roblox_web_close")).toHaveLength(0);
  });

  it("switches the website account by clicking a row in the selected accounts list, without reordering", async () => {
    const store = await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    await userEvent.hover(screen.getByTestId("cg-accounts-trigger"));
    const list = await screen.findByTestId("cg-accounts-list");
    // Marker starts on the first account only.
    expect(within(list).getAllByRole("img", { name: "Signed in on the website" })).toHaveLength(1);
    const bravoRow = within(list).getByRole("button", { name: /^bravo/ });
    expect(bravoRow).toHaveAttribute("title", "Use on the website");
    await userEvent.click(bravoRow);
    await waitFor(() => expect(calls("roblox_web_open").map((c) => c.userId)).toEqual([1001, 1002]));
    expect(screen.getByText("Signed in as bravo")).toBeInTheDocument();
    const marked = within(list).getByRole("img", { name: "Signed in on the website" });
    expect(bravoRow).toContainElement(marked);
    expect(bravoRow).toHaveAttribute("aria-pressed", "true");
    // The selection (launch order) is untouched.
    expect(store.selectedAccounts.map((a) => a.UserID)).toEqual([1001, 1002]);
    // Removing a row is a separate button and does not pick it.
    expect(within(list).getAllByRole("button", { name: /^Remove / })).toHaveLength(2);
  });

  it("falls back to the first selected account when the chosen one leaves the selection", async () => {
    setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1001, 1002]), selectedAccounts: [ALPHA, BRAVO] });
    const { rerender } = render(<ChooseGameScreen />);
    await userEvent.click(screen.getByRole("button", { name: /^Webview$/ }));
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    await userEvent.hover(screen.getByTestId("cg-accounts-trigger"));
    await userEvent.click(within(await screen.findByTestId("cg-accounts-list")).getByRole("button", { name: /^bravo/ }));
    await waitFor(() => expect(calls("roblox_web_open").map((c) => c.userId)).toEqual([1001, 1002]));
    setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1001]), selectedAccounts: [ALPHA] });
    rerender(<ChooseGameScreen />);
    await waitFor(() => expect(calls("roblox_web_open").map((c) => c.userId)).toEqual([1001, 1002, 1001]));
    expect(screen.getByText("Signed in as alpha")).toBeInTheDocument();
  });

  it("leaves the site to the backend when the tab is left, with this mount's number", async () => {
    await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    await waitFor(() => expect(calls("roblox_web_set_bounds").length).toBeGreaterThan(0));
    const tab = calls("roblox_web_open")[0].tab;
    expect(typeof tab).toBe("number");
    expect(calls("roblox_web_set_bounds").every((c) => c.tab === tab)).toBe(true);
    expect(calls("roblox_web_leave")).toHaveLength(0);
    await userEvent.click(screen.getByRole("button", { name: "Recent" }));
    // Pré-carregar ligado: o backend estaciona; desligado: fecha.
    expect(calls("roblox_web_leave")).toEqual([{ tab }]);
    expect(calls("roblox_web_close")).toHaveLength(0);
    // Voltar à aba é outra montagem.
    await userEvent.click(screen.getByRole("button", { name: /^Webview$/ }));
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(2));
    expect(calls("roblox_web_open")[1].tab).not.toBe(tab);
  });

  it("shows a site that was preloaded right away, with its address and times", async () => {
    setInvokeHandler((cmd) => {
      if (cmd === "roblox_web_open") {
        return {
          ready: true,
          address: "www.roblox.com/home",
          times: {
            warm: true,
            keeperMs: 0,
            buildMs: 80,
            prepareMs: 20,
            firstContentMs: 900,
            preloaded: true,
            tabWaitMs: 0,
          },
        };
      }
      return cmd === "get_presence" ? [] : undefined;
    });
    await openWebviewTab();
    await waitFor(() => expect(screen.getByTestId("roblox-webview-tab")).toHaveAttribute("data-open-preloaded", "true"));
    expect(screen.queryByText("Opening roblox.com...")).toBeNull();
    expect(screen.getByTestId("roblox-webview-tab")).toHaveAttribute("data-open-wait-ms", "0");
    expect(await screen.findByDisplayValue("www.roblox.com/home")).toBeInTheDocument();
  });

  it("leaves preloading off by default and turns it on from the options menu", async () => {
    const store = await openWebviewTab();
    await userEvent.click(screen.getByRole("button", { name: "Webview options" }));
    const toggle = await screen.findByTestId("webview-preload-toggle");
    expect(toggle).toHaveAttribute("aria-checked", "false");
    expect(toggle).toHaveTextContent("Preload when Choose Game opens");
    await userEvent.click(toggle);
    expect(calls("update_setting")).toEqual([{ section: "Webview", key: "Preload", value: "true" }]);
    await waitFor(() => expect(store.reloadSettings).toHaveBeenCalled());
    expect(screen.queryByTestId("webview-preload-toggle")).toBeNull();
  });

  it("shows preloading as on only when the setting says true", async () => {
    setStore({
      accounts: [ALPHA],
      selectedIds: new Set([1001]),
      selectedAccounts: [ALPHA],
      settings: { ...defaultSettings(), Webview: { Preload: "true" } },
    });
    render(<ChooseGameScreen />);
    await userEvent.click(screen.getByRole("button", { name: /^Webview$/ }));
    await userEvent.click(await screen.findByRole("button", { name: "Webview options" }));
    expect(await screen.findByTestId("webview-preload-toggle")).toHaveAttribute("aria-checked", "true");
    await userEvent.click(screen.getByTestId("webview-preload-toggle"));
    expect(calls("update_setting")).toEqual([{ section: "Webview", key: "Preload", value: "false" }]);
  });

  it("launches Play through MultiAlt for the webview's account only", async () => {
    const store = await openWebviewTab();
    notice({
      kind: "launch",
      userId: 1001,
      target: { placeId: 606849621, jobId: "abc-123", privateCode: "", followUserId: null, launchData: "" },
    });
    await waitFor(() => expect(store.joinServer).toHaveBeenCalledTimes(1));
    expect(store.joinServer).toHaveBeenCalledWith(
      1001,
      expect.objectContaining({ placeId: "606849621", jobId: "abc-123" })
    );
    expect(store.launchMultiple).not.toHaveBeenCalled();
  });

  it("opens our game page for a plain Play instead of joining (item 1)", async () => {
    const store = await openWebviewTab();
    notice({
      kind: "launch",
      userId: 1001,
      target: { placeId: 606849621, jobId: "", privateCode: "", followUserId: null, launchData: "" },
    });
    await waitFor(() => expect(store.setPlaceId).toHaveBeenCalledWith("606849621"));
    // Saiu da aba Webview para a nossa página do jogo (aba Servers), sem lançar nada.
    await waitFor(() => expect(calls("roblox_web_leave")).toHaveLength(1));
    expect(screen.queryByTestId("roblox-webview-viewport")).toBeNull();
    expect(store.joinServer).not.toHaveBeenCalled();
    expect(store.launchMultiple).not.toHaveBeenCalled();
  });

  it("joins private servers with the code and follows friends through the batch launch", async () => {
    const store = await openWebviewTab();
    notice({
      kind: "launch",
      userId: 1001,
      target: { placeId: 1818, jobId: "", privateCode: "VIPCODE", followUserId: null, launchData: "" },
    });
    await waitFor(() => expect(store.joinServer).toHaveBeenCalledTimes(1));
    expect(store.joinServer).toHaveBeenCalledWith(
      1001,
      expect.objectContaining({ placeId: "1818", jobId: "", joinVip: true, linkCode: "VIPCODE" })
    );

    resetLaunchesPreparingForTests();
    notice({
      kind: "launch",
      userId: 1001,
      target: { placeId: 0, jobId: "", privateCode: "", followUserId: 156, launchData: "" },
    });
    await waitFor(() => expect(store.launchMultiple).toHaveBeenCalledTimes(1));
    expect(store.launchMultiple).toHaveBeenCalledWith([1001], expect.objectContaining({ followUserId: 156 }));
  });

  it("ignores notices from a webview of another account", async () => {
    const store = await openWebviewTab();
    notice({
      kind: "launch",
      userId: 1002,
      target: { placeId: 1, jobId: "", privateCode: "", followUserId: null, launchData: "" },
    });
    await new Promise((r) => setTimeout(r, 20));
    expect(store.joinServer).not.toHaveBeenCalled();
    expect(store.launchMultiple).not.toHaveBeenCalled();
  });

  it("explains a link it could not read instead of opening anything", async () => {
    const store = await openWebviewTab();
    notice({ kind: "refused", userId: 1001, reason: "unreadable" });
    expect(
      await screen.findByText("MultiAlt couldn't read which game this link opens, so nothing was opened.")
    ).toBeInTheDocument();
    notice({ kind: "blocked", userId: 1001, what: "logout" });
    expect(
      await screen.findByText("Logging out here would end this account's saved session in MultiAlt, so it was blocked.")
    ).toBeInTheDocument();
    expect(store.joinServer).not.toHaveBeenCalled();
  });

  it("shows the page address and loading state", async () => {
    await openWebviewTab();
    notice({ kind: "page", userId: 1001, address: "www.roblox.com/games/1/X", loading: false });
    expect(await screen.findByDisplayValue("www.roblox.com/games/1/X")).toBeInTheDocument();
  });

  it("goes to a typed address through the backend fence and keeps the current one while not editing", async () => {
    setInvokeHandler((cmd, args) => {
      if (cmd === "roblox_web_go") {
        const url = (args as { url: string }).url;
        if (url.startsWith("javascript:")) {
          throw "Only web addresses open from here: roblox.com in this tab, other sites in your browser.";
        }
        return "load";
      }
      return cmd === "get_presence" ? [] : undefined;
    });
    await openWebviewTab();
    notice({ kind: "page", userId: 1001, address: "www.roblox.com/home", loading: false });
    const field = await screen.findByRole("textbox", { name: "Address" });
    await waitFor(() => expect(field).toBeEnabled());
    expect(field).toHaveValue("www.roblox.com/home");

    await userEvent.click(field);
    await userEvent.clear(field);
    await userEvent.type(field, "usermoderation.roblox.com/v1/not-approved{Enter}");
    expect(calls("roblox_web_go")).toEqual([{ url: "usermoderation.roblox.com/v1/not-approved" }]);
    // Fora de foco, volta a mostrar o endereço da página.
    expect(field).not.toHaveFocus();
    expect(field).toHaveValue("www.roblox.com/home");

    // Esc no campo desfaz o digitado e não fecha a Choose Game.
    await userEvent.click(field);
    await userEvent.type(field, "abc{Escape}");
    expect(field).toHaveValue("www.roblox.com/home");
    expect(screen.getByRole("button", { name: /^Webview$/ })).toBeInTheDocument();

    await userEvent.click(field);
    await userEvent.clear(field);
    await userEvent.type(field, "javascript:alert(1){Enter}");
    expect(
      await screen.findByText("Only web addresses open from here: roblox.com in this tab, other sites in your browser.")
    ).toBeInTheDocument();
  });

  it("expands to full view, exits with Esc without closing Choose Game, and remembers it", async () => {
    await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    const pane = () => screen.getByTestId("roblox-webview-tab");
    expect(pane()).not.toHaveAttribute("data-expanded");

    await userEvent.click(screen.getByRole("button", { name: "Full view" }));
    expect(pane()).toHaveAttribute("data-expanded", "true");
    expect(localStorage.getItem(EXPANDED_KEY)).toBe("1");
    // A própria entrada no Escape não pode esconder a janela nativa.
    await waitFor(() => expect(calls("roblox_web_set_bounds").slice(-1)[0]?.visible).toBe(true));

    await userEvent.keyboard("{Escape}");
    expect(pane()).not.toHaveAttribute("data-expanded");
    expect(localStorage.getItem(EXPANDED_KEY)).toBeNull();
    // Saiu só da vista ampliada: a Choose Game e o site continuam.
    expect(screen.getByRole("button", { name: /^Webview$/ })).toBeInTheDocument();
    expect(calls("roblox_web_close")).toHaveLength(0);
    await waitFor(() => expect(calls("roblox_web_set_bounds").slice(-1)[0]?.visible).toBe(true));

    await userEvent.click(screen.getByRole("button", { name: "Full view" }));
    await userEvent.click(screen.getByRole("button", { name: "Exit full view" }));
    expect(pane()).not.toHaveAttribute("data-expanded");
  });

  it("opens in full view when it was left that way", async () => {
    localStorage.setItem(EXPANDED_KEY, "1");
    await openWebviewTab();
    await waitFor(() => expect(screen.getByTestId("roblox-webview-tab")).toHaveAttribute("data-expanded", "true"));
    expect(screen.getByRole("button", { name: "Exit full view" })).toHaveAttribute("aria-pressed", "true");
  });

  it("zooms with the buttons, resets, and follows Ctrl+wheel inside the site", async () => {
    localStorage.setItem(ZOOM_KEY, "1.25");
    setInvokeHandler((cmd, args) => {
      if (cmd === "roblox_web_set_zoom") return (args as { factor: number }).factor;
      return cmd === "get_presence" ? [] : undefined;
    });
    await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    expect(calls("roblox_web_open")[0].zoom).toBe(1.25);
    expect(screen.getByRole("button", { name: "Reset zoom (125%)" })).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(calls("roblox_web_set_zoom").slice(-1)[0]).toEqual({ factor: 1.5 });
    expect(localStorage.getItem(ZOOM_KEY)).toBe("1.5");

    await userEvent.click(screen.getByRole("button", { name: "Reset zoom (150%)" }));
    expect(calls("roblox_web_set_zoom").slice(-1)[0]).toEqual({ factor: 1 });
    expect(localStorage.getItem(ZOOM_KEY)).toBeNull();

    notice({ kind: "zoom", userId: 1001, factor: 0.8 });
    expect(await screen.findByRole("button", { name: "Reset zoom (80%)" })).toBeInTheDocument();
    expect(localStorage.getItem(ZOOM_KEY)).toBe("0.8");
  });

  it("stops at 50% and 200%", async () => {
    localStorage.setItem(ZOOM_KEY, "2");
    await openWebviewTab();
    expect(screen.getByRole("button", { name: "Zoom in" })).toBeDisabled();
    localStorage.setItem(ZOOM_KEY, "0.5");
    cleanup();
    await openWebviewTab();
    expect(screen.getByRole("button", { name: "Zoom out" })).toBeDisabled();
  });

  it("shows the site dark by default and switches it locally, instantly, with no account call", async () => {
    let release: (() => void) | undefined;
    setInvokeHandler((cmd, args) => {
      if (cmd === "roblox_web_set_theme") {
        // O backend ainda não respondeu: o botão já mudou.
        return new Promise((resolve) => {
          release = () => resolve((args as { dark: boolean }).dark);
        });
      }
      return cmd === "get_presence" ? [] : undefined;
    });
    const store = await openWebviewTab();
    const toggle = await screen.findByRole("button", { name: "Dark mode on roblox.com" });
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(toggle.getAttribute("title")).toContain("account settings are not changed");
    // O ícone mostra o modo atual (lua = escuro); a dica diz o que o clique faz.
    expect(toggle.querySelector(".lucide-moon")).not.toBeNull();
    expect(toggle.querySelector(".lucide-sun")).toBeNull();
    expect(toggle.getAttribute("title")).toContain("Switch roblox.com to light mode");
    // Ler nunca pergunta ao Roblox (o tema da conta não vale mais no site).
    expect(calls("roblox_web_get_theme")).toHaveLength(0);
    expect(calls("roblox_web_set_theme")).toHaveLength(0);

    await userEvent.click(toggle);
    expect(calls("roblox_web_set_theme")).toEqual([{ dark: false }]);
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(toggle.querySelector(".lucide-sun")).not.toBeNull();
    expect(toggle.querySelector(".lucide-moon")).toBeNull();
    expect(toggle.getAttribute("title")).toContain("Switch roblox.com to dark mode");
    release?.();
    await waitFor(() => expect(store.reloadSettings).toHaveBeenCalled());
  });

  it("starts light when the setting says so, and undoes the click when it fails", async () => {
    setStore({
      accounts: [ALPHA],
      selectedIds: new Set([1001]),
      selectedAccounts: [ALPHA],
      settings: { ...defaultSettings(), Webview: { DarkMode: "false" } },
    });
    setInvokeHandler((cmd) => {
      if (cmd === "roblox_web_set_theme") throw "The webview closed.";
      return cmd === "get_presence" ? [] : undefined;
    });
    render(<ChooseGameScreen />);
    await userEvent.click(screen.getByRole("button", { name: /^Webview$/ }));
    const toggle = await screen.findByRole("button", { name: "Dark mode on roblox.com" });
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    await userEvent.click(toggle);
    expect(calls("roblox_web_set_theme")).toEqual([{ dark: true }]);
    await waitFor(() => expect(toggle).toHaveAttribute("aria-pressed", "false"));
  });

  it("shows a loading state until the first page content arrives, then records the open times", async () => {
    await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    expect(await screen.findByText("Opening roblox.com...")).toBeInTheDocument();
    notice({
      kind: "ready",
      userId: 1001,
      times: { warm: true, keeperMs: 0, buildMs: 90, prepareMs: 30, firstContentMs: 850, preloaded: false, tabWaitMs: 850 },
    });
    await waitFor(() => expect(screen.queryByText("Opening roblox.com...")).toBeNull());
    expect(screen.getByTestId("roblox-webview-tab")).toHaveAttribute("data-open-ms", "850");
    expect(screen.getByTestId("roblox-webview-tab")).toHaveAttribute("data-open-warm", "true");
  });

  it("preloads the first account's site when Choose Game opens and lets it go when it closes", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      setStore({ accounts: [ALPHA], selectedIds: new Set([1001]), selectedAccounts: [ALPHA] });
      const { unmount } = render(<ChooseGameScreen />);
      expect(calls("roblox_web_preload")).toHaveLength(0);
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      expect(calls("roblox_web_preload")).toEqual([{ userId: 1001 }]);
      expect(calls("roblox_web_cool")).toHaveLength(0);
      unmount();
      expect(calls("roblox_web_cool")).toHaveLength(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("re-targets the preload when the first account changes, once the selection settles", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1001]), selectedAccounts: [ALPHA] });
      const { rerender } = render(<ChooseGameScreen />);
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      expect(calls("roblox_web_preload").map((c) => c.userId)).toEqual([1001]);
      // Clica em várias contas em seguida: só a última vale.
      setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1002]), selectedAccounts: [BRAVO] });
      rerender(<ChooseGameScreen />);
      await act(async () => {
        vi.advanceTimersByTime(300);
      });
      setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1001]), selectedAccounts: [ALPHA] });
      rerender(<ChooseGameScreen />);
      await act(async () => {
        vi.advanceTimersByTime(300);
      });
      setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1002, 1001]), selectedAccounts: [BRAVO, ALPHA] });
      rerender(<ChooseGameScreen />);
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      expect(calls("roblox_web_preload").map((c) => c.userId)).toEqual([1001, 1002]);
      // Trocar de conta não fecha a Choose Game.
      expect(calls("roblox_web_cool")).toHaveLength(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("offers a retry when opening fails", async () => {
    let attempts = 0;
    setInvokeHandler((cmd) => {
      if (cmd === "roblox_web_open") {
        attempts += 1;
        if (attempts === 1) throw "This account has no saved session. Log in again to browse roblox.com with it.";
      }
      return undefined;
    });
    await openWebviewTab();
    expect(await screen.findByText(/no saved session/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(attempts).toBe(2));
  });

  // Relato do dono (02/12/2026): com a sessão guardada morta, o site caía na tela de login do Roblox e a barra
  // seguia dizendo "Signed in as". O backend confere o cookie e avisa; a aba para de fingir e oferece entrar de novo.
  it("says the session expired and offers to sign in again, instead of 'Signed in as' over Roblox's login page", async () => {
    const store = await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    notice({ kind: "sessionExpired", userId: 1001 });
    expect(await screen.findByText("Roblox ended this session. Sign in again to use the account.")).toBeInTheDocument();
    expect(screen.queryByText("Signed in as alpha")).toBeNull();
    promptAnswers.confirm = true;
    await userEvent.click(screen.getByRole("button", { name: "Sign in again" }));
    await waitFor(() => expect(store.reloginAccounts).toHaveBeenCalledWith([1001]));
    // Depois de entrar de novo, abre o site outra vez.
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(2));
  });

  it("ignores an expired notice from another account's webview", async () => {
    await openWebviewTab();
    await waitFor(() => expect(calls("roblox_web_open")).toHaveLength(1));
    notice({ kind: "sessionExpired", userId: 1002 });
    expect(screen.getByText("Signed in as alpha")).toBeInTheDocument();
    expect(screen.queryByText("Roblox ended this session. Sign in again to use the account.")).toBeNull();
  });
});

describe("robloxWeb helpers", () => {
  it("turns the CSS rect into physical pixels with the UI zoom and monitor scale", () => {
    expect(physicalBounds({ left: 10, top: 20, right: 110, bottom: 220 }, 1.5)).toEqual({
      x: 15,
      y: 30,
      width: 150,
      height: 300,
    });
    expect(physicalBounds({ left: 0.4, top: 0.4, right: 10.4, bottom: 10.4 }, 1)).toEqual({
      x: 0,
      y: 0,
      width: 10,
      height: 10,
    });
    // Escala inválida não pode zerar nem inverter o retângulo.
    expect(physicalBounds({ left: 1, top: 1, right: 2, bottom: 2 }, 0)).toEqual({ x: 1, y: 1, width: 1, height: 1 });
    expect(physicalBounds({ left: 5, top: 5, right: 1, bottom: 1 }, 1)).toEqual({ x: 5, y: 5, width: 0, height: 0 });
  });

  it("clips the site to the visible part of the scrolling tab, never above it", () => {
    const clip = { left: 0, top: 100, right: 800, bottom: 600 };
    // Rolou para baixo: o topo da área subiu para trás das abas.
    expect(clipRect({ left: 24, top: 60, right: 776, bottom: 700 }, clip)).toEqual({
      left: 24,
      top: 100,
      right: 776,
      bottom: 600,
    });
    // Totalmente fora: vira um retângulo vazio (a janela some).
    const gone = clipRect({ left: 24, top: 0, right: 776, bottom: 50 }, clip);
    expect(physicalBounds(gone, 1).height).toBe(0);
    expect(clipRect({ left: 1, top: 2, right: 3, bottom: 4 }, null)).toEqual({ left: 1, top: 2, right: 3, bottom: 4 });
  });

  it("hides the native window while anything sits on top of the screen", () => {
    const base = { escapeDepth: 1, baseEscapeDepth: 1, documentHidden: false };
    expect(shouldShowWebview(base)).toBe(true);
    expect(shouldShowWebview({ ...base, escapeDepth: 2 })).toBe(false);
    expect(shouldShowWebview({ ...base, documentHidden: true })).toBe(false);
  });

  it("counts the tab's own Escape entry and hides while the app is locked", () => {
    const base = { escapeDepth: 2, baseEscapeDepth: 1, documentHidden: false };
    expect(shouldShowWebview(base)).toBe(false);
    expect(shouldShowWebview({ ...base, ownEscapeEntries: 1 })).toBe(true);
    // Diálogo aberto por cima da vista ampliada: some.
    expect(shouldShowWebview({ ...base, escapeDepth: 3, ownEscapeEntries: 1 })).toBe(false);
    expect(shouldShowWebview({ ...base, escapeDepth: 1, appLocked: true })).toBe(false);
  });

  it("keeps zoom between 50% and 200% and steps like a browser", () => {
    expect(clampZoom(1)).toBe(1);
    expect(clampZoom(0.1)).toBe(0.5);
    expect(clampZoom(9)).toBe(2);
    expect(clampZoom(1.104)).toBe(1.1);
    for (const junk of [Number.NaN, Number.POSITIVE_INFINITY, 0, -2]) expect(clampZoom(junk)).toBe(1);
    expect(stepZoom(1, 1)).toBe(1.1);
    expect(stepZoom(1, -1)).toBe(0.9);
    expect(stepZoom(1.2, 1)).toBe(1.25);
    expect(stepZoom(1.2, -1)).toBe(1.1);
    expect(stepZoom(2, 1)).toBe(2);
    expect(stepZoom(0.5, -1)).toBe(0.5);
  });

  it("reads saved zoom and full view defensively", () => {
    expect(loadZoom()).toBe(1);
    localStorage.setItem(ZOOM_KEY, "abc");
    expect(loadZoom()).toBe(1);
    localStorage.setItem(ZOOM_KEY, "7");
    expect(loadZoom()).toBe(2);
    saveZoom(1);
    expect(localStorage.getItem(ZOOM_KEY)).toBeNull();
    expect(loadExpanded()).toBe(false);
    saveExpanded(true);
    expect(loadExpanded()).toBe(true);
    saveExpanded(false);
    expect(localStorage.getItem(EXPANDED_KEY)).toBeNull();
  });

  it("maps site launches onto the Choose Game launch like the Join link does", () => {
    expect(launchCall({ placeId: 1, jobId: " job ", privateCode: "", followUserId: null, launchData: "" })).toEqual({
      placeId: 1,
      jobId: "job",
      extras: { launchData: undefined, joinVip: undefined, linkCode: undefined, followUserId: undefined },
    });
    expect(launchCall({ placeId: 1, jobId: "job", privateCode: "CODE", followUserId: null, launchData: "x" })).toEqual({
      placeId: 1,
      jobId: "",
      extras: { launchData: "x", joinVip: true, linkCode: "CODE", followUserId: undefined },
    });
    expect(launchCall({ placeId: 0, jobId: "job", privateCode: "", followUserId: 7, launchData: "" }).jobId).toBe("");
  });

  it("treats only a bare place as a plain Play; server, private, follow and launch data join directly", () => {
    const base = { placeId: 5, jobId: "", privateCode: "", followUserId: null, launchData: "" };
    expect(isPlainPlay(base)).toBe(true);
    expect(isPlainPlay({ ...base, jobId: " " })).toBe(true);
    expect(isPlainPlay({ ...base, jobId: "job" })).toBe(false);
    expect(isPlainPlay({ ...base, privateCode: "CODE" })).toBe(false);
    expect(isPlainPlay({ ...base, followUserId: 7 })).toBe(false);
    expect(isPlainPlay({ ...base, launchData: "x" })).toBe(false);
    expect(isPlainPlay({ ...base, placeId: 0 })).toBe(false);
  });

  it("has a sentence for every refusal and block, and none for page updates", () => {
    for (const reason of ["studio", "noGame", "unreadable", "shareLink"] as const) {
      expect(noticeNote({ kind: "refused", userId: 1, reason })?.text).toBeTruthy();
    }
    for (const what of ["download", "link", "logout", "password"] as const) {
      expect(noticeNote({ kind: "blocked", userId: 1, what })?.text).toBeTruthy();
    }
    expect(noticeNote({ kind: "external", userId: 1, host: "x.com" })?.text).toContain("x.com");
    expect(noticeNote({ kind: "page", userId: 1, address: "a", loading: true })).toBeNull();
  });
});

describe("Choose Game › Friends hover card links", () => {
  const FRIEND = {
    userId: 7001,
    name: "friendo",
    displayName: "Friendo",
    presenceType: 2,
    lastLocation: "Natural Disaster Survival",
    placeId: 555,
    rootPlaceId: 189707,
    gameId: "job-a",
  };

  async function openFriendCard() {
    setInvokeHandler((cmd) => {
      if (cmd === "get_presence") return [];
      if (cmd === "get_online_friends_for_accounts") return [{ userId: 1001, friends: [FRIEND], error: null }];
      if (cmd === "batched_get_avatar_headshots") return [];
      if (cmd === "get_user_profile_card")
        return { userId: 7001, created: null, friends: 1, followers: 2, following: 3 };
      return undefined;
    });
    const store = setStore({ accounts: [ALPHA, BRAVO], selectedIds: new Set([1001]), selectedAccounts: [ALPHA] });
    render(<ChooseGameScreen />);
    await userEvent.click(screen.getByRole("button", { name: "Friends" }));
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    return { store, card: await screen.findByTestId("friend-hover-7001") };
  }

  it("clicking the person opens their roblox.com profile in the Webview tab", async () => {
    const { card } = await openFriendCard();
    await userEvent.click(within(card).getByRole("button", { name: "Open Friendo's profile" }));

    expect(screen.getByRole("button", { name: /^Webview$/ })).toHaveAttribute("aria-current", "page");
    await waitFor(() =>
      expect(calls("roblox_web_go")).toEqual([{ url: "https://www.roblox.com/users/7001/profile" }])
    );
    expect(calls("roblox_web_open")[0].userId).toBe(1001);
  });

  it("clicking the game opens its page in the Servers tab", async () => {
    const { store, card } = await openFriendCard();
    await userEvent.click(within(card).getByRole("button", { name: "Open Natural Disaster Survival" }));

    expect(store.setPlaceId).toHaveBeenCalledWith("189707");
    expect(screen.getByRole("button", { name: "Servers" })).toHaveAttribute("aria-current", "page");
    expect(calls("roblox_web_go")).toHaveLength(0);
  });
});
