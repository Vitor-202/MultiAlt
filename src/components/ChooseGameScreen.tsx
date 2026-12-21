import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useConfirm, usePrompt } from "../hooks/usePrompt";
import { useJoinOnlineWarning } from "../hooks/useJoinOnlineWarning";
import { useEscapeStack } from "../hooks/useEscapeStack";
import { FavoritesRail } from "./server-list/FavoritesRail";
import { getVipLinkChecks, isBrokenVipCheck, vipCheckFor } from "./server-list/vipLinkChecks";
import { GamesTab } from "./server-list/GamesTab";
import { RecentTab } from "./server-list/RecentTab";
import { JoinByFollowingToggle, useJoinByFollowing } from "./friends/JoinByFollowingToggle";
import { AccountRecentGames } from "./server-list/AccountRecentGames";
import { loadFavorites, recordRecentGame, updateFavorites } from "./server-list/types";
import type { FavoriteGame, GameEntry, VipServer } from "./server-list/types";
import { FriendsTab } from "./friends/FriendsTab";
import { SelectedAccountsPreview } from "./accounts/SelectedAccountsPreview";
import { tr, useTr } from "../i18n/text";
import { useStore } from "../store";
import {
  AlertTriangle,
  ArrowLeft,
  Bookmark,
  Bot,
  CheckCircle2,
  Eye,
  Hourglass,
  Info,
  Lightbulb,
  Link2,
  Loader2,
  Play,
  Server,
  TerminalSquare,
  UserSearch,
  Wrench,
} from "lucide-react";
import { Button } from "./ui/Button";
import {
  cancelWaitForPlayer,
  startWaitForPlayer,
  useWaitForPlayerHost,
  useWaitWatch,
} from "./follow/waitForPlayerWatch";
import { WAIT_POLL_INTERVAL_MS } from "../utils/waitForPlayer";
import { LinkPreviewCard, PlayerPreviewCard, useLinkPreview, usePlayerPreview } from "./follow/followPreviews";
import { RecentLinksList, RecentPlayersList } from "./follow/FollowRecentList";
import {
  addRecentFollowLink,
  addRecentFollowPlayer,
  clearRecentFollowLinks,
  clearRecentFollowPlayers,
  loadFollowRecents,
  visibleRecentFollowLinks,
} from "./follow/followRecents";
import { newPresetDraft } from "../utils/presets";
import type { AutoServerPick, LaunchTarget } from "../store";
import type { JoinTarget, PickedServer, ServerPreference } from "../types";
import { isLaunchAlreadyActiveError, launchErrorText } from "../utils/robloxErrors";
import { TourButton } from "./tour/TourButton";

/**
 * Aba Webview: o roblox.com logado na primeira conta selecionada. Grátis nas
 * duas builds desde 03/12/2026 (dono); nasceu PRO.
 */
const RobloxWebviewTab = lazy(() => import("./webview/RobloxWebviewTab").then((m) => ({ default: m.RobloxWebviewTab })));

/**
 * Aba Servers: a página do jogo (arte, descrição, links, game passes) com os
 * servidores ao lado. Desenho, então grátis nas duas builds (regra do dono de
 * 14/11/2026); só os servidores dos amigos são PRO, dentro dela.
 */
const GamePage = lazy(() => import("./servers/GamePage").then((m) => ({ default: m.GamePage })));

/**
 * Só as formas de escolher o jogo. Console e Windows viraram a página Console
 * da barra lateral (11/10/2026), e as listas da sessão moram na página Session.
 */
type TabId = "games" | "recent" | "servers" | "friends" | "follow" | "webview";

/** Extra launch parameters for targets that were already resolved (join links). */
type LaunchExtras = Pick<LaunchTarget, "launchData" | "joinVip" | "linkCode" | "followUserId" | "autoServer">;
/**
 * `quickJoin`: "Entrar no jogo" dos Favoritos, Jogos e Recentes — sem servidor
 * escolhido. Os filtros da aba Servidores (preferência, região) não valem aí
 * (pedido do dono, 15/10/2026): uma conta entra direto (o Roblox escolhe o
 * servidor, na hora); várias procuram só um servidor onde caibam juntas.
 */
type LaunchOptions = LaunchExtras & {
  quickJoin?: boolean;
  /**
   * Força o jeito de escolher o servidor deste launch, sem filtro de região —
   * o "Random server" dos cards e do cartão do amigo. Sem o campo, vale a
   * preferência da aba Servers (ou o "melhor encaixe" da entrada rápida).
   */
  preference?: ServerPreference;
};

/** Result of a launch attempt, so callers can surface the failure inline. */
type LaunchResult = { ok: boolean; error?: string };

/** Launches all selected accounts into a given place/job. */
/**
 * Contas cujo launch está na preparação (conferindo presença, escolhendo
 * servidor) — compartilhado entre todas as abas, que têm cada uma o seu
 * `useLauncher`. Ver a trava de duplo clique em `launchAll`.
 */
const launchesPreparing = new Set<number>();

export function resetLaunchesPreparingForTests() {
  launchesPreparing.clear();
  lastTab = "games";
}

/**
 * A última aba usada, enquanto o app está aberto: sair para outra página
 * (Session, Console...) e voltar reabre a Choose Game nela (pedido do dono,
 * 13/11/2026). A primeira é a Games, que tem os favoritos no topo — a aba
 * Favorites saiu no mesmo dia.
 */
let lastTab: TabId = "games";

