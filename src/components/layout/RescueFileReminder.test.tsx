import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());

import { RescueFileReminder } from "./RescueFileReminder";
import { invokeMock, resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";

beforeEach(resetTauriMocks);
afterEach(cleanup);

const RESCUE = "C:\dados\AccountData.unsaved-accounts.txt";

/**
 * F-08, acabamento (fiscalização v3, 13.3): o arquivo de resgate fica ao lado
 * dos dados, em texto puro. Na abertura seguinte o app lembra dele, com calma:
 * como importar e que depois é para apagar. Só o caminho; o conteúdo nunca.
 */
describe("RescueFileReminder", () => {
  it("draws nothing when there is no rescue file", async () => {
    setInvokeMap({ get_new_accounts_save_state: { rescueFile: null } });
    render(<RescueFileReminder />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("get_new_accounts_save_state"));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("reminds how to import the rescue file and to delete it afterwards", async () => {
    setInvokeMap({ get_new_accounts_save_state: { rescueFile: RESCUE } });
    render(<RescueFileReminder />);

    const notice = await screen.findByRole("status");
    expect(notice).toHaveTextContent(RESCUE);
    expect(notice).toHaveTextContent(/Add > Import Accounts > Import with cookies/);
    expect(notice).toHaveTextContent(/delete the file/);
    expect(notice).toHaveAttribute("data-tone", "info");
  });

  it("goes away when dismissed", async () => {
    setInvokeMap({ get_new_accounts_save_state: { rescueFile: RESCUE } });
    render(<RescueFileReminder />);

    fireEvent.click(await screen.findByRole("button", { name: "Dismiss" }));
    // Sob carga a faixa sai um instante depois: espera, não confere na hora.
    await waitFor(() => expect(screen.queryByRole("status")).not.toBeInTheDocument());
  });

  it("stays quiet when the state cannot be read", async () => {
    setInvokeMap({ get_new_accounts_save_state: () => Promise.reject(new Error("boom")) });
    render(<RescueFileReminder />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalled());
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });
});
