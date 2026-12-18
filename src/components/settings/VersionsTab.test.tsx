import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

import { VersionsTab } from "./VersionsTab";
import { useSettings } from "../../hooks/useSettings";
import { emitTauriEvent, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";

const installed = [
  { channel: "LIVE", versionHash: "version-oldoldoldold0001", installPath: "C:\v1", displayVersion: "0.711.0", userLabel: null },
  { channel: "LIVE", versionHash: "version-newnewnewnew0002", installPath: "C:\v2", displayVersion: "0.712.1", userLabel: null },
];

function Harness() {
  const s = useSettings();
  useEffect(() => {
    void s.load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (!s.loaded) return <div>Loading settings...</div>;
  return <VersionsTab s={s} />;
}

function backend(check: () => unknown) {
  setInvokeHandler((cmd) => {
    if (cmd === "get_all_settings") return {};
    if (cmd === "versions_list_installed") return installed;
    if (cmd === "versions_check_outdated") return check();
    return undefined;
  });
}

beforeEach(resetTauriMocks);
afterEach(cleanup);

/**
 * Pedido do dono (02/11/2026): um botão para ver se as versões instaladas
 * ficaram para trás do Roblox, sem esperar o launch perguntar.
 */
describe("Settings › Versions › Check for updates", () => {
  it("marks each installed version as outdated or up to date", async () => {
    backend(() => [
      { versionId: "LIVE:version-oldoldoldold0001", current: "version-newnewnewnew0002", outdated: true },
      { versionId: "LIVE:version-newnewnewnew0002", current: "version-newnewnewnew0002", outdated: false },
    ]);
    render(<Harness />);
    await userEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    expect(await screen.findByText(/Outdated\. The current build is/)).toBeInTheDocument();
    expect(screen.getByText("Up to date")).toBeInTheDocument();
  });

  it("says so when Roblox can't be reached, without calling anything outdated", async () => {
    backend(() => {
      throw new Error("offline");
    });
    render(<Harness />);
    await userEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    expect(await screen.findByText(/Couldn't reach Roblox/)).toBeInTheDocument();
    expect(screen.queryByText(/Outdated/)).not.toBeInTheDocument();
  });

  it("shows 'Couldn't check' for a version whose build lookup had no answer", async () => {
    backend(() => [
      { versionId: "LIVE:version-oldoldoldold0001", current: null, outdated: null },
      { versionId: "LIVE:version-newnewnewnew0002", current: null, outdated: null },
    ]);
    render(<Harness />);
    await userEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    expect((await screen.findAllByText("Couldn't check")).length).toBe(2);
  });
});

/**
 * E2E do B04 (20/11/2026): desinstalar a versão padrão pelo diálogo deixava o
 * seletor "Default" mostrando a versão que já não existia (o backend já tinha
 * limpado `DefaultVersion`), até trocar de página. O backend avisa
 * `versions-changed` quando muda o catálogo ou o padrão, e a tela relê os dois.
 */
describe("Settings › Versions follows changes made elsewhere", () => {
  it("drops an uninstalled default from the picker when the backend announces versions-changed", async () => {
    let settings: Record<string, Record<string, string>> = {
      Versions: { DefaultVersion: "LIVE:version-oldoldoldold0001" },
    };
    let list = installed;
    setInvokeHandler((cmd) => {
      if (cmd === "get_all_settings") return settings;
      if (cmd === "versions_list_installed") return list;
      return undefined;
    });
    render(<Harness />);
    const picker = await screen.findByRole("button", { name: "Default" });
    await waitFor(() => expect(picker).toHaveTextContent("0.711.0"));

    // O diálogo desinstalou a versão: o backend tirou do catálogo e do padrão.
    settings = { Versions: { DefaultVersion: "" } };
    list = installed.slice(1);
    await act(async () => {
      emitTauriEvent("versions-changed", null);
    });

    await waitFor(() => expect(picker).toHaveTextContent("Roblox official install"));
    await userEvent.click(picker);
    expect(screen.queryByRole("button", { name: /0\.711\.0/ })).not.toBeInTheDocument();
  });
});

/**
 * Versão mantida de propósito: aparece marcada, com a pasta para copiar e um botão para desfazer. O atalho
 * "Your executor" saiu na 3.3.0 (16/12/2026).
 */
describe("Settings › Versions › versions kept on purpose", () => {
  function keptBackend(list: unknown[], calls: Array<[string, unknown]>) {
    setInvokeHandler((cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === "get_all_settings") return {};
      if (cmd === "versions_list_installed") return list;
      if (cmd === "versions_install") {
        const a = args as { channel: string; versionHash: string };
        return { channel: a.channel, versionHash: a.versionHash, installPath: "C:/MultiAlt/Versions/x", displayVersion: null, userLabel: null };
      }
      return undefined;
    });
  }

  it("shows a kept version with its folder and undoes it", async () => {
    const calls: Array<[string, unknown]> = [];
    keptBackend([{ ...installed[0], installPath: "C:/MultiAlt/Versions/legacy", userLabel: "Legacy", keepOutdated: true }, installed[1]], calls);
    render(<Harness />);
    expect(await screen.findByText("Legacy: kept on purpose")).toBeInTheDocument();
    expect(screen.getAllByTestId("kept-version")).toHaveLength(1);
    expect(screen.getByTitle("C:/MultiAlt/Versions/legacy")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Stop keeping" }));
    await waitFor(() =>
      expect(calls).toContainEqual(["versions_set_keep_outdated", { versionId: "LIVE:version-oldoldoldold0001", keep: false }])
    );
  });

  it("no longer has the shortcut that installed a version for a third-party program", async () => {
    keptBackend(installed, []);
    render(<Harness />);
    expect(await screen.findByText("Installed versions")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Version or folder" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use this version" })).not.toBeInTheDocument();
  });
});
