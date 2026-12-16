import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());

import { AccountUtilsDialog } from "./AccountUtilsDialog";
import { makeAccount, setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import { confirmMock, promptAnswers, resetPromptMocks } from "../../test-utils/promptMocks";

const ACCOUNT = makeAccount({ UserID: 42, Username: "ann", Alias: "Main" });

function renderDialog() {
  const store = setStore({
    accounts: [ACCOUNT],
    selectedIds: new Set([ACCOUNT.UserID]),
    selectedAccounts: [ACCOUNT],
  });
  render(<AccountUtilsDialog open onClose={() => {}} />);
  return store;
}

/** Abre uma aba do diálogo (Profile, Security, Social, Avatar, Places). */
async function openTab(name: string) {
  await userEvent.click(screen.getByRole("tab", { name }));
}

/** Preenche a senha atual + a nova senha e clica em Change Password. */
async function submitPasswordChange() {
  await openTab("Security");
  await userEvent.type(screen.getByPlaceholderText("Current Password"), "old-pw");
  await userEvent.type(screen.getByPlaceholderText("New Password"), "new-pw");
  await userEvent.click(screen.getByRole("button", { name: "Change Password" }));
}

/** Preenche a senha atual + o novo e-mail e clica em Change Email. */
async function submitEmailChange() {
  await openTab("Security");
  await userEvent.type(screen.getByPlaceholderText("Current Password"), "old-pw");
  await userEvent.type(
    screen.getByPlaceholderText("New email (needs the current password)"),
    "new@example.com"
  );
  await userEvent.click(screen.getByRole("button", { name: "Change Email" }));
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  setInvokeHandler((cmd) => {
    switch (cmd) {
      case "get_robux":
        return 1234;
      case "get_account_email_verified":
        return true;
      case "get_private_server_invite_privacy":
        return "AllUsers";
      default:
        return undefined;
    }
  });
});

afterEach(cleanup);

