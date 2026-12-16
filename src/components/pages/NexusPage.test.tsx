import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

import { NexusPage } from "./NexusPage";
import { setStore } from "../../test-utils/renderWithStore";
import { resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import { loadNexusSetupMarks } from "../nexus/NexusSetup";

/** Estado do servidor devolvido pelo backend em cada teste. */
let nexusStatus = { running: false, port: null as number | null, connected_count: 0 };

function renderDialog() {
  const store = setStore({});
  const onLeave = vi.fn();
  render(<NexusPage active onLeave={onLeave} />);
  return { store, onLeave };
}

/** Abre uma aba da página (Setup, Control, Settings). */
async function openTab(name: string) {
  await userEvent.click(await screen.findByRole("button", { name }));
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
  nexusStatus = { running: false, port: null, connected_count: 0 };
  setInvokeHandler((cmd) => {
    switch (cmd) {
      case "get_nexus_status":
        return nexusStatus;
      case "get_nexus_accounts":
      case "get_nexus_elements":
      case "get_nexus_log":
        return [];
      default:
        return undefined;
    }
  });
});

afterEach(cleanup);

describe("NexusPage — identidade", () => {
  it("renders nothing while another page is open", () => {
    setStore({});
    const { container } = render(<NexusPage active={false} onLeave={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
  });

  it("names itself Nexus in the header, matching the sidebar item", () => {
    renderDialog();
    expect(screen.getByRole("heading", { name: "Nexus" })).toBeInTheDocument();
  });

  it("says what it is for in a subtitle, not in the title", () => {
    renderDialog();
    const subtitle = screen.getByText("Connect other tools and automations to MultiAlt");
    expect(subtitle.tagName).not.toMatch(/^H[12]$/);
  });
});

/**
 * O que a antiga aba Help explicava mora agora no Setup (o passo a passo) e no Control (comandos e endereço):
 * o dono e um cliente com 71 contas não entendiam o fluxo com o executor (01/12/2026).
 */
describe("NexusPage — o Setup explica o pré-requisito", () => {
  it("opens on Setup while nothing is set up", async () => {
    renderDialog();
    expect(await screen.findByTestId("nexus-setup")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Setup" })).toHaveAttribute("aria-pressed", "true");
  });

  it("says it connects other tools and automations and that the app only listens", async () => {
    renderDialog();
    expect(await screen.findByText(/Connect your own scripts/i)).toBeInTheDocument();
    expect(screen.getByText(/only listens on your PC/i)).toBeInTheDocument();
  });

  it("names the WebSocket requirement among the reasons an account does not connect", async () => {
    renderDialog();
    await openStep("Open an account and let it connect");
    expect(screen.getByText(/support WebSockets/i)).toBeInTheDocument();
  });

  it("shows the address the clients connect to under Commands, using the live port", async () => {
    nexusStatus = { running: true, port: 5300, connected_count: 0 };
    renderDialog();
    await openTab("Control");
    await userEvent.click(screen.getByRole("button", { name: "Commands" }));
    expect(await screen.findByText("ws://localhost:5300/Nexus")).toBeInTheDocument();
  });

  it("puts the Save Nexus.lua button in the step that says where the file goes", async () => {
    renderDialog();
    await openStep("Put Nexus.lua in your automation tool");
    expect(screen.getByRole("button", { name: "Save Nexus.lua" })).toBeInTheDocument();
    expect(screen.getByText(/Copy the file into your tool's autoexec folder/i)).toBeInTheDocument();
  });

  /**
   * O clique gravava o arquivo, copiava o caminho e nao dizia nada: sucesso era
   * silencio e erro era engolido por um `catch {}` vazio.
   */
  it("says where the file went, and says when it failed", async () => {
    setInvokeHandler((cmd) => {
      if (cmd === "export_nexus_lua") return "C:/RAM/Nexus.lua";
      if (cmd === "get_nexus_status") return { running: false, port: null, connected_count: 0 };
      return [];
    });
    const { store } = renderDialog();
    await openStep("Put Nexus.lua in your automation tool");

    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith(expect.stringContaining("C:/RAM/Nexus.lua"))
    );
    // O passo pronto mostra onde o arquivo ficou.
    expect(await screen.findByText("Saved in C:/RAM/Nexus.lua")).toBeInTheDocument();

    setInvokeHandler((cmd) => {
      if (cmd === "export_nexus_lua") throw new Error("feature nexus desligada");
      if (cmd === "get_nexus_status") return { running: false, port: null, connected_count: 0 };
      return [];
    });
    await openStep("Put Nexus.lua in your automation tool");
    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua again" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith(expect.stringMatching(/Não foi possível|Could not|failed/i))
    );
  });

  /**
   * Se o comando devolver vazio (ou algo que nao e string), a frase "salvo em
   * {{path}}" fica pendurada sem caminho.
   */
  it("does not leave a dangling path when the command returns nothing", async () => {
    setInvokeHandler((cmd) => {
      if (cmd === "export_nexus_lua") return "";
      if (cmd === "get_nexus_status") return { running: false, port: null, connected_count: 0 };
      return [];
    });
    const { store } = renderDialog();
    await openStep("Put Nexus.lua in your automation tool");

    await userEvent.click(screen.getByRole("button", { name: "Save Nexus.lua" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalled());
    const chamadas = vi.mocked(store.addToast).mock.calls;
    const mensagem = String(chamadas[chamadas.length - 1][0]);
    expect(mensagem).not.toMatch(/in\s*(\(|$)/);
    expect(mensagem).not.toMatch(/\s{2}/);
    expect(mensagem).toMatch(/Nexus\.lua/);
  });

  it("warns that only accounts already in the list may connect", async () => {
    renderDialog();
    await openStep("Choose the accounts");
    expect(screen.getByText(/exact Roblox username/i)).toBeInTheDocument();
  });
});

describe("NexusPage — página", () => {
  // Revisão do dono (07/12/2026): o liga/desliga é o cartão padrão
  // (ModeStatusBar, o do Discord alerts), não um botão solto no cabeçalho.
  it("turns on and off from the same on/off card as Discord alerts", () => {
    renderDialog();
    const header = screen.getByRole("heading", { level: 1, name: "Nexus" }).closest("header") as HTMLElement;
    expect(within(header).queryByRole("button", { name: "Start" })).toBeNull();
    const card = screen.getByTestId("nexus-status");
    expect(card).toHaveClass("afk-bar");
    expect(card).toHaveTextContent("Nexus is off");
    expect(within(card).getByRole("button", { name: "Turn on Nexus" })).toBeInTheDocument();
  });

  it("volta para a lista de contas com Escape", async () => {
    const { onLeave } = renderDialog();
    await userEvent.keyboard("{Escape}");
    expect(onLeave).toHaveBeenCalledTimes(1);
  });
});

describe("NexusPage — nomes ocultos", () => {
  /** As contas do Nexus são as do usuário; a lista mostrava o username com "Names hidden". */
  it("a lista de contas sai mascarada", async () => {
    setInvokeHandler((cmd) => {
      switch (cmd) {
        case "get_nexus_status":
          return nexusStatus;
        case "get_nexus_accounts":
          return [
            {
              username: "secretnexus",
              auto_execute: "",
              place_id: 0,
              job_id: "",
              relaunch_delay: 30,
              auto_relaunch: false,
              is_checked: false,
              status: "",
              in_game_job_id: "",
            },
          ];
        case "get_nexus_elements":
        case "get_nexus_log":
          return [];
        default:
          return undefined;
      }
    });
    setStore({ hideUsernames: true, hiddenNameLetters: 0 });
    render(<NexusPage active onLeave={vi.fn()} />);
    await openTab("Control");
    expect(await screen.findByText("************")).toBeInTheDocument();
    expect(screen.queryByText("secretnexus")).not.toBeInTheDocument();
  });
});

/**
 * Ideia 69 (02/12/2026): o Nexus.lua salvo ficava com a porta 5242 para sempre e nada avisava quando a porta ou a
 * senha mudavam depois. A página avisa e salva de novo num clique.
 */
describe("NexusPage — Nexus.lua salvo com outra porta ou senha", () => {
  function withScriptState(state: Record<string, unknown>, onExport?: () => void) {
    setInvokeHandler((cmd) => {
      switch (cmd) {
        case "get_nexus_status":
          return nexusStatus;
        case "get_nexus_lua_state":
          return state;
        case "export_nexus_lua":
          onExport?.();
          return "C:/MultiAlt/Nexus.lua";
        case "get_nexus_accounts":
        case "get_nexus_elements":
        case "get_nexus_log":
          return [];
        default:
          return undefined;
      }
    });
  }

  it("says nothing when the file was never saved by this version", async () => {
    withScriptState({ exported: false, path: "", exported_port: null, port_changed: false, password_changed: false });
    renderDialog();
    await screen.findByTestId("nexus-setup");
    expect(screen.queryByTestId("nexus-lua-stale")).not.toBeInTheDocument();
  });

  it("warns that the saved file connects to the old port and saves it again", async () => {
    const state = { exported: true, path: "C:/x", exported_port: 5242, port_changed: true, password_changed: false };
    withScriptState(state, () => {
      state.port_changed = false;
    });
    const { store } = renderDialog();
    const notice = await screen.findByTestId("nexus-lua-stale");
    expect(notice).toHaveTextContent("port 5242");
    await userEvent.click(screen.getAllByRole("button", { name: "Save Nexus.lua again" })[0]);
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith(expect.stringContaining("C:/MultiAlt/Nexus.lua")));
    await waitFor(() => expect(screen.queryByTestId("nexus-lua-stale")).not.toBeInTheDocument());
  });

  it("warns when only the password changed", async () => {
    withScriptState({ exported: true, path: "", exported_port: 5242, port_changed: false, password_changed: true });
    renderDialog();
    expect(await screen.findByTestId("nexus-lua-stale")).toHaveTextContent(/password changed/);
  });

  it("shows the warning on the Control tab too", async () => {
    withScriptState({ exported: true, path: "", exported_port: 5242, port_changed: true, password_changed: false });
    renderDialog();
    await openTab("Control");
    expect(await screen.findByTestId("nexus-lua-stale")).toBeInTheDocument();
  });
});

/** Teste no exe (02/12/2026): a porta mudou com o Nexus ligado e ele continuava ouvindo na velha, sem aviso. */
describe("NexusPage — port changed while Nexus is on", () => {
  it("says Nexus still listens on the old port until it restarts, and restarts on a click", async () => {
    nexusStatus = { running: true, port: 5242, connected_count: 0 };
    let listening = 5242;
    setInvokeHandler((cmd) => {
      switch (cmd) {
        case "get_nexus_status":
          return { running: true, port: listening, connected_count: 0 };
        case "stop_nexus_server":
          return null;
        case "start_nexus_server":
          listening = 6000;
          return 6000;
        case "get_nexus_accounts":
        case "get_nexus_elements":
        case "get_nexus_log":
          return [];
        default:
          return undefined;
      }
    });
    setStore({ settings: { AccountControl: { NexusPort: "6000" } } });
    render(<NexusPage active onLeave={vi.fn()} />);
    const notice = await screen.findByTestId("nexus-port-restart");
    expect(notice).toHaveTextContent("5242");
    expect(notice).toHaveTextContent("6000");
    await userEvent.click(screen.getByRole("button", { name: "Restart Nexus" }));
    await waitFor(() => expect(screen.queryByTestId("nexus-port-restart")).not.toBeInTheDocument());
  });

  it("says nothing while the server listens on the configured port", async () => {
    nexusStatus = { running: true, port: 5242, connected_count: 0 };
    setStore({ settings: { AccountControl: { NexusPort: "5242" } } });
    render(<NexusPage active onLeave={vi.fn()} />);
    await screen.findByTestId("nexus-setup");
    expect(screen.queryByTestId("nexus-port-restart")).not.toBeInTheDocument();
  });
});

/** Teste no exe (02/12/2026): com o setup pronto, o diagnóstico só aparecia atrás do "Change" do passo 4. */
describe("NexusPage — the diagnosis on the Control tab", () => {
  it("shows why accounts do not connect on Control too", async () => {
    nexusStatus = { running: true, port: 5242, connected_count: 0 };
    setInvokeHandler((cmd) => {
      switch (cmd) {
        case "get_nexus_status":
          return nexusStatus;
        case "get_nexus_accounts":
          return [{ username: "alice", auto_execute: "", job_id: "", status: "Offline", in_game_job_id: "", place_id: 0, relaunch_delay: 30, auto_relaunch: false, is_checked: false }];
        case "get_nexus_diagnosis":
          return {
            running: true,
            port: 5242,
            accounts: [{ username: "alice", connected: false, executor: null, client_open: false, refusal: null }],
            strangers: [],
          };
        case "get_nexus_elements":
        case "get_nexus_log":
          return [];
        default:
          return undefined;
      }
    });
    setStore({});
    render(<NexusPage active onLeave={vi.fn()} />);
    await openTab("Control");
    await userEvent.click(await screen.findByRole("button", { name: /Not connecting\?/ }));
    expect(await screen.findByTestId("nexus-diagnosis")).toHaveTextContent("Roblox is not open for this account.");
  });
});
