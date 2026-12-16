import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { ExecutorVersion } from "./ExecutorVersion";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../../test-utils/tauriMocks";

/**
 * "My tool needs a specific version": a pessoa cola o hash (ou uma pasta que o tenha) e o app instala, põe como padrão
 * e mantém essa versão. Desde 14/12/2026 não há lista de terceiros: a tela só fala com o Roblox.
 */
function backend() {
  setInvokeHandler((cmd, args) => {
    if (cmd === "versions_install") {
      const { channel, versionHash } = args as { channel: string; versionHash: string };
      return { channel, versionHash, installPath: `C:/v/${versionHash}`, displayVersion: null, userLabel: "Executor" };
    }
    return undefined;
  });
}

beforeEach(() => {
  resetTauriMocks();
  backend();
});
afterEach(cleanup);

describe("ExecutorVersion — paste the version", () => {
  it("installs, sets as default and keeps the version that was pasted", async () => {
    render(<ExecutorVersion installed={[]} onChanged={() => {}} />);
    await userEvent.type(screen.getByRole("textbox", { name: "Version or folder" }), "C:/tools/version-2c6fd5e09aaf4cfa");
    await userEvent.click(screen.getByRole("button", { name: "Use this version" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith(
        "versions_install",
        expect.objectContaining({ channel: "LIVE", versionHash: "version-2c6fd5e09aaf4cfa", label: "Executor" })
      )
    );
    expect(invokeMock).toHaveBeenCalledWith("versions_set_default", { versionId: "LIVE:version-2c6fd5e09aaf4cfa" });
    expect(invokeMock).toHaveBeenCalledWith("versions_set_keep_outdated", {
      versionId: "LIVE:version-2c6fd5e09aaf4cfa",
      keep: true,
    });
    expect(await screen.findByText(/is now the default and is kept on purpose/)).toBeInTheDocument();
  });

  it("says what to paste when the text has no version", async () => {
    render(<ExecutorVersion installed={[]} onChanged={() => {}} />);
    await userEvent.type(screen.getByRole("textbox", { name: "Version or folder" }), "nothing useful");
    await userEvent.click(screen.getByRole("button", { name: "Use this version" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/Paste the version your tool needs/);
    expect(invokeMock).not.toHaveBeenCalledWith("versions_install", expect.anything());
  });

  it("never talks to a third-party list", async () => {
    render(<ExecutorVersion installed={[]} onChanged={() => {}} />);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(invokeMock.mock.calls.filter(([cmd]) => String(cmd).includes("executor_list"))).toHaveLength(0);
    expect(screen.queryByRole("button", { name: /tool list/i })).not.toBeInTheDocument();
  });
});
