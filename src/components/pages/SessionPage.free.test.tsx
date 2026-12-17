import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// A build grátis: o teto de memória e o controle de CPU (cartões da página
// Session e chips da lista "Em jogo") são grátis desde 05/12/2026 (foram PRO de
// 13/11 a 05/12) e aparecem sem selo.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));
vi.mock("../../upgrade/upgradeDialogState", () => ({ openUpgradeDialog: vi.fn() }));

import { SessionPage } from "./SessionPage";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { makeAccount, makePlatformCapabilities, renderWithStore } from "../../test-utils/renderWithStore";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";

// Quem já tinha limites gravados na época do PRO: voltam a valer como estavam.
const ACCOUNTS = [
  makeAccount({ UserID: 10, Username: "alpha", Fields: { MemoryLimit: "1536", CpuPriority: "low", CpuCapCores: "0.5" } }),
  makeAccount({ UserID: 20, Username: "bravo" }),
];

function renderFree() {
  return renderWithStore(<SessionPage active onLeave={vi.fn()} />, {
    accounts: ACCOUNTS,
    launchQueue: null,
    launchedByProgram: new Set([10, 20]),
    platformCapabilities: makePlatformCapabilities({ supportsMemoryTrim: true }),
    // A lista "In game" de sempre (modo Simplificada); os cartões moram na aba Session settings.
    settings: { Session: { View: "simplified" }, Optimization: { MemoryLimit: "2048", CloseOverMemoryLimit: "true", CpuPriority: "high" } },
    clientMemory: new Map([[10, { memoryMb: 2500, limitMb: 1536, over: true, trimmedAtMs: 1 }]]),
  });
}

beforeEach(() => {
  sessionStorage.clear();
  resetTauriMocks();
  resetPromptMocks();
  vi.mocked(openUpgradeDialog).mockClear();
  setInvokeMap({});
});
afterEach(cleanup);

