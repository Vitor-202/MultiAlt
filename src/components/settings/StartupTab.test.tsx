import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("@tauri-apps/api/window", async () => (await import("../../test-utils/tauriMocks")).tauriWindowMock());
vi.mock("@tauri-apps/api/webview", async () => (await import("../../test-utils/tauriMocks")).tauriWebviewMock());
vi.mock("@tauri-apps/plugin-autostart", () => ({
  enable: vi.fn(async () => {}),
  disable: vi.fn(async () => {}),
}));

import { SettingsPage } from "../pages/SettingsPage";
import { setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import type { PlatformCapabilities } from "../../types";
import i18n from "../../i18n";

// Item 15 do lote de referência (06/12/2026): Settings › Startup.
// As linhas foram movidas (mesmo componente, mesma chave): cada uma aparece
// uma vez só na página inteira, e a busca acha onde ela mora agora.

beforeEach(async () => {
  resetTauriMocks();
  window.localStorage.clear();
  await i18n.changeLanguage("en");
  setStore({ platformCapabilities: { os: "windows" } as PlatformCapabilities });
  setInvokeHandler((cmd) => {
    switch (cmd) {
      case "get_all_settings":
        return {};
      case "get_web_server_status":
        return { running: false, port: 0 };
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
  });
});

afterEach(cleanup);

async function openPage() {
  render(<SettingsPage active onLeave={() => {}} />);
  await screen.findByRole("navigation", { name: "Settings sections" });
  await waitFor(() => expect(document.querySelector('[data-settings-pane="startup"] .set-row')).not.toBeNull());
}

function startupPane(): HTMLElement {
  return document.querySelector('[data-settings-pane="startup"]') as HTMLElement;
}

describe("Settings › Startup", { timeout: 30_000 }, () => {
  it("startup_has_the_four_groups_in_order", async () => {
    await openPage();
    const ids = Array.from(startupPane().querySelectorAll<HTMLElement>("[data-settings-group]")).map(
      (g) => g.dataset.settingsGroup
    );
    expect(ids).toEqual(["startup-on-start", "startup-recovery", "startup-shutdown", "startup-roblox-client"]);
  });

  it.each([
    ["Open when Windows starts", "StartOnPCStartup"],
    ["Minimize to the tray", "MinimizeToTray"],
    ["Restore Roblox settings when no game is open", "RestoreRobloxSettingsOnExit"],
  ])("each_moved_key_is_edited_from_exactly_one_section: %s", async (label, key) => {
    await openPage();
    const switches = screen.getAllByRole("switch", { name: label, hidden: true });
    expect(switches).toHaveLength(1);
    expect(startupPane()).toContainElement(switches[0]);
    await userEvent.click(within(screen.getByRole("navigation", { name: "Settings sections" })).getByRole("button", { name: "Startup" }));
    await userEvent.click(switches[0]);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "General", key, value: "true" })
    );
  });

  it("search_finds_restore_roblox_settings_under_startup", async () => {
    await openPage();
    await userEvent.type(screen.getByRole("combobox"), "restore roblox settings");
    const list = await screen.findByRole("listbox", { name: "Search results" });
    const option = within(list).getAllByRole("option")[0];
    expect(option).toHaveTextContent("Restore Roblox settings when no game is open");
    expect(option).toHaveTextContent("Startup");
  });

  it("the old places point to Startup", async () => {
    await openPage();
    const app = document.querySelector('[data-settings-pane="app"]') as HTMLElement;
    expect(within(app).getByText("Open with Windows and the tray")).toBeInTheDocument();
    const optimization = document.querySelector('[data-settings-pane="performance"]') as HTMLElement;
    expect(within(optimization).getByText("Restoring Roblox settings")).toBeInTheDocument();
  });
});
