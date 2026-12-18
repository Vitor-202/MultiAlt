import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// A build grátis: a otimização de um clique é grátis desde 05/12/2026 (foi PRO
// de 14/11 a 05/12), com a prévia de cada mudança antes de gravar. O "Find my
// maximum", a eficiência extrema e as FastFlags de desempenho, desde 07/12/2026.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));
vi.mock("../../upgrade/upgradeDialogState", () => ({ openUpgradeDialog: vi.fn() }));

import { EasySetupPage, resetEasySetupPageStateForTests } from "./EasySetupPage";
import { SessionPage } from "./SessionPage";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { makeAccount, renderWithStore } from "../../test-utils/renderWithStore";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";
import type { Account } from "../../types";
import { EASY_SETUP_UNDO_KEY } from "../../utils/easySetupUndo";

const SAMPLE_PC = {
  cpuName: "Intel(R) Core(TM) i7-7700 CPU @ 3.60GHz",
  logicalThreads: 8,
  ramTotalMb: 16384,
  ramFreeMb: 12000,
  commitLimitMb: 32768,
  gpuName: "NVIDIA GeForce GTX 1660 SUPER",
  vramMb: 6144,
};

function renderFree() {
  const list: Account[] = Array.from({ length: 13 }, (_, i) => makeAccount({ UserID: 100 + i, Username: `alt${i + 1}` }));
  const settings: Record<string, Record<string, string>> = { General: { ClientWindowWidth: "1280" }, Optimization: {} };
  const updateSetting = vi.fn(async (section: string, key: string, value: string) => {
    settings[section] = { ...(settings[section] ?? {}), [key]: value };
  });
  const result = renderWithStore(<EasySetupPage active onLeave={vi.fn()} analyzeMs={0} />, {
    accounts: list,
    settings,
    updateSetting,
  });
  return { ...result, settings, updateSetting };
}

async function analyze() {
  await screen.findByText("Intel Core i7-7700");
  await userEvent.click(screen.getByTestId("easy-setup-analyze"));
  return screen.findByTestId("easy-setup-result");
}

