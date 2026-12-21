import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { HOVER_CLOSE_DELAY_MS } from "../ui/hoverClose";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

import { FriendsTab } from "./FriendsTab";
import { FRIENDS_REQUEST_DELAY_MS, FRIENDS_ROUND_MIN_INTERVAL_MS, friendsRoundIsFresh } from "./friendsData";
import { resetFriendHoverCachesForTests } from "./FriendHoverCard";
import { defaultSettings, makeAccount, renderWithStore } from "../../test-utils/renderWithStore";
import {
  emitTauriEvent,
  invokeMock,
  resetTauriMocks,
  setInvokeHandler,
  setInvokeMap,
} from "../../test-utils/tauriMocks";
import type { Account, AccountFriends, OnlineFriend, ThumbnailData } from "../../types";
import type { StoreValue } from "../../store";

const ACCOUNT_A = makeAccount({ UserID: 1001, Username: "alpha" });
const ACCOUNT_B = makeAccount({ UserID: 1002, Username: "bravo", Alias: "Bravo Alt" });

function friend(overrides: Partial<OnlineFriend> = {}): OnlineFriend {
  return {
    userId: 7001,
    name: "friendo",
    displayName: "Friendo",
    presenceType: 2,
    lastLocation: "Natural Disaster Survival",
    placeId: 189707,
    rootPlaceId: 189707,
    gameId: "job-a",
    ...overrides,
  };
}

function group(userId: number, friends: OnlineFriend[], error: string | null = null): AccountFriends {
  return { userId, friends, error };
}

/**
 * Dublê de `useLauncher().launchAll`. A aba **não pode** ter caminho de launch
 * próprio, então o contrato que estes testes travam é: um único `launchAll`
 * com todas as contas e o alvo já resolvido.
 */
const launchAll = vi.fn(
  async (
    _userIds: number[],
    _placeId: number,
    _jobId?: string,
    _onStarted?: () => void,
    _extras?: { followUserId?: number }
  ): Promise<{ ok: boolean; error?: string }> => ({ ok: true })
);

/** Rota padrão: amigos vindos do backend + avatares em lote. */
function setFriends(rows: AccountFriends[], avatars: ThumbnailData[] = []) {
  setInvokeMap({
    get_online_friends_for_accounts: rows,
    batched_get_avatar_headshots: avatars,
  });
}

function renderTab(selected: Account[] = [ACCOUNT_A, ACCOUNT_B], overrides: Partial<StoreValue> = {}) {
  const userIds = selected.map((a) => a.UserID);
  return renderWithStore(<FriendsTab userIds={userIds} launchAll={launchAll} />, {
    accounts: [ACCOUNT_A, ACCOUNT_B],
    selectedIds: new Set(userIds),
    selectedAccounts: selected,
    ...overrides,
  });
}

function callsFor(cmd: string) {
  return invokeMock.mock.calls.filter((call) => call[0] === cmd);
}

beforeEach(() => {
  resetTauriMocks();
  launchAll.mockReset();
  launchAll.mockResolvedValue({ ok: true });
});

afterEach(cleanup);

