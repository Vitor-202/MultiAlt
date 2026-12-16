import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
// A build grátis: "Create Accounts" leva ao upgrade.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));

import { AddAccountDialog } from "./AddAccountDialog";
import { Toolbar } from "../layout/Toolbar";
import { makeAccount, setStore } from "../../test-utils/renderWithStore";
import { resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import * as upgrade from "../../upgrade/upgradeDialogState";

beforeEach(() => {
  resetTauriMocks();
  setInvokeHandler((cmd) => (cmd === "get_all_settings" ? {} : undefined));
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Create Accounts in the free build", () => {
  it("is badged in the toolbar Add menu and opens the upgrade, not the creator", async () => {
    const store = setStore({ accounts: [makeAccount({ UserID: 1 })] });
    const open = vi.spyOn(upgrade, "openUpgradeDialog");
    render(<Toolbar />);
    await userEvent.click(screen.getByRole("button", { name: /^Add/ }));
    const entry = screen.getByRole("button", { name: /^Fill sign-up form/ });
    expect(within(entry).getByTestId("pro-badge")).toBeInTheDocument();
    await userEvent.click(entry);
    expect(open).toHaveBeenCalledWith("account_creator");
    expect(store.openGeneratorDialog).not.toHaveBeenCalled();
  });

  it("is badged in the Add Account dialog and opens the upgrade", async () => {
    const store = setStore({ accounts: [makeAccount({ UserID: 1 })] });
    const open = vi.spyOn(upgrade, "openUpgradeDialog");
    render(<AddAccountDialog open onClose={() => {}} />);
    const entry = screen.getByRole("button", { name: /^Fill sign-up form/ });
    expect(within(entry).getByTestId("pro-badge")).toBeInTheDocument();
    await userEvent.click(entry);
    expect(open).toHaveBeenCalledWith("account_creator");
    expect(store.openGeneratorDialog).not.toHaveBeenCalled();
  });
});
