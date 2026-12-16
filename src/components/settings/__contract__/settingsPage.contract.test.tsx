import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("@tauri-apps/api/window", async () => (await import("../../../test-utils/tauriMocks")).tauriWindowMock());
vi.mock("@tauri-apps/api/webview", async () => (await import("../../../test-utils/tauriMocks")).tauriWebviewMock());
const autostart = vi.hoisted(() => ({ enable: vi.fn(async () => {}), disable: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/plugin-autostart", () => autostart);

import { SettingsPage } from "../../pages/SettingsPage";
import { SETTINGS_TABS, TAB_ORDER, type TabId } from "../tabs";
import { setStore } from "../../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../../test-utils/tauriMocks";
import i18n from "../../../i18n";
import type { StoreValue } from "../../../store";

/**
 * B13 contract: the Settings page frame (docs/gpl-rewrite/specs/
 * B13-settings-theme.md, "Página Settings"): the sections, their order and
 * grouping, navigation, the request from other screens, loading, saving and
 * the App and Checks sections. The reset flow is covered by settingsReset.test.tsx.
 */

/** The full section table: id, label (translation key), Advanced group, build switch. */
// Itens 4, 5, 15 e 18 do lote de referência (design de 06/12/2026):
// a página abre na Home; Startup, Performance e Shortcuts são seções novas e a
// barra ganhou os grupos Play, You e App. Os ids antigos continuam valendo.
const SECTIONS: Array<{ id: TabId; label: string; advanced: boolean; shown: boolean; group?: string }> = [
  { id: "home", label: "Home", advanced: false, shown: true },
  { id: "startup", label: "Startup", advanced: false, shown: true, group: "play" },
  { id: "launch", label: "Launch", advanced: false, shown: true, group: "play" },
  { id: "keep-in-game", label: "Keep in game", advanced: false, shown: true, group: "play" },
  { id: "performance", label: "Performance", advanced: false, shown: true, group: "play" },
  { id: "accounts", label: "Accounts", advanced: false, shown: true, group: "you" },
  { id: "privacy", label: "Privacy & security", advanced: false, shown: true, group: "you" },
  { id: "shortcuts", label: "Shortcuts", advanced: false, shown: true, group: "you" },
  { id: "app", label: "App", advanced: false, shown: true, group: "app" },
  { id: "updates", label: "Updates", advanced: false, shown: true, group: "app" },
  { id: "backups", label: "Backups", advanced: false, shown: true, group: "app" },
  { id: "checks", label: "Checks and cleanup", advanced: false, shown: true, group: "app" },
  { id: "developer", label: "Developer", advanced: true, shown: true },
  { id: "webserver", label: "Web Server", advanced: true, shown: true },
  { id: "watcher", label: "Watcher", advanced: true, shown: true },
  { id: "isolation", label: "Isolation", advanced: true, shown: true },
  { id: "versions", label: "Versions", advanced: true, shown: true },
  { id: "optimization", label: "Optimization", advanced: true, shown: true },
];
const VISIBLE = SECTIONS.filter((s) => s.shown);

let stored: Record<string, Record<string, string>>;

function handler(cmd: string): unknown {
  switch (cmd) {
    case "get_all_settings":
      return stored;
    case "get_web_server_status":
      return { running: false, port: 0 };
    case "isolation_list_adapters":
    case "versions_list_installed":
    case "list_backups":
      return [];
    case "remembered_unlock_state":
      return { remembered: false, expiresAt: null };
    case "backups_info":
      return { dir: "C:/data", portable: false, totalBytes: 0, count: 0 };
    default:
      return undefined;
  }
}

function nav() {
  return screen.getByRole("navigation", { name: "Settings sections" });
}

function current(): HTMLElement {
  return within(nav()).getAllByRole("button").find((b) => b.getAttribute("aria-current") === "true")!;
}

function renderPage(overrides: Partial<StoreValue> = {}) {
  const store = setStore(overrides);
  const onLeave = vi.fn();
  const onSettingsChanged = vi.fn();
  const view = render(<SettingsPage active onLeave={onLeave} onSettingsChanged={onSettingsChanged} />);
  return { store, onLeave, onSettingsChanged, view };
}

beforeEach(async () => {
  resetTauriMocks();
  autostart.enable.mockClear();
  autostart.disable.mockClear();
  await i18n.changeLanguage("en");
  stored = { General: { MinimizeToTray: "false", Language: "en", MaxRecentGames: "8" } };
  setInvokeHandler((cmd) => handler(cmd));
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("tabs.tsx", () => {
  it("keeps the section table", () => {
    expect(
      SETTINGS_TABS.map((t) => ({ id: t.id, label: t.label, advanced: t.advanced === true, group: t.group }))
    ).toEqual(SECTIONS.map(({ id, label, advanced, group }) => ({ id, label, advanced, group })));
    expect(SETTINGS_TABS.map((t) => t.id)).toEqual(VISIBLE.map((s) => s.id));
    expect(TAB_ORDER).toEqual(VISIBLE.map((s) => s.id));
  });
});

describe("Settings page", () => {
  it("has the page frame, the reset action and the tour anchors", async () => {
    renderPage();
    expect(screen.getByRole("heading", { name: "Settings" })).toBeInTheDocument();
    expect(screen.getByText("Every change is saved right away")).toBeInTheDocument();
    const reset = screen.getByRole("button", { name: "Reset to default" });
    expect(reset).toHaveAttribute("title", "Put the options on this page back to their defaults");
    await waitFor(() => expect(reset).toBeEnabled());
    for (const tour of ["settings-page", "settings-sections", "settings-content", "settings-reset"]) {
      expect(document.querySelector(`[data-tour="${tour}"]`), tour).not.toBeNull();
    }
    for (const s of VISIBLE) {
      expect(document.querySelector(`[data-tour="settings-section-${s.id}"]`), s.id).not.toBeNull();
    }
  });

  it("lists the visible sections in order, with the technical ones under Advanced", () => {
    renderPage();
    const buttons = within(nav()).getAllByRole("button");
    expect(buttons.map((b) => b.getAttribute("aria-label"))).toEqual(VISIBLE.map((s) => s.label));
    expect(buttons.map((b) => b.getAttribute("title"))).toEqual(VISIBLE.map((s) => s.label));
    // One "Advanced" heading, right before the first technical section.
    const headings = within(nav()).getAllByText("Advanced");
    expect(headings).toHaveLength(1);
    const firstAdvanced = within(nav()).getByRole("button", { name: VISIBLE.find((s) => s.advanced)!.label });
    expect(firstAdvanced.closest("li")!.contains(headings[0])).toBe(true);
  });

  it("opens on Home and switches sections from the list", async () => {
    renderPage();
    expect(current()).toHaveAccessibleName("Home");
    expect(screen.getByRole("heading", { level: 2, name: "Home" })).toBeInTheDocument();

    await userEvent.click(within(nav()).getByRole("button", { name: "App" }));
    expect(current()).toHaveAccessibleName("App");
    expect(screen.getByRole("heading", { level: 2, name: "App" })).toBeInTheDocument();
  });

  it("keeps every section mounted and shows only the current one", async () => {
    renderPage();
    await screen.findByText("Language");
    for (const id of TAB_ORDER) {
      const pane = document.querySelector(`[data-settings-pane="${id}"]`) as HTMLElement;
      expect(pane, id).not.toBeNull();
      expect(pane.style.display, id).toBe(id === "home" ? "block" : "none");
    }
    await userEvent.click(within(nav()).getByRole("button", { name: "Checks and cleanup" }));
    expect((document.querySelector('[data-settings-pane="checks"]') as HTMLElement).style.display).toBe("block");
    expect((document.querySelector('[data-settings-pane="home"]') as HTMLElement).style.display).toBe("none");
  });

  it("shows a loading state until the settings arrive", async () => {
    let release: (v: unknown) => void = () => {};
    setInvokeHandler((cmd) => (cmd === "get_all_settings" ? new Promise((r) => (release = r)) : handler(cmd)));
    renderPage();
    expect(screen.getByRole("status")).toHaveTextContent("Loading settings...");
    expect(screen.getByRole("button", { name: "Reset to default" })).toBeDisabled();
    await act(async () => release(stored));
    await waitFor(() => expect(screen.queryByText("Loading settings...")).not.toBeInTheDocument());
  });

  it("reloads the settings each time it opens and tells the app when it closes", async () => {
    const { view, onSettingsChanged, onLeave } = renderPage();
    await waitFor(() => expect(invokeMock.mock.calls.some(([c]) => c === "get_all_settings")).toBe(true));
    const loads = () => invokeMock.mock.calls.filter(([c]) => c === "get_all_settings").length;
    const first = loads();

    view.rerender(<SettingsPage active={false} onLeave={onLeave} onSettingsChanged={onSettingsChanged} />);
    expect(onSettingsChanged).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("navigation", { name: "Settings sections" })).not.toBeInTheDocument();

    view.rerender(<SettingsPage active onLeave={onLeave} onSettingsChanged={onSettingsChanged} />);
    await waitFor(() => expect(loads()).toBeGreaterThan(first));
    expect(onSettingsChanged).toHaveBeenCalledTimes(1);
  });

  it("opens the section another screen asks for", async () => {
    const { view, onLeave } = renderPage({ settingsSectionRequest: { section: "accounts", seq: 1 } });
    await waitFor(() => expect(current()).toHaveAccessibleName("Accounts"));
    setStore({ settingsSectionRequest: { section: "keep-in-game", seq: 2 } });
    view.rerender(<SettingsPage active onLeave={onLeave} />);
    await waitFor(() => expect(current()).toHaveAccessibleName("Keep in game"));
  });

  it("Escape leaves the page", async () => {
    const { onLeave } = renderPage();
    await userEvent.keyboard("{Escape}");
    expect(onLeave).toHaveBeenCalledTimes(1);
  });

  it("saves a change through update_setting after a short pause and shows it is saving", async () => {
    // O "saving..." dura até o backend responder. Segurar a resposta torna o
    // teste determinístico: sob carga (vitest da exportação), a pausa e a
    // gravação podiam acabar antes de a asserção rodar.
    let release!: () => void;
    const held = new Promise<void>((r) => (release = r));
    setInvokeHandler(async (cmd) => {
      if (cmd === "update_setting") await held;
      return handler(cmd);
    });
    renderPage();
    // A bandeja mora em Startup desde 06/12/2026.
    await userEvent.click(within(nav()).getByRole("button", { name: "Startup" }));
    const pane = document.querySelector('[data-settings-pane="startup"]') as HTMLElement;
    await userEvent.click(within(pane).getByRole("switch", { name: "Minimize to the tray" }));
    expect(screen.getByRole("status")).toHaveTextContent("saving...");
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", {
        section: "General",
        key: "MinimizeToTray",
        value: "true",
      })
    );
    expect(screen.getByRole("status")).toHaveTextContent("saving...");
    release();
    await waitFor(() => expect(screen.queryByText("saving...")).not.toBeInTheDocument());
  });
});

describe("Settings › App", () => {
  async function openApp() {
    renderPage();
    await userEvent.click(within(nav()).getByRole("button", { name: "App" }));
    await screen.findByText("Language");
    return document.querySelector('[data-settings-pane="app"]') as HTMLElement;
  }

  // Abrir com o Windows e a bandeja foram para Startup (06/12/2026): no lugar fica o caminho até lá.
  it("groups the options under Window, Overlay, Recent games and servers and Help", async () => {
    const pane = await openApp();
    for (const text of ["Language", "Interface size", "Window", "Open with Windows and the tray", "Overlay", "Recent games and servers", "Recent games to keep", "Max Recent Servers", "Region Format", "Help", "First-Time Walkthrough"]) {
      expect(within(pane).getAllByText(text).length, text).toBeGreaterThan(0);
    }
  });

  it("Run on Windows Startup writes the key and turns the OS autostart on and off", async () => {
    renderPage();
    await userEvent.click(within(nav()).getByRole("button", { name: "Startup" }));
    const pane = document.querySelector('[data-settings-pane="startup"]') as HTMLElement;
    await within(pane).findByRole("switch", { name: "Open when Windows starts" });
    const toggle = within(pane).getByRole("switch", { name: "Open when Windows starts" });
    await userEvent.click(toggle);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "General", key: "StartOnPCStartup", value: "true" })
    );
    expect(autostart.enable).toHaveBeenCalled();
  });

  it("replays the walkthrough from Help", async () => {
    const { store } = renderPage();
    await userEvent.click(within(nav()).getByRole("button", { name: "App" }));
    const pane = document.querySelector('[data-settings-pane="app"]') as HTMLElement;
    await userEvent.click(await within(pane).findByRole("button", { name: "Open Walkthrough" }));
    expect(store.openFirstRunWalkthroughFromSettings).toHaveBeenCalled();
  });
});

describe("Settings › Checks", () => {
  it("opens the launch check and the login browser check", async () => {
    const { store } = renderPage();
    await userEvent.click(within(nav()).getByRole("button", { name: "Checks and cleanup" }));
    const pane = document.querySelector('[data-settings-pane="checks"]') as HTMLElement;
    expect(within(pane).getByText("Launch does nothing?")).toBeInTheDocument();
    expect(within(pane).getByText("Login browser does nothing?")).toBeInTheDocument();
    const [launch, browser] = within(pane).getAllByRole("button", { name: "Run check" });
    await userEvent.click(launch);
    expect(store.setDiagnosticsOpen).toHaveBeenCalledWith(true);
    await userEvent.click(browser);
    expect(store.setBrowserCheckOpen).toHaveBeenCalledWith(true);
  });
});