describe("FriendsTab — grouping", () => {
  it("lists the online friends of each selected account under that account", async () => {
    setFriends([
      group(1001, [friend({ userId: 7001, displayName: "Friendo" })]),
      group(1002, [friend({ userId: 7002, displayName: "Buddy" })]),
    ]);
    renderTab();

    const first = await screen.findByTestId("friends-group-1001");
    const second = screen.getByTestId("friends-group-1002");

    expect(within(first).getByText("alpha")).toBeInTheDocument();
    expect(within(first).getByText("Friendo")).toBeInTheDocument();
    expect(within(first).queryByText("Buddy")).not.toBeInTheDocument();

    expect(within(second).getByText("Bravo Alt")).toBeInTheDocument();
    expect(within(second).getByText("Buddy")).toBeInTheDocument();
  });

  it("requests the friends of every selected account in one batched call", async () => {
    setFriends([group(1001, []), group(1002, [])]);
    renderTab();

    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));
    const args = (callsFor("get_online_friends_for_accounts")[0][1] ?? {}) as Record<string, unknown>;
    expect(args.userIds).toEqual([1001, 1002]);
    // 2 s entre contas (o backend sorteia até +1 s em cima).
    expect(args.delayMs).toBe(FRIENDS_REQUEST_DELAY_MS);
    expect(FRIENDS_REQUEST_DELAY_MS).toBe(2_000);
  });

  it("a full round counts as fresh for 2 min", () => {
    expect(FRIENDS_ROUND_MIN_INTERVAL_MS).toBe(120_000);
    expect(friendsRoundIsFresh(undefined, 1_000)).toBe(false);
    expect(friendsRoundIsFresh(0, 119_999)).toBe(true);
    expect(friendsRoundIsFresh(0, 120_000)).toBe(false);
  });

  it("masks the user's own account names but never the friends' names", async () => {
    setFriends([group(1002, [friend({ userId: 7002, displayName: "Buddy" })])]);
    renderTab([ACCOUNT_B], { hideUsernames: true, hiddenNameLetters: 2 });

    const block = await screen.findByTestId("friends-group-1002");
    expect(within(block).queryByText("Bravo Alt")).not.toBeInTheDocument();
    expect(within(block).getByText("Br********")).toBeInTheDocument();
    // Nome de terceiro fica legível: o usuário precisa reconhecer o amigo.
    expect(within(block).getByText("Buddy")).toBeInTheDocument();
  });

  it("hides the user's own account photo with the names, unless avatars are kept", async () => {
    setFriends([group(1002, [friend({ userId: 7002, displayName: "Buddy" })])]);
    renderTab([ACCOUNT_B], {
      hideUsernames: true,
      showAvatarsWhenHidden: false,
      avatarUrls: new Map([[1002, "https://avatar.test/1002.png"]]),
    });
    const block = await screen.findByTestId("friends-group-1002");
    expect(block.innerHTML).not.toContain("avatar.test/1002.png");
  });

  it("loads the friends' avatars through the batched thumbnail command", async () => {
    setFriends(
      [group(1001, [friend({ userId: 7001 }), friend({ userId: 7002 })])],
      [{ targetId: 7001, imageUrl: "https://img/7001.png", state: "Completed" }]
    );
    renderTab([ACCOUNT_A]);

    await waitFor(() => expect(callsFor("batched_get_avatar_headshots")).toHaveLength(1));
    expect(callsFor("batched_get_avatar_headshots")[0][1]).toMatchObject({
      userIds: [7001, 7002],
      size: "150x150",
    });
  });
});

describe("FriendsTab — joinable vs. not joinable", () => {
  it("makes a friend in a visible server clickable", async () => {
    setFriends([group(1001, [friend({ userId: 7001 })])]);
    renderTab([ACCOUNT_A]);

    const row = await screen.findByTestId("friend-1001-7001");
    expect(within(row).getByRole("button")).toBeEnabled();
    expect(within(row).getByText("Natural Disaster Survival")).toBeInTheDocument();
  });

  it.each([
    [
      "online on the website",
      { presenceType: 1, gameId: null, placeId: null, rootPlaceId: null },
      "On the website",
    ],
    ["in Studio", { presenceType: 3, gameId: null, placeId: null, rootPlaceId: null }, "In Studio"],
    ["in a hidden server", { presenceType: 2, gameId: null }, "Server not visible"],
    [
      "in a game with no place id",
      { presenceType: 2, gameId: "job-a", placeId: null, rootPlaceId: null },
      "Server not visible",
    ],
  ])("dims a friend %s and shows the reason", async (_case, overrides, reason) => {
    setFriends([group(1001, [friend({ userId: 7001, ...overrides })])]);
    renderTab([ACCOUNT_A]);

    const row = await screen.findByTestId("friend-1001-7001");
    expect(within(row).queryByRole("button")).not.toBeInTheDocument();
    expect(within(row).getAllByText(reason).length).toBeGreaterThan(0);
    expect(row.querySelector(".opacity-50")).not.toBeNull();
  });

  it("keeps joinable and non-joinable friends in the same list", async () => {
    setFriends([
      group(1001, [
        friend({ userId: 7001, displayName: "Joinable" }),
        friend({ userId: 7002, displayName: "Website", presenceType: 1, gameId: null }),
      ]),
    ]);
    renderTab([ACCOUNT_A]);

    expect(await screen.findByText("Joinable")).toBeInTheDocument();
    expect(screen.getByText("Website")).toBeInTheDocument();
  });
});

