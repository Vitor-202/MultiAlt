/**
 * B04 contract: Settings › Versions (`VersionsTab`). The default-version
 * picker, the INI keys of each switch and number (section `[Versions]`), when
 * the installed list is re-read, and the credits. See
 * docs/gpl-rewrite/specs/B04-versions-windows-optimization.md, §10.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { VersionsTab } from "../../settings/VersionsTab";
import { useSettings } from "../../../hooks/useSettings";
import { setStore } from "../../../test-utils/renderWithStore";
import { emitTauriEvent, invokeMock, resetTauriMocks, setInvokeHandler } from "../../../test-utils/tauriMocks";

const INSTALLED = [
  { channel: "LIVE", versionHash: "version-aaaaaaaabbbbbbbb", displayVersion: "0.700.1", userLabel: null, installPath: "C:/a" },
  { channel: "zcanary", versionHash: "version-ccccccccdddddddd", displayVersion: null, userLabel: null, installPath: "C:/b" },
  { channel: "LIVE", versionHash: "version-eeeeeeeeffffffff", displayVersion: "0.699.0", userLabel: "Pinned", installPath: "C:/c" },
];

let stored: Record<string, Record<string, string>> = {};

function Harness() {
  const s = useSettings();
  useEffect(() => {
    void s.load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (!s.loaded) return <div>Loading settings...</div>;
  return <VersionsTab s={s} />;
}

const calls = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd);

async function expectSaved(section: string, key: string, value: string) {
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("update_setting", { section, key, value }));
}

function renderTab(initial: Record<string, Record<string, string>> = {}) {
  stored = initial;
  const store = setStore({});
  render(<Harness />);
  return store;
}

beforeEach(() => {
  resetTauriMocks();
  stored = {};
  setInvokeHandler((cmd) => {
    if (cmd === "get_all_settings") return stored;
    if (cmd === "versions_list_installed") return INSTALLED;
    return undefined;
  });
});

afterEach(cleanup);

describe("VersionsTab contract — default version", () => {
  // 20/11/2026 (E2E B04, de propósito): com o número da versão, o hash curto
  // fica junto como texto secundário ("LIVE · 0.700.1 (aaaaaaaa)"); sem número,
  // só o hash, como antes.
  it("offers the official install first, then each installed version by nickname or channel · version (hash)", async () => {
    renderTab();
    const picker = await screen.findByRole("button", { name: "Default" });
    expect(picker).toHaveTextContent("Roblox official install");
    await userEvent.click(picker);
    for (const label of ["Roblox official install", "LIVE · 0.700.1 (aaaaaaaa)", "zcanary · cccccccc", "Pinned"]) {
      expect(await screen.findByRole("button", { name: label })).toBeInTheDocument();
    }
  });

  it("writes through versions_set_default (null for the official install)", async () => {
    renderTab({ Versions: { DefaultVersion: "LIVE:version-aaaaaaaabbbbbbbb" } });
    const picker = await screen.findByRole("button", { name: "Default" });
    await waitFor(() => expect(picker).toHaveTextContent("LIVE · 0.700.1 (aaaaaaaa)"));
    await userEvent.click(picker);
    await userEvent.click(await screen.findByRole("button", { name: "Pinned" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("versions_set_default", { versionId: "LIVE:version-eeeeeeeeffffffff" })
    );
    await userEvent.click(screen.getByRole("button", { name: "Default" }));
    await userEvent.click(await screen.findByRole("button", { name: "Roblox official install" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("versions_set_default", { versionId: null }));
    expect(calls("update_setting").filter((c) => (c[1] as { key: string }).key === "DefaultVersion")).toHaveLength(0);
  });

  it("Manage opens the Versions dialog", async () => {
    const store = renderTab();
    await userEvent.click(await screen.findByRole("button", { name: "Manage installed versions" }));
    expect(store.setVersionsDialogOpen).toHaveBeenCalledWith(true);
  });

  it("re-reads the installed list on a finished install and when the window comes back", async () => {
    renderTab();
    await waitFor(() => expect(calls("versions_list_installed")).toHaveLength(1));
    await act(async () => {
      emitTauriEvent("version-install-progress", { stage: "installing" });
    });
    expect(calls("versions_list_installed")).toHaveLength(1);
    await act(async () => {
      emitTauriEvent("version-install-progress", { stage: "ready" });
    });
    await waitFor(() => expect(calls("versions_list_installed")).toHaveLength(2));
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await waitFor(() => expect(calls("versions_list_installed")).toHaveLength(3));
  });
});

describe("VersionsTab contract — [Versions] keys", () => {
  it("Max parallel downloads writes MaxParallelDownloads, 1..8, default 4", async () => {
    renderTab();
    const input = await screen.findByLabelText("Max parallel downloads");
    expect(input).toHaveValue("4");
    fireEvent.change(input, { target: { value: "50" } });
    await expectSaved("Versions", "MaxParallelDownloads", "8");
    fireEvent.change(input, { target: { value: "0" } });
    await expectSaved("Versions", "MaxParallelDownloads", "1");
  });

  // D1 (16/11/2026): "Show pre-release channels" e "Always use direct exe
  // launch for managed versions" saíram da tela — nada no backend os lia.
  it("has no switch for the keys the backend never reads", async () => {
    renderTab();
    await screen.findByRole("switch", { name: "Open outdated versions without asking" });
    expect(screen.queryByRole("switch", { name: "Show pre-release channels" })).not.toBeInTheDocument();
    expect(
      screen.queryByRole("switch", { name: "Always use direct exe launch for managed versions" })
    ).not.toBeInTheDocument();
  });

  it.each([
    ["Allow launching on an already open version", "AllowLaunchOnOpenVersion", false],
    ["Open outdated versions without asking", "AllowOutdated", false],
  ])("%s writes Versions.%s (default %s)", async (label, key, on) => {
    renderTab();
    const sw = await screen.findByRole("switch", { name: label });
    expect(sw).toHaveAttribute("aria-checked", String(on));
    await userEvent.click(sw);
    await expectSaved("Versions", key, String(!on));
  });

  // Os números e datas vêm do Roblox; nenhuma lista de terceiros é citada.
  it("says where the version list comes from and shows no credits or links", async () => {
    renderTab();
    expect(await screen.findByText(/Version numbers and dates from Roblox/)).toBeInTheDocument();
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    expect(screen.queryByText("Credits")).not.toBeInTheDocument();
  });
});
