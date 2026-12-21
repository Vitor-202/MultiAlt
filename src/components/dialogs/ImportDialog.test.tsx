import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());

import { IMPORT_PAUSE_SECONDS, ImportDialog, USERPASS_PAUSE_SECONDS, isAccountDataFileName } from "./ImportDialog";
import { setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";
import { resetPromptMocks } from "../../test-utils/promptMocks";

const COOKIE =
  "_|WARNING:-DO-NOT-SHARE-THIS.--Sharing-this-will-allow-someone-to-log-in-as-you-and-to-steal-your-ROBUX-and-items.|TOKEN";

function renderDialog() {
  const store = setStore({ accounts: [] });
  const onClose = vi.fn();
  render(<ImportDialog open onClose={onClose} defaultTab="cookie" />);
  return { store, onClose };
}

describe("USERPASS_PAUSE_SECONDS (3.3.1: a fixed 8 s between username:password logins)", () => {
  it("is 8 seconds, not drawn", () => {
    expect(USERPASS_PAUSE_SECONDS).toBe(8);
  });
});

beforeEach(() => {
  IMPORT_PAUSE_SECONDS.value = 0;
  resetTauriMocks();
  resetPromptMocks();
});

afterEach(cleanup);

/**
 * O cookie `.ROBLOSECURITY` é a sessão inteira da conta: quem o tem entra como
 * ela, sem senha e sem verificação em duas etapas (`api/auth.rs:45`,
 * `validate_cookie` manda só o cookie e recebe a conta). A tela pedia o dado
 * sem dizer o que era, onde achar nem o que ele entrega.
 */
describe("ImportDialog — the cookie tab explains the cookie", () => {
  it("says the cookie signs in as the account, with no password", () => {
    renderDialog();
    expect(screen.getByText(/signed in as that account/i)).toBeInTheDocument();
  });

  it("says where to find it in the browser", () => {
    renderDialog();
    const where = screen.getByText(/DevTools/);
    expect(where).toHaveTextContent(/Application/);
    expect(where).toHaveTextContent(/Cookies/);
  });

  /**
   * A caixa passou a aceitar `username:password:cookie`, e a senha é mais do
   * que a sessão: troca e-mail e senha, e sair de todas as sessões não a
   * revoga. O aviso que falava só do cookie subestimava o que está em jogo.
   */
  it("says the password raises the stakes over the cookie alone", () => {
    renderDialog();
    const warning = screen.getByText(/also saves the password/i);
    expect(warning).toHaveTextContent(/email and password/i);
    expect(warning).toHaveTextContent(/AccountData\.json/);
  });

  /**
   * A7 do checkup: desde a criptografia do vault, o `AccountData.json` e cifrado
   * **sempre** — com a chave do aparelho, ou com a senha do app. O aviso dizia
   * "encrypted only if you set an app password" e contradizia a tela de
   * criptografia justamente no momento em que o dono decide colar senhas.
   */
  it("does not claim the account file is only encrypted with an app password", () => {
    renderDialog();
    const warning = screen.getByText(/also saves the password/i);
    expect(warning).not.toHaveTextContent(/only if you set an app password/i);
    expect(warning).toHaveTextContent(/always encrypted/i);
    expect(warning).toHaveTextContent(/this device's key/i);
    expect(warning).toHaveTextContent(/app password if you set one/i);
  });

  it("offers the username:password:cookie format in the hint", () => {
    renderDialog();
    expect(
      screen.getByText(/Paste one \.ROBLOSECURITY cookie per line, or one username:password:cookie/)
    ).toBeInTheDocument();
  });
});

describe("ImportDialog — importing cookies", () => {
  it("validates and adds one account per pasted line", async () => {
    setInvokeMap({ validate_cookie: { user_id: 5, name: "alt_one" } });
    const { store } = renderDialog();

    await userEvent.type(screen.getByRole("textbox"), COOKIE);
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("add_account", {
        securityToken: COOKIE,
        username: "alt_one",
        userId: 5,
      })
    );
    expect(store.loadAccounts).toHaveBeenCalled();
  });

  /** O resultado "Added <nome>" ficava com o nome real com "Names hidden" ligado. */
  it("masks the imported name in the results while names are hidden", async () => {
    setInvokeMap({ validate_cookie: { user_id: 5, name: "secret_alt" } });
    setStore({ accounts: [], hideUsernames: true, hiddenNameLetters: 0 });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="cookie" />);

    await userEvent.type(screen.getByRole("textbox"), COOKIE);
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    expect(await screen.findByText("Added ************")).toBeInTheDocument();
    // O backend continua recebendo o nome de verdade.
    expect(invokeMock).toHaveBeenCalledWith("add_account", {
      securityToken: COOKIE,
      username: "secret_alt",
      userId: 5,
    });
    expect(document.body.textContent).not.toContain("secret_alt");
  });

  /**
   * O cookie tem `:` dentro dele (`_|WARNING:-DO-NOT-SHARE...`): um
   * `split(":")` ingênuo manda `_|WARNING` como cookie e grava credencial
   * quebrada. O corte é pelo lugar onde o cookie começa, não pelos dois-pontos.
   */
  it("imports username:password:cookie without cutting the cookie in half", async () => {
    setInvokeMap({ validate_cookie: { user_id: 7, name: "name_from_roblox" } });
    renderDialog();

    fireEvent.change(screen.getByRole("textbox"), {
      // O nome da linha difere só em maiúsculas: é a mesma conta.
      target: { value: `Name_From_Roblox:hunter2:${COOKIE}` },
    });
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("add_account", {
        securityToken: COOKIE,
        username: "name_from_roblox",
        userId: 7,
        password: "hunter2",
      })
    );
    expect(invokeMock).toHaveBeenCalledWith("validate_cookie", { cookie: COOKIE });
  });

  /**
   * Regra 3 das senhas (CLAUDE.md): só grava senha que se sabe ser desta
   * conta. Uma linha `alt_two:hunter2:<cookie da conta B>` gravava `hunter2`
   * na conta B — senha de outra identidade, que se perde quando a sessão cair.
   * O cookie é da B (ela entra), mas sem a senha da linha, e a tela diz por quê.
   */
  it("does not store the line's password on the account the cookie belongs to when the names differ", async () => {
    setInvokeMap({ validate_cookie: { user_id: 7, name: "someone_else" } });
    renderDialog();

    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: `alt_two:hunter2:${COOKIE}` },
    });
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("add_account", {
        securityToken: COOKIE,
        username: "someone_else",
        userId: 7,
      })
    );
    expect(
      await screen.findByText(/cookie in this line belongs to someone_else, not alt_two/i)
    ).toBeInTheDocument();
  });

  /**
   * Conta que já existe não passa pelo `add_account`, então a senha da linha
   * **não** é gravada. "already exists" sozinho deixava pensar que foi.
   */
  it("says the password was not stored when the account already exists", async () => {
    setInvokeMap({ validate_cookie: { user_id: 5, name: "alt_one" } });
    setStore({ accounts: [{ UserID: 5, Username: "alt_one" } as never] });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="cookie" />);

    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: `alt_one:hunter2:${COOKIE}` },
    });
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    await waitFor(() =>
      expect(screen.getByText(/password in this line was not stored/i)).toBeInTheDocument()
    );
    expect(invokeMock).not.toHaveBeenCalledWith("add_account", expect.anything());
  });

  it("skips a line that has only username:password, instead of importing half a credential", async () => {
    // O nome gravado é o que `validate_cookie` devolve, não o da linha.
    setInvokeMap({ validate_cookie: { user_id: 9, name: "name_from_roblox" } });
    renderDialog();

    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: `alt_three:hunter2\nname_from_roblox:hunter2:${COOKIE}` },
    });
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    await waitFor(() => expect(screen.getByText(/no cookie in this line/i)).toBeInTheDocument());
    // A linha completa depois dela continua entrando: pular não é abortar.
    expect(invokeMock).toHaveBeenCalledWith("add_account", {
      securityToken: COOKIE,
      username: "name_from_roblox",
      userId: 9,
      password: "hunter2",
    });
    const validated = invokeMock.mock.calls.filter((c) => c[0] === "validate_cookie");
    expect(validated).toHaveLength(1);
  });
});