/** Modo "servidor exato" (toggle "Join by following" desligado). */
const EXACT_SERVER: Partial<StoreValue> = {
  settings: { ...defaultSettings(), General: { ...defaultSettings().General, JoinFriendsByFollowing: "false" } },
};

/**
 * Padrão desde 14/10/2026: entrar **seguindo** o amigo, como o RAM antigo — o
 * jeito que não esbarrava no CAPTCHA no relato de um usuário.
 */
describe("FriendsTab — join by following (default)", () => {
  it("follows the friend with every selected account, without a server ID", async () => {
    setFriends([group(1001, [friend({ userId: 7001 })]), group(1002, [])]);
    renderTab();

    await userEvent.click(within(await screen.findByTestId("friend-1001-7001")).getByRole("button"));

    await waitFor(() => expect(launchAll).toHaveBeenCalledTimes(1));
    expect(launchAll).toHaveBeenCalledWith([1001, 1002], 189707, "", undefined, { followUserId: 7001 });
  });

  it("shows the toggle for joining through the player's profile", async () => {
    setFriends([group(1001, [])]);
    renderTab([ACCOUNT_A]);
    const toggle = await screen.findByRole("checkbox", { name: /Join through the player.s profile/ });
    expect(toggle).toBeChecked();
    expect(screen.getByText(/Joins the way the Roblox website does/)).toBeInTheDocument();
  });

  it("turning it off is saved", async () => {
    setInvokeMap({ get_online_friends_for_accounts: [group(1001, [])], batched_get_avatar_headshots: [], update_setting: null });
    renderTab([ACCOUNT_A]);
    await userEvent.click(await screen.findByRole("checkbox", { name: /Join through the player.s profile/ }));
    await waitFor(() =>
      expect(callsFor("update_setting")).toContainEqual([
        "update_setting",
        { section: "General", key: "JoinFriendsByFollowing", value: "false" },
      ])
    );
  });
});

describe("FriendsTab — joining", () => {
  it("sends every selected account to the friend's server in a single launch call", async () => {
    setFriends([group(1001, [friend({ userId: 7001 })]), group(1002, [])]);
    renderTab(undefined, EXACT_SERVER);

    await userEvent.click(within(await screen.findByTestId("friend-1001-7001")).getByRole("button"));

    await waitFor(() => expect(launchAll).toHaveBeenCalledTimes(1));
    expect(launchAll).toHaveBeenCalledWith([1001, 1002], 189707, "job-a", undefined);
    // Nunca um laço próprio de launch: o piso de espaçamento vive no backend.
    expect(callsFor("launch_roblox")).toHaveLength(0);
  });

  /**
   * O Job ID é de um servidor **do place em que o amigo está**. Num jogo com
   * sub-places (Life Sentence tem 6: o raiz distribui para "VC Only", "Pro
   * Players"...), mandar o raiz com o Job ID do sub-place pede um servidor que
   * não existe ali — o cliente abria em "This experience has ended, or the
   * server became unavailable" (relato do dono, 28/09/2026).
   */
  it("joins the place the friend's server is in, not the root place", async () => {
    setFriends([group(1001, [friend({ userId: 7001, placeId: 111, rootPlaceId: 999, gameId: "job-b" })])]);
    renderTab([ACCOUNT_A], EXACT_SERVER);

    await userEvent.click(within(await screen.findByTestId("friend-1001-7001")).getByRole("button"));

    await waitFor(() => expect(launchAll).toHaveBeenCalledWith([1001], 111, "job-b", undefined));
  });

  it("falls back to rootPlaceId when placeId is missing", async () => {
    setFriends([group(1001, [friend({ userId: 7001, placeId: null, rootPlaceId: 999, gameId: "job-c" })])]);
    renderTab([ACCOUNT_A], EXACT_SERVER);

    await userEvent.click(within(await screen.findByTestId("friend-1001-7001")).getByRole("button"));

    await waitFor(() => expect(launchAll).toHaveBeenCalledWith([1001], 999, "job-c", undefined));
  });

  it("does not launch twice while a join is in flight", async () => {
    let release: (value: { ok: boolean }) => void = () => {};
    launchAll.mockImplementation(
      () => new Promise<{ ok: boolean }>((resolve) => { release = resolve; })
    );
    setFriends([group(1001, [friend({ userId: 7001 })])]);
    renderTab([ACCOUNT_A]);

    const button = within(await screen.findByTestId("friend-1001-7001")).getByRole("button");
    await userEvent.click(button);
    await waitFor(() => expect(button).toBeDisabled());
    expect(launchAll).toHaveBeenCalledTimes(1);

    await act(async () => release({ ok: true }));
    await waitFor(() => expect(button).toBeEnabled());
  });
});

