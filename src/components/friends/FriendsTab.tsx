import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { AlertTriangle, Loader2, Play, RefreshCw, User, Users } from "lucide-react";
import { useStore } from "../../store";
import { accountLabel, hideAccountAvatar } from "../../utils/accountName";
import { useTr } from "../../i18n/text";
import { friendAvatarCache, friendsCache, friendsRoundFresh, startOrJoinRun, type FriendsRun } from "./friendsData";
import { JoinByFollowingToggle, useJoinByFollowing } from "./JoinByFollowingToggle";
import { CardRail } from "../ui/CardRail";
import { Button } from "../ui/Button";
import { StatusBadge, type StatusKind } from "../accounts/StatusBadge";
import type {
  AccountFriends,
  FriendsOnlineProgress,
  OnlineFriend,
  ServerPreference,
  ThumbnailData,
} from "../../types";
import { FriendHoverCard } from "./FriendHoverCard";
import { HOVER_CLOSE_DELAY_MS } from "../ui/hoverClose";
import { useEscapeStack } from "../../hooks/useEscapeStack";

/** Espera do mouse parado num amigo antes de abrir o cartão (e de consultar). */
const HOVER_OPEN_DELAY_MS = 380;
/** Folga para o mouse ir do card do amigo até o cartão sem ele fechar (a de todo o app). */
const FRIEND_HOVER_CLOSE_MS = HOVER_CLOSE_DELAY_MS;

/** O próximo elemento focável depois de `el`, na ordem do documento. */
function focusNextAfter(el: HTMLElement) {
  const focusables = [
    ...document.querySelectorAll<HTMLElement>(
      'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'
    ),
  ].filter((node) => node.offsetParent !== null);
  const index = focusables.indexOf(el);
  focusables[index + 1]?.focus();
}

/**
 * Aba "Friends" da Choose Game.
 *
 * Lista os amigos **online** de cada conta selecionada, agrupados por conta, e
 * manda **todas** as contas selecionadas para o servidor do amigo clicado.
 *
 * Regras de produto que não podem se perder:
 *
 * - O launch passa SEMPRE por `launchAll` (`useLauncher` da Choose Game), que
 *   chama `launch_multiple`. Um laço próprio com `launch_roblox` fura o piso
 *   de espaçamento de 8 s que o backend aplica entre contas.
 * - A lista mostra TODOS os online, não só os entráveis: quem não dá para
 *   seguir aparece esmaecido com o motivo, senão o usuário fica sem entender
 *   por que o amigo sumiu.
 * - Nomes dos AMIGOS nunca são mascarados (são de terceiros e o usuário precisa
 *   reconhecê-los); só os nomes das contas do próprio usuário respeitam
 *   `hideUsernames`.
 */

/**
 * Põe a entrada de uma conta no lugar dela: troca a que já existia ou entra na
 * posição da conta na seleção — a ordem da tela é a da seleção, não a ordem em
 * que as respostas chegam.
 */
export function upsertAccountFriends(
  rows: AccountFriends[],
  entry: AccountFriends,
  order: number[]
): AccountFriends[] {
  const next = rows.filter((row) => row.userId !== entry.userId);
  next.push(entry);
  const position = (userId: number) => {
    const index = order.indexOf(userId);
    return index === -1 ? Number.MAX_SAFE_INTEGER : index;
  };
  return next.sort((a, b) => position(a.userId) - position(b.userId));
}

/**
 * Assinatura de `useLauncher().launchAll`. Declarada aqui (e não importada da
 * `ChooseGameScreen`) só para não criar import circular — a Choose Game importa
 * esta aba.
 */
export type LaunchAllFn = (
  userIds: number[],
  placeId: number,
  jobId?: string,
  onStarted?: () => void,
  extras?: { followUserId?: number; preference?: ServerPreference }
) => Promise<{ ok: boolean; error?: string }>;

/** Um amigo ou é entrável (com alvo resolvido) ou tem um motivo para não ser. */
export type FriendTarget =
  | { joinable: true; placeId: number; jobId: string }
  | { joinable: false; reason: string };

type Translate = ReturnType<typeof useTr>;

/**
 * Decide se dá para entrar no servidor do amigo e, quando não dá, por quê.
 *
 * `placeId` tem prioridade sobre `rootPlaceId`: o Job ID é de um servidor **do
 * place em que o amigo está**, que pode ser um sub-place (Life Sentence tem 6 —
 * o raiz distribui para "VC Only", "Pro Players"...). O raiz com o Job ID de um
 * sub-place pede um servidor que não existe no raiz, e o cliente abria em "This
 * experience has ended". O raiz fica de reserva, para quando o `placeId` não
 * vem.
 */