describe("AccountUtilsDialog", () => {
  it("does not change the Roblox password without confirmation", async () => {
    renderDialog();
    await submitPasswordChange();

    expect(confirmMock).toHaveBeenCalledTimes(1);
    const [message, destructive] = confirmMock.mock.calls[0];
    expect(message).toContain("Main");
    expect(message).toContain("Roblox account");
    expect(destructive).toBe(true);

    expect(invokeMock).not.toHaveBeenCalledWith("change_password", expect.anything());
  });

  it("asks again, and only then forces the sign out, when the account is in game", async () => {
    promptAnswers.confirm = true;
    const store = renderDialog();
    vi.mocked(store.refreshCookie).mockRejectedValueOnce(
      "This account has a client open: signing out its other sessions can disconnect it."
    );
    await openTab("Security");

    await userEvent.click(screen.getByRole("button", { name: "Sign out" }));

    await waitFor(() => expect(store.refreshCookie).toHaveBeenCalledTimes(2));
    expect(store.refreshCookie).toHaveBeenNthCalledWith(1, ACCOUNT.UserID);
    expect(store.refreshCookie).toHaveBeenNthCalledWith(2, ACCOUNT.UserID, true);
    expect(confirmMock).toHaveBeenCalledTimes(2);
    expect(String(confirmMock.mock.calls[1][0])).toMatch(/in game/i);
  });

  it("leaves a playing account alone when the second question is refused", async () => {
    const store = renderDialog();
    vi.mocked(store.refreshCookie).mockRejectedValueOnce(
      "This account has a client open: signing out its other sessions can disconnect it."
    );
    // A primeira pergunta é respondida com sim, a segunda com não.
    confirmMock.mockResolvedValueOnce(true).mockResolvedValueOnce(false);
    await openTab("Security");

    await userEvent.click(screen.getByRole("button", { name: "Sign out" }));

    await waitFor(() => expect(confirmMock).toHaveBeenCalledTimes(2));
    expect(store.refreshCookie).toHaveBeenCalledTimes(1);
  });

  it("changes the Roblox password once confirmed", async () => {
    promptAnswers.confirm = true;
    renderDialog();
    await submitPasswordChange();

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("change_password", {
        userId: ACCOUNT.UserID,
        currentPassword: "old-pw",
        newPassword: "new-pw",
      })
    );
  });

  it("does not change the Roblox email without confirmation", async () => {
    renderDialog();
    await submitEmailChange();

    expect(confirmMock).toHaveBeenCalledTimes(1);
    const [message, destructive] = confirmMock.mock.calls[0];
    expect(message).toContain("Main");
    expect(message).toContain("new@example.com");
    expect(message).toContain("Roblox account");
    expect(destructive).toBe(true);

    expect(invokeMock).not.toHaveBeenCalledWith("change_email", expect.anything());
  });

  it("changes the Roblox email once confirmed", async () => {
    promptAnswers.confirm = true;
    renderDialog();
    await submitEmailChange();

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("change_email", {
        userId: ACCOUNT.UserID,
        password: "old-pw",
        newEmail: "new@example.com",
      })
    );
  });

  /**
   * O PIN de 4 dígitos é o da conta Roblox — não a senha do app nem a da
   * criptografia local. A tela tinha só um campo "PIN (4 digits)" e um botão
   * "Unlock", sem dizer o que destrava nem por quanto tempo.
   */
  it("explains which PIN this is and what unlocking it does", async () => {
    renderDialog();
    await openTab("Security");

    const explanation = screen.getByText(/Roblox account PIN/i);
    expect(explanation).toBeInTheDocument();
    expect(explanation.textContent).toMatch(/not this app/i);
    expect(explanation.textContent).toMatch(/re-?locks/i);
  });

  it("marks both credential changes as a danger zone", async () => {
    renderDialog();
    await openTab("Security");
    expect(screen.getByText("Danger Zone")).toBeInTheDocument();

    for (const name of ["Change Password", "Change Email"]) {
      // Variante de perigo do botão do app (UtilButton → Button "danger").
      expect(screen.getByRole("button", { name })).toHaveClass("ui-btn-danger");
    }
  });

  /**
   * O campo aceitava só dígitos crus via `parseInt` e, se a pessoa colasse um
   * link, falhava em silêncio (`return` sem toast nenhum). Agora aceita um
   * link colado e sempre diz por que não deu, quando não dá.
   */
  describe("Universe ID", () => {
    it("loads places from a plain numeric Universe ID", async () => {
      setInvokeHandler((cmd) => {
        switch (cmd) {
          case "get_robux":
            return 1234;
          case "get_account_email_verified":
            return true;
          case "get_private_server_invite_privacy":
            return "AllUsers";
          case "get_universe_places":
            return [{ id: 606849621, name: "Jailbreak" }];
          default:
            return undefined;
        }
      });
      renderDialog();
      await openTab("Places");

      await userEvent.type(screen.getByPlaceholderText("Universe ID"), "555");
      await userEvent.click(screen.getByRole("button", { name: "Load Places" }));

      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith("get_universe_places", {
          universeId: 555,
          userId: ACCOUNT.UserID,
        })
      );
      expect(await screen.findByText(/Jailbreak/)).toBeInTheDocument();
    });

    it("extracts the Universe ID from a pasted link instead of failing silently", async () => {
      setInvokeHandler((cmd) => {
        switch (cmd) {
          case "get_robux":
            return 1234;
          case "get_account_email_verified":
            return true;
          case "get_private_server_invite_privacy":
            return "AllUsers";
          case "get_universe_places":
            return [{ id: 1, name: "Some Place" }];
          default:
            return undefined;
        }
      });
      renderDialog();
      await openTab("Places");

      await userEvent.type(
        screen.getByPlaceholderText("Universe ID"),
        "https://www.roblox.com/places/1818/universes/configure?universeId=987654"
      );
      await userEvent.click(screen.getByRole("button", { name: "Load Places" }));

      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith("get_universe_places", {
          universeId: 987654,
          userId: ACCOUNT.UserID,
        })
      );
    });

    it("explains why it could not resolve a Universe ID instead of doing nothing", async () => {
      const { addToast } = renderDialog();
      await openTab("Places");

      await userEvent.type(screen.getByPlaceholderText("Universe ID"), "not a universe id");
      await userEvent.click(screen.getByRole("button", { name: "Load Places" }));

      await waitFor(() => expect(addToast).toHaveBeenCalled());
      const [message] = vi.mocked(addToast).mock.calls[0];
      expect(message).toMatch(/universe id/i);
      expect(invokeMock).not.toHaveBeenCalledWith("get_universe_places", expect.anything());
    });
  });

  /**
   * `JSON.parse` corria dentro do `try` do `set_avatar`: um JSON errado só
   * aparecia como o toast genérico "Error: ...", depois de já ter tentado
   * chamar o backend. Agora valida antes, no onChange, e aponta para o
   * caminho que já monta o JSON sozinho (Wear Outfit).
   */
  describe("Avatar as JSON", () => {
    function jsonField() {
      return screen.getByPlaceholderText('{"assets":[{"id":1818}]}');
    }

    it("shows an inline error for invalid JSON without calling set_avatar", async () => {
      renderDialog();
      await openTab("Avatar");

      // userEvent.type interpreta `{` como início de tecla especial; um textarea
      // JSON precisa de fireEvent.change para colar chaves literais.
      fireEvent.change(jsonField(), { target: { value: "{not valid json" } });
      expect(await screen.findByText(/check the commas, braces and quotes/i)).toBeInTheDocument();
      // A mensagem do motor JS ("Expected property name or '}' in JSON at
      // position 1") e inglesa e cripta para quem joga: nao pode chegar a tela.
      expect(screen.queryByText(/Expected property name/i)).not.toBeInTheDocument();

      await userEvent.click(screen.getByRole("button", { name: "Apply Avatar JSON" }));
      expect(invokeMock).not.toHaveBeenCalledWith("set_avatar", expect.anything());
    });

    it("points to Wear Outfit as the easier path for named items", async () => {
      renderDialog();
      await openTab("Avatar");
      expect(screen.getByText(/Wear Outfit/)).toBeInTheDocument();
    });

    it("applies valid avatar JSON once it parses cleanly", async () => {
      setInvokeHandler((cmd) => {
        switch (cmd) {
          case "get_robux":
            return 1234;
          case "get_account_email_verified":
            return true;
          case "get_private_server_invite_privacy":
            return "AllUsers";
          case "set_avatar":
            return [];
          default:
            return undefined;
        }
      });
      renderDialog();
      await openTab("Avatar");

      fireEvent.change(jsonField(), { target: { value: '{"assets":[{"id":1818}]}' } });
      await userEvent.click(screen.getByRole("button", { name: "Apply Avatar JSON" }));

      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith("set_avatar", {
          userId: ACCOUNT.UserID,
          avatarJson: { assets: [{ id: 1818 }] },
        })
      );
    });
  });
});