describe("FriendsTab — loading, errors and reload", () => {
  it("shows the per-account progress while the backend walks the accounts", async () => {
    let resolveRows: (rows: AccountFriends[]) => void = () => {};
    setInvokeHandler((cmd) => {
      if (cmd === "get_online_friends_for_accounts") {
        return new Promise<AccountFriends[]>((resolve) => { resolveRows = resolve; });
      }
      return [];
    });
    renderTab();

    // Começa em 0/N e só então o backend reporta cada conta concluída.
    expect(await screen.findByText("Checking friends 0/2...")).toBeInTheDocument();

    act(() => emitTauriEvent("friends-online-progress", { done: 1, total: 2 }));
    expect(await screen.findByText("Checking friends 1/2...")).toBeInTheDocument();

    await act(async () => resolveRows([group(1001, [friend({ userId: 7001 })]), group(1002, [])]));
    expect(await screen.findByTestId("friend-1001-7001")).toBeInTheDocument();
  });

  it("keeps the other accounts' friends when one account fails", async () => {
    setFriends([
      group(1001, [], "Cookie expired"),
      group(1002, [friend({ userId: 7002, displayName: "Buddy" })]),
    ]);
    renderTab();

    const failed = await screen.findByTestId("friends-group-1001");
    expect(within(failed).getByText("Cookie expired")).toBeInTheDocument();
    // A conta boa continua listada com os amigos dela.
    expect(within(screen.getByTestId("friends-group-1002")).getByText("Buddy")).toBeInTheDocument();
    expect(screen.queryByTestId("friends-empty")).not.toBeInTheDocument();
  });

  it("says 'no friends online' inside each account, without a second notice on top", async () => {
    // O aviso grande no topo repetia o que cada conta já diz (pedido do dono, 08/10/2026).
    setFriends([group(1001, []), group(1002, [])]);
    renderTab();

    expect(await screen.findByTestId("friends-group-1001")).toHaveTextContent("No friends online");
    expect(screen.getByTestId("friends-group-1002")).toHaveTextContent("No friends online");
    expect(screen.queryByTestId("friends-empty")).not.toBeInTheDocument();
  });

  it("surfaces a global failure without blowing up the tab", async () => {
    setInvokeHandler((cmd) => {
      if (cmd === "get_online_friends_for_accounts") throw new Error("friends endpoint is down");
      return [];
    });
    renderTab();

    expect(await screen.findByRole("alert")).toHaveTextContent("friends endpoint is down");
  });

  it("refetches when Reload is clicked", async () => {
    setFriends([group(1001, []), group(1002, [])]);
    renderTab();

    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));
    await userEvent.click(screen.getByRole("button", { name: "Reload" }));
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(2));
  });

  it("does not call the backend when no account is selected", async () => {
    setFriends([]);
    renderTab([]);

    expect(await screen.findByTestId("friends-empty")).toBeInTheDocument();
    expect(callsFor("get_online_friends_for_accounts")).toHaveLength(0);
  });
});

