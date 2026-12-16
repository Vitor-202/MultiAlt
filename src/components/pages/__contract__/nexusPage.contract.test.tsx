/**
 * B08 contract: the Nexus page as the user and the backend see it
 * (docs/gpl-rewrite/specs/B08-nexus-webapi.md, "Página Nexus"). Real page with
 * the shared store/IPC doubles; only what reaches the screen and what goes out
 * through `invoke` is checked. Must keep passing after the rewrite.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { NexusPage } from "../NexusPage";
import { setStore } from "../../../test-utils/renderWithStore";
import {
  emitTauriEvent,
  invokeMock,
  listenMock,
  resetTauriMocks,
  setInvokeHandler,
  unlistenMock,
  type InvokeArgs,
} from "../../../test-utils/tauriMocks";
import { REPO_URL } from "../../../repo";
import { loadNexusSetupMarks } from "../../nexus/NexusSetup";

interface Acc {
  username: string;
  auto_scripts?: string[];
  status: string;
  is_checked: boolean; auto_relaunch: boolean;
  relaunch_delay: number; auto_execute: string;
  place_id: number; job_id: string; in_game_job_id: string;
}

function acc(username: string, over: Partial<Acc> = {}): Acc {
  return {
    username,
    auto_execute: "",
    place_id: 0,
    job_id: "",
    relaunch_delay: 30,
    auto_relaunch: false,
    is_checked: false,
    status: "Offline",
    in_game_job_id: "",
    ...over,
  };
}

let backend: {
  status: { running: boolean; port: number | null; connected_count: number };
  accounts: Acc[];
  elements: unknown[];
  log: string[];
  scripts: Array<{ id: string; name: string; content: string }>;
  overrides: Record<string, (args: InvokeArgs) => unknown>;
};

function setClipboard(writeText: (text: string) => Promise<void>) {
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
}

function calls(cmd: string): InvokeArgs[] {
  return invokeMock.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1] as InvokeArgs);
}

function renderPage(settings?: Record<string, Record<string, string>>, extra: Record<string, unknown> = {}) {
  const store = setStore(settings ? { settings, ...extra } : extra);
  const onLeave = vi.fn();
  const view = render(<NexusPage active onLeave={onLeave} />);
  return { store, onLeave, view };
}

/** Abre a página já no Control (sem setup feito ela abre no Setup). */
async function renderControl(settings?: Record<string, Record<string, string>>, extra: Record<string, unknown> = {}) {
  const rendered = renderPage(settings, extra);
  await userEvent.click(await screen.findByRole("button", { name: "Control" }));
  return rendered;
}

/** Abre um passo do setup pelo título (o da vez já abre sozinho). */
async function openStep(title: string) {
  const toggle = await screen.findByRole("button", { name: new RegExp(title) });
  if (toggle.getAttribute("aria-expanded") !== "true") await userEvent.click(toggle);
}