function useLauncher() {
  const store = useStore();
  const confirmJoinOnline = useJoinOnlineWarning(); // the "already online" question
  const confirm = useConfirm();

  /**
   * Resolve o servidor do lote conforme a preferência do usuário
   * (`Random`/`Emptiest`/`Fullest`, com filtro de país opcional).
   *
   * Resolvido **uma vez** para o lote inteiro: todas as contas recebem o mesmo
   * Job ID e caem juntas. Só roda quando o usuário não escolheu servidor — um
   * Job ID explícito, um VIP ou o Follow sempre vencem a preferência.
   *
   * Falha aqui nunca cancela o launch: sem servidor resolvido o lote segue com
   * Job vazio, que é o comportamento de sempre.
   */
  async function resolvePreferredJob(
    userIds: number[],
    placeId: number,
    quickJoin = false,
    forced?: ServerPreference
  ): Promise<{ jobId: string; cancelled: boolean; auto?: AutoServerPick }> {
    // Entrada rápida com várias contas: só o "mesmo servidor com vaga para
    // todas" (melhor encaixe), sem a preferência nem o filtro de região.
    // Um jeito forçado (o "Random server") vale como pedido, também sem região.
    const preference = forced ?? (quickJoin ? "bestfit" : store.serverPreference);
    const regionFilter = forced || quickJoin ? "" : store.serverRegionFilter;
    if (preference === "none" || userIds.length === 0) {
      return { jobId: "", cancelled: false };
    }
    try {
      const picked = await invoke<PickedServer>("pick_server", {
        userId: userIds[0],
        placeId,
        preference,
        accounts: userIds.length,
        countryCode: regionFilter || null,
      });
      if (picked.regionFallback) {
        const ok = await confirm(
          tr("No server found in {{region}}. Join the best available one instead?", {
            region: regionFilter,
          })
        );
        if (!ok) return { jobId: "", cancelled: true };
      }
      // A fila confere a vaga deste servidor antes de cada conta e troca de
      // servidor para as que faltam quando ele enche (relato de 04/12/2026).
      const auto: AutoServerPick = {
        preference,
        playing: picked.playing,
        maxPlayers: picked.maxPlayers,
      };
      return { jobId: picked.jobId, cancelled: false, auto };
    } catch (e) {
      store.addToast(tr("Could not pick a server: {{error}}", { error: String(e) }));
      return { jobId: "", cancelled: false };
    }
  }

  async function launchAll(
    userIds: number[],
    placeId: number,
    jobId: string = "",
    onStarted?: () => void,
    options?: LaunchOptions
  ): Promise<LaunchResult> {
    const { quickJoin = false, preference, ...extras } = options ?? {};
    // Duplo clique (relato do dono, 15/10/2026): entre o clique e a fila
    // existir, a tela confere quem está online e escolhe o servidor — alguns
    // segundos sem resposta. O segundo clique abria a mesma conta de novo e o
    // Roblox derrubava uma das duas (erro 276). Conta já em preparação aqui
    // não começa outro launch.
    if (userIds.some((id) => launchesPreparing.has(id))) {
      const error = tr("This launch is already starting");
      store.addToast(error);
      return { ok: false, error };
    }
    userIds.forEach((id) => launchesPreparing.add(id));
    // Resposta na hora: fecha a Escolher jogo e vai para a Sessão, que mostra
    // a preparação ("Escolhendo servidor...") e, depois, a fila.
    onStarted?.();
    store.setLaunchPreparing({ userIds, step: "checking" });
    try {
      if (!(await confirmJoinOnline(userIds))) return { ok: false };

      // A preferência só entra quando o usuário não escolheu servidor (e não
      // quando se segue alguém: aí quem escolhe o servidor é o Roblox).
      // Uma conta na entrada rápida: nada a buscar — o Roblox põe a conta num
      // servidor na hora. Era aqui que o clique demorava segundos.
      // Com o Shuffle Job ID ligado, nada de servidor único para o lote: o
      // shuffle pede servidores diferentes, e o backend só sorteia com Job ID
      // vazio (antes a preferência "bestfit" punha todas no mesmo servidor).
      const needsServer =
        !jobId.trim() && !extras.joinVip && !extras.followUserId && !store.shuffleJobId;
      if (needsServer && !(quickJoin && userIds.length === 1 && !preference)) {
        store.setLaunchPreparing({ userIds, step: "server" });
        const preferred = await resolvePreferredJob(userIds, placeId, quickJoin, preference);
        if (preferred.cancelled) return { ok: false };
        jobId = preferred.jobId;
        if (preferred.jobId && preferred.auto) extras.autoServer = preferred.auto;
      }
      store.setLaunchPreparing({ userIds, step: "starting" });
      return await startLaunch(userIds, placeId, jobId, extras);
    } finally {
      userIds.forEach((id) => launchesPreparing.delete(id));
      store.setLaunchPreparing(null);
    }
  }

  async function startLaunch(
    userIds: number[],
    placeId: number,
    jobId: string,
    extras?: LaunchExtras
  ): Promise<LaunchResult> {
    // Keep the launch input fields in sync for the UI, but pass the target
    // explicitly to the launch call. setPlaceId/setJobId are async state
    // updates, so the launch closure would otherwise read the PREVIOUS
    // place/job — this is what caused clicking a game's VIP to sometimes join
    // the previously-selected game's VIP instead.
    const placeIdText = String(placeId);
    // `askRobloxUpdate`: o clique veio da Choose Game (item 17).
    const target: LaunchTarget = { placeId: placeIdText, jobId, ...(extras || {}), askRobloxUpdate: true };
    store.setPlaceId(placeIdText);
    // The visible Job ID field holds the VIP code in its `vip:` form so a
    // manual re-launch from the field hits the same private server.
    store.setJobId(extras?.joinVip && extras.linkCode ? `vip:${extras.linkCode}` : jobId);
    try {
      // "Seguir" só existe no lote (`launch_multiple`), que aceita uma conta.
      if (userIds.length === 1 && !extras?.followUserId) {
        const attempt = await store.joinServer(userIds[0], target);
        if (attempt !== "started") {
          // O store já avisou (recusa) ou já pôs a faixa de erro (falha): aqui só
          // não se pode devolver `ok`, senão a tela anuncia um launch que não
          // aconteceu. A frase da recusa vai para a linha inline de quem a mostra.
          if (attempt === "refused") {
            return { ok: false, error: tr("Another launch is still running") };
          }
          return { ok: false };
        }
      } else {
        await store.launchMultiple(userIds, target);
      }
      // Recent games are recorded by the store on a successful launch.
      return { ok: true };
    } catch (e) {
      if (isLaunchAlreadyActiveError(e)) {
        // Recusa por sequência já em andamento: o store já avisou com um toast
        // traduzido. Repetir aqui mostraria a mesma frase duas vezes, e o
        // "Launch failed: {{error}}" despejaria o código do backend na tela.
        return { ok: false, error: tr("Another launch is still running") };
      }
      store.addToast(tr("Launch error: {{error}}", { error: launchErrorText(e, tr) }));
      return { ok: false, error: launchErrorText(e, tr) };
    }
  }

  return launchAll;
}

