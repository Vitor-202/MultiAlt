import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());

import { UnsavedAccountsNotice } from "./UnsavedAccountsNotice";
import { renderWithStore } from "../../test-utils/renderWithStore";
import type { UnsavedAccount } from "../../types";

afterEach(cleanup);

const lost = (overrides: Partial<UnsavedAccount> = {}): UnsavedAccount => ({
  username: "NovaConta",
  password: "Typed123",
  userId: 77,
  reason: "Refusing to write the account file: the account file was restored from a backup.",
  rescueFile: "C:\\dados\\AccountData.unsaved-accounts.txt",
  rescueError: null,
  ...overrides,
});

/**
 * F-08 (fiscalização v3): a conta nasceu no Roblox e não entrou na lista. Conta
 * criada pelo app não tem e-mail; a senha que some não volta. O aviso é a cópia
 * na tela (a outra é o arquivo de resgate), então ele tem de mostrar usuário e
 * senha, deixar copiar e dizer onde está o arquivo.
 */
describe("UnsavedAccountsNotice", () => {
  it("draws nothing when every created account was saved", () => {
    renderWithStore(<UnsavedAccountsNotice />, { unsavedAccounts: [] });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows the username, the password, the rescue file and the reason", () => {
    renderWithStore(<UnsavedAccountsNotice />, { unsavedAccounts: [lost()] });
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent("NovaConta");
    expect(notice).toHaveTextContent("Typed123");
    expect(notice).toHaveTextContent("C:\\dados\\AccountData.unsaved-accounts.txt");
    expect(notice).toHaveTextContent(/restored from a backup/);
    expect(notice).toHaveTextContent(/Import with cookies/);
  });

  it("says the screen is the only copy when the rescue file could not be written", () => {
    renderWithStore(<UnsavedAccountsNotice />, {
      unsavedAccounts: [lost({ rescueFile: null, rescueError: "access denied" })],
    });
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent(/only copy of the password/);
    expect(notice).toHaveTextContent("access denied");
    expect(notice).toHaveTextContent("Typed123");
  });

  it("says a possible account may exist and how to try it", () => {
    renderWithStore(<UnsavedAccountsNotice />, {
      unsavedAccounts: [lost({ possible: true, userId: null, rescueFile: null, rescueError: "access denied" })],
    });
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent(/may exist on Roblox/);
    expect(notice).toHaveTextContent(/Import with user:pass/);
    expect(notice).toHaveTextContent("Typed123");
  });

  it("does not call a possible account created, nor send it to the cookie import", () => {
    renderWithStore(<UnsavedAccountsNotice />, {
      unsavedAccounts: [lost({ possible: true, userId: null })],
    });
    const notice = screen.getByRole("alert");
    expect(notice).not.toHaveTextContent(/were created on Roblox/);
    expect(notice).not.toHaveTextContent(/Import with cookies/);
    expect(notice).toHaveTextContent(/may or may not exist/);
  });

  it("uses a neutral header when only some of the accounts are possible ones", () => {
    renderWithStore(<UnsavedAccountsNotice />, {
      unsavedAccounts: [lost({ possible: true, userId: null }), lost()],
    });
    const notice = screen.getByRole("alert");
    expect(notice).not.toHaveTextContent(/were created on Roblox/);
    expect(notice).toHaveTextContent(/Import with cookies/);
    expect(notice).toHaveTextContent(/Import with user:pass/);
  });

  it("says nothing about a possible account for an account that was created", () => {
    renderWithStore(<UnsavedAccountsNotice />, { unsavedAccounts: [lost()] });
    expect(screen.getByRole("alert")).not.toHaveTextContent(/may exist on Roblox/);
  });

  it("copies username and password of each account", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const { store } = renderWithStore(<UnsavedAccountsNotice />, {
      unsavedAccounts: [lost(), lost({ username: "Outra", password: "Other456" })],
    });
    fireEvent.click(screen.getAllByRole("button", { name: /Copy/ })[1]);
    expect(writeText).toHaveBeenCalledWith("Outra\tOther456");
    await waitFor(() => expect(store.addToast).toHaveBeenCalled());
  });

  it("closes only when the person says so", () => {
    const { store } = renderWithStore(<UnsavedAccountsNotice />, { unsavedAccounts: [lost()] });
    fireEvent.click(screen.getByRole("button", { name: "I copied them" }));
    expect(store.dismissUnsavedAccounts).toHaveBeenCalled();
  });
});
