/**
 * Decisões do dono sobre a janela de atualização (spec B12, §15, 15/11/2026):
 * - D1: o Escape não fecha a janela enquanto baixa ou instala (como o X e o fundo);
 * - D2: "Skip this version" também esconde a faixa daquela versão;
 * - D11: velocidade abaixo de 1 KB/s com no máximo uma casa decimal.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

import { UpdateDialog } from "./UpdateDialog";
import { UpdateBanner } from "../layout/UpdateBanner";
import i18n, { DEFAULT_LANGUAGE } from "../../i18n/index";
import { setStore } from "../../test-utils/renderWithStore";
import { emitTauriEvent, listenMock, resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";

const INFO = {
  version: "0.1.7",
  currentVersion: "0.1.6",
  date: "",
  body: "",
  releaseChannel: "beta" as const,
  featureChannel: "standard" as const,
};

function hang() {
  return new Promise<void>(() => {});
}

beforeEach(async () => {
  await i18n.changeLanguage(DEFAULT_LANGUAGE);
  resetTauriMocks();
  localStorage.clear();
  vi.stubGlobal("fetch", vi.fn(async () => ({ ok: false, json: async () => ({}) }) as Response));
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("D1 — Escape while busy", () => {
  it("Escape closes the window while nothing is running", async () => {
    const store = setStore({ updateDialogOpen: true, updateInfo: INFO, setUpdateDialogOpen: vi.fn() });
    render(<UpdateDialog />);
    await userEvent.keyboard("{Escape}");
    expect(store.setUpdateDialogOpen).toHaveBeenCalledWith(false);
  });

  it("Escape does nothing while the update downloads", async () => {
    setInvokeMap({ download_selected_update: hang });
    const store = setStore({ updateDialogOpen: true, updateInfo: INFO, setUpdateDialogOpen: vi.fn() });
    render(<UpdateDialog />);
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    expect(screen.getByRole("button", { name: "Downloading update..." })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    expect(store.setUpdateDialogOpen).not.toHaveBeenCalled();
  });

  it("Escape does nothing while the update installs", async () => {
    setInvokeMap({ download_selected_update: undefined, install_selected_update: hang });
    const store = setStore({ updateDialogOpen: true, updateInfo: INFO, setUpdateDialogOpen: vi.fn() });
    render(<UpdateDialog />);
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    await userEvent.click(await screen.findByRole("button", { name: "Install and reopen" }));
    expect(screen.getByRole("status")).toHaveTextContent("Installing v0.1.7");
    await userEvent.keyboard("{Escape}");
    expect(store.setUpdateDialogOpen).not.toHaveBeenCalled();
  });
});

describe("D2 — skipping hides the banner", () => {
  it("Skip This Version removes the banner for that version", async () => {
    setStore({ updateDialogOpen: true, updateInfo: INFO, setUpdateDialogOpen: vi.fn() });
    render(
      <>
        <UpdateBanner />
        <UpdateDialog />
      </>
    );
    expect(screen.getByText("v0.1.7 available")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Skip this version" }));
    expect(screen.queryByText("v0.1.7 available")).toBeNull();
  });

  it("a version skipped earlier on the same channels shows no banner; another version does", () => {
    localStorage.setItem("skipped-update-version:beta:standard", "0.1.7");
    setStore({ updateInfo: INFO });
    const a = render(<UpdateBanner />);
    expect(a.container).toBeEmptyDOMElement();
    a.unmount();
    setStore({ updateInfo: { ...INFO, version: "0.1.8" } });
    render(<UpdateBanner />);
    expect(screen.getByText("v0.1.8 available")).toBeInTheDocument();
  });

  it("the skip is per channel pair", () => {
    localStorage.setItem("skipped-update-version:stable:standard", "0.1.7");
    setStore({ updateInfo: INFO });
    render(<UpdateBanner />);
    expect(screen.getByText("v0.1.7 available")).toBeInTheDocument();
  });
});

describe("D11 — slow speeds", () => {
  it("a speed under 1 KB/s shows at most one decimal", async () => {
    let clock = 1000;
    vi.spyOn(performance, "now").mockImplementation(() => clock);
    setInvokeMap({ download_selected_update: hang });
    setStore({ updateDialogOpen: true, updateInfo: INFO, setUpdateDialogOpen: vi.fn() });
    render(<UpdateDialog />);
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    await waitFor(() => expect(listenMock.mock.calls.some((c) => c[0] === "update-download-progress")).toBe(true));

    act(() => emitTauriEvent("update-download-progress", { downloaded: 0, total: null }));
    clock = 4000;
    act(() => emitTauriEvent("update-download-progress", { downloaded: 1537, total: null }));
    expect(await screen.findByText("512.3 B/s")).toBeInTheDocument();

    clock = 6000;
    act(() => emitTauriEvent("update-download-progress", { downloaded: 2137, total: null }));
    expect(await screen.findByText("300 B/s")).toBeInTheDocument();
  });
});