/**
 * Como lançar um alvo que o `resolve_join_link` resolveu — o mesmo para o Join
 * link da aba Follow e o "Join" de um VIP salvo num favorito:
 * private → `joinVip` + código (o `launchMultiple` o reescreve como `vip:<código>`);
 * invite/job → o Job ID resolvido; place → sem Job ID nenhum.
 */
export function launchForJoinTarget(target: JoinTarget): { placeId: number; jobId: string; extras: LaunchExtras } {
  const vipCode = (target.linkCode || target.accessCode || "").trim();
  const isPrivate = target.kind === "private" && vipCode !== "";
  const jobId = isPrivate || target.kind === "place" ? "" : target.jobId;
  return {
    placeId: target.placeId,
    jobId,
    extras: {
      launchData: target.launchData || undefined,
      joinVip: isPrivate || undefined,
      linkCode: isPrivate ? vipCode : undefined,
    },
  };
}

// ── Join link section ─────────────────────────────────────────────────────────
/**
 * Resolves a pasted Roblox link (experience invite, VIP/private server, plain
 * game, `roblox://` deep link, `ro.blox.com` short link) through the backend
 * and launches every selected account into the resolved target.
 */
function JoinLinkSection({ userIds, onOpenSession }: { userIds: number[]; onOpenSession?: () => void }) {
  const t = useTr();
  const launchAll = useLauncher();
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<null | string>(null);
  const [resolved, setResolved] = useState<JoinTarget | null>(null);
  const [recentLinks, setRecentLinks] = useState(() => loadFollowRecents().links);
  const id = useId();
  const viewer = userIds[0] ?? null;
  const linkPreview = useLinkPreview(link, viewer);
  const visibleLinks = visibleRecentFollowLinks(recentLinks, userIds);

  function describeTarget(target: JoinTarget): string {
    const kindLabel =
      target.kind === "invite"
        ? t("Invite")
        : target.kind === "private"
          ? t("Private server")
          : target.kind === "job"
            ? t("Server")
            : t("Game");
    const parts = [kindLabel, t("place {{placeId}}", { placeId: String(target.placeId) })];
    if (target.jobId) parts.push(t("server {{jobId}}", { jobId: target.jobId }));
    return parts.join(" · ");
  }

  function changeLink(value: string, pasted: boolean) {
    setLink(value);
    setResolved(null);
    setError(null);
    // Colou: a prévia vem na hora, sem esperar a digitação parar.
    if (pasted) linkPreview.check(value);
  }

  async function handleJoin() {
    const value = link.trim();
    if (!value || busy || userIds.length === 0) return;
    // O Join resolve por conta própria; a prévia pendente não vale a ida.
    linkPreview.cancel();
    setBusy(true);
    setError(null);
    setResolved(null);
    try {
      const target = await invoke<JoinTarget>("resolve_join_link", {
        userId: userIds[0],
        link: value,
      });
      setResolved(target);
      if (target && target.placeId > 0) {
        setRecentLinks(addRecentFollowLink({ raw: value, kind: target.kind, placeId: target.placeId }, userIds).links);
      }

      const launch = launchForJoinTarget(target);
      const result = await launchAll(userIds, launch.placeId, launch.jobId, undefined, launch.extras);
      if (!result.ok && result.error) setError(result.error);
    } catch (e) {
      // Keep the typed link so the user can fix it.
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="fw-card" aria-labelledby={`${id}-title`} data-testid="follow-join-link">
      <FollowSectionHead
        id={`${id}-title`}
        icon={<Link2 size={17} strokeWidth={1.8} />}
        title={t("Join link")}
        text={t("Paste an experience invite, a VIP/private server link or a plain game link. All selected accounts join the same place.")}
        count={userIds.length}
      />

      <div className="fw-field">
        <label htmlFor={`${id}-link`} className="fw-label">
          {t("Link")}
        </label>
        <div className="fw-row">
          <input
            id={`${id}-link`}
            value={link}
            onChange={(e) =>
              changeLink(e.target.value, (e.nativeEvent as InputEvent).inputType === "insertFromPaste")
            }
            onKeyDown={(e) => {
              if (e.key === "Enter") handleJoin();
            }}
            placeholder={t("e.g. https://www.roblox.com/share?code=abc123&type=ExperienceInvite")}
            className="ui-field fw-input"
            spellCheck={false}
            autoComplete="off"
            disabled={busy}
          />
          <Button
            onClick={handleJoin}
            disabled={busy || !link.trim() || userIds.length === 0}
            className="gl-join fw-go"
          >
            {busy ? (
              <Loader2 size={14} className="animate-spin" aria-hidden="true" />
            ) : (
              <Play size={13} strokeWidth={2.4} fill="currentColor" aria-hidden="true" />
            )}
            {busy ? t("Resolving link...") : t("Join")}
          </Button>
        </div>
      </div>

      {/* Depois do Join quem fala é o resultado; antes, a prévia do link. */}
      {!resolved && !error && !busy && <LinkPreviewCard preview={linkPreview.preview} />}

      {resolved && (
        <div className="cg-note">
          <CheckCircle2 size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon cg-note-icon-ok" />
          <span className="cg-note-body truncate">{describeTarget(resolved)}</span>
          {/* Quem está entrando aparece na página Session. */}
          {onOpenSession && (
            <Button variant="ghost" size="sm" onClick={onOpenSession} className="cg-note-action">
              {t("Open Session")}
            </Button>
          )}
        </div>
      )}

      {resolved?.note && (
        <div className="cg-note" data-tone="warn">
          <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
          <span className="cg-note-body">
            {t("This invite is no longer valid ({{note}}) — joining the game's public servers instead.", {
              note: resolved.note,
            })}
          </span>
        </div>
      )}

      {error && (
        <div className="cg-note" data-tone="danger">
          <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
          <span className="cg-note-body break-words">{error}</span>
        </div>
      )}

      <RecentLinksList
        id={`${id}-recent`}
        links={visibleLinks}
        viewerUserId={viewer}
        onPick={(entry) => {
          setLink(entry.raw);
          setResolved(null);
          setError(null);
          linkPreview.check(entry.raw);
        }}
        onClear={() => setRecentLinks(clearRecentFollowLinks().links)}
      />
    </section>
  );
}

/**
 * O cabeçalho de cada seção da aba Seguir: ícone, título, a frase do que ela
 * faz e quantas contas vão juntas.
 */
function FollowSectionHead({
  id,
  icon,
  title,
  text,
  count,
}: {
  id: string;
  icon: React.ReactNode;
  title: string;
  text: string;
  count?: number;
}) {
  const t = useTr();
  return (
    <header className="fw-head">
      <span className="fw-icon" aria-hidden="true">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <h3 id={id} className="fw-title">
          {title}
        </h3>
        <p className="fw-text">{text}</p>
      </div>
      {count !== undefined && (
        <span className="fw-count">{count === 1 ? t("1 account") : t("{{count}} accounts", { count })}</span>
      )}
    </header>
  );
}

// ── Follow Tab ────────────────────────────────────────────────────────────────
/** Presença do alvo do Follow — o backend devolve o place e o Job ID do servidor. */
type FollowPresence = {
  userPresenceType?: number;
  user_presence_type?: number;
  placeId?: number | null;
  place_id?: number | null;
  rootPlaceId?: null | number;
  root_place_id?: number | null;
  gameId?: string | null;
  game_id?: string | null;
};

function FollowTab({
  userIds,
  onLaunchStarted,
  onOpenSession,
}: {
  userIds: number[];
  onLaunchStarted?: () => void;
  /** O "Open Session" do link resolvido: aí a pessoa pediu a Session. */
  onOpenSession?: () => void;
}) {
  const t = useTr();
  const store = useStore();
  const confirm = useConfirm();
  const launchAll = useLauncher();
  const [joinByFollowing] = useJoinByFollowing();
  const id = useId();
  const [followUser, setFollowUser] = useState("");
  const [launching, setLaunching] = useState(false);
  /** Jogador que não deu para seguir agora: oferece esperar por ele. */
  const [waitOffer, setWaitOffer] = useState<{ userId: number; name: string } | null>(null);
  const watch = useWaitWatch();
  const viewer = userIds[0] ?? null;
  const player = usePlayerPreview(followUser, viewer);
  const [recentPlayers, setRecentPlayers] = useState(() => loadFollowRecents().players);
  const followButtonRef = useRef<HTMLButtonElement | null>(null);

  /**
   * Resolve o servidor do alvo UMA vez e manda todas as contas selecionadas
   * para lá com `launchAll`.
   *
   * Isto já foi um laço próprio de `launch_roblox` com `sleep(3000)` entre
   * contas — o que furava o piso de espaçamento de 8 s que `launch_multiple`
   * aplica no backend. Nada aqui pode voltar a lançar conta por conta.
   */
  async function handleFollow() {
    if (!followUser.trim() || launching) return;
    setLaunching(true);
    setWaitOffer(null);
    try {
      const user = await invoke<{ id: number; name?: string; displayName?: string }>("lookup_user", {
        username: followUser.trim(),
      });
      if (user && Number.isSafeInteger(user.id)) {
        setRecentPlayers(
          addRecentFollowPlayer({
            userId: user.id,
            username: user.name || followUser.trim(),
            displayName: user.displayName || "",
          }).players
        );
      }
      const offerWait = () => setWaitOffer({ userId: user.id, name: followUser.trim() });
      const presence = await invoke<FollowPresence[]>("get_presence", { userIds: [user.id] });
      const entry = presence?.[0];
      const presenceType = entry?.userPresenceType ?? entry?.user_presence_type ?? 0;
      const jobId = entry?.gameId ?? entry?.game_id ?? "";
      const serverPlace = entry?.placeId ?? entry?.place_id ?? null;
      const rootPlace = entry?.rootPlaceId ?? entry?.root_place_id ?? null;
      // Com Job ID, o place é o do servidor: o Job ID é de um servidor do place
      // em que o jogador está, que pode ser um sub-place — o raiz + esse Job ID
      // pede um servidor que não existe no raiz ("This experience has ended").
      // Sem Job ID entra-se num servidor público do jogo, e aí é o raiz: um
      // sub-place de teleporte pode não aceitar entrada direta.
      const placeId = jobId ? (serverPlace ?? rootPlace) : (rootPlace ?? serverPlace);

      if (joinByFollowing) {
        // Seguindo (como o RAM antigo): o Roblox acha o servidor do jogador,
        // mesmo com ele escondido. Só não adianta com ele offline.
        if (presenceType === 0) {
          store.addToast(tr("{{name}} is not in a game right now.", { name: followUser }));
          offerWait();
          return;
        }
        const followed = await launchAll(userIds, rootPlace ?? serverPlace ?? 0, "", onLaunchStarted, {
          followUserId: user.id,
        });
        if (followed.ok) {
          store.addToast(
            tr("Following {{name}} with {{count}} account(s)...", { name: followUser, count: userIds.length })
          );
        }
        return;
      }

      if (presenceType < 2 || !placeId) {
        store.addToast(tr("{{name}} is not in a game right now.", { name: followUser }));
        offerWait();
        return;
      }
      if (!jobId) {
        // Em jogo, mas com o servidor escondido pela privacidade: só dá para
        // cair num servidor público do mesmo jogo.
        const ok = await confirm(
          tr("{{name}}'s server is not visible. Join a public server of that game instead?", {
            name: followUser,
          })
        );
        if (!ok) {
          // Recusou o servidor público: pode esperar o servidor dele aparecer.
          offerWait();
          return;
        }
      }

      const result = await launchAll(userIds, placeId, jobId, onLaunchStarted);
      if (result.ok) {
        store.addToast(
          tr("Following {{name}} with {{count}} account(s)...", { name: followUser, count: userIds.length })
        );
      }
    } catch (e) {
      store.addToast(tr("Following the player failed: {{error}}", { error: String(e) }));
    } finally {
      setLaunching(false);
    }
  }

  return (
    <div className="h-full overflow-y-auto fw-tab">
      <div className="fw-col">
        <div className="fw-grid">
          {/* Join link */}
          <JoinLinkSection userIds={userIds} onOpenSession={onOpenSession} />

          {/* Seguir um jogador */}
          <section className="fw-card" aria-labelledby={`${id}-title`} data-testid="follow-player">
            <FollowSectionHead
              id={`${id}-title`}
              icon={<UserSearch size={17} strokeWidth={1.8} />}
              title={t("Follow a Player")}
              text={
                userIds.length === 1
                  ? t("This account will join the game that this player is currently in.")
                  : t("All {{count}} selected accounts will join the same game that this player is currently in, launched one at a time.", { count: userIds.length })
              }
              count={userIds.length}
            />

            <div className="fw-field">
              <label htmlFor={`${id}-user`} className="fw-label">
                {t("Roblox Username")}
              </label>
              <div className="fw-row">
                <input
                  id={`${id}-user`}
                  value={followUser}
                  onChange={(e) => setFollowUser(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && handleFollow()}
                  onBlur={(e) => {
                    // Saiu do campo: a prévia vem já. Indo para o Follow, não —
                    // o próprio Follow consulta o jogador.
                    if (e.relatedTarget && e.relatedTarget === followButtonRef.current) return;
                    player.check(e.target.value);
                  }}
                  placeholder={t("e.g. Builderman")}
                  className="ui-field fw-input"
                  spellCheck={false}
                  autoComplete="off"
                  disabled={launching}
                />
                <Button
                  ref={followButtonRef}
                  onClick={handleFollow}
                  disabled={launching || !followUser.trim()}
                  className="gl-join fw-go"
                >
                  {launching ? (
                    <Loader2 size={14} className="animate-spin" aria-hidden="true" />
                  ) : (
                    <Play size={13} strokeWidth={2.4} fill="currentColor" aria-hidden="true" />
                  )}
                  {launching ? t("Launching...") : t("Follow")}
                </Button>
              </div>
            </div>

            {!watch && !waitOffer && (
              <PlayerPreviewCard
                preview={player.preview}
                joinByFollowing={joinByFollowing}
                onRefresh={() => player.check(followUser, true)}
              />
            )}

            {watch ? (
              <div data-testid="follow-wait-status" className="cg-note" data-tone="accent">
                <Eye size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
                <div className="cg-note-body">
                  <div>
                    {watch.phase === "launching"
                      ? t("{{name}} is in a game. Launching...", { name: watch.name })
                      : t("Watching {{name}}… (checks every {{seconds}} s)", {
                          name: watch.name,
                          seconds: Math.round(WAIT_POLL_INTERVAL_MS / 1000),
                        })}
                  </div>
                  {watch.lastError && watch.phase === "watching" && (
                    <div className="cg-note-sub cg-note-sub-warn break-words">
                      {t("Last check failed: {{error}}. Next check at {{time}}.", {
                        error: watch.lastError,
                        time: new Date(watch.nextCheckAt).toLocaleTimeString(),
                      })}
                    </div>
                  )}
                </div>
                {watch.phase === "watching" && (
                  <Button variant="secondary" size="sm" onClick={cancelWaitForPlayer} className="cg-note-action">
                    {t("Cancel")}
                  </Button>
                )}
              </div>
            ) : (
              waitOffer && (
                <div data-testid="follow-wait-offer" className="cg-note">
                  <Hourglass size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
                  <div className="cg-note-body">
                    <div>{t("{{name}} is not in a game you can join yet.", { name: waitOffer.name })}</div>
                    {!joinByFollowing && (
                      <div className="cg-note-sub">{t("With “Join through the player's profile” off, their server must also be visible.")}</div>
                    )}
                  </div>
                  <Button
                    variant="tinted"
                    size="sm"
                    onClick={() => {
                      startWaitForPlayer({ targetUserId: waitOffer.userId, name: waitOffer.name, userIds });
                      setWaitOffer(null);
                    }}
                    disabled={userIds.length === 0}
                    className="cg-note-action"
                  >
                    {t("Wait until they're in a game")}
                  </Button>
                </div>
              )
            )}

            <JoinByFollowingToggle />

            <p className="fw-fine">
              <Info size={14} strokeWidth={1.8} aria-hidden="true" />
              <span>
                {t("If the player is not in a game, nothing opens. If their server is hidden, you'll be asked before joining a public server of the same game. The player's profile must be public.")}
              </span>
            </p>

            <RecentPlayersList
              id={`${id}-recent`}
              players={recentPlayers}
              onPick={(entry) => {
                setFollowUser(entry.username);
                setWaitOffer(null);
                player.check(entry.username);
              }}
              onClear={() => setRecentPlayers(clearRecentFollowPlayers().players)}
            />
          </section>
        </div>

        {/* Outras ferramentas que valem para o lote todo */}
        <section className="fw-tools-bar" aria-labelledby={`${id}-tools`}>
          <h3 id={`${id}-tools`} className="fw-tools-title">
            {t("Other Batch Tools")}
          </h3>
          <div className="fw-tools">
            {[
              { label: t("Server List"), Icon: Server, onClick: () => store.setServerListOpen(true) },
              { label: t("Utilities"), Icon: Wrench, onClick: () => store.setAccountUtilsOpen(true) },
              { label: t("Auto Rejoin"), Icon: Bot, onClick: () => store.openBottingDialog() },
              { label: t("Scripts"), Icon: TerminalSquare, onClick: () => store.setScriptsOpen(true) },
            ].map(({ label, Icon, onClick }) => (
              <Button key={label} variant="secondary" size="sm" onClick={onClick}>
                <Icon size={15} strokeWidth={1.8} aria-hidden="true" className="text-[var(--ink-muted)]" />
                {label}
              </Button>
            ))}
          </div>
        </section>
      </div>
    </div>
  );
}

// ── Main Screen ───────────────────────────────────────────────────────────────
export function ChooseGameScreen() {
  const store = useStore();
  const prompt = usePrompt();
  const t = useTr();
  const launchAll = useLauncher();
  const [joinByFollowing] = useJoinByFollowing();
  const [activeTab, setActiveTabState] = useState<TabId>(() => lastTab);
  const setActiveTab = useCallback((tab: TabId) => {
    lastTab = tab;
    setActiveTabState(tab);
  }, []);

  // Página que a aba Webview abre assim que estiver aberta (perfil clicado).
  const [webviewGoTo, setWebviewGoTo] = useState<{ url: string } | null>(null);

  const accounts = store.selectedAccounts;
  const userIds = accounts.map((a) => a.UserID);
  const maxRecent = parseInt(store.settings?.General?.MaxRecentGames || "8", 10) || 8;

  // Esta tela fica na **base** da pilha de Escape: qualquer diálogo ou popover
  // aberto por cima monta depois e consome o Escape antes. Antes ela era sempre
  // o primeiro listener de `window`, então um Escape fechava o diálogo de cima
  // **e** a tela de trás no mesmo evento. `ignoreFromFields` deixa o Escape
  // digitado num campo (o link da aba Follow, por exemplo) passar direto.
  // `closesOnNavigate: false`: indo para a página Plans (um recurso PRO travado),
  // ela só sai de vista com a página de contas e continua aberta na volta.
  useEscapeStack(true, () => store.setChooseGameOpen(false), { ignoreFromFields: true, closesOnNavigate: false });

  // Carrega escondido o roblox.com da primeira conta (aba Webview), para
  // ela abrir na hora; trocar a primeira conta troca (depois de 0,8 s parada).
  // Com o "Preload" desligado (o padrão desde 21/12/2026; só `true` no INI
  // liga) o backend só sobe o processo do navegador, sem cookie. Tudo
  // some quando a Choose Game fecha. Ver docs/features/roblox-webview.md.
  // A conta do site é a escolhida na lista de contas (se ainda estiver no lote)
  // ou a primeira. É só estado de tela: a ordem do lote não muda.
  const [webviewPick, setWebviewPick] = useState<number | null>(null);
  const webviewAccount = accounts.find((a) => a.UserID === webviewPick) ?? accounts[0];
  const webviewUserId = webviewAccount?.UserID ?? 0;
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void invoke("roblox_web_preload", { userId: webviewUserId }).catch(() => {});
    }, 800);
    return () => window.clearTimeout(timer);
  }, [webviewUserId]);
  useEffect(() => {
    return () => {
      void invoke("roblox_web_cool").catch(() => {});
    };
  }, []);

  // ── Game selection handlers ────────────────────────────────────────────────

  /**
   * Lançou: fecha a Choose Game e volta para a lista de contas, que mostra o
   * estado de cada conta ao vivo (Entrando, Jogando...). Pedido do dono,
   * 12/10/2026: antes ia para a Session e a Choose Game ficava aberta por
   * baixo — clicar em Contas a reabria com as contas do lote anterior. A fila
   * continua na Session (chip e barra lateral levam até ela).
   */
  const goToSession = () => store.setActivePage("session");
  const backToAccounts = () => {
    // 15/10/2026 (pedido do dono): o launch leva para a Sessão, onde a
    // preparação e a fila aparecem na hora. A Escolher jogo fecha junto — em
    // 12/10 o problema era ela ficar aberta por baixo da Sessão e reabrir com
    // as contas do lote anterior ao clicar em Contas.
    store.setChooseGameOpen(false);
    store.setActivePage("session");
  };

  /**
   * A espera da aba Seguir ("Wait until they're in a game") vive enquanto esta
   * tela vive: trocar de aba não a para, fechar a Choose Game para. O launch é
   * o mesmo `launchAll` do Follow — seguindo o jogador ou no servidor exato,
   * conforme o toggle no momento em que ele entra.
   */
  useWaitForPlayerHost({
    byFollowing: () => joinByFollowing,
    currentUserIds: () => userIds,
    notify: store.addToast,
    launch: async (watch, join) => {
      const result = await launchAll(
        watch.userIds,
        join.placeId,
        join.jobId,
        backToAccounts,
        join.follow ? { followUserId: watch.targetUserId } : undefined
      );
      if (result.ok) {
        store.addToast(
          tr("Following {{name}} with {{count}} account(s)...", { name: watch.name, count: watch.userIds.length })
        );
      }
      return result.ok;
    },
  });

  /**
   * Clique no card, nas abas Games/Recent.
   *
   * Já lançou direto — o único freio era `confirmJoinOnline`, que só entra
   * com a conta online, então uma conta offline lançava sem passo nenhum no
   * meio. Desde o P1, Games/Recent já têm a própria ação "Join Game"
   * (`handleJoinGame`, no ícone da linha), então o card lançando também era
   * um gesto duplicado. Agora o card só abre os servidores do jogo — mesmo
   * destino que `ServerListDialog.handleSelectGame` já usa para o clique no
   * card lá.
   *
   * Decisão sobre o Recent: como o jogo só entra na lista num launch
   * bem-sucedido (`store.tsx`), e o card não lança mais nada, gravamos aqui
   * manualmente — a mesma saída que o `ServerListDialog` já usa — para o
   * jogo clicado não sumir do Recent.
   */
  function handleSelectGame(placeId: number, name?: string, iconUrl?: string | null) {
    void recordRecentGame(placeId, userIds[0] ?? null, maxRecent, { name, iconUrl }).catch(() => {});
    handleBrowseServers(placeId);
  }

  /**
   * "Join" de um VIP salvo num favorito. O link passa pelo `resolve_join_link`
   * (o mesmo do Join link da aba Follow): é ele que entende link de
   * compartilhamento (`share?code=…&type=Server`) e devolve o código do
   * servidor privado. Se não resolver (sem rede, código puro antigo como
   * `vip:ABC`), o launch segue com o link salvo no Job ID, que o launch já sabe
   * ler — regra nº 1: nunca deixar de jogar por um passo opcional.
   */
  async function handleFavoriteVipJoin(game: FavoriteGame, vip: VipServer) {
    // PRO: a conferência marcou o link como quebrado. Só avisa — o Join tenta
    // do mesmo jeito (regra nº 1: a conferência pode estar errada, e um link
    // que voltou a valer não pode ficar barrado).
    if (isBrokenVipCheck(vipCheckFor(getVipLinkChecks().results, vip.link))) {
      store.addToast(t("This VIP link was marked as not working. Trying to join anyway..."));
    }
    let target: JoinTarget | null = null;
    if (userIds.length > 0) {
      try {
        target = await invoke<JoinTarget>("resolve_join_link", { userId: userIds[0], link: vip.link });
      } catch {
        target = null;
      }
    }
    if (target && target.placeId > 0) {
      const launch = launchForJoinTarget(target);
      await launchAll(userIds, launch.placeId, launch.jobId, backToAccounts, launch.extras);
      return;
    }
    await launchAll(userIds, game.placeId, vip.link, backToAccounts, { quickJoin: true });
  }

  /**
   * Confere o link antes de salvar o VIP. Só recusa o que o parser reconhece
   * como **outra coisa** — o link do jogo, sem servidor nenhum. Não resolver
   * (sem rede, código puro) não impede de salvar: o Join tenta de novo.
   */
  async function validateVipLink(link: string): Promise<string | null> {
    if (userIds.length === 0) return null;
    try {
      const target = await invoke<JoinTarget>("resolve_join_link", { userId: userIds[0], link });
      if (target?.kind === "place") {
        return t("This is the game's link, not a private server. Paste the private server's link.");
      }
      return null;
    } catch {
      return null;
    }
  }

  async function handleJoinGame(placeId: number) {
    await launchAll(userIds, placeId, "", backToAccounts, { quickJoin: true });
  }

  /**
   * "Random server" dos cards: as contas caem juntas num servidor sorteado do
   * jogo. Se o sorteio falhar, o launch segue sem servidor (o Roblox escolhe):
   * o sorteio é opcional, nunca motivo para não jogar.
   */
  async function handleRandomServer(placeId: number) {
    await launchAll(userIds, placeId, "", backToAccounts, { preference: "random" });
  }

  /** Vai para a aba Servers já com o place do jogo clicado. */
  function handleBrowseServers(placeId: number) {
    store.setPlaceId(String(placeId));
    setActiveTab("servers");
  }

  /**
   * Perfil de alguém (clique na pessoa do cartão do amigo): o app não tem tela
   * de perfil de terceiros, então abre o do roblox.com na aba Webview, logada
   * na primeira conta selecionada — como clicar num perfil no site.
   */
  function handleOpenProfile(userId: number) {
    setWebviewGoTo({ url: `https://www.roblox.com/users/${userId}/profile` });
    setActiveTab("webview");
  }

  /**
   * Abre o Auto Rejoin **com o jogo escolhido**. O place vai explícito na
   * abertura porque o rascunho salvo (`General.BottingDraftPlaceId`) vence a
   * store: sem isso, escolher o jogo aqui e ver outro place no diálogo.
   */
  function handleBottingForGame(placeId: number) {
    store.setPlaceId(String(placeId));
    store.openBottingDialog(String(placeId));
  }

  /** Abre os Scripts com este jogo como place atual (é o que `ram.window` expõe). */
  function handleScriptsForGame(placeId: number) {
    store.setPlaceId(String(placeId));
    store.setScriptsOpen(true);
  }

  /**
   * Tira uma conta do lote pelo "x" do chip. A última não sai: um lote vazio
   * deixaria a tela sem nada para lançar.
   */
  function handleRemoveAccount(userId: number) {
    if (userIds.length <= 1) return;
    store.setSelectedIds(new Set(userIds.filter((id) => id !== userId)));
  }

  async function handleAddFavorite(game: GameEntry) {
    if (loadFavorites().some((f) => f.placeId === game.placeId)) {
      store.addToast(t("This is already a favorite"));
      return;
    }
    const customName = await prompt(t("Favorite name:"), game.name);
    if (!customName || !customName.trim()) return;
    // Lê-muda-grava depois do prompt: a lista lida antes dele pode ter mudado
    // enquanto o diálogo estava aberto (ícones chegando, outra tela). Gravar a
    // cópia de antes apagaria o que entrou no meio.
    const saved = updateFavorites((list) =>
      list.some((f) => f.placeId === game.placeId)
        ? list
        : [...list, { placeId: game.placeId, name: customName.trim(), iconUrl: game.iconUrl, addedAt: Date.now() }]
    );
    if (!saved) return;
    store.addToast(t("Now in your favorites"));
  }

  // ── Tab definitions ────────────────────────────────────────────────────────
  /**
   * Cada aba explica o que faz na dica 💡. Algumas ganham um atalho ao lado da
   * dica: é o caminho curto para a aba que resolve o caso que a pessoa tem em
   * mãos (colar um link, por exemplo) sem duplicar a lógica que resolve.
   */
  const TABS: { id: TabId; label: string; hint?: string; action?: { label: string; onClick: () => void } }[] = [
    {
      id: "games",
      label: t("Games"),
      // Clicar no card não lança mais direto (item de usabilidade: era um
      // duplicado do botão "Join Game" da própria linha, sem nenhum passo no
      // meio). Os favoritos são a primeira fileira desde que a aba Favorites
      // saiu (13/11/2026): a dica ensina a pôr um ali e onde moram os VIPs.
      hint: t("Your favorites come first: star a game to add it, then click a favorite to save VIP server links and hover it to join them. Below, click a game to see its servers, or hover it to play."),
    },
    {
      id: "recent",
      label: t("Recent"),
      hint: t("Games opened by MultiAlt and, below, the games each selected account played recently on Roblox. Click a game to see its servers, or hover it to play directly."),
    },
    {
      id: "servers",
      label: t("Servers"),
      // A aba é a página do jogo, que se explica sozinha e traz o "Paste a
      // join link" ao lado do campo: sem dica, que só ocuparia altura.
    },
    {
      id: "friends",
      label: t("Friends"),
      hint: t("Online friends of each selected account. Click a friend to send every selected account into their server; hover one for their profile and game."),
    },
    {
      id: "follow",
      label: t("Follow"),
      hint: t("Paste any Roblox link here — experience invite, VIP/private server or a plain game link — or follow a player into the game they are in right now."),
    },
    {
      id: "webview",
      label: t("Webview"),
      hint: t("roblox.com inside MultiAlt, signed in as the first selected account. Play and Join open that account through MultiAlt, never through the Roblox installer."),
    },
  ];
  const activeTabDef = TABS.find((tab) => tab.id === activeTab);
  const activeHint = activeTabDef?.hint;
  const activeAction = activeTabDef?.action;

  return (
    <div data-tour="choose-game" className="cg-screen animate-fade-in">

      {/* ── Header ── */}
      <div className="cg-head">
        {/* Top row: back + title + preset + tutorial */}
        <div className="cg-head-row">
          <Button variant="ghost" size="sm" onClick={() => store.setChooseGameOpen(false)}>
            <ArrowLeft size={15} strokeWidth={2} aria-hidden="true" />
            {t("Back")}
          </Button>
          <div className="cg-title-block">
            <h2 className="cg-title">{t("Choose Game")}</h2>
            <p className="cg-sub">
              {accounts.length === 1
                ? t("1 account will be launched")
                : t("{{count}} accounts will be launched together", { count: accounts.length })}
            </p>
          </div>
          <div className="cg-head-actions">
            {/* Guarda estas contas (e o jogo do campo, se houver) como preset. */}
            <Button
              variant="secondary"
              size="sm"
              onClick={() =>
                store.openPresetsDialog(newPresetDraft(userIds, parseInt(store.placeId) || 0))
              }
              title={t("Save these accounts and a game as a preset, to launch them later in one click")}
            >
              <Bookmark size={14} strokeWidth={1.8} aria-hidden="true" />
              {t("Save as preset")}
            </Button>
            <TourButton tour="choose-game" />
          </div>
        </div>

        {/* As contas do lote: prévia compacta (a lista inteira no hover/foco). */}
        <div data-tour="cg-accounts" className="cg-chips">
          <SelectedAccountsPreview
            accounts={accounts}
            onRemove={handleRemoveAccount}
            webviewUserId={webviewUserId}
            onPickWebview={setWebviewPick}
          />
        </div>

        {/* Tab bar */}
        <div data-tour="cg-tabs" className="cg-tabs">
          {TABS.map((tab) => (
            <button
              key={tab.id}
              type="button"
              data-tour={`cg-tab-${tab.id}`}
              aria-current={activeTab === tab.id ? "page" : undefined}
              onClick={() => setActiveTab(tab.id)}
              className="cg-tab"
            >
              {tab.label}
            </button>
          ))}
        </div>
      </div>

      {/* Dica + conteúdo da aba juntos: é a área que o tutorial aponta em cada aba. */}
      <div data-tour="cg-panel" className="flex-1 min-h-0 flex flex-col">
      {/* ── Tab hint ── */}
      {activeHint && (
        <div className="cg-hint">
          <Lightbulb size={15} strokeWidth={1.8} aria-hidden="true" className="cg-hint-icon" />
          <p className="min-w-0">{activeHint}</p>
          {activeAction && (
            <Button variant="secondary" size="sm" onClick={activeAction.onClick} className="cg-hint-action">
              <Link2 size={14} strokeWidth={1.8} aria-hidden="true" />
              {activeAction.label}
            </Button>
          )}
        </div>
      )}

      {/* ── Tab content ── */}
      {/* overflow-y-auto e não hidden: cada aba rola a si mesma (h-full), e
          esta rolagem é a garantia para a que esquecer — em monitor pequeno o
          conteúdo cortado sem barra de rolagem ficava inalcançável. */}
      <div className="flex-1 min-h-0 overflow-y-auto">
        {activeTab === "games" && (
          <div className="cg-pane">
            <GamesTab
              charts
              onSelectGame={handleSelectGame}
              onJoinGame={handleJoinGame}
              addToast={store.addToast}
              onAddFavorite={handleAddFavorite}
              onBrowseServers={(placeId) => handleBrowseServers(placeId)}
              onBotting={handleBottingForGame}
              onScripts={handleScriptsForGame}
              onRandomServer={handleRandomServer}
              renderTop={(keyword) => (
                <FavoritesRail
                  keyword={keyword}
                  addToast={store.addToast}
                  onJoinGame={handleJoinGame}
                  onJoinVip={(game, vip) => void handleFavoriteVipJoin(game, vip)}
                  onRandomServer={handleRandomServer}
                  onBrowseServers={handleBrowseServers}
                  onBotting={handleBottingForGame}
                  onScripts={handleScriptsForGame}
                  validateLink={validateVipLink}
                  checkUserId={userIds[0] ?? null}
                />
              )}
            />
          </div>
        )}
        {activeTab === "recent" && (
          <div className="cg-pane cg-pane-scroll">
            {/* Em cima, os jogos abertos pelo MultiAlt (a lista de sempre);
                embaixo, os recentes de cada conta no Roblox, como a aba Amigos. */}
            <section data-testid="recent-opened-by-app">
              <RecentTab
                onSelectGame={handleSelectGame}
                onJoinGame={handleJoinGame}
                maxRecent={maxRecent}
                userId={userIds[0] ?? null}
                onBrowseServers={handleBrowseServers}
                onAddFavorite={handleAddFavorite}
                onBotting={handleBottingForGame}
                onScripts={handleScriptsForGame}
                onRandomServer={handleRandomServer}
                fill={false}
                layout="rail"
                addToast={store.addToast}
              />
            </section>
            <AccountRecentGames
              userIds={userIds}
              onSelectGame={handleSelectGame}
              onJoinGame={handleJoinGame}
              onBrowseServers={handleBrowseServers}
              onAddFavorite={handleAddFavorite}
              onRandomServer={handleRandomServer}
            />
          </div>
        )}
        {activeTab === "servers" && (
          <Suspense fallback={null}>
            <GamePage
              userIds={userIds}
              placeId={store.placeId}
              setPlaceId={store.setPlaceId}
              launchAll={launchAll}
              onLaunchStarted={backToAccounts}
              onPlay={(placeId) => void handleJoinGame(placeId)}
              onRandomServer={(placeId) => void handleRandomServer(placeId)}
              onAddFavorite={(game) => void handleAddFavorite({ ...game, playerCount: 0, likeRatio: null })}
              onPasteLink={() => setActiveTab("follow")}
              onJoinVip={(game, vip) => void handleFavoriteVipJoin(game, vip)}
              validateLink={validateVipLink}
            />
          </Suspense>
        )}
        {activeTab === "friends" && (
          <FriendsTab
            userIds={userIds}
            launchAll={launchAll}
            onLaunchStarted={backToAccounts}
            onOpenProfile={handleOpenProfile}
            onOpenGame={handleBrowseServers}
          />
        )}
        {activeTab === "follow" && (
          <FollowTab userIds={userIds} onLaunchStarted={backToAccounts} onOpenSession={goToSession} />
        )}
        {activeTab === "webview" && (
          <Suspense fallback={null}>
            <RobloxWebviewTab
              account={webviewAccount}
              launchAll={launchAll}
              onLaunchStarted={backToAccounts}
              goTo={webviewGoTo}
              onGoToDone={() => setWebviewGoTo(null)}
              onOpenGame={handleBrowseServers}
            />
          </Suspense>
        )}
      </div>
      </div>

      {/* ── Launch progress ── */}
      {store.launchProgress && (
        <div className="cg-progress animate-fade-in" role="status">
          <div className="cg-progress-text">
            <span className="ui-dot animate-pulse" style={{ ["--dot" as string]: "var(--status-launching)" }} />
            {store.launchProgress.mode === "multi"
              ? t("Launching {{current}}/{{total}} accounts...", {
                  current: store.launchProgress.current,
                  total: store.launchProgress.total,
                })
              : t("Launching account...")}
          </div>
        </div>
      )}
    </div>
  );
}
