import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// A build grátis: reconectar as contas que caem é grátis desde 05/12/2026 (foi
// PRO de 14/11 a 05/12, `auto_reconnect`), como o reinício do cliente que vaza
// memória. Toda opção funciona, sem selo.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));
vi.mock("../../upgrade/upgradeDialogState", () => ({ openUpgradeDialog: vi.fn() }));

import { ReconnectBulkChip, ReconnectChip } from "./ReconnectChip";
import { SessionPage } from "../pages/SessionPage";
import { KeepInGameTab } from "../settings/KeepInGameTab";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { useSettings } from "../../hooks/useSettings";
import { makeAccount, renderWithStore } from "../../test-utils/renderWithStore";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { invokeMock, resetTauriMocks, setInvokeHandler, setInvokeMap } from "../../test-utils/tauriMocks";
import { reconnectChoice } from "../../utils/autoReconnect";

let userAgent: { mockRestore: () => void } | null = null;

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  vi.mocked(openUpgradeDialog).mockClear();
  userAgent = vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
});
afterEach(() => {
  cleanup();
  userAgent?.mockRestore();
});

describe("Auto-reconnect in the free build (free since 05/12/2026)", () => {
  it("the chip of an account opens its menu and saves the choice, with no PRO badge", async () => {
    const onChange = vi.fn();
    render(<ReconnectChip name="alpha" choice={reconnectChoice({ AutoReconnect: "true" }, true)} onChange={onChange} />);
    const chip = screen.getByTestId("reconnect-chip");
    expect(screen.queryByTestId("reconnect-chip-locked")).toBeNull();
    expect(screen.queryByTestId("pro-badge")).toBeNull();
    await userEvent.click(chip);
    await userEvent.click(within(screen.getByRole("menu")).getByRole("menuitemradio", { name: "Off" }));
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(openUpgradeDialog).not.toHaveBeenCalled();
  });

  it("the batch chip works too", async () => {
    const onChange = vi.fn();
    render(<ReconnectBulkChip count={2} globalDefault onChange={onChange} />);
    expect(screen.queryByTestId("reconnect-bulk-chip-locked")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Auto-reconnect for 2 selected" }));
    await userEvent.click(within(screen.getByRole("menu")).getByRole("menuitemradio", { name: "On" }));
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(openUpgradeDialog).not.toHaveBeenCalled();
  });

  it("the Session page shows the working switch in the Keep accounts in game card", async () => {
    setInvokeMap({});
    const { store } = renderWithStore(<SessionPage active onLeave={vi.fn()} />, {
      accounts: [makeAccount({ UserID: 10, Username: "alpha" })],
      launchQueue: null,
      launchedByProgram: new Set([10]),
      settings: { General: { AutoReconnect: "true" } },
    });
    // O cartão mora na aba "Session settings" desde 06/12/2026.
    await userEvent.click(screen.getByRole("tab", { name: "Session settings" }));
    const rail = within(screen.getByRole("complementary", { name: "Session settings" }));
    expect(rail.queryByTestId("pro-locked-setting-auto_reconnect")).toBeNull();
    const toggle = rail.getByRole("switch", { name: "Reconnect accounts that drop" });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    await userEvent.click(toggle);
    expect(store.updateSetting).toHaveBeenCalledWith("General", "AutoReconnect", "false");
    expect(openUpgradeDialog).not.toHaveBeenCalled();
  });

  it("Settings › Keep in game shows every reconnect option and the memory-growth restart working", async () => {
    setInvokeHandler((cmd) =>
      cmd === "get_all_settings" ? { General: { AutoReconnect: "true", ReconnectSameServer: "false" } } : undefined
    );
    function Harness() {
      const s = useSettings();
      useEffect(() => {
        void s.load();
        // eslint-disable-next-line react-hooks/exhaustive-deps
      }, []);
      if (!s.loaded) return <div>Loading settings...</div>;
      return <KeepInGameTab s={s} />;
    }
    render(<Harness />);
    expect(await screen.findByRole("switch", { name: /Auto Rejoin/ })).not.toHaveAttribute("aria-disabled");
    expect(screen.queryByTestId("pro-locked-setting-auto-reconnect")).toBeNull();
    expect(screen.queryByTestId("pro-badge")).toBeNull();
    expect(screen.getByRole("button", { name: "Change it on the Session page" })).toBeInTheDocument();
    const same = screen.getByRole("switch", { name: /Reconnect to the same server/ });
    expect(same).toHaveAttribute("aria-checked", "false");
    const growth = screen.getByRole("switch", { name: /Restart a client whose memory keeps growing/ });
    await userEvent.click(growth);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", expect.objectContaining({ key: "MemoryGrowthRestart", value: "true" }))
    );
    expect(openUpgradeDialog).not.toHaveBeenCalled();
  });
});