/**
 * Teste do dono (10/10/2026): com várias linhas, o erro saía só como
 * "Failed: …" — com 10 contas e uma banida, não dava para saber qual. Cada
 * falha diz de que conta (ou de que linha) é, e a de conta moderada vem
 * traduzida em vez do texto cru do backend.
 */
describe("ImportDialog — failures name the account", () => {
  const MODERATED =
    "Roblox is restricting this account (moderated: banned, warned or under review). Check it at roblox.com/not-approved, then add it again.";

  it("prefixes each user:pass failure with its username", async () => {
    setInvokeMap({
      import_userpass: (args: unknown) => {
        if ((args as { username: string }).username === "alt_bad") throw MODERATED;
        return { user_id: 7, name: "alt_ok" };
      },
    });
    setStore({ accounts: [] });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="userpass" />);

    fireEvent.change(screen.getByRole("textbox"), { target: { value: "alt_ok:pw1\nalt_bad:pw2" } });
    await userEvent.click(screen.getByRole("button", { name: "Sign in and add" }));

    expect(await screen.findByText(/^alt_bad — failed:/)).toBeInTheDocument();
    expect(screen.getByText(/alt_bad — failed:/)).toHaveTextContent(/banned, warned or under review/);
    expect(screen.getByText("Added alt_ok")).toBeInTheDocument();
  });

  it("names the line when a pasted cookie fails", async () => {
    setInvokeMap({
      validate_cookie: () => {
        throw "Invalid cookie (status 401)";
      },
    });
    renderDialog();

    fireEvent.change(screen.getByRole("textbox"), { target: { value: COOKIE } });
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    expect(await screen.findByText(/^Line 1 — failed: Invalid cookie/)).toBeInTheDocument();
  });

  it("keeps a hidden username hidden in the failure", async () => {
    setInvokeMap({
      import_userpass: () => {
        throw MODERATED;
      },
    });
    setStore({ accounts: [], hideUsernames: true, hiddenNameLetters: 0 });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="userpass" />);

    fireEvent.change(screen.getByRole("textbox"), { target: { value: "secret_alt:pw" } });
    await userEvent.click(screen.getByRole("button", { name: "Sign in and add" }));

    // A caixa de texto mostra o que a pessoa colou; o resultado não repete o nome.
    const line = await screen.findByText(/^\*+ — failed:/);
    expect(line).not.toHaveTextContent("secret_alt");
  });
});