/**
 * O backend percorre as contas uma a uma, com pausa entre elas (rate limit).
 * Esperar o lote inteiro deixava a aba vazia por segundos com 6+ contas; agora
 * cada conta aparece quando o evento dela chega.
 */
describe("FriendsTab — progressive loading", () => {
  /** Backend pendurado: devolve o `requestId` mandado e o gatilho do fim. */
  function hangingBackend() {
    const control = { finish: (_rows: AccountFriends[]) => {} };
    setInvokeHandler((cmd) => {
      if (cmd === "get_online_friends_for_accounts") {
        return new Promise<AccountFriends[]>((resolve) => {
          control.finish = resolve;
        });
      }
      return [];
    });
    return control;
  }

  function lastRequestId(): number {
    const calls = callsFor("get_online_friends_for_accounts");
    const args = (calls[calls.length - 1]?.[1] ?? {}) as Record<string, unknown>;
    return args.requestId as number;
  }

  it("sends a request id so the progress events can be told apart", async () => {
    hangingBackend();
    renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));
    expect(typeof lastRequestId()).toBe("number");
  });

  it("shows an account's friends as soon as its progress event arrives", async () => {
    hangingBackend();
    renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));

    // Antes de qualquer conta voltar, as duas aparecem como pendentes.
    expect(screen.getByTestId("friends-pending-1001")).toBeInTheDocument();
    expect(screen.getByTestId("friends-pending-1002")).toBeInTheDocument();

    act(() =>
      emitTauriEvent("friends-online-progress", {
        done: 1,
        total: 2,
        requestId: lastRequestId(),
        entry: group(1001, [friend({ userId: 7001, displayName: "Friendo" })]),
      })
    );

    expect(await screen.findByTestId("friend-1001-7001")).toBeInTheDocument();
    // A segunda conta continua esperando, com o próprio indicador.
    expect(screen.getByTestId("friends-pending-1002")).toBeInTheDocument();
    expect(screen.queryByTestId("friends-group-1002")).not.toBeInTheDocument();
  });

  it("keeps the selection order no matter which account answers first", async () => {
    hangingBackend();
    renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));

    act(() =>
      emitTauriEvent("friends-online-progress", {
        done: 1,
        total: 2,
        requestId: lastRequestId(),
        entry: group(1002, [friend({ userId: 7002, displayName: "Buddy" })]),
      })
    );
    await screen.findByTestId("friend-1002-7002");

    const sections = [...screen.getByTestId("friends-tab").querySelectorAll("section")];
    expect(sections.map((s) => s.getAttribute("data-testid"))).toEqual([
      "friends-pending-1001",
      "friends-group-1002",
    ]);
  });

  it("ignores progress entries from another request", async () => {
    hangingBackend();
    renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));

    act(() =>
      emitTauriEvent("friends-online-progress", {
        done: 1,
        total: 2,
        requestId: lastRequestId() + 1000,
        entry: group(1001, [friend({ userId: 7001 })]),
      })
    );

    expect(screen.queryByTestId("friend-1001-7001")).not.toBeInTheDocument();
    expect(screen.getByTestId("friends-pending-1001")).toBeInTheDocument();
  });

  it("the final answer replaces what was streamed", async () => {
    const backend = hangingBackend();
    renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));

    act(() =>
      emitTauriEvent("friends-online-progress", {
        done: 1,
        total: 2,
        requestId: lastRequestId(),
        entry: group(1001, [friend({ userId: 7001 })]),
      })
    );
    await screen.findByTestId("friend-1001-7001");

    await act(async () =>
      backend.finish([group(1001, [friend({ userId: 7009 })]), group(1002, [])])
    );
    expect(await screen.findByTestId("friend-1001-7009")).toBeInTheDocument();
    expect(screen.queryByTestId("friend-1001-7001")).not.toBeInTheDocument();
    expect(screen.queryByTestId("friends-pending-1002")).not.toBeInTheDocument();
  });
});

/**
 * Sair da aba e voltar não pode recomeçar do zero: a aba mostra o que já tinha
 * na hora e atualiza por trás.
 */
