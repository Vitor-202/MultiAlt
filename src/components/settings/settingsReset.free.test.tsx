import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("@tauri-apps/api/window", async () => (await import("../../test-utils/tauriMocks")).tauriWindowMock());
vi.mock("@tauri-apps/api/webview", async () => (await import("../../test-utils/tauriMocks")).tauriWebviewMock());
// Build grátis: o botão existe e funciona; o que é só do PRO fica de fora.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));
const autostart = vi.hoisted(() => ({ enable: vi.fn(async () => {}), disable: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/plugin-autostart", () => autostart);

import { SettingsPage } from "../pages/SettingsPage";
import { setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import i18n from "../../i18n";


describe("Settings › Reset to default in the free build", () => {
  beforeEach(async () => {
    resetTauriMocks();
    await i18n.changeLanguage("en");
    setStore({});
    setInvokeHandler((cmd) => {
      switch (cmd) {
        case "get_all_settings":
          return { General: { AccountJoinDelay: "30" } };
        case "reset_settings_to_default":
          return { changed: ["General.AccountJoinDelay"], restartNeeded: false };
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

  it("is there, enabled, and resets the free options while saying PRO ones are kept", async () => {
    render(<SettingsPage active onLeave={() => {}} />);
    const button = await screen.findByRole("button", { name: "Reset to default" });
    await waitFor(() => expect(button).toBeEnabled());
    await userEvent.click(button);
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText("PRO options")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Reset to default" }));
    await waitFor(() =>
      expect(invokeMock.mock.calls.some(([cmd]) => cmd === "reset_settings_to_default")).toBe(true)
    );
  });
});