/**
 * O export protegido por senha (Settings › Backups) sai como
 * `AccountData-export-<data>.json`. Se o import só aceitasse o nome exato, o
 * arquivo feito para levar as contas a outro PC seria recusado na porta.
 */
describe("ImportDialog — which files the old-data import accepts", () => {
  it("accepts AccountData.json and the password-protected export", () => {
    expect(isAccountDataFileName("AccountData.json")).toBe(true);
    expect(isAccountDataFileName("accountdata.JSON")).toBe(true);
    expect(isAccountDataFileName("AccountData-export-20261015-090507.json")).toBe(true);
    expect(isAccountDataFileName("AccountData-export-20261015-090507 (1).json")).toBe(true);
  });

  it("still refuses other files", () => {
    expect(isAccountDataFileName("RAMSettings.json")).toBe(false);
    expect(isAccountDataFileName("AccountData.key")).toBe(false);
    expect(isAccountDataFileName("AccountData.json.bak")).toBe(false);
  });
});

/**
 * `saved_accounts.json` do evanovar (ideia 52): lido na aba Import Old Account
 * Data e importado pelo mesmo caminho do Import by Cookie — a senha só é
 * guardada em conta nova (regras de senha, docs/features/accounts.md).
 */
describe("ImportDialog — saved_accounts.json from evanovar", () => {
  function evanovarFile(content: unknown, name = "saved_accounts.json"): File {
    const body = typeof content === "string" ? content : JSON.stringify(content);
    const file = new File([body], name, { type: "application/json" });
    // happy-dom's File may lack text(); keep the test independent of it.
    if (typeof file.text !== "function") Object.defineProperty(file, "text", { value: async () => body });
    return file;
  }

  async function pickFile(file: File) {
    render(<ImportDialog open onClose={vi.fn()} defaultTab="legacy" />);
    const input = document.querySelector('input[type="file"]') as HTMLInputElement;
    fireEvent.change(input, { target: { files: [file] } });
  }

  it("imports each account by cookie and keeps the password of the new account", async () => {
    setInvokeMap({ validate_cookie: (args: { cookie: string }) => ({ user_id: args.cookie.endsWith("2") ? 8 : 7, name: args.cookie.endsWith("2") ? "bravo" : "alpha" }) });
    setStore({ accounts: [] });
    await pickFile(
      evanovarFile({
        accounts: {
          alpha: { username: "alpha", cookie: COOKIE + "1", password: "pw-a" },
          bravo: { username: "bravo", cookie: COOKIE + "2", password: "" },
        },
      })
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("add_account", {
        securityToken: COOKIE + "1",
        username: "alpha",
        userId: 7,
        password: "pw-a",
      })
    );
    // Sem senha no registro: a chave `password` nem vai.
    expect(invokeMock).toHaveBeenCalledWith("add_account", { securityToken: COOKIE + "2", username: "bravo", userId: 8 });
  });

  it("never stores the password of a record whose account already exists", async () => {
    setInvokeMap({ validate_cookie: { user_id: 7, name: "alpha" } });
    setStore({ accounts: [{ UserID: 7, Username: "alpha" } as never] });
    await pickFile(evanovarFile({ accounts: { alpha: { cookie: COOKIE, password: "other-password" } } }));
    await waitFor(() => expect(screen.getByText(/password in this line was not stored/i)).toBeInTheDocument());
    expect(invokeMock).not.toHaveBeenCalledWith("add_account", expect.anything());
  });

  it("tells the person when the file is encrypted by the other manager, and imports nothing", async () => {
    setStore({ accounts: [] });
    await pickFile(evanovarFile({ encrypted: true, data: "xyz" }));
    await waitFor(() => expect(screen.getByText(/encrypted by the other manager/i)).toBeInTheDocument());
    expect(invokeMock).not.toHaveBeenCalledWith("validate_cookie", expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith("import_old_account_data", expect.anything());
  });

  it("refuses a saved_accounts.json that is not an account map", async () => {
    setStore({ accounts: [] });
    await pickFile(evanovarFile("[1,2,3]"));
    await waitFor(() => expect(screen.getByText(/not a saved_accounts.json file/i)).toBeInTheDocument());
  });

  it("keeps going when one account fails to validate", async () => {
    setInvokeMap({
      validate_cookie: (args: { cookie: string }) => {
        if (args.cookie.endsWith("1")) throw "Invalid cookie";
        return { user_id: 8, name: "bravo" };
      },
    });
    setStore({ accounts: [] });
    await pickFile(evanovarFile({ accounts: { alpha: { cookie: COOKIE + "1" }, bravo: { cookie: COOKIE + "2" } } }));
    await waitFor(() => expect(screen.getByText("Added bravo")).toBeInTheDocument());
    expect(screen.getByText(/alpha — failed: Invalid cookie/)).toBeInTheDocument();
  });
});

/**
 * O `.txt` das contas dos backups (pedido do dono, 21/11/2026) volta pelo
 * import: o fixture é o arquivo que o backend gera (o teste Rust
 * `the_txt_has_one_block_per_backup_in_the_format_the_import_reads` exige
 * que ele saia igual). Os cabeçalhos `# Backup N: ...` e os avisos não viram
 * linha pulada nem falha; cada conta entra com a senha da linha.
 */
describe("ImportDialog — the .txt with the accounts of the backups imports back", () => {
  const TOKENS: Record<string, number> = { AAAA1111: 1, BBBB2222: 2, OLD00000: 1 };
  const NAMES: Record<number, string> = { 1: "Alpha", 2: "Beta", 3: "Gamma" };

  function mockRoblox() {
    setInvokeMap({
      validate_cookie: ({ cookie }: { cookie: string }) => {
        const id = TOKENS[cookie.slice(cookie.lastIndexOf("|") + 1)];
        return { user_id: id, name: NAMES[id] };
      },
      import_userpass: ({ username }: { username: string }) => ({ user_id: 3, name: username }),
    } as never);
  }

  it("imports every account line and ignores the backup headers (user:pass tab)", async () => {
    const { default: fixture } = await import("../settings/backupAccountsTxt.fixture.txt?raw");
    mockRoblox();
    setStore({ accounts: [] });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="userpass" />);

    fireEvent.change(screen.getByRole("textbox"), { target: { value: fixture } });
    await userEvent.click(screen.getByRole("button", { name: "Sign in and add" }));

    await waitFor(() => expect(screen.getByText("Added Gamma")).toBeInTheDocument());
    const cookie = (token: string) => `${COOKIE.slice(0, -"TOKEN".length)}${token}`;
    expect(invokeMock).toHaveBeenCalledWith("add_account", {
      securityToken: cookie("AAAA1111"),
      username: "Alpha",
      userId: 1,
      password: "p:a:ss",
    });
    expect(invokeMock).toHaveBeenCalledWith("add_account", {
      securityToken: cookie("BBBB2222"),
      username: "Beta",
      userId: 2,
    });
    expect(invokeMock).toHaveBeenCalledWith("import_userpass", { username: "Gamma", password: "gamma-pass" });
    // O Alpha do backup mais antigo já entrou pelo bloco mais novo: a senha
    // antiga não substitui a que acabou de ser guardada.
    expect(screen.getByText(/Alpha is already in the app; the password in this line was not stored/)).toBeInTheDocument();
    expect(invokeMock.mock.calls.filter((c) => c[0] === "add_account")).toHaveLength(2);
    // Cabeçalho com `:` ("# Backup 1: ...") nunca vira login de user:pass.
    expect(invokeMock.mock.calls.filter((c) => c[0] === "import_userpass")).toHaveLength(1);
    expect(screen.queryByText(/A line was skipped/)).toBeNull();
    expect(screen.queryByText(/failed/)).toBeNull();
  });

  it("the cookie tab also skips the headers without calling them failures", async () => {
    const { default: fixture } = await import("../settings/backupAccountsTxt.fixture.txt?raw");
    mockRoblox();
    renderDialog();

    fireEvent.change(screen.getByRole("textbox"), { target: { value: fixture } });
    await userEvent.click(screen.getByRole("button", { name: "Import" }));

    await waitFor(() => expect(screen.getByText(/Skipped Gamma: no cookie in this line/)).toBeInTheDocument());
    expect(invokeMock.mock.calls.filter((c) => c[0] === "validate_cookie")).toHaveLength(3);
    expect(screen.queryByText(/failed/)).toBeNull();
  });
});