describe("AccountUtilsDialog — cabe na janela", () => {
  /**
   * O teto era só `max-h-[600px]`: na janela mínima do app (750x450) o quadro
   * ia de y −67 a 524 — o X acima da tela e o fim da lista abaixo, fora do
   * alcance da rolagem (medido no harness, 27/09/2026).
   */
  it("o quadro nunca passa do tamanho da janela", () => {
    renderDialog();
    const quadro = screen.getByRole("dialog") as HTMLElement;
    expect(quadro.className.split(/\s+/)).toContain("max-h-[min(640px,var(--modal-max-h))]");
    // Na largura, o quadro ocupa no máximo o fundo (`modal-layer`), que deixa
    // 12 px de cada lado e a faixa da pílula de janela em cima.
    expect(quadro.className.split(/\s+/)).toContain("w-full");
    expect((quadro.parentElement as HTMLElement).className.split(/\s+/)).toContain("modal-layer");
  });
});

/**
 * Com "Names hidden" o cabeçalho do diálogo mostrava o alias e a foto da conta,
 * e o campo de Outfits abria com o username dela à mostra.
 */
describe("AccountUtilsDialog — nomes ocultos", () => {
  const SECRET = makeAccount({ UserID: 42, Username: "secretann", Alias: "AliasAnn" });

  it("o cabeçalho não mostra nome nem foto, e o username do Outfits fica em bolinhas", async () => {
    setStore({
      accounts: [SECRET],
      selectedIds: new Set([SECRET.UserID]),
      selectedAccounts: [SECRET],
      hideUsernames: true,
      hiddenNameLetters: 0,
      showAvatarsWhenHidden: false,
      avatarUrls: new Map([[42, "https://avatar.test/42.png"]]),
    });
    render(<AccountUtilsDialog open onClose={() => {}} />);
    expect(screen.getByText("************")).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/secretann|AliasAnn/);
    expect(document.body.innerHTML).not.toContain("avatar.test");
    // O campo de Outfits (aba Avatar) nasce com o username da conta.
    await openTab("Avatar");
    const outfit = screen.getByPlaceholderText("Username") as HTMLInputElement;
    expect(outfit.value).toBe("secretann");
    expect(outfit).toHaveClass("masked-input");
  });
});