export function friendTarget(friend: OnlineFriend, t: Translate): FriendTarget {
  if (friend.presenceType === 3) return { joinable: false, reason: t("In Studio") };
  if (friend.presenceType === 1) return { joinable: false, reason: t("On the website") };

  const placeId = friend.placeId ?? friend.rootPlaceId;
  if (friend.presenceType === 2 && friend.gameId && placeId) {
    return { joinable: true, placeId, jobId: friend.gameId };
  }
  // Em jogo, mas sem Job ID: a privacidade do amigo esconde o servidor.
  return { joinable: false, reason: t("Server not visible") };
}

export interface FriendsTabProps {
  /** Contas selecionadas — todas entram juntas no servidor do amigo clicado. */
  userIds: number[];
  /** `useLauncher().launchAll` da Choose Game. Único caminho de launch. */
  launchAll: LaunchAllFn;
  onLaunchStarted?: () => void;
  /** Clique na pessoa do cartão do amigo: abre o perfil dela. */
  onOpenProfile?: (userId: number) => void;
  /** Clique no jogo do cartão do amigo: abre a página do jogo (aba Servers). */
  onOpenGame?: (placeId: number) => void;
}

export function FriendsTab({ userIds, launchAll, onLaunchStarted, onOpenProfile, onOpenGame }: FriendsTabProps) {
  const t = useTr();
  const store = useStore();
  const [joinByFollowing] = useJoinByFollowing();

  // A seleção muda de identidade a cada render da Choose Game; a chave é o que
  // realmente define "outra seleção".
  const userIdsKey = userIds.join(",");
  const userIdsRef = useRef(userIds);
  userIdsRef.current = userIds;
  const userIdsKeyRef = useRef(userIdsKey);
  userIdsKeyRef.current = userIdsKey;

  // Nasce com a última lista desta seleção, se houver: a volta à aba não
  // começa vazia.
  const [groups, setGroups] = useState<AccountFriends[] | null>(
    () => friendsCache.get(userIdsKey) ?? null
  );
  // Montagem com contas consulta o backend (salvo rodada de menos de 2 min);
  // já nascer "carregando" evita um quadro com o estado vazio antes do efeito.
  const [loading, setLoading] = useState(() => userIds.length > 0 && !friendsRoundFresh(userIdsKey));
  const [error, setError] = useState<null | string>(null);
  const [progress, setProgress] = useState<FriendsOnlineProgress | null>(null);
  const [joining, setJoining] = useState<number | null>(null);
  /** Contas que já voltaram na rodada atual (as outras mostram o cache ou "pendente"). */
  const [arrived, setArrived] = useState<Set<number>>(new Set());
  const [, setAvatarVersion] = useState(0);

  /** A rodada que esta tela está acompanhando — eventos de outra são ignorados. */
  const runRef = useRef<FriendsRun | null>(null);
  const avatarsLoadingRef = useRef<Set<number>>(new Set());

  /**
   * Busca as miniaturas dos amigos ainda sem avatar, **em lote** (mesmo comando
   * usado pela lista de contas). O cache é da sessão: voltar à aba não refaz a
   * chamada para quem já tem foto.
   */
  const loadFriendAvatars = useCallback(async (rows: AccountFriends[]) => {
    const wanted = new Set<number>();
    for (const row of rows) for (const friend of row.friends) wanted.add(friend.userId);
    const missing = [...wanted].filter(
      (id) => !friendAvatarCache.has(String(id)) && !avatarsLoadingRef.current.has(id)
    );
    if (missing.length === 0) return;
    missing.forEach((id) => avatarsLoadingRef.current.add(id));
    try {
      const results: ThumbnailData[] = await invoke("batched_get_avatar_headshots", {
        userIds: missing,
        // A foto é grande no card (76px): 48x48 ficava borrada.
        size: "150x150",
      });
      for (const result of results || []) {
        if (result.imageUrl) friendAvatarCache.set(String(result.targetId), result.imageUrl);
      }
      setAvatarVersion((v) => v + 1);
    } catch {
      // Avatar é enfeite: falhar aqui não pode derrubar a lista de amigos.
    } finally {
      missing.forEach((id) => avatarsLoadingRef.current.delete(id));
    }
  }, []);

  const load = useCallback(async () => {
    const ids = userIdsRef.current;
    const key = userIdsKeyRef.current;
    if (ids.length === 0) {
      runRef.current = null;
      setGroups([]);
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    setProgress({ done: 0, total: ids.length });
    // Se o backend ainda está percorrendo esta mesma seleção (a aba saiu e
    // voltou no meio), acompanha aquela rodada em vez de abrir outra.
    const run = startOrJoinRun(key, ids);
    runRef.current = run;
    setArrived(new Set(run.arrived));
    try {
      const list = await run.promise;
      if (runRef.current !== run) return;
      setGroups(list);
      void loadFriendAvatars(list);
    } catch (e) {
      if (runRef.current !== run) return;
      // Falha global (o comando inteiro caiu) — erro por conta vem em `row.error`.
      // O que estava na tela (do cache) fica: o erro aparece em cima dela.
      setError(String(e));
      setGroups((prev) => prev ?? []);
    } finally {
      if (runRef.current === run) {
        setLoading(false);
        setProgress(null);
      }
    }
  }, [loadFriendAvatars]);

  // Recarrega quando a seleção muda — partindo da última lista dela, se houver.
  // Voltar à aba com uma rodada de menos de 2 min só mostra a lista: no máximo
  // uma rodada inteira a cada 2 min (o Reload continua forçando).
  useEffect(() => {
    const cached = friendsCache.get(userIdsKey);
    setGroups(cached ?? null);
    if (cached && friendsRoundFresh(userIdsKey)) {
      runRef.current = null;
      setLoading(false);
      setProgress(null);
      void loadFriendAvatars(cached);
      return;
    }
    void load();
  }, [userIdsKey, load, loadFriendAvatars]);

  // Progresso do backend enquanto percorre as contas: a contagem e a entrada
  // da conta que acabou de voltar, que já vai para a tela. `listen` é
  // assíncrono: se o efeito já foi desmontado quando a promise resolver,
  // desinscreve na hora.
  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    void listen<FriendsOnlineProgress>("friends-online-progress", (event) => {
      const payload = event.payload;
      if (!payload) return;
      const run = runRef.current;
      if (!run) return;
      // Sem `requestId` é evento antigo do backend: vale só a contagem.
      if (payload.requestId != null && payload.requestId !== run.requestId) return;
      setProgress({ done: payload.done, total: payload.total });

      const entry = payload.entry;
      if (!entry || payload.requestId == null) return;
      run.arrived.add(entry.userId);
      setArrived(new Set(run.arrived));
      const key = userIdsKeyRef.current;
      const order = userIdsRef.current;
      setGroups((prev) => upsertAccountFriends(prev ?? [], entry, order));
      // O cache também recebe a conta: sair da aba no meio da rodada e voltar
      // mostra o que já tinha chegado.
      friendsCache.set(key, upsertAccountFriends(friendsCache.get(key) ?? [], entry, order));
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // ── Cartão do amigo (hover / foco do teclado) ────────────────────────────
  const [hover, setHover] = useState<{ friend: OnlineFriend; anchor: HTMLElement } | null>(null);
  const hoverRef = useRef(hover);
  hoverRef.current = hover;
  const openTimer = useRef<number | null>(null);
  const closeTimer = useRef<null | number>(null);
  const hoverCardEl = useRef<HTMLDivElement | null>(null);
  /** Devolver o foco ao card (Escape) não pode reabrir o cartão na hora. */
  const suppressFocusOpen = useRef(false);

  const clearHoverTimers = useCallback(() => {
    if (openTimer.current !== null) window.clearTimeout(openTimer.current);
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
    openTimer.current = null;
    closeTimer.current = null;
  }, []);

  function scheduleHoverOpen(friend: OnlineFriend, anchor: HTMLElement) {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
    closeTimer.current = null;
    const current = hoverRef.current;
    if (current && current.friend.userId === friend.userId && current.anchor === anchor) return;
    if (openTimer.current !== null) window.clearTimeout(openTimer.current);
    openTimer.current = window.setTimeout(() => {
      openTimer.current = null;
      setHover({ friend, anchor });
    }, HOVER_OPEN_DELAY_MS);
  }

  function scheduleHoverClose() {
    if (openTimer.current !== null) window.clearTimeout(openTimer.current);
    openTimer.current = null;
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout((): void => {
      closeTimer.current = null;
      setHover(null);
    }, FRIEND_HOVER_CLOSE_MS);
  }

  function keepHoverOpen() {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
    closeTimer.current = null;
  }

  function closeHoverNow() {
    clearHoverTimers();
    setHover(null);
  }

  useEffect(() => clearHoverTimers, [clearHoverTimers]);

  // Rolar a fileira ou a aba tira o card do lugar: o cartão fecha.
  useEffect(() => {
    if (!hover) return;
    const onScroll = (e: Event) => {
      if (hoverCardEl.current && e.target instanceof Node && hoverCardEl.current.contains(e.target)) return;
      closeHoverNow();
    };
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hover]);

  // Escape com o cartão aberto fecha só o cartão (não a Choose Game).
  useEscapeStack(hover !== null, closeHoverNow);

  /** O card focável de um amigo (o botão do Join, ou o card de quem não dá para entrar). */
  const cardOf = (anchor: HTMLElement) => anchor.querySelector<HTMLElement>(".fr-card") ?? anchor;

  function exitHoverCard(direction: "back" | "forward" | "escape") {
    const current = hoverRef.current;
    if (!current) return;
    const card = cardOf(current.anchor);
    if (direction === "forward") {
      closeHoverNow();
      focusNextAfter(card);
      return;
    }
    if (direction === "escape") closeHoverNow();
    suppressFocusOpen.current = direction === "escape";
    card.focus();
  }

  async function handleRandomFriendGame(friend: OnlineFriend) {
    const placeId = friend.rootPlaceId ?? friend.placeId;
    if (!placeId || joining !== null) return;
    closeHoverNow();
    setJoining(friend.userId);
    try {
      // Servidor sorteado do jogo do amigo, pelo mesmo caminho de launch; se o
      // sorteio falhar, o launch segue e o Roblox escolhe o servidor.
      await launchAll(userIdsRef.current, placeId, "", onLaunchStarted, { preference: "random" });
    } finally {
      setJoining(null);
    }
  }

  /** Nome da CONTA do usuário (respeita o mascaramento). */
  function accountName(userId: number): string {
    const account = store.accounts.find((a) => a.UserID === userId);
    return accountLabel(account, store, userId);
  }

  async function handleJoinFriend(friend: OnlineFriend, target: FriendTarget) {
    if (!target.joinable || joining !== null) return;
    setJoining(friend.userId);
    try {
      // Um alvo só, resolvido uma vez: TODAS as contas selecionadas entram no
      // mesmo servidor pelo caminho normal de launch em lote. Com "seguir"
      // (padrão), o Roblox põe as contas no servidor do amigo — o jeito do RAM
      // antigo, que não esbarrava no CAPTCHA (ver JoinByFollowingToggle).
      if (joinByFollowing) {
        await launchAll(userIdsRef.current, target.placeId, "", onLaunchStarted, { followUserId: friend.userId });
      } else {
        await launchAll(userIdsRef.current, target.placeId, target.jobId, onLaunchStarted);
      }
    } finally {
      setJoining(null);
    }
  }

  const rows = groups ?? [];
  const totalFriends = rows.reduce((sum, row) => sum + row.friends.length, 0);
  const hasAccountError = rows.some((row) => row.error);
  // Com contas na tela, cada uma já diz "No friends online" no próprio bloco:
  // o aviso grande do topo só repetia isso (pedido do dono, 08/10/2026). Ele
  // fica só para quando não sobra bloco nenhum para dizer.
  const showEmptyState =
    !loading && groups !== null && totalFriends === 0 && !hasAccountError && !error && rows.length === 0;

  /**
   * O que a tela desenha, conta por conta. Enquanto a rodada corre, a ordem é
   * a da seleção (a mesma que o backend devolve no fim) e cada conta é uma de
   * três: já voltou nesta rodada, ainda mostra a lista anterior (com um
   * indicador de atualização) ou ainda não tem nada (pendente). Fora da
   * rodada, é a lista do backend como veio.
   */
  type Slot =
    | { kind: "row"; row: AccountFriends; updating: boolean }
    | { kind: "pending"; userId: number };
  const slots: Slot[] = loading
    ? [...new Set(userIds.filter((id) => id > 0))].map((userId): Slot => {
        const row = rows.find((r) => r.userId === userId);
        return row
          ? { kind: "row", row, updating: !arrived.has(userId) }
          : { kind: "pending", userId };
      })
    : rows.map((row): Slot => ({ kind: "row", row, updating: false }));

  /** Foto da CONTA do usuário (respeita o mascaramento). */
  function accountAvatar(userId: number) {
    const url = hideAccountAvatar(store) ? undefined : store.avatarUrls.get(userId);
    return url ? (
      <img src={url} alt="" className="gl-rail-avatar" />
    ) : (
      <span className="gl-rail-avatar" aria-hidden="true">
        <User size={13} strokeWidth={1.8} />
      </span>
    );
  }

  return (
    <div className="cg-pane fr-tab" data-testid="friends-tab">
      {/* ── Cabeçalho: quantos estão online (ou o progresso da rodada) e recarregar. */}
      <header className="fr-head">
        <div className="min-w-0">
          <h3 className="gl-section-title">{t("Online friends")}</h3>
          <p className="gl-section-text tabular-nums">
            {loading
              ? progress
                ? t("Checking friends {{done}}/{{total}}...", {
                    done: progress.done,
                    total: progress.total,
                  })
                : t("Loading friends...")
              : t("{{count}} online", { count: totalFriends })}
          </p>
        </div>
        <Button variant="secondary" size="sm" onClick={() => void load()} disabled={loading}>
          <RefreshCw size={14} strokeWidth={1.8} className={loading ? "animate-spin" : undefined} aria-hidden="true" />
          {t("Reload")}
        </Button>
      </header>

      <JoinByFollowingToggle />

      {error && (
        <div role="alert" className="cg-note" data-tone="danger">
          <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
          <span className="cg-note-body break-words">{error}</span>
        </div>
      )}

      {showEmptyState && (
        <div data-testid="friends-empty" className="gl-empty">
          <Users size={22} strokeWidth={1.6} aria-hidden="true" />
          <p className="gl-empty-title">{t("No friends online right now")}</p>
        </div>
      )}

      {/* ── Uma fileira por conta selecionada, como o "Friends" do site do
          Roblox (pedido do dono, 14/10/2026): a lista em linha cheia deixava
          a tela larga vazia. Cada conta aparece quando a leitura dela volta.
          `div` e não `section` em volta: as seções aqui dentro são as
          fileiras, uma por conta (o teste conta e ordena por elas). */}
      <div className="gl-section fr-rails">
        {slots.map((slot) =>
          slot.kind === "pending" ? (
            // Conta que ainda não voltou: o cabeçalho já aparece, com lugares
            // vazios do tamanho dos amigos.
            <CardRail
              key={slot.userId}
              testId={`friends-pending-${slot.userId}`}
              ariaBusy
              leading={accountAvatar(slot.userId)}
              title={accountName(slot.userId)}
              meta={
                <>
                  <Loader2 size={13} className="animate-spin" aria-hidden="true" />
                  {t("Loading friends...")}
                </>
              }
            >
              {Array.from({ length: 6 }, (_, i) => (
                <div key={i} className="fr-card fr-card-skeleton" aria-hidden="true">
                  <span className="fr-avatar gl-shimmer" />
                  <span className="gl-bar gl-shimmer fr-bar" />
                  <span className="gl-bar gl-bar-short gl-shimmer fr-bar" />
                </div>
              ))}
            </CardRail>
          ) : (
            <CardRail
              key={slot.row.userId}
              testId={`friends-group-${slot.row.userId}`}
              ariaBusy={slot.updating}
              leading={accountAvatar(slot.row.userId)}
              title={accountName(slot.row.userId)}
              meta={
                <>
                  {slot.updating && (
                    // A lista é a da última consulta; a nova desta conta ainda
                    // não voltou.
                    <Loader2
                      size={13}
                      className="animate-spin"
                      data-testid={`friends-updating-${slot.row.userId}`}
                      aria-label={t("Updating...")}
                    />
                  )}
                  <span className="tabular-nums">{t("{{count}} online", { count: slot.row.friends.length })}</span>
                </>
              }
            >
              {slot.row.error ? (
                <div className="gl-rail-note gl-error">{slot.row.error}</div>
              ) : slot.row.friends.length === 0 ? (
                <div className="gl-rail-note">{t("No friends online")}</div>
              ) : (
                slot.row.friends.map((friend) => {
                  const target = friendTarget(friend, t);
                  const label = friend.displayName || friend.name;
                  const avatar = friendAvatarCache.get(String(friend.userId));
                  const busy = joining === friend.userId;
                  const presence = PRESENCE[friend.presenceType];

                  const inner = (
                    <>
                      <span className="fr-avatar">
                        {avatar ? <img src={avatar} alt="" /> : <User size={28} strokeWidth={1.4} aria-hidden="true" />}
                        {presence && (
                          <span className="fr-presence">
                            <StatusBadge kind={presence} label="" size={18} decorative />
                          </span>
                        )}
                      </span>
                      <span className="fr-name">{label}</span>
                      <span className="fr-where">
                        {target.joinable ? friend.lastLocation || t("In Game") : target.reason}
                      </span>
                    </>
                  );

                  return (
                    <div
                      key={friend.userId}
                      data-testid={`friend-${slot.row.userId}-${friend.userId}`}
                      className="fr-slot"
                      onMouseEnter={(e) => scheduleHoverOpen(friend, e.currentTarget)}
                      onMouseLeave={scheduleHoverClose}
                      onFocus={(e) => {
                        if (suppressFocusOpen.current) {
                          suppressFocusOpen.current = false;
                          return;
                        }
                        // Só o foco do teclado abre na hora; o do clique já tem o mouse.
                        if (e.target.matches?.(":focus-visible")) {
                          clearHoverTimers();
                          setHover({ friend, anchor: e.currentTarget });
                        }
                      }}
                      onBlur={(e) => {
                        const next = e.relatedTarget as Node | null;
                        if (next && hoverCardEl.current?.contains(next)) return;
                        if (next && e.currentTarget.contains(next)) return;
                        scheduleHoverClose();
                      }}
                      onKeyDown={(e) => {
                        // Tab no card com o cartão aberto entra no cartão (Join, Random server).
                        const current = hoverRef.current;
                        if (e.key !== "Tab" || e.shiftKey || !current || current.friend.userId !== friend.userId) return;
                        const first = hoverCardEl.current?.querySelector<HTMLButtonElement>("button:not(:disabled)");
                        if (!first) return;
                        e.preventDefault();
                        keepHoverOpen();
                        first.focus();
                      }}
                    >
                      {target.joinable ? (
                        <button
                          type="button"
                          onClick={() => {
                            closeHoverNow();
                            void handleJoinFriend(friend, target);
                          }}
                          disabled={joining !== null || userIds.length === 0}
                          className="fr-card"
                          aria-label={t("Join {{name}}", { name: label })}
                        >
                          {inner}
                          {/* O botão é o card inteiro; isto é só a cara do Jogar. */}
                          <span className="ui-btn ui-btn-sm gl-join fr-join">
                            {busy ? (
                              <Loader2 size={13} className="animate-spin" aria-hidden="true" />
                            ) : (
                              <Play size={12} strokeWidth={2.4} fill="currentColor" aria-hidden="true" />
                            )}
                            {busy ? t("Joining...") : t("Join")}
                          </span>
                        </button>
                      ) : (
                        // Focável de propósito: o teclado também abre o cartão
                        // (o "Random server" do jogo dele vale mesmo com o
                        // servidor escondido).
                        <div
                          className="fr-card opacity-50"
                          tabIndex={0}
                          aria-label={`${label} · ${target.reason}`}
                        >
                          {inner}
                        </div>
                      )}
                    </div>
                  );
                })
              )}
            </CardRail>
          )
        )}
      </div>

      {hover &&
        (() => {
          const { friend, anchor } = hover;
          const target = friendTarget(friend, t);
          const placeForRandom = friend.presenceType === 2 ? (friend.rootPlaceId ?? friend.placeId) : null;
          return (
            <FriendHoverCard
              key={friend.userId}
              friend={friend}
              anchor={anchor}
              avatarUrl={friendAvatarCache.get(String(friend.userId))}
              iconUserId={userIds[0] ?? null}
              joinBlockedReason={target.joinable ? null : target.reason}
              busy={joining === friend.userId}
              disabled={joining !== null || userIds.length === 0}
              onJoin={() => {
                if (!target.joinable) return;
                closeHoverNow();
                void handleJoinFriend(friend, target);
              }}
              onRandomServer={placeForRandom ? () => void handleRandomFriendGame(friend) : null}
              onPointerEnter={keepHoverOpen}
              onPointerLeave={scheduleHoverClose}
              onExit={exitHoverCard}
              onOpenProfile={
                onOpenProfile
                  ? () => {
                      closeHoverNow();
                      onOpenProfile(friend.userId);
                    }
                  : undefined
              }
              onOpenGame={
                onOpenGame
                  ? (placeId) => {
                      closeHoverNow();
                      onOpenGame(placeId);
                    }
                  : undefined
              }
              containerRef={(el) => {
                hoverCardEl.current = el;
              }}
            />
          );
        })()}
    </div>
  );
}

/** O selo de presença no canto da foto do amigo (o mesmo da lista de contas). */
const PRESENCE: Partial<Record<number, StatusKind>> = {
  1: "online",
  2: "ingame",
  3: "studio",
};