describe("FriendsTab — cache across tab switches", () => {
  it("coming back within 2 min shows the last list and asks nothing", async () => {
    setFriends([group(1001, [friend({ userId: 7001 })]), group(1002, [])]);
    const first = renderTab();
    await screen.findByTestId("friend-1001-7001");
    first.unmount();

    renderTab();

    // Já no primeiro desenho, sem esperar o backend.
    expect(screen.getByTestId("friend-1001-7001")).toBeInTheDocument();
    expect(screen.queryByTestId("friends-pending-1001")).not.toBeInTheDocument();
    expect(screen.queryByTestId("friends-updating-1001")).not.toBeInTheDocument();
    // Uma rodada inteira por 2 min no máximo: a volta não pergunta de novo.
    await act(async () => {});
    expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1);
  });

  it("Reload still asks again within the 2 min", async () => {
    setFriends([group(1001, []), group(1002, [])]);
    const first = renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));
    first.unmount();
    renderTab();
    await userEvent.click(screen.getByRole("button", { name: "Reload" }));
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(2));
  });

  it("coming back after 2 min shows the last list at once and refreshes in the background", async () => {
    setFriends([group(1001, [friend({ userId: 7001 })]), group(1002, [])]);
    const first = renderTab();
    await screen.findByTestId("friend-1001-7001");
    first.unmount();

    const later = Date.now() + FRIENDS_ROUND_MIN_INTERVAL_MS + 1;
    vi.spyOn(Date, "now").mockReturnValue(later);
    let finish: (rows: AccountFriends[]) => void = () => {};
    setInvokeHandler((cmd) => {
      if (cmd === "get_online_friends_for_accounts") {
        return new Promise<AccountFriends[]>((resolve) => {
          finish = resolve;
        });
      }
      return [];
    });
    renderTab();

    // Já no primeiro desenho, sem esperar o backend.
    expect(screen.getByTestId("friend-1001-7001")).toBeInTheDocument();
    expect(screen.queryByTestId("friends-pending-1001")).not.toBeInTheDocument();
    // E a atualização roda por trás, com o indicador por conta.
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(2));
    expect(screen.getByTestId("friends-updating-1001")).toBeInTheDocument();

    await act(async () => finish([group(1001, [friend({ userId: 7005 })]), group(1002, [])]));
    expect(await screen.findByTestId("friend-1001-7005")).toBeInTheDocument();
    expect(screen.queryByTestId("friend-1001-7001")).not.toBeInTheDocument();
    expect(screen.queryByTestId("friends-updating-1001")).not.toBeInTheDocument();
    vi.restoreAllMocks();
  });

  it("does not reuse the list of a different selection", async () => {
    setFriends([group(1001, [friend({ userId: 7001 })]), group(1002, [])]);
    const first = renderTab();
    await screen.findByTestId("friend-1001-7001");
    first.unmount();

    setInvokeHandler((cmd) =>
      cmd === "get_online_friends_for_accounts" ? new Promise(() => {}) : []
    );
    renderTab([ACCOUNT_A]);

    expect(screen.queryByTestId("friend-1001-7001")).not.toBeInTheDocument();
    expect(screen.getByTestId("friends-pending-1001")).toBeInTheDocument();
  });

  it("re-entering while a load is still running reuses it instead of asking again", async () => {
    let finish: (rows: AccountFriends[]) => void = () => {};
    setInvokeHandler((cmd) => {
      if (cmd === "get_online_friends_for_accounts") {
        return new Promise<AccountFriends[]>((resolve) => {
          finish = resolve;
        });
      }
      return [];
    });
    const first = renderTab();
    await waitFor(() => expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1));
    first.unmount();

    renderTab();
    await act(async () => finish([group(1001, [friend({ userId: 7001 })]), group(1002, [])]));

    expect(await screen.findByTestId("friend-1001-7001")).toBeInTheDocument();
    // O backend já estava percorrendo as contas: uma segunda rodada dobraria
    // as chamadas à API de amigos (rate limit por IP).
    expect(callsFor("get_online_friends_for_accounts")).toHaveLength(1);
  });
});

