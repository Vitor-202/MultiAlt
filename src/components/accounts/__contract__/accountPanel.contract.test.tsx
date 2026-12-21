/**
 * B15 contract: the one-account side panel — `DetailSidebar` and the
 * inherited parts of `SingleSelectSidebar` (docs/gpl-rewrite/specs/
 * B15-app-shell.md §6.5): identity header, presence, alias, description,
 * tools, Join Group and the global Roblox version picker.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../../hooks/usePrompt", async () => (await import("../../../test-utils/promptMocks")).promptModuleMock());

import { DetailSidebar } from "../DetailSidebar";
import { SingleSelectSidebar } from "../SingleSelectSidebar";
import { defaultSettings, makeAccount, setStore } from "../../../test-utils/renderWithStore";
import { emitTauriEvent, invokeMock, resetTauriMocks, setInvokeHandler, type InvokeArgs } from "../../../test-utils/tauriMocks";
import { promptAnswers, promptMock, resetPromptMocks } from "../../../test-utils/promptMocks";
import { MAX_ALIAS_LENGTH } from "../../../types";
import type { StoreValue } from "../../../store";

const ANN = makeAccount({ UserID: 77, Username: "ann", Alias: "Annie", Description: "main farm", Valid: true });
const BOB = makeAccount({ UserID: 88, Username: "bob" });

const VERSIONS = [
  { channel: "production", versionHash: "version-0123456789abcdef", displayVersion: "0.650.1", userLabel: null },
  { channel: "zbeta", versionHash: "version-fedcba9876543210", displayVersion: null, userLabel: "My beta" },
];

let installed: typeof VERSIONS = [];
let joinResult: unknown = "joined";

function backend(cmd: string, args: InvokeArgs) {
  if (cmd === "versions_list_installed") return installed;
  if (cmd === "join_group") {
    if (joinResult instanceof Error) throw joinResult;
    return joinResult;
  }
  void args;
  return undefined;
}

function renderPanel(account = ANN, overrides: Partial<StoreValue> = {}) {
  const store = setStore({
    accounts: [ANN, BOB],
    selectedIds: new Set([account.UserID]),
    selectedAccounts: [account],
    ...overrides,
  });
  const view = render(<SingleSelectSidebar />);
  return { store, ...view };
}

const panel = () => document.querySelector("[data-tour='launch-sidebar']") as HTMLElement;

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  localStorage.clear();
  installed = [];
  joinResult = "joined";
  setInvokeHandler(backend);
});
afterEach(cleanup);

describe("DetailSidebar", () => {
  it("shows the panel only for exactly one selected account", () => {
    setStore({ accounts: [ANN, BOB], selectedIds: new Set(), selectedAccounts: [] });
    const none = render(<DetailSidebar />);
    expect(none.container).toBeEmptyDOMElement();
    none.unmount();

    setStore({ accounts: [ANN, BOB], selectedIds: new Set([77, 88]), selectedAccounts: [ANN, BOB] });
    const two = render(<DetailSidebar />);
    expect(two.container).toBeEmptyDOMElement();
    two.unmount();

    setStore({ accounts: [ANN, BOB], selectedIds: new Set([77]), selectedAccounts: [ANN] });
    render(<DetailSidebar />);
    expect(panel()).toBeInTheDocument();
  });
});

describe("SingleSelectSidebar — header", () => {
  it("is the tour anchor launch-sidebar and names the account", () => {
    renderPanel();
    expect(panel().tagName).toBe("ASIDE");
    expect(within(panel()).getAllByText("Annie").length).toBeGreaterThan(0);
    expect(panel()).toHaveTextContent("@ann");
  });

  it("shows Valid / Invalid and the user id", () => {
    renderPanel();
    expect(panel()).toHaveTextContent("Valid");
    expect(panel()).toHaveTextContent("ID: 77");
    cleanup();
    renderPanel(makeAccount({ UserID: 5, Username: "eve", Valid: false }));
    expect(panel()).toHaveTextContent("Invalid");
  });

  it("hides the username and the id while names are hidden", () => {
    renderPanel(ANN, { hideUsernames: true });
    expect(panel()).not.toHaveTextContent("@ann");
    expect(panel()).not.toHaveTextContent("ID: 77");
  });

  // 21/12/2026: presença só local (clientes deste PC). "In Game" quando o cliente
  // daqui está num jogo; sem cliente aqui não se sabe, e o painel não diz nada.
  it("reads In Game for an account in game on this PC (only with presence on)", () => {
    const settings = defaultSettings();
    renderPanel(ANN, {
      presenceByUserId: new Map([[77, 2]]),
      settings: { ...settings, General: { ...settings.General, ShowPresence: "true" } },
    });
    expect(within(panel()).getByText("In Game")).toBeInTheDocument();
    cleanup();
    renderPanel(ANN, { presenceByUserId: new Map([[77, 2]]) });
    expect(within(panel()).queryByText("In Game")).not.toBeInTheDocument();
  });

  it("says nothing about presence for an account with no client on this PC", () => {
    const settings = defaultSettings();
    renderPanel(ANN, {
      presenceByUserId: new Map(),
      settings: { ...settings, General: { ...settings.General, ShowPresence: "true" } },
    });
    for (const label of ["Offline", "Online", "In Game", "In Studio"]) {
      expect(within(panel()).queryByText(label)).not.toBeInTheDocument();
    }
  });
});

describe("SingleSelectSidebar — alias and description", () => {
  it("starts with the saved alias and saves the new one with Set, with a toast", async () => {
    const { store } = renderPanel();
    const field = screen.getByDisplayValue("Annie");
    await userEvent.clear(field);
    await userEvent.type(field, "Queen");
    await userEvent.click(screen.getByRole("button", { name: "Set" }));
    expect(store.updateAccount).toHaveBeenCalledWith({ ...ANN, Alias: "Queen" });
    expect(store.addToast).toHaveBeenCalledWith("Alias updated");
  });

  it("Enter in the alias field saves it too", async () => {
    const { store } = renderPanel();
    const field = screen.getByDisplayValue("Annie");
    await userEvent.type(field, "!{Enter}");
    expect(store.updateAccount).toHaveBeenCalledWith({ ...ANN, Alias: "Annie!" });
  });

  it("caps the alias at MAX_ALIAS_LENGTH", () => {
    const { store } = renderPanel();
    const field = screen.getByDisplayValue("Annie") as HTMLInputElement;
    expect(field.maxLength).toBe(MAX_ALIAS_LENGTH);
    fireEvent.change(field, { target: { value: "x".repeat(MAX_ALIAS_LENGTH + 20) } });
    fireEvent.click(screen.getByRole("button", { name: "Set" }));
    const saved = (store.updateAccount as ReturnType<typeof vi.fn>).mock.lastCall?.[0];
    expect(saved.Alias.length).toBeLessThanOrEqual(MAX_ALIAS_LENGTH);
  });

  it("saves the description with Save, with a toast", async () => {
    const { store } = renderPanel();
    const notes = screen.getByDisplayValue("main farm");
    await userEvent.clear(notes);
    await userEvent.type(notes, "trade alt");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(store.updateAccount).toHaveBeenCalledWith({ ...ANN, Description: "trade alt" });
    expect(store.addToast).toHaveBeenCalledWith("Description updated");
  });

  it("reloads both fields when another account is shown", () => {
    const { rerender } = renderPanel();
    screen.getByDisplayValue("Annie");
    setStore({ accounts: [ANN, BOB], selectedIds: new Set([88]), selectedAccounts: [BOB] });
    rerender(<SingleSelectSidebar />);
    expect(screen.queryByDisplayValue("Annie")).not.toBeInTheDocument();
    expect(screen.queryByDisplayValue("main farm")).not.toBeInTheDocument();
  });
});

describe("SingleSelectSidebar — tools", () => {
  it("Server List, Utilities and Browser open their screens for this account", async () => {
    const { store } = renderPanel();
    const tools = screen.getByRole("group", { name: "Account utilities and quick actions" });
    await userEvent.click(within(tools).getByRole("button", { name: "Server List" }));
    expect(store.setServerListOpen).toHaveBeenCalledWith(true);
    await userEvent.click(within(tools).getByRole("button", { name: "Utilities" }));
    expect(store.setAccountUtilsOpen).toHaveBeenCalledWith(true);
    await userEvent.click(within(tools).getByRole("button", { name: "Browser" }));
    expect(store.openAccountBrowser).toHaveBeenCalledWith(77);
  });

  it("Join Group asks for the id and does nothing on cancel", async () => {
    const { store } = renderPanel();
    promptAnswers.prompt = null;
    await userEvent.click(screen.getByRole("button", { name: "Join Group" }));
    expect(promptMock).toHaveBeenCalledWith("Group ID:");
    expect(invokeMock).not.toHaveBeenCalledWith("join_group", expect.anything());
    expect(store.addToast).not.toHaveBeenCalled();
  });

  it.each(["abc", "0", "-4"])("Join Group refuses the id %j", async (input) => {
    const { store } = renderPanel();
    promptAnswers.prompt = input;
    await userEvent.click(screen.getByRole("button", { name: "Join Group" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("That group ID is not valid"));
    expect(invokeMock).not.toHaveBeenCalledWith("join_group", expect.anything());
  });

  it.each([
    ["joined", "Now in group 4321"],
    ["pending", "Join request sent to group 4321"],
    ["alreadyMember", "Already in group 4321"],
  ])("Join Group: backend %s -> toast %j", async (result, toast) => {
    joinResult = result;
    const { store } = renderPanel();
    promptAnswers.prompt = " 4321 ";
    await userEvent.click(screen.getByRole("button", { name: "Join Group" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith(toast));
    expect(invokeMock).toHaveBeenCalledWith("join_group", { userId: 77, groupId: 4321 });
  });

  it("Join Group reports a failure", async () => {
    joinResult = new Error("captcha");
    const { store } = renderPanel();
    promptAnswers.prompt = "99";
    await userEvent.click(screen.getByRole("button", { name: "Join Group" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith(expect.stringMatching(/^Joining the group failed: .*captcha/)));
  });
});

describe("SingleSelectSidebar — Roblox version (all accounts)", () => {
  it("is absent when no version is installed", async () => {
    renderPanel();
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("versions_list_installed"));
    expect(screen.queryByText("Roblox Version (all accounts)")).not.toBeInTheDocument();
  });

  it("lists the installed versions and saves the global choice", async () => {
    installed = VERSIONS;
    const { store } = renderPanel();
    expect(await screen.findByText("Roblox Version (all accounts)")).toBeInTheDocument();
    const picker = screen.getByRole("button", { name: /Latest installed/ });
    await userEvent.click(picker);
    await userEvent.click(await screen.findByText("My beta"));
    expect(store.setDefaultVersion).toHaveBeenCalledWith("zbeta:version-fedcba9876543210");
  });

  it("labels a version without a user label as channel · version", async () => {
    installed = VERSIONS;
    const settings = defaultSettings();
    renderPanel(ANN, {
      settings: { ...settings, Versions: { DefaultVersion: "production:version-0123456789abcdef" } },
    });
    expect(await screen.findByText("production · 0.650.1")).toBeInTheDocument();
  });

  it("choosing Latest installed clears the choice", async () => {
    installed = VERSIONS;
    const settings = defaultSettings();
    const { store } = renderPanel(ANN, {
      settings: { ...settings, Versions: { DefaultVersion: "zbeta:version-fedcba9876543210" } },
    });
    await userEvent.click(await screen.findByRole("button", { name: /My beta/ }));
    await userEvent.click(await screen.findByText("Latest installed"));
    expect(store.setDefaultVersion).toHaveBeenCalledWith(null);
  });

  it("Manage versions... opens the versions dialog", async () => {
    installed = VERSIONS;
    const { store } = renderPanel();
    await userEvent.click(await screen.findByRole("button", { name: /Manage versions/ }));
    expect(store.setVersionsDialogOpen).toHaveBeenCalledWith(true);
  });

  it("reloads the list when a version install finishes", async () => {
    renderPanel();
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("versions_list_installed"));
    installed = VERSIONS;
    emitTauriEvent("version-install-progress", { stage: "downloading" });
    emitTauriEvent("version-install-progress", { stage: "ready" });
    expect(await screen.findByText("Roblox Version (all accounts)")).toBeInTheDocument();
  });
});