/**
 * Redesign de 13/11/2026: o diálogo abre no perfil da conta, como a página de
 * perfil do roblox.com — nome de exibição editável ali mesmo, @username,
 * contagens públicas, data de criação e o "About" editável. O resto foi para
 * abas.
 */
describe("AccountUtilsDialog — perfil", () => {
  const PROFILE = {
    id: ACCOUNT.UserID,
    name: "ann",
    displayName: "Annie",
    description: "Trading pets daily.",
    created: "2019-03-03T12:00:00Z",
    isBanned: false,
    hasVerifiedBadge: true,
  };

  function profileHandler(extra: (cmd: string, args: Record<string, unknown>) => unknown = () => undefined) {
    setInvokeHandler((cmd, args) => {
      const fromExtra = extra(cmd, (args ?? {}) as Record<string, unknown>);
      if (fromExtra !== undefined) return fromExtra;
      switch (cmd) {
        case "get_robux":
          return 1234;
        case "get_account_email_verified":
          return true;
        case "get_private_server_invite_privacy":
          return "AllUsers";
        case "get_user_info":
          return PROFILE;
        case "get_user_profile_card":
          return { userId: ACCOUNT.UserID, created: PROFILE.created, friends: 54, followers: 12_400, following: null };
        default:
          return undefined;
      }
    });
  }

  it("shows the profile the way roblox.com does: display name, @username, counts and join date", async () => {
    profileHandler();
    renderDialog();

    expect(await screen.findByRole("heading", { name: "Annie" })).toBeInTheDocument();
    expect(screen.getByText("@ann")).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "Verified badge" })).toBeInTheDocument();
    // O alias do app ("Main") aparece como apelido, não como nome do perfil.
    expect(screen.getByText(/Saved as Main/)).toBeInTheDocument();
    expect(await screen.findByText("54")).toBeInTheDocument();
    expect(screen.getByText("12.4K")).toBeInTheDocument();
    // Contagem que falhou na API: "—", não zero.
    const following = screen.getByText("Following").closest(".au-stat") as HTMLElement;
    expect(within(following).getByText("—")).toBeInTheDocument();
    expect(screen.getByText("1,234")).toBeInTheDocument();
    expect(screen.getByText(/Joined/)).toBeInTheDocument();
    expect(screen.getByText("Trading pets daily.")).toBeInTheDocument();
    // Leituras públicas e sem refresh de sessão (derrubaria as sessões abertas).
    expect(invokeMock).toHaveBeenCalledWith("get_user_info", { userId: ACCOUNT.UserID });
    expect(invokeMock).toHaveBeenCalledWith("get_user_profile_card", { userId: ACCOUNT.UserID });
    expect(invokeMock).not.toHaveBeenCalledWith("refresh_cookie", expect.anything());
  });

  it("edits the display name in place and keeps calling set_display_name the same way", async () => {
    profileHandler();
    const store = renderDialog();
    await screen.findByRole("heading", { name: "Annie" });

    await userEvent.click(screen.getByRole("button", { name: "Edit display name" }));
    const field = screen.getByRole("textbox", { name: "Display name" });
    expect(field).toHaveValue("Annie");
    await userEvent.clear(field);
    await userEvent.type(field, "Annabel{Enter}");

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_display_name", { userId: ACCOUNT.UserID, displayName: "Annabel" })
    );
    expect(await screen.findByRole("heading", { name: "Annabel" })).toBeInTheDocument();
    expect(store.addToast).toHaveBeenCalledWith("Updated the display name");
  });

  it("keeps the editor open with the typed name when Roblox refuses it", async () => {
    profileHandler((cmd) => (cmd === "set_display_name" ? Promise.reject("Display name is not appropriate") : undefined));
    const store = renderDialog();
    await screen.findByRole("heading", { name: "Annie" });

    await userEvent.click(screen.getByRole("button", { name: "Edit display name" }));
    const field = screen.getByRole("textbox", { name: "Display name" });
    await userEvent.clear(field);
    await userEvent.type(field, "bad{Enter}");

    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith(expect.stringContaining("not appropriate")));
    expect(screen.getByRole("textbox", { name: "Display name" })).toHaveValue("bad");
  });

  it("edits the About text and shows what Roblox saved (filtered), not what was typed", async () => {
    profileHandler((cmd) => (cmd === "set_profile_description" ? "Selling ####" : undefined));
    const store = renderDialog();
    await screen.findByText("Trading pets daily.");

    await userEvent.click(screen.getByRole("button", { name: "Edit about" }));
    const field = screen.getByRole("textbox", { name: "About" });
    await userEvent.clear(field);
    await userEvent.type(field, "Selling stuff");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_profile_description", {
        userId: ACCOUNT.UserID,
        description: "Selling stuff",
      })
    );
    expect(await screen.findByText("Selling ####")).toBeInTheDocument();
    expect(store.addToast).toHaveBeenCalledWith(expect.stringMatching(/filtered/));
  });

  it("groups the rest into tabs that the arrow keys walk through", async () => {
    profileHandler();
    renderDialog();
    const profileTab = screen.getByRole("tab", { name: "Profile" });
    expect(profileTab).toHaveAttribute("aria-selected", "true");
    // Nada de credencial na aba do perfil.
    expect(screen.queryByPlaceholderText("Current Password")).not.toBeInTheDocument();

    profileTab.focus();
    await userEvent.keyboard("{ArrowRight}");
    const security = screen.getByRole("tab", { name: "Security" });
    expect(security).toHaveAttribute("aria-selected", "true");
    expect(security).toHaveFocus();
    expect(screen.getByRole("tabpanel")).toHaveAttribute("aria-labelledby", security.id);
    expect(screen.getByPlaceholderText("Current Password")).toBeInTheDocument();
  });

  it("with names hidden shows no username, ID, About or balance", async () => {
    profileHandler();
    setStore({
      accounts: [ACCOUNT],
      selectedIds: new Set([ACCOUNT.UserID]),
      selectedAccounts: [ACCOUNT],
      hideUsernames: true,
      hiddenNameLetters: 0,
    });
    render(<AccountUtilsDialog open onClose={() => {}} />);

    expect(await screen.findByText("****")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "************" })).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/Annie|@ann|Trading pets|1,234|Main/);
    expect(document.body.textContent).not.toContain(String(ACCOUNT.UserID));
    expect(screen.queryByRole("button", { name: "Edit about" })).not.toBeInTheDocument();
  });
});