beforeEach(() => {
  resetTauriMocks();
  localStorage.clear();
  loadNexusSetupMarks({}, true);
  backend = {
    status: { running: false, port: null, connected_count: 0 },
    accounts: [],
    elements: [],
    log: [],
    scripts: [],
    overrides: {},
  };
  setInvokeHandler((cmd, args) => {
    if (backend.overrides[cmd]) return backend.overrides[cmd](args);
    switch (cmd) {
      case "get_nexus_status":
        return backend.status;
      case "get_nexus_accounts":
        return backend.accounts;
      case "get_nexus_elements":
        return backend.elements;
      case "get_nexus_log":
        return backend.log;
      case "get_nexus_scripts":
        return backend.scripts;
      case "save_nexus_script": {
        const a = args as { id: string | null; name: string; content: string };
        const id = a.id ?? `s${backend.scripts.length + 1}`;
        const script = { id, name: a.name, content: a.content };
        backend.scripts = backend.scripts.some((x) => x.id === id)
          ? backend.scripts.map((x) => (x.id === id ? script : x))
          : [...backend.scripts, script];
        return script;
      }
      case "set_nexus_account_scripts": {
        const a = args as { username: string; ids: string[] };
        backend.accounts = backend.accounts.map((acct) => (acct.username === a.username ? { ...acct, auto_scripts: a.ids } : acct));
        return null;
      }
      case "set_nexus_script_accounts": {
        const a = args as { id: string; usernames: string[] };
        backend.accounts = backend.accounts.map((acct) => {
          const has = (acct.auto_scripts ?? []).filter((x) => x !== a.id);
          return { ...acct, auto_scripts: a.usernames.includes(acct.username) ? [...has, a.id] : has };
        });
        return null;
      }
      case "set_nexus_ticked": {
        const ticked = new Set((args as { usernames: string[] }).usernames);
        backend.accounts = backend.accounts.map((a) => ({ ...a, is_checked: ticked.has(a.username) }));
        return null;
      }
      default:
        return undefined;
    }
  });
  setClipboard(vi.fn(async () => {}));
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("Nexus page: frame and server state", () => {
  it("renders nothing and asks nothing while inactive", () => {
    setStore({});
    const { container } = render(<NexusPage active={false} onLeave={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
    expect(invokeMock).not.toHaveBeenCalled();
    expect(listenMock).not.toHaveBeenCalled();
  });

  it("is titled Nexus with what it is for as subtitle and leaves on Escape", async () => {
    const { onLeave } = renderPage();
    expect(screen.getByRole("heading", { level: 1, name: "Nexus" })).toBeInTheDocument();
    expect(screen.getByText("Connect other tools and automations to MultiAlt")).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    expect(onLeave).toHaveBeenCalledTimes(1);
  });

  it("reads status, accounts, elements and log when it opens", async () => {
    renderPage();
    await waitFor(() => {
      for (const cmd of ["get_nexus_status", "get_nexus_accounts", "get_nexus_elements", "get_nexus_log"]) {
        expect(calls(cmd).length).toBeGreaterThan(0);
      }
    });
  });

  it("listens to the five Nexus events while open and unsubscribes when it closes", async () => {
    const view = renderPage().view;
    await waitFor(() => expect(listenMock).toHaveBeenCalledTimes(5));
    expect(listenMock.mock.calls.map((c) => c[0]).sort()).toEqual(
      [
        "nexus-account-connected",
        "nexus-account-disconnected",
        "nexus-element-created",
        "nexus-element-newline",
        "nexus-log",
      ].sort()
    );
    view.rerender(<NexusPage active={false} onLeave={vi.fn()} />);
    await waitFor(() => expect(unlistenMock).toHaveBeenCalledTimes(5));
  });

  it("polls the backend every 2 seconds only while active", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const view = renderPage().view;
    await act(async () => {
      await Promise.resolve();
    });
    const before = calls("get_nexus_status").length;
    await act(async () => {
      vi.advanceTimersByTime(2000);
    });
    expect(calls("get_nexus_status").length).toBeGreaterThan(before);

    view.rerender(<NexusPage active={false} onLeave={vi.fn()} />);
    const stopped = calls("get_nexus_status").length;
    await act(async () => {
      vi.advanceTimersByTime(6000);
    });
    expect(calls("get_nexus_status").length).toBe(stopped);
  });

  it("shows Offline and Start while stopped, port and clients while running", async () => {
    renderPage();
    // O liga/desliga é o cartão padrão (ModeStatusBar; revisão do dono, 07/12/2026).
    expect(await screen.findByText("Offline")).toBeInTheDocument();
    expect(within(screen.getByTestId("nexus-status")).getByRole("button", { name: "Turn on Nexus" })).toBeInTheDocument();

    cleanup();
    backend.status = { running: true, port: 5300, connected_count: 2 };
    renderPage();
    expect(await screen.findByText("Port 5300: 2 connected")).toBeInTheDocument();
    expect(within(screen.getByTestId("nexus-status")).getByRole("button", { name: "Turn off Nexus" })).toBeInTheDocument();
  });

  it("starts and stops the server with a toast", async () => {
    backend.overrides.start_nexus_server = () => {
      backend.status = { running: true, port: 5242, connected_count: 0 };
      return 5242;
    };
    backend.overrides.stop_nexus_server = () => {
      backend.status = { running: false, port: null, connected_count: 0 };
      return undefined;
    };
    const { store } = renderPage();
    await userEvent.click(within(screen.getByTestId("nexus-status")).getByRole("button", { name: "Turn on Nexus" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("Nexus started on port 5242"));

    await userEvent.click(await within(screen.getByTestId("nexus-status")).findByRole("button", { name: "Turn off Nexus" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("Nexus is off"));
    expect(calls("stop_nexus_server")).toHaveLength(1);
  });

  it("reports a failed start as an error toast", async () => {
    backend.overrides.start_nexus_server = () => {
      throw "Failed to bind port 5242: in use";
    };
    const { store } = renderPage();
    await userEvent.click(within(screen.getByTestId("nexus-status")).getByRole("button", { name: "Turn on Nexus" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith("Error: Failed to bind port 5242: in use")
    );
  });

  // Desde 01/12/2026: Setup (o passo a passo, onde caiu o que a aba Help explicava), Control e Settings.
  it("has three tabs: Setup, Control and Settings, and opens on Setup until it is set up", async () => {
    renderPage();
    expect(await screen.findByRole("button", { name: "Setup" })).toHaveAttribute("aria-pressed", "true");
    await userEvent.click(screen.getByRole("button", { name: "Control" }));
    expect(screen.getByRole("button", { name: "Control" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-pressed", "false");
  });

  it("opens on Control when accounts on the list are already connected", async () => {
    backend.status = { running: true, port: 5242, connected_count: 1 };
    backend.accounts = [acc("alice", { status: "Online" })];
    renderPage();
    await waitFor(() => expect(screen.getByRole("button", { name: "Control" })).toHaveAttribute("aria-pressed", "true"));
  });

  /** Quem já usava o Nexus abre o app sem conta conectada (o normal): não pode cair num Setup com passos pendentes. */
  it("opens on Control with the server off and nobody connected when the list already has accounts", async () => {
    backend.accounts = [acc("alice"), acc("bob")];
    renderPage();
    await waitFor(() => expect(screen.getByRole("button", { name: "Control" })).toHaveAttribute("aria-pressed", "true"));
    // E, se a pessoa abrir o Setup, o script e a conexão já contam como feitos.
    await userEvent.click(screen.getByRole("button", { name: "Setup" }));
    expect(await screen.findByTestId("setup-step-script")).toHaveAttribute("data-state", "done");
    expect(screen.getByTestId("setup-step-connect")).toHaveAttribute("data-state", "done");
  });

  it("keeps the setup steps honest for someone who started from an empty list", async () => {
    renderPage();
    await screen.findByTestId("nexus-setup");
    cleanup();
    backend.accounts = [acc("alice")];
    renderPage();
    await waitFor(() => expect(screen.getByRole("button", { name: "Control" })).toHaveAttribute("aria-pressed", "true"));
    await userEvent.click(screen.getByRole("button", { name: "Setup" }));
    expect(await screen.findByTestId("setup-step-script")).toHaveAttribute("data-state", "todo");
  });
});

describe("Nexus page: control panel", () => {
  it("lists the accounts with a count and an empty state", async () => {
    await renderControl();
    expect(await screen.findByText("No account here yet")).toBeInTheDocument();

    cleanup();
    backend.accounts = [acc("alice", { status: "Online", in_game_job_id: "1234567890abc" }), acc("bob")];
    await renderControl();
    const list = await screen.findByRole("complementary", { name: "Accounts" });
    expect(await within(list).findByText("alice")).toBeInTheDocument();
    expect(within(list).getByText("bob")).toBeInTheDocument();
    expect(within(list).getByText("2")).toBeInTheDocument();
    // An online account shows the first 8 characters of its server's Job ID.
    expect(within(list).getByText("12345678")).toBeInTheDocument();
  });

  it("adds an account by username, trimmed, with Enter or the Add button", async () => {
    const { store } = await renderControl();
    const input = screen.getByRole("textbox", { name: "Usernames" });
    await userEvent.type(input, "  alice  {Enter}");
    await waitFor(() => expect(calls("add_nexus_account")).toEqual([{ username: "alice" }]));
    expect(input).toHaveValue("");

    await userEvent.type(input, "   ");
    await userEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(calls("add_nexus_account")).toHaveLength(1);

    backend.overrides.add_nexus_account = () => {
      throw "bob is already in the control list";
    };
    await userEvent.clear(input);
    await userEvent.type(input, "bob");
    await userEvent.click(screen.getByRole("button", { name: "Add" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith("These accounts are already on the list")
    );
  });

  // Desde 01/12/2026 a marcação vai inteira numa chamada só (`set_nexus_ticked`): intervalo e "todas" eram uma
  // chamada por conta, em sequência.
  it("ticks one account with its box, or all of them with the header box, in one call each", async () => {
    backend.accounts = [acc("alice"), acc("bob", { is_checked: true }), acc("carol")];
    await renderControl();
    await userEvent.click(await screen.findByRole("checkbox", { name: "alice" }));
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: ["alice", "bob"] }]));
    expect(calls("update_nexus_account")).toEqual([]);

    invokeMock.mockClear();
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "alice" })).toBeChecked());
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all" }));
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: ["alice", "bob", "carol"] }]));
  });

  /**
   * Dono, 02/12/2026: o quadradinho só liga ou desliga aquela conta, nunca desmarca as outras — nem quando o clique cai
   * na borda em volta da caixinha (a área de toque dela), que antes era clique na linha e deixava só ela marcada.
   */
  it("the box of an account only flips that account and never clears the others", async () => {
    backend.accounts = [acc("alice", { is_checked: true }), acc("bob", { is_checked: true }), acc("carol"), acc("dave")];
    await renderControl();
    await userEvent.click(await screen.findByRole("checkbox", { name: "carol" }));
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: ["alice", "bob", "carol"] }]));
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "carol" })).toBeChecked());
    await userEvent.click(screen.getByRole("checkbox", { name: "bob" }));
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(2));
    expect(calls("set_nexus_ticked")[1]).toEqual({ usernames: ["alice", "carol"] });

    // O clique na área em volta da caixinha (não na caixinha em si) vale como a caixinha.
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "bob" })).not.toBeChecked());
    const hit = screen.getByRole("checkbox", { name: "dave" }).closest(".nx-check-hit") as HTMLElement;
    expect(hit).not.toBeNull();
    await userEvent.click(hit);
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(3));
    expect(calls("set_nexus_ticked")[2]).toEqual({ usernames: ["alice", "carol", "dave"] });
    // E a conta não foi aberta no painel por isso (não foi clique na linha).
    expect(screen.queryByRole("region", { name: "dave" })).toBeNull();
  });

  it("Deselect all clears every tick in one saved call, and is off when nothing is ticked", async () => {
    backend.accounts = [acc("alice", { is_checked: true }), acc("bob"), acc("carol", { is_checked: true })];
    await renderControl();
    const button = await screen.findByRole("button", { name: "Deselect all" });
    // Fica ao lado do "Select all", no topo da lista.
    expect(button.closest(".nx-accounts-head")).toBe(screen.getByRole("checkbox", { name: "Select all" }).closest(".nx-accounts-head"));
    expect(button).toBeEnabled();
    await userEvent.click(button);
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: [] }]));
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "alice" })).not.toBeChecked());
    expect(screen.getByRole("checkbox", { name: "carol" })).not.toBeChecked();
    expect(backend.accounts.every((a) => !a.is_checked)).toBe(true);
    expect(screen.getByRole("button", { name: "Deselect all" })).toBeDisabled();
  });

  it("a click on a row ticks only that account and opens it in the panel", async () => {
    backend.accounts = [acc("alice", { is_checked: true }), acc("bob", { is_checked: true }), acc("carol")];
    await renderControl();
    await userEvent.click(await screen.findByText("carol"));
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: ["carol"] }]));
    expect(await screen.findByRole("region", { name: "carol" })).toBeInTheDocument();
  });

  // Dono, 06/12/2026: o clique simples continua trocando a seleção por só aquela linha, mas avisa e deixa desfazer.
  it("a single click shows 'Only X selected' with Undo, and Undo restores the previous set saved and on screen", async () => {
    backend.accounts = [acc("alice", { is_checked: true }), acc("bob", { is_checked: true }), acc("carol")];
    await renderControl();
    await userEvent.click(await screen.findByText("carol"));
    const notice = await screen.findByTestId("nx-undo");
    expect(notice).toHaveTextContent("Only carol selected");
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: ["carol"] }]));
    await userEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(2));
    expect(calls("set_nexus_ticked")[1]).toEqual({ usernames: ["alice", "bob"] });
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "alice" })).toBeChecked());
    expect(screen.getByRole("checkbox", { name: "bob" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "carol" })).not.toBeChecked();
    expect(screen.queryByTestId("nx-undo")).toBeNull();
  });

  it("a multi-select (Ctrl+click, Shift+click, a box) does not show the notice", async () => {
    const user = userEvent.setup();
    backend.accounts = [acc("alice"), acc("bob", { is_checked: true }), acc("carol"), acc("dave")];
    await renderControl();
    await user.click(await screen.findByRole("checkbox", { name: "carol" }));
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(1));
    expect(screen.queryByTestId("nx-undo")).toBeNull();
    await user.keyboard("{Control>}");
    await user.click(screen.getByText("alice"));
    await user.keyboard("{/Control}");
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(2));
    expect(screen.queryByTestId("nx-undo")).toBeNull();
    await user.keyboard("{Shift>}");
    await user.click(screen.getByText("dave"));
    await user.keyboard("{/Shift}");
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(3));
    expect(screen.queryByTestId("nx-undo")).toBeNull();
  });

  it("the notice goes away on the next selection change and after a few seconds", async () => {
    backend.accounts = [acc("alice", { is_checked: true }), acc("bob"), acc("carol")];
    await renderControl();
    await userEvent.click(await screen.findByText("bob"));
    expect(await screen.findByTestId("nx-undo")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("checkbox", { name: "carol" }));
    await waitFor(() => expect(screen.queryByTestId("nx-undo")).toBeNull());
  });

  it("the notice disappears by itself after a few seconds", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    backend.accounts = [acc("alice", { is_checked: true }), acc("bob")];
    await renderControl();
    fireEvent.click(await screen.findByText("bob"));
    expect(await screen.findByTestId("nx-undo")).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(7000);
    });
    await waitFor(() => expect(screen.queryByTestId("nx-undo")).toBeNull());
  });

  it("Ctrl+click adds or removes one account and leaves the others", async () => {
    const user = userEvent.setup();
    backend.accounts = [acc("alice"), acc("bob", { is_checked: true }), acc("carol")];
    await renderControl();
    await user.keyboard("{Control>}");
    await user.click(await screen.findByText("alice"));
    await user.keyboard("{/Control}");
    await waitFor(() => expect(calls("set_nexus_ticked")).toEqual([{ usernames: ["alice", "bob"] }]));
  });

  it("Shift+click ticks the range from the last clicked account, in one call", async () => {
    const user = userEvent.setup();
    backend.accounts = [acc("alice"), acc("bob"), acc("carol"), acc("dave")];
    await renderControl();
    await user.click(await screen.findByText("bob"));
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(1));
    await user.keyboard("{Shift>}");
    await user.click(screen.getByText("dave"));
    await user.keyboard("{/Shift}");
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(2));
    expect(calls("set_nexus_ticked")[1]).toEqual({ usernames: ["bob", "carol", "dave"] });
  });

  /** Auditoria B1 (02/12/2026): cada gravação partia do que o backend devolveu da vez anterior, ainda velho. */
  function row(name: string) {
    return screen.getByText(name, { selector: ".nx-row-name" }).closest(".nx-row") as HTMLElement;
  }

  it("dragging over rows quickly keeps every row it crossed", async () => {
    backend.accounts = [acc("alice"), acc("bob"), acc("carol"), acc("dave")];
    await renderControl();
    await screen.findByText("dave", { selector: ".nx-row-name" });
    fireEvent.mouseDown(row("alice"), { button: 0 });
    fireEvent.mouseMove(row("bob"));
    fireEvent.mouseMove(row("carol"));
    fireEvent.mouseMove(row("dave"));
    fireEvent.mouseUp(row("dave"));
    fireEvent.click(row("dave"));
    await waitFor(() => expect(calls("set_nexus_ticked").length).toBeGreaterThan(0));
    await waitFor(() =>
      expect(calls("set_nexus_ticked").slice(-1)[0]).toEqual({ usernames: ["alice", "bob", "carol", "dave"] })
    );
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "dave" })).toBeChecked());
    expect(screen.getByRole("checkbox", { name: "alice" })).toBeChecked();
  });

  it("Ctrl+clicks one after the other add up", async () => {
    backend.accounts = [acc("alice"), acc("bob"), acc("carol")];
    await renderControl();
    await screen.findByText("carol", { selector: ".nx-row-name" });
    fireEvent.click(row("alice"), { ctrlKey: true });
    fireEvent.click(row("carol"), { ctrlKey: true });
    await waitFor(() => expect(calls("set_nexus_ticked")).toHaveLength(2));
    expect(calls("set_nexus_ticked")[1]).toEqual({ usernames: ["alice", "carol"] });
  });

  /** Auditoria B2: o arrasto que volta e solta na linha onde começou não vira clique simples. */
  it("a drag that ends on the row where it started is not a click", async () => {
    backend.accounts = [acc("alice"), acc("bob"), acc("carol")];
    await renderControl();
    await screen.findByText("carol", { selector: ".nx-row-name" });
    fireEvent.mouseDown(row("alice"), { button: 0 });
    fireEvent.mouseMove(row("bob"));
    fireEvent.mouseMove(row("carol"));
    fireEvent.mouseMove(row("alice"));
    fireEvent.mouseUp(row("alice"));
    fireEvent.click(row("alice"));
    await waitFor(() => expect(calls("set_nexus_ticked").length).toBeGreaterThan(0));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(calls("set_nexus_ticked").slice(-1)[0]).toEqual({ usernames: ["alice", "bob", "carol"] });
    expect(calls("set_nexus_ticked")).not.toContainEqual({ usernames: ["alice"] });
  });

  it("Ctrl+A in the list ticks every account", async () => {
    const user = userEvent.setup();
    backend.accounts = [acc("alice"), acc("bob"), acc("carol")];
    await renderControl();
    await user.click(await screen.findByText("alice"));
    await user.keyboard("{Control>}a{/Control}");
    await waitFor(() =>
      expect(calls("set_nexus_ticked")).toContainEqual({ usernames: ["alice", "bob", "carol"] })
    );
  });

  it("edits the selected account: Auto Relaunch, Place ID, Job ID and Auto Execute", async () => {
    // Clicar na linha marca a conta (01/12/2026): as gravações seguintes já vêm com ela marcada.
    backend.accounts = [acc("alice", { place_id: 0, job_id: "", is_checked: true })];
    await renderControl();
    await userEvent.click(await screen.findByText("alice"));
    const section = await screen.findByRole("region", { name: "alice" });

    await userEvent.click(within(section).getByRole("switch", { name: "Auto Relaunch" }));
    await waitFor(() =>
      expect(calls("update_nexus_account")).toContainEqual({ account: { ...acc("alice", { is_checked: true }), auto_relaunch: true } })
    );

    const [place, job] = within(section).getAllByRole("textbox");
    await userEvent.type(place, "606849621");
    fireEvent.blur(place);
    await waitFor(() =>
      expect(calls("update_nexus_account")).toContainEqual({ account: { ...acc("alice", { is_checked: true }), place_id: 606849621 } })
    );
    await userEvent.clear(place);
    await userEvent.type(place, "abc");
    fireEvent.blur(place);
    await waitFor(() =>
      expect(calls("update_nexus_account")).toContainEqual({ account: { ...acc("alice", { is_checked: true }), place_id: 0 } })
    );

    await userEvent.type(job, "job-1");
    fireEvent.blur(job);
    await waitFor(() =>
      expect(calls("update_nexus_account")).toContainEqual({ account: { ...acc("alice", { is_checked: true }), job_id: "job-1" } })
    );

    // Desde 01/12/2026 o Auto Execute é a escolha de scripts da biblioteca (os testes ficam em "scripts" abaixo).
    const disclosure = within(section).getByRole("button", { name: "Auto Execute" });
    expect(disclosure).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(disclosure);
    expect(within(section).getByText("No scripts yet. Create one in Scripts below, then tick it here.")).toBeInTheDocument();
  });

  it("fills the account fields from what the backend has", async () => {
    backend.accounts = [acc("alice", { place_id: 123, job_id: "jj", auto_execute: "x()" })];
    await renderControl();
    await userEvent.click(await screen.findByText("alice"));
    const section = await screen.findByRole("region", { name: "alice" });
    const [place, job] = within(section).getAllByRole("textbox");
    expect(place).toHaveValue("123");
    expect(job).toHaveValue("jj");
  });

  // Decision D8 (15/11/2026): the 2-second refresh used to rewrite Place ID,
  // Job ID and Auto Execute with the backend's values while the user typed.
  it("keeps what the user is typing when the backend refreshes, and saves it on leaving the field", async () => {
    backend.accounts = [acc("alice", { place_id: 1 })];
    await renderControl();
    await waitFor(() => expect(listenMock).toHaveBeenCalledTimes(5));
    await userEvent.click(await screen.findByText("alice"));
    const section = await screen.findByRole("region", { name: "alice" });
    const [place, job] = within(section).getAllByRole("textbox");
    await userEvent.type(place, "99");
    expect(place).toHaveValue("199");

    backend.accounts = [acc("alice", { place_id: 555, job_id: "from-server" })];
    act(() => emitTauriEvent("nexus-account-connected", { username: "alice" }));
    // The field nobody is in follows the backend; the one being typed in does not.
    await waitFor(() => expect(job).toHaveValue("from-server"));
    expect(place).toHaveValue("199");

    fireEvent.blur(place);
    await waitFor(() =>
      expect(calls("update_nexus_account")).toContainEqual({
        account: acc("alice", { place_id: 199, job_id: "from-server" }),
      })
    );
  });

  it("sends the command line as typed and clears it", async () => {
    await renderControl();
    const command = screen.getByRole("textbox", { name: "Command" });
    await userEvent.type(command, "teleport 1818 abc{Enter}");
    await waitFor(() => expect(calls("nexus_send_command")).toEqual([{ message: "teleport 1818 abc" }]));
    expect(command).toHaveValue("");

    await userEvent.type(command, "  ");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(calls("nexus_send_command")).toHaveLength(1);

    await userEvent.clear(command);
    await userEvent.type(command, " mute");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(calls("nexus_send_command")).toContainEqual({ message: " mute" }));
  });

  // O painel Script virou o editor em abas da biblioteca (01/12/2026).
  it("runs the open script tab on the ticked accounts as `execute <script>`", async () => {
    backend.scripts = [
      { id: "a", name: "Farm", content: "print('a')" },
      { id: "b", name: "Sell", content: "sell()" },
    ];
    backend.accounts = [acc("alice", { is_checked: true, status: "Online" })];
    await renderControl();
    expect(await screen.findByRole("tab", { name: "Farm" })).toHaveAttribute("aria-selected", "true");
    await userEvent.click(screen.getByRole("button", { name: "Run on ticked" }));
    await waitFor(() => expect(calls("nexus_send_command")).toEqual([{ message: "execute print('a')" }]));

    await userEvent.click(screen.getByRole("tab", { name: "Sell" }));
    await userEvent.click(screen.getByRole("button", { name: "Run on ticked" }));
    await waitFor(() => expect(calls("nexus_send_command")).toContainEqual({ message: "execute sell()" }));
  });

  // Teste no exe (02/12/2026): sem ninguém marcado e conectado, o "Run on ticked" não dava retorno nenhum.
  it("says so when no ticked account is connected, and sends nothing", async () => {
    backend.scripts = [{ id: "a", name: "Farm", content: "print('a')" }];
    backend.accounts = [acc("alice", { is_checked: true, status: "Offline" })];
    const { store } = await renderControl();
    await userEvent.click(await screen.findByRole("button", { name: "Run on ticked" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith(expect.stringContaining("No ticked account is connected")));
    expect(calls("nexus_send_command")).toEqual([]);
  });

  it("creates a script from the empty library and opens its tab", async () => {
    await renderControl();
    await userEvent.click(await screen.findByRole("button", { name: "New script" }));
    await waitFor(() => expect(calls("save_nexus_script")).toEqual([{ id: null, name: "Script 1", content: "" }]));
    expect(await screen.findByRole("tab", { name: "Script 1" })).toHaveAttribute("aria-selected", "true");
  });

  it("chooses, from the script, which accounts run it on connect", async () => {
    backend.scripts = [{ id: "a", name: "Farm", content: "farm()" }];
    backend.accounts = [acc("alice"), acc("bob", { auto_scripts: ["a"] })];
    await renderControl();
    const button = await screen.findByRole("button", { name: "Runs on connect for: 1 accounts" });
    await userEvent.click(button);
    const group = screen.getByRole("group", { name: "Runs on connect for" });
    await userEvent.click(within(group).getByRole("checkbox", { name: "alice" }));
    await waitFor(() =>
      expect(calls("set_nexus_script_accounts")).toEqual([{ id: "a", usernames: ["bob", "alice"] }])
    );
    expect(await screen.findByRole("button", { name: "Runs on connect for: 2 accounts" })).toBeInTheDocument();
  });

  it("ticks a library script in the account's Auto Execute, the same data seen from the account", async () => {
    backend.scripts = [{ id: "a", name: "Farm", content: "farm()" }, { id: "b", name: "Sell", content: "sell()" }];
    backend.accounts = [acc("alice", { is_checked: true, auto_scripts: ["b"] })];
    await renderControl();
    await userEvent.click(await screen.findByText("alice", { selector: ".nx-row-name" }));
    const section = await screen.findByRole("region", { name: "alice" });
    await userEvent.click(within(section).getByRole("button", { name: "Auto Execute" }));
    const group = within(section).getByRole("group", { name: "Scripts that run when this account connects" });
    expect(within(group).getByRole("checkbox", { name: "Sell" })).toBeChecked();
    await userEvent.click(within(group).getByRole("checkbox", { name: "Farm" }));
    // Pelo comando próprio, não pelo update da conta inteira (auditoria R2, 02/12/2026).
    await waitFor(() => expect(calls("set_nexus_account_scripts")).toEqual([{ username: "alice", ids: ["b", "a"] }]));
  });

  /** Texto livre que não migrou (biblioteca ilegível): continua à vista e editável, nada se perde. */
  it("keeps showing an old free-text Auto Execute that was not migrated", async () => {
    backend.accounts = [acc("alice", { is_checked: true, auto_execute: "old()" })];
    await renderControl();
    await userEvent.click(await screen.findByText("alice", { selector: ".nx-row-name" }));
    const section = await screen.findByRole("region", { name: "alice" });
    await userEvent.click(within(section).getByRole("button", { name: "Auto Execute" }));
    const text = within(section).getByRole("textbox", { name: "Auto Execute" });
    expect(text).toHaveValue("old()");
    await userEvent.type(text, "2");
    fireEvent.blur(text);
    await waitFor(() =>
      expect(calls("update_nexus_account")).toContainEqual({ account: { ...acc("alice", { is_checked: true }), auto_execute: "old()2" } })
    );
  });

  it("draws the controls a client created and reports their use", async () => {
    backend.elements = [
      { name: "Go", element_type: "Button", content: "Go!", size: null, margin: null, decimal_places: null, increment: null, value: "Go!", is_newline: false },
      { name: "__newline_1", element_type: "NewLine", content: "", size: null, margin: null, decimal_places: null, increment: null, value: "", is_newline: true },
      { name: "Box", element_type: "TextBox", content: "start", size: [120, 20], margin: null, decimal_places: null, increment: null, value: "start", is_newline: false },
      { name: "Num", element_type: "Numeric", content: "5", size: null, margin: null, decimal_places: 0, increment: "1", value: "5", is_newline: false },
      { name: "Lbl", element_type: "Label", content: "Hello label", size: null, margin: null, decimal_places: null, increment: null, value: "", is_newline: false },
    ];
    await renderControl();
    await userEvent.click(await screen.findByRole("button", { name: "Go!" }));
    await waitFor(() => expect(calls("nexus_send_command")).toEqual([{ message: "ButtonClicked:Go" }]));

    const box = screen.getByRole("textbox", { name: "Box" });
    expect(box).toHaveValue("start");
    fireEvent.change(box, { target: { value: "typed" } });
    await waitFor(() => expect(calls("set_nexus_element_value")).toContainEqual({ name: "Box", value: "typed" }));

    const num = screen.getByRole("textbox", { name: "Num" });
    expect(num).toHaveValue("5");
    fireEvent.change(num, { target: { value: "7" } });
    await waitFor(() => expect(calls("set_nexus_element_value")).toContainEqual({ name: "Num", value: "7" }));

    expect(screen.getByText("Hello label")).toBeInTheDocument();
  });

  it("shows the output log, appends nexus-log events and clears it", async () => {
    backend.log = ["first"];
    await renderControl();
    const log = await screen.findByRole("log", { name: "Output" });
    expect(await within(log).findByText("first")).toBeInTheDocument();
    await waitFor(() => expect(listenMock).toHaveBeenCalledTimes(5));
    act(() => emitTauriEvent("nexus-log", { message: "from client" }));
    expect(await within(log).findByText("from client")).toBeInTheDocument();

    backend.log = [];
    const outputHead = screen.getByRole("button", { name: "Output" }).parentElement as HTMLElement;
    await userEvent.click(within(outputHead).getByRole("button", { name: "Clear" }));
    await waitFor(() => expect(calls("clear_nexus_log")).toHaveLength(1));
    expect(await within(log).findByText("No output")).toBeInTheDocument();
  });

  it("refreshes when a client connects", async () => {
    await renderControl();
    await waitFor(() => expect(listenMock).toHaveBeenCalledTimes(5));
    backend.accounts = [acc("late", { status: "Online" })];
    act(() => emitTauriEvent("nexus-account-connected", { username: "late" }));
    expect(await screen.findByText("late")).toBeInTheDocument();
  });

  it("offers Copy the Job ID and Remove on right click", async () => {
    backend.accounts = [acc("alice", { status: "Online", in_game_job_id: "job-full-id" })];
    await renderControl();
    fireEvent.contextMenu(await screen.findByText("alice"));
    const menu = screen.getByRole("menu");
    await userEvent.click(within(menu).getByRole("menuitem", { name: "Copy the Job ID" }));
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith("job-full-id");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();

    const list = screen.getByRole("complementary", { name: "Accounts" });
    fireEvent.contextMenu(within(list).getByText("alice"));
    await userEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Remove" }));
    await waitFor(() => expect(calls("remove_nexus_accounts")).toEqual([{ usernames: ["alice"] }]));
  });

  it("masks the usernames when names are hidden", async () => {
    backend.accounts = [acc("secretnexus")];
    await renderControl(undefined, { hideUsernames: true, hiddenNameLetters: 0 });
    expect(await screen.findByText("************")).toBeInTheDocument();
    expect(screen.queryByText("secretnexus")).not.toBeInTheDocument();
  });
});

