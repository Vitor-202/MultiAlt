import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());

import {
  NEXUS_SETUP_KEYS,
  NexusSetup,
  loadNexusSetupMarks,
  nexusSetupComplete,
  noteNexusSetupState,
  readNexusSetupMark,
  shouldCreateNexusPassword,
} from "./NexusSetup";
import { makeAccount, setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";

type Listed = { username: string; status: string };

function renderSetup(props: Partial<Parameters<typeof NexusSetup>[0]> = {}) {
  const toast = vi.fn();
  const onToggleServer = vi.fn(async () => {});
  const refresh = vi.fn(async () => {});
  const view = render(
    <NexusSetup
      running={false}
      port={5242}
      connected={0}
      accounts={[] as Listed[]}
      startWithApp={false}
      hasPassword={false}
      onToggleServer={onToggleServer}
      onStartWithApp={vi.fn()}
      refresh={refresh}
      toast={toast}
      onOpenControl={vi.fn()}
      {...props}
    />
  );
  return { toast, onToggleServer, refresh, view };
}

function added(): string[] {
  return invokeMock.mock.calls.filter((c) => c[0] === "add_nexus_account").map((c) => (c[1] as { username: string }).username);
}

beforeEach(() => {
  resetTauriMocks();
  localStorage.clear();
  loadNexusSetupMarks({}, true);
  setInvokeHandler(() => undefined);
});

afterEach(cleanup);

describe("NexusSetup", () => {
  it("starts on turning the server on, and the button does it", async () => {
    setStore({});
    const { onToggleServer } = renderSetup();
    expect(screen.getByTestId("setup-step-server")).toHaveAttribute("data-current", "true");
    await userEvent.click(screen.getByRole("button", { name: "Turn on" }));
    expect(onToggleServer).toHaveBeenCalledTimes(1);
  });

  /** Cliente com 71 contas (01/12/2026): adicionar uma por uma não dá. */
  it("adds every account the person has in one click, skipping the ones already listed", async () => {
    setStore({ accounts: ["ana", "bia", "caio"].map((name, i) => makeAccount({ UserID: i + 1, Username: name })) });
    const { toast } = renderSetup({ running: true, accounts: [{ username: "bia", status: "" }] });
    // Com alguém na lista o passo já está pronto: reabre pelo "Change".
    await userEvent.click(screen.getByRole("button", { name: /Choose the accounts/ }));
    await userEvent.click(screen.getByRole("button", { name: "Add all my accounts (2)" }));
    await waitFor(() => expect(added()).toEqual(["ana", "caio"]));
    expect(toast).toHaveBeenCalledWith("Accounts added to Nexus: 2");
  });

  it("adds pasted usernames, separated by commas, spaces or lines", async () => {
    setStore({});
    renderSetup({ running: true });
    await userEvent.click(screen.getByRole("button", { name: "Type usernames" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Usernames" }), "one, two{Enter}three");
    await userEvent.click(screen.getByRole("button", { name: "Add" }));
    await waitFor(() => expect(added()).toEqual(["one", "two", "three"]));
  });

  /** Auditoria B2/B3: só usernames do Roblox, sem repetir por caixa, com a grafia da conta salva. */
  it("refuses pasted entries that are not usernames and uses the saved spelling", async () => {
    setStore({ accounts: [makeAccount({ UserID: 1, Username: "CaioX" })] });
    const { toast } = renderSetup({ running: true });
    await userEvent.click(screen.getByRole("button", { name: "Type usernames" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Usernames" }), "caiox CAIOX bob:hunter2");
    await userEvent.click(screen.getByRole("button", { name: "Add" }));
    await waitFor(() => expect(added()).toEqual(["CaioX"]));
    expect(toast).toHaveBeenCalledWith("Left out, not a Roblox username (3 to 20 letters, numbers or _): 1");
    expect(toast.mock.calls.flat().join(" ")).not.toContain("hunter2");
  });

  it("offers only the selected accounts when some are selected on the Accounts page", async () => {
    const accounts = ["ana", "bia", "caio"].map((name, i) => makeAccount({ UserID: i + 1, Username: name }));
    setStore({ accounts, selectedAccounts: [accounts[2]] });
    renderSetup({ running: true });
    await userEvent.click(screen.getByRole("button", { name: "Add the 1 selected" }));
    await waitFor(() => expect(added()).toEqual(["caio"]));
  });

  it("marks the last two steps by itself once an account connects", () => {
    setStore({});
    renderSetup({ running: true, connected: 1, accounts: [{ username: "ana", status: "Online" }] });
    expect(screen.getByTestId("setup-step-script")).toHaveAttribute("data-state", "done");
    expect(screen.getByTestId("setup-step-connect")).toHaveAttribute("data-state", "done");
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.connectedOnce)).toBe(true);
    expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "AccountControl", key: "SetupConnectedOnce", value: "true" });
    expect(nexusSetupComplete(true, 1)).toBe(true);
  });

  it("waits for a connection while the server is on, and says to turn it on first while it is off", async () => {
    setStore({});
    loadNexusSetupMarks({ SetupScriptSaved: "true" }, true);
    const { view } = renderSetup({ running: true, accounts: [{ username: "ana", status: "" }] });
    expect(screen.getByRole("status")).toHaveTextContent("Waiting for an account to connect…");
    view.unmount();
    renderSetup({ running: false, accounts: [{ username: "ana", status: "" }] });
    await userEvent.click(screen.getByRole("button", { name: /Open an account and let it connect/ }));
    expect(screen.getByText("Turn on Nexus first (step 1)")).toBeInTheDocument();
  });
});

/** Ideia 77 (02/12/2026): o Nexus.lua vai direto para a pasta autoexec do executor, com um clique. */
describe("NexusSetup — Nexus.lua in the executor's autoexec folder", () => {
  async function openScriptStep() {
    const toggle = await screen.findByRole("button", { name: /Put Nexus.lua in your automation tool/ });
    if (toggle.getAttribute("aria-expanded") !== "true") await userEvent.click(toggle);
  }

  it("lists the autoexec folders found and puts the file in the chosen one", async () => {
    setStore({});
    const onScriptSaved = vi.fn();
    setInvokeHandler((cmd) => {
      if (cmd === "find_executor_autoexec_folders") return ["C:/Users/x/AppData/Local/Exec/autoexec"];
      if (cmd === "install_nexus_lua") return "C:/Users/x/AppData/Local/Exec/autoexec/Nexus.lua";
      return undefined;
    });
    const { toast } = renderSetup({ onScriptSaved });
    await openScriptStep();
    await userEvent.click(screen.getByRole("button", { name: "Find my tool's autoexec folder" }));
    expect(await screen.findByText("C:/Users/x/AppData/Local/Exec/autoexec")).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole("button", { name: "Put Nexus.lua here" })[0]);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("install_nexus_lua", { folder: "C:/Users/x/AppData/Local/Exec/autoexec" })
    );
    expect(toast).toHaveBeenCalledWith(expect.stringContaining("autoexec/Nexus.lua"));
    expect(onScriptSaved).toHaveBeenCalled();
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.scriptSaved)).toBe(true);
  });

  it("asks for the path when nothing is found, and shows the refusal", async () => {
    setStore({});
    setInvokeHandler((cmd) => {
      if (cmd === "find_executor_autoexec_folders") return [];
      if (cmd === "install_nexus_lua") throw new Error("There is no autoexec folder here");
      return undefined;
    });
    const { toast } = renderSetup();
    await openScriptStep();
    await userEvent.click(screen.getByRole("button", { name: "Find my tool's autoexec folder" }));
    expect(await screen.findByText(/No autoexec folder found/)).toBeInTheDocument();
    await userEvent.type(screen.getByRole("textbox", { name: "Tool folder" }), "D:/Exec");
    await userEvent.click(screen.getByRole("button", { name: "Put Nexus.lua here" }));
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringContaining("no autoexec folder here")));
  });

  it("says where the kept copy is", async () => {
    setStore({});
    renderSetup({ autoexecPath: "C:/Exec/autoexec" });
    await openScriptStep();
    expect(screen.getByTestId("nexus-autoexec")).toHaveTextContent("C:/Exec/autoexec");
  });
});

