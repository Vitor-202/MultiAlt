/**
 * B03 contract: Settings › Isolation (`IsolationTab`). The two modes the
 * screen offers, the `[Isolation]` INI keys of each switch and the wipe preview
 * (`isolation_dry_run` payload). The MachineGuid/MAC change was removed in
 * 3.3.0; what the screen still shows of it is covered in
 * `settings/IsolationTab.test.tsx`. See docs/gpl-rewrite/specs/B03-isolation.md,
 * §10. Nothing here reaches the backend: every command is a mock.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { IsolationTab } from "../../settings/IsolationTab";
import { useSettings } from "../../../hooks/useSettings";
import { setStore } from "../../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../../test-utils/tauriMocks";

let stored: Record<string, Record<string, string>> = {};
let dryRun: (args: unknown) => unknown = () => ({ paths: [], registryKeys: [] });

function Harness() {
  const s = useSettings();
  useEffect(() => {
    void s.load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (!s.loaded) return <div>Loading settings...</div>;
  return <IsolationTab s={s} />;
}

const calls = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd);

async function expectSaved(section: string, key: string, value: string) {
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("update_setting", { section, key, value }));
}

function renderTab(initial: Record<string, Record<string, string>> = {}) {
  stored = initial;
  setStore({});
  render(<Harness />);
}

beforeEach(() => {
  resetTauriMocks();
  stored = {};
  dryRun = () => ({ paths: [], registryKeys: [] });
  setInvokeHandler((cmd, args) => {
    if (cmd === "get_all_settings") return stored;
    if (cmd === "isolation_dry_run") return dryRun(args);
    return undefined;
  });
});

afterEach(cleanup);

describe("IsolationTab contract — mode", () => {
  it("offers exactly Off and Full, Off selected by default", async () => {
    renderTab();
    const radios = await screen.findAllByRole("radio");
    expect(radios.map((r) => r.textContent)).toEqual([
      expect.stringContaining("Off"),
      expect.stringContaining("Full"),
    ]);
    expect(radios[0]).toHaveAttribute("aria-checked", "true");
    expect(radios[1]).toHaveAttribute("aria-checked", "false");
  });

  it("writes Isolation.Mode = Full / Off", async () => {
    renderTab();
    await userEvent.click((await screen.findAllByRole("radio"))[1]);
    await expectSaved("Isolation", "Mode", "Full");
    cleanup();
    resetTauriMocks();
    setInvokeHandler((cmd) => (cmd === "get_all_settings" ? stored : undefined));
    renderTab({ Isolation: { Mode: "Full" } });
    await userEvent.click((await screen.findAllByRole("radio"))[0]);
    await expectSaved("Isolation", "Mode", "Off");
  });

  // Spec D1, decidido em 17/11/2026: abrir a aba não grava nada. Antes, um
  // Light/Medium salvo virava Full (o modo que apaga as versões) sem clique.
  it.each(["Light", "medium"])("keeps a stored %s as it is on mount (spec D1)", async (mode) => {
    renderTab({ Isolation: { Mode: mode } });
    const radios = await screen.findAllByRole("radio");
    await new Promise((r) => setTimeout(r, 400));
    expect(calls("update_setting")).toEqual([]);
    expect(radios[0]).toHaveAttribute("aria-checked", "false");
    expect(radios[1]).toHaveAttribute("aria-checked", "false");
  });

  it("does not write anything on mount for Off or Full", async () => {
    for (const mode of ["Off", "Full"]) {
      cleanup();
      invokeMock.mockClear();
      renderTab({ Isolation: { Mode: mode } });
      await screen.findAllByRole("radio");
      await new Promise((r) => setTimeout(r, 50));
      expect(calls("update_setting")).toEqual([]);
    }
  });
});

describe("IsolationTab contract — switches", () => {
  it("keeps the preservation and Studio switches behind Advanced, with their defaults", async () => {
    renderTab();
    await screen.findAllByRole("radio");
    expect(screen.queryByRole("switch", { name: /Preserve fast flags/ })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Advanced" }));

    const fast = screen.getByRole("switch", { name: /Preserve fast flags/ });
    const basic = screen.getByRole("switch", { name: /Preserve basic settings/ });
    const studio = screen.getByRole("switch", { name: /Include Roblox Studio in Full wipe/ });
    expect(fast).toHaveAttribute("aria-checked", "true");
    expect(basic).toHaveAttribute("aria-checked", "true");
    expect(studio).toHaveAttribute("aria-checked", "false");
    expect(studio).toHaveAttribute("aria-disabled", "true");

    await userEvent.click(fast);
    await expectSaved("Isolation", "PreserveFastFlags", "false");
    await userEvent.click(basic);
    await expectSaved("Isolation", "PreserveBasicSettings", "false");
  });

  it("enables Include Studio only with Full and writes Isolation.IncludeStudio", async () => {
    renderTab({ Isolation: { Mode: "Full" } });
    await screen.findAllByRole("radio");
    await userEvent.click(screen.getByRole("button", { name: "Advanced" }));
    const studio = screen.getByRole("switch", { name: /Include Roblox Studio in Full wipe/ });
    expect(studio).not.toHaveAttribute("aria-disabled");
    await userEvent.click(studio);
    await expectSaved("Isolation", "IncludeStudio", "true");
  });
});

describe("IsolationTab contract — preview", () => {
  it("sends the four cleanup options to isolation_dry_run (mode Full/Off only) and lists the result", async () => {
    dryRun = () => ({ paths: ["C:\\Users\\me\\AppData\\Roaming\\Roblox\\logs"], registryKeys: ["HKCU\\Software\\ROBLOX Corporation"] });
    renderTab({
      Isolation: {
        Mode: "Full",
        IncludeStudio: "true",
        PreserveFastFlags: "false",
      },
    });
    await userEvent.click(await screen.findByRole("button", { name: "Preview what gets wiped" }));
    await waitFor(() => expect(calls("isolation_dry_run").length).toBe(1));
    expect(calls("isolation_dry_run")[0][1]).toEqual({
      mode: "Full",
      includeStudio: true,
      preserveFastFlags: false,
      preserveBasicSettings: true,
    });
    expect(await screen.findByText("C:\\Users\\me\\AppData\\Roaming\\Roblox\\logs")).toBeInTheDocument();
    expect(screen.getByText("HKCU\\Software\\ROBLOX Corporation")).toBeInTheDocument();
  });

  it("previews Off as Off, says when nothing would be removed, and shows an error in the list", async () => {
    renderTab();
    await userEvent.click(await screen.findByRole("button", { name: "Preview what gets wiped" }));
    await waitFor(() => expect(calls("isolation_dry_run").length).toBe(1));
    expect((calls("isolation_dry_run")[0][1] as { mode: string }).mode).toBe("Off");
    expect(await screen.findByText("Nothing would be removed")).toBeInTheDocument();

    dryRun = () => {
      throw "Available on Windows only";
    };
    await userEvent.click(screen.getByRole("button", { name: "Preview what gets wiped" }));
    expect(await screen.findByText("Available on Windows only")).toBeInTheDocument();
  });
});

describe("IsolationTab contract — commands", () => {
  it("never calls the save/status commands: the screen writes through the settings store", async () => {
    renderTab({ Isolation: { Mode: "Full" } });
    await screen.findAllByRole("radio");
    expect(calls("isolation_save")).toEqual([]);
    expect(calls("isolation_get_status")).toEqual([]);
  });
});