describe("Session page in the free build — memory limit (free since 05/12/2026)", () => {
  it("shows the real Memory limit card, with no PRO badge", async () => {
    renderFree();
    await userEvent.click(screen.getByRole("tab", { name: "Session settings" }));
    const summary = within(screen.getByRole("complementary", { name: "Session settings" }));
    expect(summary.queryByTestId("session-memory-limit-locked")).toBeNull();
    expect(summary.queryByTestId("pro-locked-row-memory_limit")).toBeNull();
    expect(summary.getByRole("combobox", { name: "Memory limit for every client" })).toBeInTheDocument();
    expect(summary.getByRole("switch", { name: "Close a client that stays over its limit" })).toBeChecked();
    expect(openUpgradeDialog).not.toHaveBeenCalled();
  });

  it("shows the memory chip on the In game rows and in the selection bar", async () => {
    renderFree();
    expect(within(screen.getByTestId("session-running-10")).getByTestId("memory-chip")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select alpha" }));
    const bar = await screen.findByTestId("session-bulk-bar");
    expect(within(bar).getByRole("button", { name: /Memory limit for/ })).toBeInTheDocument();
  });
});

describe("Session page in the free build — CPU control (free since 05/12/2026)", () => {
  it("shows the real CPU control card, with no PRO badge", async () => {
    renderFree();
    await userEvent.click(screen.getByRole("tab", { name: "Session settings" }));
    const summary = within(screen.getByRole("complementary", { name: "Session settings" }));
    expect(summary.queryByTestId("session-cpu-control-locked")).toBeNull();
    const card = summary.getByTestId("session-cpu-control");
    expect(within(card).queryByTestId("pro-badge")).toBeNull();
    expect(summary.getByRole("combobox", { name: "CPU priority for every client" })).toBeInTheDocument();
  });

  it("shows the CPU chip on the In game rows and in the selection bar", async () => {
    renderFree();
    expect(within(screen.getByTestId("session-running-10")).getByTestId("cpu-chip")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select alpha" }));
    const bar = await screen.findByTestId("session-bulk-bar");
    expect(within(bar).getByRole("button", { name: /CPU for/ })).toBeInTheDocument();
  });
});

describe("Session page — views and the settings tab (06/12/2026, front A)", () => {
  function renderView(view?: string) {
    return renderWithStore(<SessionPage active onLeave={vi.fn()} />, {
      accounts: ACCOUNTS,
      launchQueue: null,
      launchedByProgram: new Set([10, 20]),
      platformCapabilities: makePlatformCapabilities({ supportsMemoryTrim: true }),
      settings: view ? { Session: { View: view } } : {},
    });
  }
  beforeEach(() => sessionStorage.clear());

  it("opens on the detailed preview by default on Windows", () => {
    renderView();
    expect(screen.getByTestId("session-view-switch")).toHaveAttribute("data-view", "detailed");
    expect(screen.getByTestId("session-preview-grid")).toHaveAttribute("data-view", "detailed");
  });

  it("remembers the chosen view in Session.View", async () => {
    const { store } = renderView();
    await userEvent.click(screen.getByTestId("session-view-compact"));
    expect(store.updateSetting).toHaveBeenCalledWith("Session", "View", "compact");
  });

  it("simplified shows today's lists", () => {
    renderView("simplified");
    expect(screen.queryByTestId("session-preview-grid")).toBeNull();
    expect(screen.getByTestId("session-running-10")).toBeInTheDocument();
  });

  it("preview modes keep the joining queue but not the In game list", () => {
    renderView("compact");
    expect(screen.getByTestId("session-preview-grid")).toHaveAttribute("data-view", "compact");
    expect(screen.getByTestId("session-panel")).toBeInTheDocument();
    expect(screen.queryByTestId("session-in-game")).toBeNull();
  });

  it("the show-minimized switch sits by the view tabs, off by default, and saves Session.LiveMinimized", async () => {
    const { store } = renderView();
    const toggle = screen.getByRole("switch", { name: "Show minimized accounts" });
    expect(toggle).not.toBeChecked();
    expect(screen.getByTestId("session-view-switch").parentElement).toContainElement(toggle);
    expect(toggle).toHaveAccessibleDescription(/heavier/i);
    await userEvent.click(toggle);
    expect(store.updateSetting).toHaveBeenCalledWith("Session", "LiveMinimized", "true");
  });

  it("the show-minimized switch is checked when the setting is on, and has no PRO lock", () => {
    renderWithStore(<SessionPage active onLeave={vi.fn()} />, {
      accounts: ACCOUNTS,
      launchQueue: null,
      launchedByProgram: new Set([10, 20]),
      platformCapabilities: makePlatformCapabilities({ supportsMemoryTrim: true }),
      settings: { Session: { LiveMinimized: "true" } },
    });
    const toggle = screen.getByRole("switch", { name: "Show minimized accounts" });
    expect(toggle).toBeChecked();
    expect(toggle).not.toHaveAttribute("aria-disabled");
  });

  it("the show-minimized switch only appears in the preview views", () => {
    renderView("simplified");
    expect(screen.queryByRole("switch", { name: "Show minimized accounts" })).toBeNull();
  });

  it("the settings tab sits right after Drop report", () => {
    renderView();
    const tabs = screen.getAllByRole("tab").map((tab) => tab.textContent?.trim());
    expect(tabs[tabs.length - 1]).toBe("Session settings");
    expect(tabs[tabs.length - 2]).toMatch(/^Drop report/);
  });

  it("the settings tab holds reconnect, memory, CPU, recordings and performance", async () => {
    renderView();
    await userEvent.click(screen.getByRole("tab", { name: "Session settings" }));
    const tab = within(screen.getByRole("complementary", { name: "Session settings" }));
    expect(tab.getByRole("switch", { name: "Reconnect accounts that drop" })).toBeInTheDocument();
    expect(tab.getByRole("combobox", { name: "Memory limit for every client" })).toBeInTheDocument();
    expect(tab.getByTestId("session-cpu-control")).toBeInTheDocument();
    expect(tab.getByTestId("session-recordings-locked")).toBeInTheDocument();
    expect(tab.getByTestId("session-performance")).toBeInTheDocument();
  });

  it("recordings is locked with the PRO badge in the free build", async () => {
    renderView();
    await userEvent.click(screen.getByRole("tab", { name: "Session settings" }));
    const card = screen.getByTestId("session-recordings-locked");
    expect(card.querySelector('[data-pro-label="recordings"]')).not.toBeNull();
    expect(card.querySelector('[data-pro-feature="recordings"]')).not.toBeNull();
  });
});
