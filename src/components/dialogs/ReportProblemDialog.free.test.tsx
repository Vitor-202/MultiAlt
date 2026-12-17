import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// A build grátis: suporte não é PRO, o botão aparece e funciona igual.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));
vi.mock("../../upgrade/upgradeDialogState", () => ({ openUpgradeDialog: vi.fn() }));

import { SessionPage } from "../pages/SessionPage";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { makeAccount, makePlatformCapabilities, renderWithStore } from "../../test-utils/renderWithStore";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { invokeMock, resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";
import { reportProblemFixture } from "../../utils/reportProblem.fixture";

const ACCOUNTS = [makeAccount({ UserID: 10, Username: "alpha" }), makeAccount({ UserID: 20, Username: "bravo" })];
const SAVED = "C:/Users/someone/AppData/Local/Roblox Account Manager/logs/multialt-report-2026-11-15_14-05-07.txt";

let writeText: ReturnType<typeof vi.fn>;

function renderFree() {
  return renderWithStore(<SessionPage active onLeave={vi.fn()} />, {
    accounts: ACCOUNTS,
    launchQueue: null,
    launchedByProgram: new Set<number>(),
    platformCapabilities: makePlatformCapabilities(),
  });
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  vi.mocked(openUpgradeDialog).mockClear();
  writeText = vi.fn(async () => undefined);
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
  setInvokeMap({
    get_problem_report: reportProblemFixture(undefined, true),
    save_problem_report: SAVED,
  });
});
afterEach(cleanup);

describe("Report a problem in the free build", () => {
  it("the Session page has the button, unlocked and outside any blurred area", () => {
    renderFree();
    const button = screen.getByTestId("report-problem-button");
    expect(button).toBeEnabled();
    expect(button).toHaveAccessibleName("Report a problem");
    expect(button.closest("[inert]")).toBeNull();
    expect(button.closest("[aria-hidden='true']")).toBeNull();
    expect(within(button).queryByTestId(/pro-badge/)).toBeNull();
  });

  it("one click saves one file with everything, shows exactly that file and copies nothing", async () => {
    renderFree();
    await userEvent.click(screen.getByTestId("report-problem-button"));
    const dialog = await screen.findByTestId("report-problem-dialog");
    await waitFor(() =>
      expect(within(dialog).getByTestId("report-problem-status")).toHaveTextContent("Send this file in the MultiAlt Discord.")
    );

    const saves = invokeMock.mock.calls.filter(([cmd]) => cmd === "save_problem_report");
    expect(saves).toHaveLength(1);
    const file = (saves[0][1] as { text: string }).text;
    // O resumo em cima, o relatório completo embaixo, no mesmo arquivo.
    expect(file.startsWith("MultiAlt problem report - ")).toBe(true);
    expect(file).toContain("Auto-reconnect: default ON");
    expect(file).toContain("free build (standard), no PRO");
    expect(file).toContain("Not attempted: automatic reconnect was off for this account");
    expect(file).toContain("Roblox log around the drop (redacted):");
    expect(file).not.toContain("attach it");

    // A prévia é o arquivo, caractere por caractere (limpeza inclusa).
    const preview = within(dialog).getByTestId("report-problem-preview");
    expect(preview).toHaveValue(file);
    expect(preview).toHaveAttribute("readonly");
    expect(preview.className).toMatch(/font-mono/);
    expect(within(dialog).getByTestId("report-problem-file")).toHaveTextContent("multialt-report-2026-11-15_14-05-07.txt");

    // Nada vai para a área de transferência, e não há "copiar" para fazer.
    expect(writeText).not.toHaveBeenCalled();
    expect(within(dialog).queryByTestId("report-problem-copy")).toBeNull();
    // Nada de upgrade: não é função paga.
    expect(openUpgradeDialog).not.toHaveBeenCalled();

    await userEvent.click(within(dialog).getByTestId("report-problem-open-folder"));
    expect(invokeMock).toHaveBeenCalledWith("open_problem_report_folder", { path: SAVED });
    await userEvent.click(within(dialog).getByTestId("report-problem-open-discord"));
    expect(invokeMock.mock.calls.some(([cmd]) => cmd === "open_discord_invite")).toBe(true);
  });

  it("the preview leaves out saved account names and ids, exactly as the file does", async () => {
    const data = reportProblemFixture(undefined, true);
    data.drops[0].message = "alpha (10) was kicked";
    setInvokeMap({ get_problem_report: data, save_problem_report: SAVED });
    renderFree();
    await userEvent.click(screen.getByTestId("report-problem-button"));
    const dialog = await screen.findByTestId("report-problem-dialog");
    const preview = await within(dialog).findByTestId("report-problem-preview");
    const file = (invokeMock.mock.calls.find(([cmd]) => cmd === "save_problem_report")?.[1] as { text: string }).text;
    expect(preview).toHaveValue(file);
    expect(file).not.toMatch(/\balpha\b/);
  });

  it("when saving fails, it says why and offers copying the same text as plan B", async () => {
    setInvokeMap({
      get_problem_report: reportProblemFixture(undefined, true),
      save_problem_report: () => {
        throw "disk full";
      },
    });
    renderFree();
    await userEvent.click(screen.getByTestId("report-problem-button"));
    const dialog = await screen.findByTestId("report-problem-dialog");
    await waitFor(() =>
      expect(within(dialog).getByTestId("report-problem-save-error")).toHaveTextContent("Could not save the file: disk full")
    );
    expect(writeText).not.toHaveBeenCalled();
    expect(within(dialog).queryByTestId("report-problem-open-folder")).toBeNull();
    // Sem arquivo, a tela não fala de mandar o arquivo.
    expect(dialog).not.toHaveTextContent("you send the file yourself");
    expect(dialog).toHaveTextContent("you paste it yourself");
    const preview = within(dialog).getByTestId("report-problem-preview") as HTMLTextAreaElement;
    expect(preview.value.startsWith("MultiAlt problem report - ")).toBe(true);

    await userEvent.click(within(dialog).getByTestId("report-problem-copy"));
    expect(writeText).toHaveBeenCalledWith(preview.value);
    await waitFor(() => expect(within(dialog).getByTestId("report-problem-copy")).toHaveTextContent("Copied"));
  });

  it("the Drop report tab stays locked, but the button is still there", async () => {
    renderFree();
    await userEvent.click(screen.getByRole("tab", { name: /Drop report/ }));
    expect(screen.getByTestId("report-problem-button")).toBeEnabled();
  });
});