describe("Nexus page: settings tab", () => {
  const configured = {
    AccountControl: {
      StartOnLaunch: "true",
      AllowExternalConnections: "false",
      InternetCheck: "false",
      UsePresence: "true",
      RelaunchDelay: "45",
      LauncherDelay: "9",
      NexusPort: "6000",
      AutoMinimizeEnabled: "false",
      AutoMinimizeInterval: "15",
      AutoCloseEnabled: "true",
      AutoCloseInterval: "5",
      AutoCloseType: "1",
      MaxInstances: "3",
    },
  };

  function updates() {
    return calls("update_setting");
  }

  it("shows the [AccountControl] values and saves each change right away", async () => {
    renderPage(configured);
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));

    expect(screen.getByRole("switch", { name: "Start with the app" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("switch", { name: "Use the presence API" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("textbox", { name: "Port" })).toHaveValue("6000");
    expect(screen.getByRole("textbox", { name: "Relaunch Delay" })).toHaveValue("45");
    expect(screen.getByRole("textbox", { name: "Max Instances" })).toHaveValue("3");

    await userEvent.click(screen.getByRole("switch", { name: "Let other devices connect" }));
    await waitFor(() =>
      expect(updates()).toContainEqual({ section: "AccountControl", key: "AllowExternalConnections", value: "true" })
    );
    await userEvent.click(screen.getByRole("switch", { name: "Check the connection before launching" }));
    await waitFor(() =>
      expect(updates()).toContainEqual({ section: "AccountControl", key: "InternetCheck", value: "true" })
    );

    const port = screen.getByRole("textbox", { name: "Port" });
    await userEvent.clear(port);
    await userEvent.type(port, "7000");
    fireEvent.blur(port);
    await waitFor(() => {
      const ports = updates().filter((u) => (u as { key: string }).key === "NexusPort");
      expect(ports[ports.length - 1]).toEqual({ section: "AccountControl", key: "NexusPort", value: "7000" });
    });
  });

  it("uses the documented fallbacks when the section is missing", async () => {
    renderPage({});
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(screen.getByRole("switch", { name: "Start with the app" })).toHaveAttribute("aria-checked", "false");
    expect(screen.getByRole("textbox", { name: "Port" })).toHaveValue("5242");
    expect(screen.getByRole("textbox", { name: "Relaunch Delay" })).toHaveValue("30");
    expect(screen.getByRole("textbox", { name: "Launcher Delay" })).toHaveValue("9");
  });

  it("shows the interval of Auto Minimize and the Auto Close options only when on", async () => {
    renderPage(configured);
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));
    // Auto Close is on: interval, type and max instances are visible.
    expect(screen.getByRole("button", { name: "Type" })).toHaveTextContent("Global");
    expect(screen.getAllByRole("textbox", { name: "Interval" })).toHaveLength(1);

    await userEvent.click(screen.getByRole("switch", { name: "Minimize Roblox on its own" }));
    await waitFor(() =>
      expect(updates()).toContainEqual({ section: "AccountControl", key: "AutoMinimizeEnabled", value: "true" })
    );
    expect(screen.getAllByRole("textbox", { name: "Interval" })).toHaveLength(2);

    await userEvent.click(screen.getByRole("button", { name: "Type" }));
    await userEvent.click(screen.getByRole("button", { name: "Per Instance" }));
    await waitFor(() =>
      expect(updates()).toContainEqual({ section: "AccountControl", key: "AutoCloseType", value: "0" })
    );

    await userEvent.click(screen.getByRole("switch", { name: "Close Roblox on its own" }));
    await waitFor(() =>
      expect(updates()).toContainEqual({ section: "AccountControl", key: "AutoCloseEnabled", value: "false" })
    );
    expect(screen.queryByRole("textbox", { name: "Max Instances" })).not.toBeInTheDocument();
  });
});

