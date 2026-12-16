/**
 * Decisões da reescrita B03 na tela Settings › Isolation
 * (docs/gpl-rewrite/specs/B03-isolation.md, "Decisões (17/11/2026)"). Todo
 * comando é dublê: nada chega ao backend.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

import { IsolationTab } from "./IsolationTab";
import { useSettings } from "../../hooks/useSettings";
import { setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";

let stored: Record<string, Record<string, string>> = {};

function Harness() {
  const s = useSettings();
  useEffect(() => {
    void s.load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (!s.loaded) return <div>Loading settings...</div>;
  return <IsolationTab s={s} />;
}

function renderTab(initial: Record<string, Record<string, string>> = {}) {
  stored = initial;
  setStore({});
  render(<Harness />);
}

const calls = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd);

beforeEach(() => {
  resetTauriMocks();
  setInvokeHandler((cmd) => {
    if (cmd === "get_all_settings") return stored;
    if (cmd === "isolation_dry_run") return { paths: [], registryKeys: [] };
    if (cmd === "isolation_list_adapters") return [];
    return undefined;
  });
});

afterEach(cleanup);

describe("IsolationTab — D1: a saved Light/Medium mode stays as it is", () => {
  it.each([
    ["Light", "Your saved mode is Light"],
    ["medium", "Your saved mode is Medium"],
  ])("%s: no write on mount, the screen says which mode is saved", async (mode, note) => {
    renderTab({ Isolation: { Mode: mode } });
    expect(await screen.findByText(new RegExp(note))).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 400));
    expect(calls("update_setting")).toEqual([]);
  });

  it("previews the saved Light mode, not Full", async () => {
    renderTab({ Isolation: { Mode: "light" } });
    await userEvent.click(await screen.findByRole("button", { name: "Preview what gets wiped" }));
    await waitFor(() => expect(calls("isolation_dry_run").length).toBe(1));
    expect((calls("isolation_dry_run")[0][1] as { mode: string }).mode).toBe("Light");
  });

  it("picking Full replaces the saved mode", async () => {
    renderTab({ Isolation: { Mode: "Medium" } });
    await userEvent.click((await screen.findAllByRole("radio"))[1]);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "Isolation", key: "Mode", value: "Full" })
    );
    expect(screen.queryByText(/Your saved mode is/)).toBeNull();
  });

  it("an unknown saved mode shows as Off, like the backend reads it", async () => {
    renderTab({ Isolation: { Mode: "nuclear" } });
    const radios = await screen.findAllByRole("radio");
    expect(radios[0]).toHaveAttribute("aria-checked", "true");
    expect(radios[1]).toHaveAttribute("aria-checked", "false");
  });
});

describe("IsolationTab — D7, D13, D15", () => {
  it("D7: the Full option says it also clears Bloxstrap, Fishstrap and Voidstrap", async () => {
    renderTab();
    const full = (await screen.findAllByRole("radio"))[1];
    expect(full).toHaveTextContent(/Bloxstrap, Fishstrap and Voidstrap/);
  });

  it("D13: shows no third-party credits", async () => {
    renderTab();
    await userEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    expect(screen.queryByText("Credits")).toBeNull();
    expect(screen.queryByText(/inspired by/)).toBeNull();
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("D15: the MachineGuid rotation warns that other programs may notice", async () => {
    renderTab();
    expect(await screen.findByText(/may ask you to activate or sign in again/)).toBeInTheDocument();
  });
});
