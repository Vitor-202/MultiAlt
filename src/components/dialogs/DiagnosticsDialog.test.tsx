import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());

import { DiagnosticsDialog } from "./DiagnosticsDialog";
import { invokeMock, resetTauriMocks, setInvokeHandler, setInvokeMap } from "../../test-utils/tauriMocks";
import { taskPacing } from "../ui/useTaskPacing";

const RESULTS = [
  { id: "robloxInstall", status: "ok", reason: "found" },
  { id: "dataFolder", status: "ok", reason: "writable" },
  { id: "internet", status: "problem", reason: "unreachable" },
  { id: "stuckProcesses", status: "warn", reason: "stuck", count: 2 },
  { id: "multiRoblox", status: "ok", reason: "held" },
];

describe("DiagnosticsDialog", () => {
  beforeEach(() => resetTauriMocks());
  afterEach(() => cleanup());

  it("runs the check when it opens and shows one line per result with what to do", async () => {
    setInvokeMap({ run_launch_diagnostics: RESULTS });
    render(<DiagnosticsDialog open onClose={() => {}} />);

    const list = await screen.findByRole("list", { name: "Check results" });
    expect(list.querySelectorAll("li")).toHaveLength(RESULTS.length);
    expect(screen.getByText("Roblox can't be reached")).toBeInTheDocument();
    expect(screen.getByText(/Check your internet connection/)).toBeInTheDocument();
    expect(screen.getByText("2 Roblox process(es) running with no window")).toBeInTheDocument();
    expect(screen.getByText("Found a problem that stops launches.")).toBeInTheDocument();
  });

  it("only ever calls the read-only check, never a command that closes something", async () => {
    setInvokeMap({ run_launch_diagnostics: RESULTS });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    await screen.findByRole("list", { name: "Check results" });
    await userEvent.click(screen.getByRole("button", { name: /Check again/ }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledTimes(2));
    for (const call of invokeMock.mock.calls) {
      expect(call[0]).toBe("run_launch_diagnostics");
    }
  });

  /**
   * Checagem do navegador de login (26/10/2026): o relato do navegador que "não
   * fazia nada" ao criar contas era o Chrome do PC sendo usado.
   */
  it("checks the login browser with its own command and texts", async () => {
    setInvokeMap({
      run_browser_diagnostics: [
        { id: "browserBinary", status: "warn", reason: "systemFallback" },
        { id: "browserStart", status: "problem", reason: "didNotOpen" },
      ],
    });
    render(<DiagnosticsDialog kind="browser" open onClose={() => {}} />);
    expect(await screen.findByRole("dialog", { name: "Login browser check" })).toBeInTheDocument();
    expect(await screen.findByText("Using the Chrome, Edge or Brave installed on this PC")).toBeInTheDocument();
    expect(screen.getByText("The browser never answered MultiAlt")).toBeInTheDocument();
    expect(screen.getByText("Found a problem that stops the login browser.")).toBeInTheDocument();
    for (const call of invokeMock.mock.calls) {
      expect(call[0]).toBe("run_browser_diagnostics");
    }
  });

  it("says when nothing is wrong", async () => {
    setInvokeMap({ run_launch_diagnostics: [{ id: "internet", status: "ok", reason: "reachable" }] });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    expect(await screen.findByText("Nothing wrong found.")).toBeInTheDocument();
  });

  it("shows the error when the check itself fails", async () => {
    setInvokeHandler(() => {
      throw new Error("boom");
    });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    expect(await screen.findByText(/The check could not run/)).toBeInTheDocument();
  });

  it("closes with Escape and renders nothing when closed", async () => {
    setInvokeMap({ run_launch_diagnostics: [] });
    const onClose = vi.fn();
    const { rerender } = render(<DiagnosticsDialog open onClose={onClose} />);
    await userEvent.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalled();
    rerender(<DiagnosticsDialog open={false} onClose={onClose} />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });
});

describe("DiagnosticsDialog — the task list while it runs", () => {
  const original = { ...taskPacing };
  beforeEach(() => {
    resetTauriMocks();
    taskPacing.stepMs = 30;
  });
  afterEach(() => {
    Object.assign(taskPacing, original);
    cleanup();
  });

  it("ticks the real steps of the launch check in order, then shows the results", async () => {
    setInvokeMap({ run_launch_diagnostics: RESULTS });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    const progress = await screen.findByTestId("check-progress");
    expect(within(progress).getAllByRole("listitem").map((li) => li.textContent)).toEqual([
      "Looking for Roblox on this PC",
      "Checking the Roblox build chosen in Settings",
      "Testing MultiAlt's data folder",
      "Testing the Roblox builds folder",
      "Reaching Roblox over the internet",
      "Looking for stuck Roblox processes",
      "Looking for Roblox waiting in the tray",
      "Checking whether Roblox's installer is running",
      "Checking how the Roblox site opens games",
      "Looking for recent Roblox crashes",
      "Checking Multi Roblox",
      "Checking teleport protection",
    ]);
    // The results wait for the list to finish.
    expect(screen.queryByRole("list", { name: "Check results" })).toBeNull();
    await screen.findByRole("list", { name: "Check results" });
    expect(screen.queryByTestId("check-progress")).toBeNull();
  });

  it("marks the step whose check found a problem or a warning", async () => {
    setInvokeMap({ run_launch_diagnostics: RESULTS });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    const progress = await screen.findByTestId("check-progress");
    const item = (name: string) => within(progress).getByText(name).closest("li");
    await waitFor(() => expect(item("Looking for stuck Roblox processes")).toHaveAttribute("data-state", "warn"), { timeout: 3000 });
    expect(item("Reaching Roblox over the internet")).toHaveAttribute("data-state", "problem");
    expect(item("Looking for Roblox on this PC")).toHaveAttribute("data-state", "done");
  });

  it("uses the browser steps for the login browser check", async () => {
    setInvokeMap({ run_browser_diagnostics: [{ id: "browserStart", status: "problem", reason: "didNotOpen" }] });
    render(<DiagnosticsDialog kind="browser" open onClose={() => {}} />);
    const progress = await screen.findByTestId("check-progress");
    expect(within(progress).getByText("Opening a test window")).toBeInTheDocument();
    expect(within(progress).getByText("Loading the Roblox login page")).toBeInTheDocument();
    await screen.findByRole("list", { name: "Check results" });
  });

  it("stops the list on the running step when the check cannot run", async () => {
    // Passo longo: com o PC ocupado, o de 30 ms avançava a lista antes de o erro chegar à tela,
    // e o passo marcado era o segundo (29/11/2026). Aqui o erro tem que pegar o primeiro.
    taskPacing.stepMs = 60_000;
    setInvokeHandler(() => {
      throw "boom";
    });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    expect(await screen.findByText(/The check could not run: boom/)).toBeInTheDocument();
    const progress = screen.getByTestId("check-progress");
    expect(within(progress).getByText("Looking for Roblox on this PC").closest("li")).toHaveAttribute("data-state", "problem");
    expect(screen.queryByRole("list", { name: "Check results" })).toBeNull();
    expect(screen.getByRole("button", { name: /Check again/ })).toBeEnabled();
  });
  /**
   * Relato de 04/12/2026: o criador ficava em about:blank e a checagem só dizia
   * que a página do Roblox não carregava. Agora ela diz por quê e oferece o
   * Reparar (os mesmos passos da recuperação do criador).
   */
  it("says why the Roblox page did not load and offers Repair", async () => {
    setInvokeMap({
      run_browser_diagnostics: [{ id: "browserRoblox", status: "problem", reason: "rateLimited" }],
      repair_login_browser: [{ id: "browserRoblox", status: "ok", reason: "reachable" }],
    });
    render(<DiagnosticsDialog kind="browser" open onClose={() => {}} />);
    expect(await screen.findByText("Roblox is limiting this network")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Repair/ }));
    expect(await screen.findByText("The Roblox login page loads in the browser")).toBeInTheDocument();
    expect(invokeMock.mock.calls.map((call) => call[0])).toEqual(["run_browser_diagnostics", "repair_login_browser"]);
    expect(screen.queryByRole("button", { name: /Repair/ })).toBeNull();
  });

  it("explains a refused repair in the screen's language", async () => {
    setInvokeHandler((cmd) => {
      if (cmd === "run_browser_diagnostics") return [{ id: "browserRoblox", status: "problem", reason: "timeout" }];
      throw "repairRefusedSignup";
    });
    render(<DiagnosticsDialog kind="browser" open onClose={() => {}} />);
    expect(await screen.findByText("The Roblox login page never answered")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Repair/ }));
    expect(await screen.findByText(/An account creation is running/)).toBeInTheDocument();
  });

  it("never offers Repair in the launch check", async () => {
    setInvokeMap({ run_launch_diagnostics: RESULTS });
    render(<DiagnosticsDialog open onClose={() => {}} />);
    await screen.findByRole("list", { name: "Check results" });
    expect(screen.queryByRole("button", { name: /Repair/ })).toBeNull();
  });
});