// A antiga aba Help: o endereço e os comandos foram para o Control (em "Commands"); o Nexus.lua e a
// documentação, para o Setup.
describe("Nexus page: commands and Nexus.lua", () => {
  it("shows the address with the live port, or the configured one while stopped", async () => {
    await renderControl({ AccountControl: { NexusPort: "6100" } });
    await userEvent.click(screen.getByRole("button", { name: "Commands" }));
    expect(await screen.findByText("ws://localhost:6100/Nexus")).toBeInTheDocument();

    cleanup();
    backend.status = { running: true, port: 5300, connected_count: 0 };
    await renderControl({ AccountControl: { NexusPort: "6100" } });
    await userEvent.click(screen.getByRole("button", { name: "Commands" }));
    expect(await screen.findByText("ws://localhost:5300/Nexus")).toBeInTheDocument();
  });

  it("lists the client commands", async () => {
    await renderControl();
    await userEvent.click(screen.getByRole("button", { name: "Commands" }));
    for (const command of ["execute <script>", "teleport <placeId> [jobId]", "rejoin", "mute", "unmute", "performance [fps]"]) {
      expect(screen.getByText(command)).toBeInTheDocument();
    }
  });

  it("saves Nexus.lua, copies the path and says where it went", async () => {
    backend.overrides.export_nexus_lua = () => "C:/MultiAlt/Nexus.lua";
    const { store } = renderPage();
    await openStep("Put Nexus.lua in your automation tool");
    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith("Nexus.lua saved in C:/MultiAlt/Nexus.lua (path copied)")
    );
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith("C:/MultiAlt/Nexus.lua");
  });

  it("still reports the path when the clipboard refuses, and the folder when there is no path", async () => {
    setClipboard(vi.fn(async () => { throw new Error("denied"); }));
    backend.overrides.export_nexus_lua = () => "C:/MultiAlt/Nexus.lua";
    const { store } = renderPage();
    await openStep("Put Nexus.lua in your automation tool");
    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("Nexus.lua saved in C:/MultiAlt/Nexus.lua"));

    backend.overrides.export_nexus_lua = () => "  ";
    await openStep("Put Nexus.lua in your automation tool");
    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua again" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("Nexus.lua saved in the app folder"));

    backend.overrides.export_nexus_lua = () => {
      throw "Nexus is disabled in this build";
    };
    await openStep("Put Nexus.lua in your automation tool");
    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua again" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith("Could not save Nexus.lua: Nexus is disabled in this build")
    );
  });

  // Auditoria B1 (01/12/2026): docs/ não vai para o repositório aberto, e o link dava 404. O Setup explica o fluxo e o
  // Control lista os comandos; nenhum botão leva à documentação.
  it("links to no documentation page", async () => {
    renderPage();
    await screen.findByTestId("nexus-setup");
    expect(screen.queryByRole("button", { name: "Documentation" })).not.toBeInTheDocument();
    expect(REPO_URL).toContain("github.com");
  });

  /** Auditoria B2: quem cola `usuario:senha` gravava a senha como nome. */
  it("adds only Roblox usernames typed in Control and says how many it refused, without showing them", async () => {
    const { store } = await renderControl();
    await userEvent.type(screen.getByRole("textbox", { name: "Usernames" }), "good_one, bob:hunter2, x{Enter}");
    await waitFor(() => expect(calls("add_nexus_account")).toEqual([{ username: "good_one" }]));
    const toasts = vi.mocked(store.addToast).mock.calls.map((c) => String(c[0]));
    expect(toasts).toContain("Left out, not a Roblox username (3 to 20 letters, numbers or _): 2");
    expect(toasts.join(" ")).not.toContain("hunter2");
  });
});