/**
 * O cartão do amigo (pedido do dono, 13/11/2026): passar o mouse num amigo
 * mostra amigos, seguidores, seguindo, a data de criação e o jogo em que ele
 * está, com "Join" e "Random server". A consulta é uma só por amigo (cache) e
 * só acontece quando o cartão abre — passar o mouse de raspão não consulta.
 */
describe("FriendsTab — cartão do amigo", () => {
  const CARD = { userId: 7001, created: "2024-03-14T10:00:00Z", friends: 54, followers: 12_400, following: null };

  function setFriendsWithCard(friends: OnlineFriend[]) {
    setInvokeMap({
      get_online_friends_for_accounts: [group(1001, friends)],
      batched_get_avatar_headshots: [],
      get_user_profile_card: CARD,
      batched_get_game_icon: "https://icon.test/189707.png",
    });
  }

  beforeEach(() => {
    resetFriendHoverCachesForTests();
  });

  it("abre com as contagens e o jogo, e não consulta de novo ao voltar no mesmo amigo", async () => {
    setFriendsWithCard([friend()]);
    renderTab([ACCOUNT_A]);
    const slot = await screen.findByTestId("friend-1001-7001");

    await userEvent.hover(slot);
    const card = await screen.findByTestId("friend-hover-7001");
    expect(within(card).getByText("@friendo")).toBeInTheDocument();
    await waitFor(() => expect(within(card).getByText("54")).toBeInTheDocument());
    expect(within(card).getByText("12.4K")).toBeInTheDocument();
    // Contagem que a API não deu aparece como traço, não como zero.
    expect(within(card).getByText("—")).toBeInTheDocument();
    expect(within(card).getByText("Natural Disaster Survival")).toBeInTheDocument();
    expect(callsFor("get_user_profile_card")).toEqual([["get_user_profile_card", { userId: 7001 }]]);

    await userEvent.unhover(slot);
    await waitFor(() => expect(screen.queryByTestId("friend-hover-7001")).not.toBeInTheDocument());
    await userEvent.hover(slot);
    await screen.findByTestId("friend-hover-7001");
    expect(callsFor("get_user_profile_card")).toHaveLength(1);
  });

  // Dono, 07/12/2026: nada fecha na hora em que o mouse sai; o respiro é o de todo o app.
  it("fecha só depois do respiro do app, e entrar no cartão nesse meio tempo o mantém", async () => {
    setFriendsWithCard([friend()]);
    renderTab([ACCOUNT_A]);
    const slot = await screen.findByTestId("friend-1001-7001");
    await userEvent.hover(slot);
    const card = await screen.findByTestId("friend-hover-7001");
    vi.useFakeTimers();
    try {
      fireEvent.mouseLeave(slot);
      act(() => vi.advanceTimersByTime(HOVER_CLOSE_DELAY_MS - 50));
      expect(screen.getByTestId("friend-hover-7001")).toBeInTheDocument();
      fireEvent.mouseEnter(card);
      act(() => vi.advanceTimersByTime(HOVER_CLOSE_DELAY_MS * 3));
      expect(screen.getByTestId("friend-hover-7001")).toBeInTheDocument();
      fireEvent.mouseLeave(card);
      act(() => vi.advanceTimersByTime(HOVER_CLOSE_DELAY_MS + 10));
      expect(screen.queryByTestId("friend-hover-7001")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("Random server manda as contas para um servidor sorteado do jogo do amigo", async () => {
    setFriendsWithCard([friend()]);
    renderTab([ACCOUNT_A]);
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    await userEvent.click(within(card).getByRole("button", { name: /Random server/ }));

    expect(launchAll).toHaveBeenCalledTimes(1);
    expect(launchAll).toHaveBeenCalledWith([1001], 189707, "", undefined, { preference: "random" });
  });

  it("Join do cartão é o mesmo do card: segue o amigo pelo caminho normal", async () => {
    setFriendsWithCard([friend()]);
    renderTab([ACCOUNT_A]);
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    await userEvent.click(within(card).getByRole("button", { name: /^Join$/ }));

    expect(launchAll).toHaveBeenCalledWith([1001], 189707, "", undefined, { followUserId: 7001 });
  });

  it("com o servidor escondido, Join fica travado com o motivo e o Random server continua", async () => {
    setFriendsWithCard([friend({ gameId: null })]);
    renderTab([ACCOUNT_A]);
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    expect(within(card).getByRole("button", { name: /^Join$/ })).toBeDisabled();
    expect(within(card).getByText("Server not visible")).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: /Random server/ })).toBeEnabled();
  });

  it("amigo no site não tem jogo nem Random server", async () => {
    setFriendsWithCard([friend({ presenceType: 1, placeId: null, rootPlaceId: null, gameId: null })]);
    renderTab([ACCOUNT_A]);
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    expect(within(card).getByText("On the website")).toBeInTheDocument();
    expect(within(card).queryByRole("button", { name: /Random server/ })).not.toBeInTheDocument();
  });

  function renderWithLinks() {
    const onOpenProfile = vi.fn();
    const onOpenGame = vi.fn();
    renderWithStore(
      <FriendsTab userIds={[1001]} launchAll={launchAll} onOpenProfile={onOpenProfile} onOpenGame={onOpenGame} />,
      { accounts: [ACCOUNT_A, ACCOUNT_B], selectedIds: new Set([1001]), selectedAccounts: [ACCOUNT_A] }
    );
    return { onOpenProfile, onOpenGame };
  }

  it("clicar na pessoa abre o perfil dela e fecha o cartão", async () => {
    setFriendsWithCard([friend()]);
    const { onOpenProfile, onOpenGame } = renderWithLinks();
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    await userEvent.click(within(card).getByRole("button", { name: "Open Friendo's profile" }));

    expect(onOpenProfile).toHaveBeenCalledWith(7001);
    expect(onOpenGame).not.toHaveBeenCalled();
    expect(launchAll).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByTestId("friend-hover-7001")).not.toBeInTheDocument());
  });

  it("clicar no jogo (ícone ou nome) abre a página do jogo", async () => {
    setFriendsWithCard([friend({ placeId: 555, rootPlaceId: 189707 })]);
    const { onOpenGame } = renderWithLinks();
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    await userEvent.click(within(card).getByText("Natural Disaster Survival"));

    expect(onOpenGame).toHaveBeenCalledWith(189707);
    expect(launchAll).not.toHaveBeenCalled();
  });

  it("amigo fora de jogo: a pessoa abre o perfil, e não há link de jogo", async () => {
    setFriendsWithCard([friend({ presenceType: 1, placeId: null, rootPlaceId: null, gameId: null })]);
    renderWithLinks();
    await userEvent.hover(await screen.findByTestId("friend-1001-7001"));
    const card = await screen.findByTestId("friend-hover-7001");

    expect(within(card).getByRole("button", { name: "Open Friendo's profile" })).toBeInTheDocument();
    expect(within(card).queryByRole("button", { name: /^Open Natural/ })).not.toBeInTheDocument();
  });

  it("pelo teclado: o foco no amigo abre o cartão, Tab entra nele e Escape volta", async () => {
    setFriendsWithCard([friend()]);
    renderWithLinks();
    await screen.findByTestId("friend-1001-7001");
    const friendCard = screen.getByRole("button", { name: "Join Friendo" });

    friendCard.focus();
    await userEvent.keyboard("{Shift>}{Tab}{/Shift}");
    await userEvent.tab();
    expect(friendCard).toHaveFocus();
    const card = await screen.findByTestId("friend-hover-7001");

    // A pessoa e o jogo são links do cartão: o Tab passa por eles antes do Join.
    await userEvent.tab();
    expect(within(card).getByRole("button", { name: "Open Friendo's profile" })).toHaveFocus();
    await userEvent.tab();
    expect(within(card).getByRole("button", { name: "Open Natural Disaster Survival" })).toHaveFocus();
    await userEvent.tab();
    expect(within(card).getByRole("button", { name: /^Join$/ })).toHaveFocus();

    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByTestId("friend-hover-7001")).not.toBeInTheDocument());
    expect(friendCard).toHaveFocus();
  });
});