beforeEach(() => {
  resetTauriMocks();
  resetEasySetupPageStateForTests();
  resetPromptMocks();
  localStorage.clear();
  vi.mocked(openUpgradeDialog).mockClear();
  setInvokeMap({ get_pc_specs: SAMPLE_PC });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("Easy setup in the free build", () => {
  it("diagnoses the PC with the memory limit counted, like the PRO", async () => {
    renderFree();
    const result = await analyze();
    // O teto de memória é grátis desde 05/12/2026: com ele as 13 cabem, como na
    // PRO (sem ele eram ~9).
    expect(within(result).getByRole("heading", { name: "This PC runs 13 accounts like this" })).toBeInTheDocument();
    // Por conta e para o grupo, dizendo quantas.
    const usage = within(result).getByTestId("easy-setup-usage");
    expect(within(usage).getByText("All 13 accounts")).toBeInTheDocument();
    expect(within(usage).getByText(/Measured in one game/)).toBeInTheDocument();
  });

  it("applies the plan in one click with no licence, after a preview of every change", async () => {
    const { updateSetting, store } = renderFree();
    const result = await analyze();
    expect(within(result).queryByTestId("easy-setup-pro-locked")).toBeNull();
    expect(within(result).queryByTestId("easy-setup-blurred-value")).toBeNull();
    const oneClick = within(result).getByTestId("easy-setup-one-click");
    // Só a linha das janelas fora de uso (`background_windows`, PRO) leva o selo.
    expect(within(oneClick).getAllByTestId("pro-badge").map((b) => b.getAttribute("data-pro-feature"))).toEqual(["background_windows"]);
    expect(within(oneClick).getByText("Memory limit per window")).toBeInTheDocument();

    // Cancel: nada muda.
    await userEvent.click(within(oneClick).getByTestId("easy-setup-apply"));
    const dialog = await screen.findByTestId("confirm-changes-dialog");
    const width = within(dialog).getByText("Window width").closest("li") as HTMLElement;
    expect(within(width).getByTestId("confirm-changes-before")).toHaveTextContent("1280");
    expect(within(width).getByTestId("confirm-changes-after")).not.toHaveTextContent("1280");
    await userEvent.click(within(dialog).getByTestId("confirm-changes-cancel"));
    await waitFor(() => expect(screen.queryByTestId("confirm-changes-dialog")).toBeNull());
    expect(updateSetting).not.toHaveBeenCalled();
    expect(store.updateAccount).not.toHaveBeenCalled();
    expect(openUpgradeDialog).not.toHaveBeenCalled();

    // Apply: grava o que a prévia mostrou, sem licença nenhuma.
    await userEvent.click(within(oneClick).getByTestId("easy-setup-apply"));
    await userEvent.click(within(await screen.findByTestId("confirm-changes-dialog")).getByTestId("confirm-changes-apply"));
    await waitFor(() => expect(updateSetting).toHaveBeenCalledWith("General", "ClientWindowWidth", expect.any(String)));
    expect(updateSetting.mock.calls.some((c) => c[1] === "MemoryLimit")).toBe(true);
    expect(openUpgradeDialog).not.toHaveBeenCalled();
    expect(await screen.findByTestId("easy-setup-undo-inline")).toHaveTextContent(/Applied/);
  });

  // Auditoria de 05/12/2026: "liberar memória das janelas fora de uso" (`FollowFocus`) é do
  // `background_windows`, que continua PRO. A grátis mostra a linha travada com o selo e nunca a grava.
  it("shows the background-windows row locked with the PRO badge and never writes FollowFocus", async () => {
    const { updateSetting } = renderFree();
    const result = await analyze();
    const oneClick = within(result).getByTestId("easy-setup-one-click");
    const row = oneClick.querySelector('[data-change="freeBackground"]') as HTMLElement;
    expect(row).not.toBeNull();
    expect(within(row).getByTestId("pro-badge")).toHaveAttribute("data-pro-feature", "background_windows");
    await userEvent.click(within(oneClick).getByTestId("easy-setup-apply"));
    const dialog = await screen.findByTestId("confirm-changes-dialog");
    expect(within(dialog).queryByText(/FollowFocus|Free memory from the windows/)).toBeNull();
    await userEvent.click(within(dialog).getByTestId("confirm-changes-apply"));
    await waitFor(() => expect(updateSetting).toHaveBeenCalled());
    expect(updateSetting.mock.calls.some((c) => c[1] === "FollowFocus")).toBe(false);
  });

  it("shows the Undo for what an older version applied, keeping it stored", async () => {
    const saved = JSON.stringify({
      appliedAt: Date.now(),
      settings: [{ section: "General", key: "ClientWindowWidth", previous: "1280", applied: "800" }],
      fields: [],
    });
    localStorage.setItem(EASY_SETUP_UNDO_KEY, saved);
    renderFree();
    await analyze();
    expect(screen.getByTestId("easy-setup-undo-top")).toBeInTheDocument();
    expect(localStorage.getItem(EASY_SETUP_UNDO_KEY)).toBe(saved);
  });

  it("the Session page header links to Easy setup", async () => {
    const { store } = renderWithStore(<SessionPage active onLeave={vi.fn()} />, {
      accounts: [],
      launchQueue: null,
      launchedByProgram: new Set(),
    });
    await userEvent.click(screen.getByTestId("session-easy-setup-link"));
    expect(store.setActivePage).toHaveBeenCalledWith("easySetup");
  });
});

describe("Easy setup in the free build: Find my maximum, Extreme efficiency and the extras are free (07/12/2026)", () => {
  it("Find my maximum works with no badge and no licence", async () => {
    renderFree();
    await screen.findByText("Intel Core i7-7700");
    const findMax = screen.getByTestId("easy-setup-find-max");
    expect(within(findMax).queryByTestId("pro-badge")).toBeNull();
    await userEvent.click(findMax);
    expect(openUpgradeDialog).not.toHaveBeenCalled();
    expect(findMax).toHaveAttribute("aria-pressed", "true");
    await userEvent.click(screen.getByTestId("easy-setup-analyze"));
    const result = await screen.findByTestId("easy-setup-result");
    expect(within(result).getByTestId("easy-setup-max-verdict")).toHaveTextContent(/This PC runs/);
  });

  it("Extreme efficiency can be picked with no badge, plans 1 FPS and applies with no licence", async () => {
    const { updateSetting } = renderFree();
    await screen.findByText("Intel Core i7-7700");
    const extreme = screen.getByRole("radio", { name: /Extreme efficiency/ });
    expect(within(extreme).queryByTestId("pro-badge")).toBeNull();
    await userEvent.click(extreme);
    expect(openUpgradeDialog).not.toHaveBeenCalled();
    expect(extreme).toHaveAttribute("aria-checked", "true");
    // As setas passam por ela também (Balanced → Quality on my main → Extreme).
    await userEvent.click(screen.getByRole("radio", { name: /Balanced/ }));
    screen.getByRole("radio", { name: /Balanced/ }).focus();
    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
    expect(screen.getByRole("radio", { name: /Extreme efficiency/ })).toHaveAttribute("aria-checked", "true");
    await userEvent.click(screen.getByTestId("easy-setup-analyze"));
    const result = await screen.findByTestId("easy-setup-result");
    expect(within(result).getByTestId("easy-setup-extreme-warning")).toBeInTheDocument();
    const oneClick = await screen.findByTestId("easy-setup-one-click");
    await userEvent.click(within(oneClick).getByTestId("easy-setup-apply"));
    await userEvent.click(within(await screen.findByTestId("confirm-changes-dialog")).getByTestId("confirm-changes-apply"));
    await waitFor(() => expect(updateSetting).toHaveBeenCalledWith("General", "MaxFPSValue", "1"));
    expect(updateSetting).toHaveBeenCalledWith("Optimization", "CpuPriority", "low");
    expect(openUpgradeDialog).not.toHaveBeenCalled();
    // As janelas em segundo plano continuam PRO: nada de FollowFocus.
    expect(updateSetting.mock.calls.some((c) => c[1] === "FollowFocus")).toBe(false);
  });

  it("the performance FastFlags option is a plain checkbox and writes the FastFlags", async () => {
    const { updateSetting } = renderFree();
    await screen.findByText("Intel Core i7-7700");
    expect(screen.queryByTestId("easy-setup-fastflags-locked")).toBeNull();
    const box = screen.getByRole("checkbox", { name: /Also apply performance FastFlags/ });
    await userEvent.click(box);
    expect(openUpgradeDialog).not.toHaveBeenCalled();
    await userEvent.click(screen.getByTestId("easy-setup-analyze"));
    const oneClick = await screen.findByTestId("easy-setup-one-click");
    expect(within(oneClick).getAllByText(/^FastFlag:/).length).toBeGreaterThan(0);
    await userEvent.click(within(oneClick).getByTestId("easy-setup-apply"));
    await userEvent.click(within(await screen.findByTestId("confirm-changes-dialog")).getByTestId("confirm-changes-apply"));
    await waitFor(() => expect(updateSetting).toHaveBeenCalledWith("Optimization", "NormalEnableFastFlags", "true"));
  });

  it("in number mode the checklist has no Find my maximum step and the result no maximum verdict", async () => {
    const list: Account[] = Array.from({ length: 13 }, (_, i) => makeAccount({ UserID: 100 + i, Username: `alt${i + 1}` }));
    renderWithStore(<EasySetupPage active onLeave={vi.fn()} analyzeMs={300} />, { accounts: list, settings: { General: {}, Optimization: {} } });
    await screen.findByText("Intel Core i7-7700");
    await userEvent.click(screen.getByTestId("easy-setup-analyze"));
    const items = within(screen.getByTestId("easy-setup-thinking"))
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    expect(items).toEqual([
      "Checking free memory",
      "Checking video memory",
      "Checking the processor",
      "Reading the page file",
      "Picking window size and frame rate",
      "Fitting memory limits",
      "Building your plan",
    ]);
    const result = await screen.findByTestId("easy-setup-result");
    expect(within(result).queryByTestId("easy-setup-max-verdict")).toBeNull();
    expect(within(result).queryByTestId("easy-setup-extreme-warning")).toBeNull();
  });

  it("Most accounts at a high count warns about the low frame rate here too", async () => {
    // 5 FPS só quando abre mais contas: a CPU é o limite (16/11/2026).
    setInvokeMap({ get_pc_specs: { ...SAMPLE_PC, logicalThreads: 4, ramTotalMb: 65536, ramFreeMb: 60000, commitLimitMb: 131072, vramMb: 12288 } });
    renderFree();
    await screen.findByText("Intel Core i7-7700");
    await userEvent.click(screen.getByRole("radio", { name: /Most accounts/ }));
    const input = screen.getByLabelText("How many accounts at the same time?");
    await userEvent.clear(input);
    await userEvent.type(input, "25");
    await userEvent.click(screen.getByTestId("easy-setup-analyze"));
    const result = await screen.findByTestId("easy-setup-result");
    expect(within(result).getByTestId("easy-setup-low-fps")).toHaveTextContent("At 5 FPS");
  });
});

describe("Easy setup page (free) — ignoring the reserve limit", () => {
  it("is a plain checkbox with no badge (free since 07/12/2026)", async () => {
    renderFree();
    await screen.findByText("Intel Core i7-7700");
    expect(screen.queryByTestId("easy-setup-ignore-reserve-locked")).toBeNull();
    const box = screen.getByRole("checkbox", { name: /Ignore the reserve limit/ });
    expect(within(box.closest("label")!).queryByTestId("pro-badge")).toBeNull();
    await userEvent.click(box);
    expect(box).toBeChecked();
    expect(openUpgradeDialog).not.toHaveBeenCalled();
  });
});