/** Ideia 76 (02/12/2026): "por que não conecta", conta por conta, em vez de uma lista fixa de frases. */
describe("NexusSetup — live diagnosis", () => {
  const diagnosis = {
    running: true,
    port: 5242,
    accounts: [
      { username: "alpha", connected: true, executor: "Volt", client_open: true, refusal: null },
      { username: "bravo", connected: false, executor: null, client_open: false, refusal: null },
      { username: "delta", connected: false, executor: null, client_open: true, refusal: null },
      { username: "echo", connected: false, executor: null, client_open: true, refusal: "wrong_password" as const },
    ],
    strangers: [{ name: "Foxtrot", reason: "not_listed", attempts: 3 }],
  };

  async function openConnectStep() {
    const toggle = await screen.findByRole("button", { name: /Open an account and let it connect/ });
    if (toggle.getAttribute("aria-expanded") !== "true") await userEvent.click(toggle);
  }

  it("gives the likely cause for each account", async () => {
    setStore({});
    renderSetup({ running: true, diagnosis, accounts: diagnosis.accounts.map((a) => ({ username: a.username, status: "Offline" })) });
    await openConnectStep();
    const box = screen.getByTestId("nexus-diagnosis");
    expect(box).toHaveTextContent("Connected via Volt");
    expect(box).toHaveTextContent("Roblox is not open for this account.");
    expect(box).toHaveTextContent("Nexus.lua has not connected");
    expect(box).toHaveTextContent("password in its Nexus.lua is not the current one");
    expect(box).toHaveTextContent("Foxtrot tried to connect but is not on the list.");
  });

  it("adds a refused name to the list in one click", async () => {
    setStore({});
    setInvokeHandler(() => undefined);
    renderSetup({ running: true, diagnosis, accounts: [{ username: "alpha", status: "Online" }] });
    await openConnectStep();
    await userEvent.click(screen.getByRole("button", { name: "Add it" }));
    await waitFor(() => expect(added()).toEqual(["Foxtrot"]));
  });

  it("tests the connection and says what came back", async () => {
    setStore({});
    setInvokeHandler((cmd) => (cmd === "nexus_test_connection" ? 5242 : undefined));
    const { toast } = renderSetup({ running: true, diagnosis, accounts: [{ username: "alpha", status: "Online" }] });
    await openConnectStep();
    await userEvent.click(screen.getByRole("button", { name: "Test connection" }));
    await waitFor(() => expect(toast).toHaveBeenCalledWith("Nexus answered on port 5242."));
  });
});

