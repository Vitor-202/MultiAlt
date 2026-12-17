import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// Build grátis: gravar vale, o relatório e o plano com os números medidos são PRO.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));
vi.mock("../../upgrade/upgradeDialogState", () => ({ openUpgradeDialog: vi.fn() }));

import { EasySetupPage, resetEasySetupPageStateForTests } from "../pages/EasySetupPage";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { makeAccount, renderWithStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";

const SAMPLE_PC = {
  cpuName: "Intel(R) Core(TM) i7-7700 CPU @ 3.60GHz",
  logicalThreads: 8,
  ramTotalMb: 16384,
  ramFreeMb: 12000,
  commitLimitMb: 32768,
  gpuName: "NVIDIA GeForce GTX 1660 SUPER",
  vramMb: 6144,
};

const SUMMARY = { enabled: true, samples: 1440, windowHours: 12, hours: 6, configs: 2, games: 1, firstAt: 0, lastAt: 18000 };

function renderFree() {
  const list = Array.from({ length: 8 }, (_, i) => makeAccount({ UserID: 100 + i, Username: `alt${i + 1}` }));
  return renderWithStore(<EasySetupPage active onLeave={vi.fn()} analyzeMs={0} />, {
    accounts: list,
    settings: { General: {}, Optimization: {} },
    updateSetting: vi.fn(async () => {}),
  });
}

beforeEach(() => {
  resetTauriMocks();
  resetEasySetupPageStateForTests();
  localStorage.clear();
  vi.mocked(openUpgradeDialog).mockClear();
  setInvokeMap({ get_pc_specs: SAMPLE_PC, get_usage_summary: SUMMARY });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("Easy setup › Usage report in the free build", () => {
  it("shows the tab locked with the PRO badge and how much is already stored", async () => {
    renderFree();
    const tab = screen.getByRole("tab", { name: /Usage report/ });
    expect(within(tab).getByTestId("pro-badge")).toHaveAttribute("data-pro-feature", "usage_report");
    await userEvent.click(tab);
    const locked = await screen.findByTestId("usage-report-locked");
    expect(locked).toHaveAttribute("data-pro-locked", "usage_report");
    expect(await within(locked).findByText("12 h recorded, ready for PRO.")).toBeInTheDocument();
    await userEvent.click(within(locked).getByTestId("usage-report-upgrade"));
    expect(openUpgradeDialog).toHaveBeenLastCalledWith("usage_report");
    expect(screen.queryByTestId("usage-report-pro")).toBeNull();
  });

  it("with nothing recorded, says where to turn recording on", async () => {
    setInvokeMap({ get_pc_specs: SAMPLE_PC, get_usage_summary: { ...SUMMARY, enabled: false, samples: 0, windowHours: 0 } });
    renderFree();
    await userEvent.click(screen.getByRole("tab", { name: /Usage report/ }));
    expect(await screen.findByTestId("usage-report-stored")).toHaveTextContent("Settings › Privacy & security");
  });

  it("never reads the report data, and the planner stays the built-in one", async () => {
    renderFree();
    await screen.findByText("Intel Core i7-7700");
    await userEvent.click(screen.getByTestId("easy-setup-analyze"));
    const result = await screen.findByTestId("easy-setup-result");
    expect(within(result).queryByTestId("easy-setup-measured-basis")).toBeNull();
    await userEvent.click(screen.getByRole("tab", { name: /Usage report/ }));
    await screen.findByTestId("usage-report-locked");
    expect(invokeMock).not.toHaveBeenCalledWith("get_usage_data");
    expect(invokeMock).not.toHaveBeenCalledWith("get_usage_data", expect.anything());
  });
});