describe("Roblox logs in Report a problem", () => {
  const ZIP = "C:/Users/someone/AppData/Local/Roblox Account Manager/logs/multialt-roblox-logs-2026-11-29_01-02-03.zip";

  async function openDialog() {
    renderFree();
    await userEvent.click(screen.getByTestId("report-problem-button"));
    return within(await screen.findByTestId("report-problem-dialog")).getByTestId("roblox-logs-export");
  }

  it("saves the cleaned logs by default, names the file and opens its folder", async () => {
    setInvokeMap({
      get_problem_report: reportProblemFixture(undefined, true),
      save_problem_report: SAVED,
      export_roblox_logs: { path: ZIP, files: 4 },
    });
    const box = await openDialog();
    expect(within(box).getByTestId("roblox-logs-redact")).toBeChecked();
    await userEvent.click(within(box).getByTestId("roblox-logs-save"));
    await waitFor(() =>
      expect(within(box).getByTestId("roblox-logs-saved")).toHaveTextContent(
        "Saved 4 logs to multialt-roblox-logs-2026-11-29_01-02-03.zip. Attach that file in the MultiAlt Discord."
      )
    );
    expect(invokeMock.mock.calls.find(([cmd]) => cmd === "export_roblox_logs")?.[1]).toEqual({ redact: true });
    expect(within(box).queryByTestId("roblox-logs-raw-warning")).toBeNull();
    await userEvent.click(within(box).getByTestId("roblox-logs-open-folder"));
    expect(invokeMock.mock.calls.find(([cmd, args]) => cmd === "open_problem_report_folder" && (args as { path: string }).path === ZIP)).toBeTruthy();
  });

  it("with the cleaning off it asks for the raw logs and warns what the file has", async () => {
    setInvokeMap({
      get_problem_report: reportProblemFixture(undefined, true),
      save_problem_report: SAVED,
      export_roblox_logs: { path: ZIP, files: 1 },
    });
    const box = await openDialog();
    await userEvent.click(within(box).getByTestId("roblox-logs-redact"));
    await userEvent.click(within(box).getByTestId("roblox-logs-save"));
    await waitFor(() => expect(within(box).getByTestId("roblox-logs-raw-warning")).toBeInTheDocument());
    expect(invokeMock.mock.calls.find(([cmd]) => cmd === "export_roblox_logs")?.[1]).toEqual({ redact: false });
  });

  it("says why when there is nothing to save", async () => {
    setInvokeMap({
      get_problem_report: reportProblemFixture(undefined, true),
      save_problem_report: SAVED,
      export_roblox_logs: () => {
        throw "No Roblox log from the last 24 hours was found.";
      },
    });
    const box = await openDialog();
    await userEvent.click(within(box).getByTestId("roblox-logs-save"));
    await waitFor(() =>
      expect(within(box).getByTestId("roblox-logs-error")).toHaveTextContent(
        "Could not save the Roblox logs: No Roblox log from the last 24 hours was found."
      )
    );
    expect(within(box).getByTestId("roblox-logs-save")).toBeEnabled();
  });
});