/** Ideia 78 (02/12/2026): quem começa pelo Setup ganha a senha sozinho; quem já usa, nunca. */
describe("NexusSetup — connection password for a fresh setup", () => {
  it("creates a password before turning on when nothing was set up yet", async () => {
    setStore({});
    const onCreatePassword = vi.fn();
    const { onToggleServer, toast } = renderSetup({ onCreatePassword });
    await userEvent.click(screen.getByRole("button", { name: "Turn on" }));
    expect(onCreatePassword).toHaveBeenCalledTimes(1);
    expect(onCreatePassword.mock.calls[0][0]).toMatch(/^[A-Za-z0-9]{16}$/);
    expect(onToggleServer).toHaveBeenCalledTimes(1);
    expect(toast).toHaveBeenCalledWith(expect.stringContaining("connection password"));
  });

  it("never sets a password for someone who already uses Nexus", () => {
    const fresh = { hasPassword: false, listed: 0, scriptSaved: false, scriptExported: false, autoexecPath: "" };
    expect(shouldCreateNexusPassword(fresh)).toBe(true);
    expect(shouldCreateNexusPassword({ ...fresh, hasPassword: true })).toBe(false);
    expect(shouldCreateNexusPassword({ ...fresh, listed: 2 })).toBe(false);
    // A marca da tela não pesa: ela vinha do localStorage, o mesmo para todas as pastas de dados.
    expect(shouldCreateNexusPassword({ ...fresh, scriptSaved: true })).toBe(true);
    expect(shouldCreateNexusPassword({ ...fresh, scriptExported: true })).toBe(false);
    expect(shouldCreateNexusPassword({ ...fresh, autoexecPath: "C:/x/autoexec" })).toBe(false);
  });

  it("turns on without a password when the list already has accounts", async () => {
    setStore({});
    const onCreatePassword = vi.fn();
    const { onToggleServer } = renderSetup({ onCreatePassword, accounts: [{ username: "alpha", status: "Offline" }] });
    await userEvent.click(screen.getByRole("button", { name: "Turn on" }));
    expect(onCreatePassword).not.toHaveBeenCalled();
    expect(onToggleServer).toHaveBeenCalledTimes(1);
  });
});

/** Portão de bb5a7d33 (B1): dá para parar de manter o arquivo, e o que sumiu só é avisado. */
describe("NexusSetup — keeping Nexus.lua in the autoexec folder", () => {
  async function openScriptStep() {
    const toggle = await screen.findByRole("button", { name: /Put Nexus.lua in your automation tool/ });
    if (toggle.getAttribute("aria-expanded") !== "true") await userEvent.click(toggle);
  }

  it("says the new password goes there too and lets the person stop it", async () => {
    setStore({});
    const onStopKeeping = vi.fn();
    renderSetup({ autoexecPath: "C:/Exec/autoexec", onStopKeeping });
    await openScriptStep();
    expect(screen.getByTestId("nexus-autoexec")).toHaveTextContent("A new password goes to that folder too");
    await userEvent.click(screen.getByRole("button", { name: "Stop keeping Nexus.lua here" }));
    expect(onStopKeeping).toHaveBeenCalledTimes(1);
  });

  it("warns instead of putting back a file that is gone, and puts it back only on a click", async () => {
    setStore({});
    setInvokeHandler((cmd) => (cmd === "install_nexus_lua" ? "C:/Exec/autoexec/Nexus.lua" : undefined));
    renderSetup({ autoexecPath: "C:/Exec/autoexec", autoexecMissing: true, onStopKeeping: vi.fn() });
    await openScriptStep();
    expect(screen.getByTestId("nexus-autoexec-missing")).toHaveTextContent("does not put it back by itself");
    expect(invokeMock).not.toHaveBeenCalledWith("install_nexus_lua", expect.anything());
    await userEvent.click(screen.getAllByRole("button", { name: "Put Nexus.lua here" })[0]);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("install_nexus_lua", { folder: "C:/Exec/autoexec" }));
  });
});