describe("ImportDialog - username:password lines", () => {
  it("signs each line in by itself, one browser window at a time", async () => {
    setInvokeMap({
      import_userpass: ({ username }: { username: string }) => ({ user_id: 1, name: username }),
    } as never);
    setStore({ accounts: [] });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="userpass" />);

    fireEvent.change(screen.getByRole("textbox"), { target: { value: ["alt_a:pw1", "alt_b:pw2"].join("\n") } });
    await userEvent.click(screen.getByRole("button", { name: "Sign in and add" }));

    await waitFor(() => expect(screen.getByText("Added alt_b")).toBeInTheDocument());
    expect(invokeMock).toHaveBeenCalledWith("import_userpass", { username: "alt_a", password: "pw1" });
    expect(invokeMock).toHaveBeenCalledWith("import_userpass", { username: "alt_b", password: "pw2" });
    expect(screen.queryByRole("switch")).toBeNull();
  });
});

/**
 * 3.3.1: entre um login e o próximo, uma pausa fixa de 8 s com a
 * contagem na tela (logins seguidos demais trancam contas). Sem limite de quantidade.
 */
describe("ImportDialog - pause between username:password logins", () => {
  it("waits a fixed 8 s, shows the countdown, and waits only between logins", async () => {
    IMPORT_PAUSE_SECONDS.value = null;
    const realSetTimeout = globalThis.setTimeout;
    let release: (() => void) | null = null;
    let ticks = 0;
    const spy = vi.spyOn(globalThis, "setTimeout").mockImplementation(((fn: () => void, ms?: number) => {
      if (ms === 1000) {
        ticks += 1;
        if (ticks === 1) {
          release = fn;
          return 0 as unknown as ReturnType<typeof setTimeout>;
        }
        return realSetTimeout(fn, 0);
      }
      return realSetTimeout(fn, ms);
    }) as unknown as typeof setTimeout);
    setInvokeMap({
      import_userpass: ({ username }: { username: string }) => ({ user_id: 1, name: username }),
    } as never);
    setStore({ accounts: [] });
    render(<ImportDialog open onClose={vi.fn()} defaultTab="userpass" />);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: ["alt_a:pw1", "alt_b:pw2", "alt_c:pw3"].join("\n") } });
    await userEvent.click(screen.getByRole("button", { name: "Sign in and add" }));

    expect(await screen.findByText("Next account in 8 s")).toBeInTheDocument();
    expect(invokeMock.mock.calls.filter((c) => c[0] === "import_userpass")).toHaveLength(1);
    release!();
    await waitFor(() => expect(screen.getByText("Added alt_c")).toBeInTheDocument());
    spy.mockRestore();
    // Two pauses (between 3 logins) of 8 ticks each; none before the first.
    expect(ticks).toBe(16);
  });
});