/** Portão de 8b49bed1: com "Hide usernames" ligado, o diagnóstico não põe nome de conta na tela. */
describe("NexusSetup — diagnosis with hidden usernames", () => {
  it("masks the accounts and the names that tried to connect, and still adds the real name", async () => {
    setStore({ hideUsernames: true });
    setInvokeHandler(() => undefined);
    const diagnosis = {
      running: true,
      port: 5242,
      accounts: [{ username: "alphaplayer", connected: true, executor: "Volt", client_open: true, refusal: null }],
      strangers: [{ name: "FoxtrotUser", reason: "not_listed", attempts: 1 }],
    };
    renderSetup({ running: true, diagnosis, accounts: [{ username: "alphaplayer", status: "Online" }] });
    const toggle = await screen.findByRole("button", { name: /Open an account and let it connect/ });
    if (toggle.getAttribute("aria-expanded") !== "true") await userEvent.click(toggle);
    const box = screen.getByTestId("nexus-diagnosis");
    expect(box.textContent).not.toContain("alphaplayer");
    expect(box.textContent).not.toContain("FoxtrotUser");
    await userEvent.click(screen.getByRole("button", { name: "Add it" }));
    await waitFor(() => expect(added()).toEqual(["FoxtrotUser"]));
  });
});

/** Portão de 35712ce1: o aviso da senha nova só sai depois de gravar; falhou, liga sem senha e diz o erro. */
describe("NexusSetup — the new password is announced only once saved", () => {
  it("shows the error instead of the notice when the password could not be saved, and still turns on", async () => {
    setStore({});
    const onCreatePassword = vi.fn(async () => {
      throw new Error("disk full");
    });
    const { onToggleServer, toast } = renderSetup({ onCreatePassword });
    await userEvent.click(screen.getByRole("button", { name: "Turn on" }));
    await waitFor(() => expect(toast).toHaveBeenCalledWith(expect.stringContaining("disk full")));
    expect(toast).not.toHaveBeenCalledWith(expect.stringContaining("connection password"));
    expect(onToggleServer).toHaveBeenCalledTimes(1);
  });
});

/** Teste no exe (02/12/2026): as marcas moravam no localStorage, o mesmo para todas as pastas de dados do PC. */
describe("NexusSetup — the setup marks belong to the data folder", () => {
  it("a new data folder starts from scratch even when this PC finished a setup before", () => {
    localStorage.setItem(NEXUS_SETUP_KEYS.setupStarted, "1");
    localStorage.setItem(NEXUS_SETUP_KEYS.scriptSaved, "1");
    localStorage.setItem(NEXUS_SETUP_KEYS.connectedOnce, "1");
    loadNexusSetupMarks({}, true);
    expect(noteNexusSetupState(0)).toBe(false);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.scriptSaved)).toBe(false);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.connectedOnce)).toBe(false);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.setupStarted)).toBe(true);
  });

  it("someone who finished the setup with the old marks keeps it done", () => {
    localStorage.setItem(NEXUS_SETUP_KEYS.setupStarted, "1");
    localStorage.setItem(NEXUS_SETUP_KEYS.scriptSaved, "1");
    loadNexusSetupMarks({}, true);
    expect(noteNexusSetupState(2)).toBe(true);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.scriptSaved)).toBe(true);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.connectedOnce)).toBe(false); // só o que estava marcado
    expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "AccountControl", key: "SetupScriptSaved", value: "true" });
  });

  it("someone who used Nexus before the setup screen sees both steps done", () => {
    loadNexusSetupMarks({}, true);
    expect(noteNexusSetupState(3)).toBe(true);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.scriptSaved)).toBe(true);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.connectedOnce)).toBe(true);
  });

  it("the marks saved in the data folder win over the old ones", () => {
    localStorage.setItem(NEXUS_SETUP_KEYS.scriptSaved, "1");
    loadNexusSetupMarks({ SetupStarted: "true" }, true);
    expect(noteNexusSetupState(1)).toBe(true);
    expect(readNexusSetupMark(NEXUS_SETUP_KEYS.scriptSaved)).toBe(false);
  });

  it("turning on in a fresh data folder creates the password even when the step looked done", async () => {
    setStore({});
    loadNexusSetupMarks({ SetupScriptSaved: "true" }, true);
    const onCreatePassword = vi.fn();
    renderSetup({ onCreatePassword });
    await userEvent.click(screen.getByRole("button", { name: "Turn on" }));
    expect(onCreatePassword).toHaveBeenCalledTimes(1);
  });
});
