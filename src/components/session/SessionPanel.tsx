import { useState, useRef, useMemo, useEffect } from "react";
import { GROUP_DEFAULTS_KEY, memoryDefaultFor, reconnectDefaultFor } from "../../utils/groupDefaults";
import { groupLabel } from "../../types";
import {
  AppWindow,
  Check,
  KeyboardOff,
  Coffee,
  Gamepad2,
  Globe,
  Hourglass,
  Loader2,
  Pause,
  Play,
  PowerOff,
  RotateCw,
  ShieldAlert,
  SquareStop,
  UserCheck,
  UserX,
  WifiOff,
  X,
} from "lucide-react";
import { useConfirmCloseClients } from "./useConfirmCloseClients";
import { useListSelection } from "../../hooks/useListSelection";
import { useTr } from "../../i18n/text";
import { accountLabel } from "../../utils/accountName";
import { useStore } from "../../store";
import { LeftGameSection } from "./LeftGameSection";
import { ModeratedNotice } from "./ModeratedNotice";
import { ReconnectBulkChip, ReconnectChip } from "./ReconnectChip";
import { RowActionsMenu, type RowMenuItem } from "./RowActionsMenu";
import { OptimizationsBadge } from "./OptimizationsBadge";
import { TruncatedName } from "./TruncatedName";
import { MemoryBulkChip, MemoryChip, type MemoryLimitValue } from "./MemoryLimitControl";
// Controle de CPU: grátis nas duas builds desde 05/12/2026.
import { CpuBulkChip, CpuChip } from "./CpuControl";
import { MEMORY_LIMIT_SETTING, fieldsWithMemoryLimit, memoryLimitChoice } from "../../utils/memoryLimit";
import {
  autoReconnectLabel,
  autoReconnectTag,
  fieldsWithReconnect,
  reconnectChoice,
  reconnectErrorText,
  type ReconnectChoice,
} from "../../utils/autoReconnect";
import { isAccountModeratedError } from "../../utils/robloxErrors";
// Progresso do Make Friends: grátis desde 03/12/2026.
import { FriendLinkPanel } from "./FriendLinkPanel";
import { useCurrentSessions } from "../../hooks/useCurrentSessions";
import { isWindowsPlatform as runsOnWindows } from "../../utils/platform";
import { SessionClock } from "./CurrentSessionLine";
import { RowAvatar, RowCpu, RowRam, RowTag, RowWhere, ramBarReference } from "./SessionRowParts";
import { SessionUsageStrip } from "./SessionUsageStrip";
import { SessionStats, type SessionCounts, type SessionFilter } from "./SessionStats";
import { AttentionGroupHeader, GameGroupHeader, NoGameGroupHeader, SelectBox, ServerHeader } from "./InGameGroups";
import { groupRunning, needsAttention, runningStatus, type RunningStatus } from "../../utils/sessionGroups";
import { clientHealthLabel, clientHealthTag, wrongAccountTag } from "../../utils/clientHealth";
import { activeReconnectIds } from "../../utils/accountLiveState";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { LowMemoryWaitBanner } from "../LowMemoryLaunchDialog";
import { afkCoverage } from "../layout/titlebar/quickActions";
import type {
  AutoReconnectEntry,
  ClientHealth,
  CurrentSession,
  LaunchQueueEntry,
  LaunchQueueState,
  UnidentifiedClient,
} from "../../types";

/**
 * Painel de Sessão: o que está entrando agora e o que já está em jogo.
 *
 * O mesmo componente é montado em dois lugares (aba Console da Choose Game e
 * `SessionDialog`, aberto pela barra principal). Todo o estado vem da store
 * (`launchQueue` do evento `launch-queue` e `launchedByProgram` do polling de
 * `get_running_instances`), então os dois mostram exatamente a mesma coisa.
 *
 * Regra de produto que não pode se perder: **cancelar nunca fecha um cliente
 * já aberto**. Cancelar só tira a conta da fila; fechar é uma ação separada,
 * explícita, na seção "In game".
 */

type Translate = ReturnType<typeof useTr>;

/** Quanto tempo o resultado de um lote terminado fica na seção "Joining". */
const QUEUE_SETTLE_MS = 6000;

function stateLabel(state: LaunchQueueState, t: Translate): string {
  switch (state) {
    case "queued":
      return t("Queued");
    case "launching":
      return t("Joining");
    case "done":
      return t("Joined");
    case "failed":
      return t("Failed");
    case "cancelled":
      return t("Cancelled");
    default:
      return state;
  }
}

const STATE_STYLES: Record<LaunchQueueState, { dot: string; text: string }> = {
  queued: { dot: "bg-[var(--panel-muted)]", text: "theme-muted" },
  launching: { dot: "bg-[var(--accent-color)] animate-pulse", text: "text-[var(--accent-color)]" },
  done: { dot: "bg-emerald-500", text: "text-emerald-400" },
  failed: { dot: "bg-red-500", text: "text-red-400" },
  cancelled: { dot: "bg-zinc-600", text: "theme-muted" },
};

/**
 * Por que o cliente aberto fora do app não foi reconhecido sozinho. `name` é o
 * nome (já mascarado) da conta que o log citou, quando citou.
 */
function unidentifiedReasonLabel(client: UnidentifiedClient, name: string, t: Translate): string {
  switch (client.reason) {
    case "waitingForGame":
      return t("It hasn't joined a game yet, so the account is still unknown");
    case "noLog":
      return t("No Roblox log matched this client");
    case "unknownAccount":
      return t("Its account is not in your list");
    case "accountBusy":
      return t("{{name}} already has a client open", { name });
    default:
      return "";
  }
}

/**
 * O jogo de uma conta da fila. Só aparece quando a fila mistura jogos (um
 * launch disparado com outro rodando entra no fim da mesma fila, com o jogo
 * dele); com um jogo só, o nome em cada linha seria a mesma palavra repetida.
 */
function QueueEntryGame({ placeId, userId }: { placeId: number; userId: number }) {
  const t = useTr();
  const identity = useGameIdentity(placeId, userId);
  const name = identity?.name ?? t("Place {{placeId}}", { placeId });
  return (
    <span className="theme-muted truncate min-w-0" title={name}>
      {name}
    </span>
  );
}

/** "CPU x% · RAM y" do cliente; sem leitura ainda, vazio. */
/** Estados em que a conta ainda pode sair da fila. */
function isPending(entry: LaunchQueueEntry): boolean {
  return entry.state === "queued" || entry.state === "launching";
}

/** Uma queda de uma conta: a mesma conta caindo de novo é outra chave. */
function dropKey(entry: AutoReconnectEntry): string {
  return `${entry.userId}:${entry.drop?.sinceMs ?? 0}`;
}

/**
 * Estado de uma conta do "Em jogo", curto, ao lado do nome: reconectando
 * (âmbar), jogando (verde) ou ainda sem jogo. A queda e o "não responde" vão
 * numa linha própria embaixo (`ClientHealthNote`), que pode quebrar: o motivo
 * cortado em 0 px não dizia nada. Sem log achado e sem sessão, não diz nada.
 */
function RunningState({
  session,
  health,
  reconnecting,
}: {
  session: CurrentSession | undefined;
  health: ClientHealth | undefined;
  reconnecting: boolean;
}) {
  const t = useTr();
  if (reconnecting) {
    return (
      <span className="shrink-0 inline-flex items-center gap-1 text-amber-400">
        <RotateCw size={11} strokeWidth={1.75} aria-hidden="true" />
        {t("Reconnecting")}
      </span>
    );
  }
  // A queda, o "não responde" e a verificação do Roblox têm a linha própria.
  if (health?.drop || health?.notResponding || health?.challenge) return null;
  if (session) {
    return (
      <span className="shrink-0 inline-flex items-center gap-1 text-emerald-400">
        <span aria-hidden="true" className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
        {t("Playing")}
      </span>
    );
  }
  if (health?.logFound && !health.inGame) {
    return <span className="shrink-0 theme-muted">{t("Not in a game yet")}</span>;
  }
  return null;
}

interface SessionPanelProps {
  className?: string;
  /**
   * Faixa de números em cima (jogando, reconectando, não responde, entrando),
   * cada um um filtro da lista. Só a página Session mostra.
   */
  showStats?: boolean;
  /**
   * Cada lista com rolagem própria (teto de altura). Embutido em outro lugar o
   * painel precisa disso; na página Session a página rola inteira e uma caixa
   * de rolagem dentro dela escondia contas.
   */
  contained?: boolean;
  /**
   * Esconde só a lista "In game" (a Sessão em modo Detalhada/Compacta mostra as
   * contas na grade do preview); fila, atenção e fechados continuam.
   */
  hideInGameList?: boolean;
  /**
   * Session › Simplificada (06/12/2026): a faixa de CPU/RAM e contagens em
   * cima (SessionUsageStrip), que leva o filtro das contagens no lugar da
   * faixa de números do cabeçalho do "In game".
   */
  dashboard?: boolean;
}

export function SessionPanel({
  className = "",
  showStats = false,
  contained = true,
  hideInGameList = false,
  dashboard = false,
}: SessionPanelProps) {
  const [error, setError] = useState<null | string>(null);
  const t = useTr();
  const askClose = useConfirmCloseClients();
  const store = useStore();
  const [busy, setBusy] = useState(false);
  const [checked, setChecked] = useState<Set<number>>(new Set());
  // Cliente não identificado com o seletor de conta aberto, e a conta escolhida.
  const [identifying, setIdentifying] = useState<{ pid: number; userId: string } | null>(null);
  // Grupos recolhidos da lista "Em jogo" (chave do grupo).
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  // "Close" da linha armado ("Close?"), esperando o segundo clique.
  const [armedClose, setArmedClose] = useState<number | null>(null);
  const armTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (armTimer.current) clearTimeout(armTimer.current);
    },
    []
  );
  // Filtro da faixa de números (só o estado escolhido na lista).
  const [filter, setFilter] = useState<SessionFilter | null>(null);

  const allEntries = store.launchQueue?.entries ?? [];
  const pending = allEntries.filter(isPending);
  const queuePaused = store.launchQueue?.paused === true;
  // Lote terminado (nenhuma conta esperando): depois de uns segundos as linhas
  // "Joined"/"Cancelled" saem; as que falharam ficam até a pessoa dispensar. A
  // chave do lote muda quando algo muda (lote novo, retry), e a lista volta.
  const batchKey = allEntries.map((e) => `${e.userId}:${e.state}:${e.updatedAtMs}`).join("|");
  const [settledKey, setSettledKey] = useState<string | null>(null);
  const [dismissedKey, setDismissedKey] = useState<string | null>(null);
  const batchFinished = allEntries.length > 0 && pending.length === 0;
  useEffect(() => {
    if (!batchFinished) return;
    const timer = setTimeout(() => setSettledKey(batchKey), QUEUE_SETTLE_MS);
    return () => clearTimeout(timer);
  }, [batchFinished, batchKey]);
  const entries =
    batchFinished && dismissedKey === batchKey
      ? []
      : batchFinished && settledKey === batchKey
        ? allEntries.filter((e) => e.state === "failed")
        : allEntries;
  // Contas que o Roblox recusou por banidas/restritas saem da lista de linhas
  // vermelhas e viram um aviso só, com o botão que abre a conta no navegador.
  const isModeratedFailure = (entry: LaunchQueueEntry) =>
    entry.state === "failed" && !!entry.error && isAccountModeratedError(entry.error);
  // O mesmo 403 vem da trava "confirme que é humano": com o estado lido do
  // Roblox dizendo `locked`, a conta vai para o aviso "não é ban".
  const isLocked = (entry: LaunchQueueEntry) => store.moderationByUserId.get(entry.userId)?.state === "locked";
  const moderatedEntries = entries.filter((entry) => isModeratedFailure(entry) && !isLocked(entry));
  const lockedEntries = entries.filter((entry) => isModeratedFailure(entry) && isLocked(entry));
  const listEntries = entries.filter((entry) => !isModeratedFailure(entry));
  // Fila com mais de um jogo: cada linha diz o seu.
  const queueMixesGames = new Set(entries.map((entry) => entry.placeId).filter((id) => !!id)).size > 1;

  // Contas com cliente rodando agora, na ordem da lista de contas (estável
  // entre polls). IDs sem conta correspondente ainda aparecem, pelo ID.
  const runningIds = useMemo(() => {
    const running = store.launchedByProgram;
    const known = store.accounts.filter((a) => running.has(a.UserID)).map((a) => a.UserID);
    const extras = [...running].filter((id) => !known.includes(id));
    return [...known, ...extras];
  }, [store.accounts, store.launchedByProgram]);

  // Clientes abertos fora do app que o backend não reconheceu (ver
  // docs/features/external-clients.md). Ficam fora da contagem e do lote de
  // fechar: não têm conta, e o app nunca fecha cliente que não sabe de quem é.
  const unidentified = store.unidentifiedClients;

  // A seleção é derivada: contas que fecharam sozinhas somem do lote.
  const selected = runningIds.filter((id) => checked.has(id));

  // Reconexão automática (commands/reconnect.rs). A contagem regressiva
  // ("em 30 s") só anda enquanto alguma conta espera a próxima tentativa.
  // "Dispensar" esconde a linha na hora, sem esperar o evento do backend. A
  // chave é a queda (conta + início): se a conta cair de novo, a linha volta.
  const [dismissed, setDismissed] = useState<Set<string>>(() => new Set());
  // Contas com um comando de reconexão em andamento (botões desabilitados).
  const [reconnectBusy, setReconnectBusy] = useState<Set<number>>(() => new Set());
  const reconnecting = (store.autoReconnect ?? []).filter((entry) => !dismissed.has(dropKey(entry)));
  const countingDown = reconnecting.some((entry) => entry.phase === "waiting");
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!countingDown) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [countingDown]);

  // Reconexão automática por conta (commands/reconnect.rs lê o log do Roblox,
  // então só no Windows). O campo da conta manda; sem ele, o padrão
  // `General.AutoReconnect`.
  const isWindows = runsOnWindows(store.platformCapabilities ?? null);
  const reconnectDefault = store.settings?.General?.AutoReconnect === "true";
  // Jogo e início da sessão de cada conta (o mesmo do histórico). Só no
  // Windows: é lá que o log do Roblox é lido.
  const sessions = useCurrentSessions(isWindows, runningIds.join(","));
  const reconnectingIds = activeReconnectIds(store.autoReconnect);
  const [reconnectSaving, setReconnectSaving] = useState(false);

  // Teto de memória (commands/memory_ceiling.rs): grátis desde 05/12/2026, só
  // com a feature `memory-trim` no binário, e só nos clientes que o app abriu.
  // O campo `MemoryLimit` da conta manda; sem ele, `Optimization.MemoryLimit`.
  const memoryTrim = isWindows && store.platformCapabilities?.supportsMemoryTrim === true;
  const memoryDefaultRaw = store.settings?.[MEMORY_LIMIT_SETTING.section]?.[MEMORY_LIMIT_SETTING.key];
  const memoryDefaultMb = memoryLimitChoice(undefined, memoryDefaultRaw).defaultMb;
  const groupDefaultsRaw = store.settings?.General?.[GROUP_DEFAULTS_KEY];
  const [memorySaving, setMemorySaving] = useState(false);
  const memoryBulkIds = selected.filter((id) => !store.adoptedClients.has(id));
  // Controle de CPU (commands/cpu_control.rs): Windows, só clientes que o app
  // abriu — o do site nunca recebe chip nem é tocado.
  const cpuControl = isWindows;

  /**
   * Grava o limite (`null` = volta ao padrão) no `Fields.MemoryLimit` de cada
   * conta, uma por vez. Vale na próxima passada do backend (2 s), sem relançar
   * e sem fechar nada.
   */
  async function saveMemoryLimit(userIds: number[], value: MemoryLimitValue) {
    const targets = store.accounts.filter((a) => userIds.includes(a.UserID));
    if (targets.length === 0) return;
    setError(null);
    setMemorySaving(true);
    try {
      for (const account of targets) {
        await store.updateAccount({ ...account, Fields: fieldsWithMemoryLimit(account.Fields, value) });
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setMemorySaving(false);
    }
  }

  function nameFor(userId: number): string {
    const account = store.accounts.find((a) => a.UserID === userId);
    return accountLabel(account, store, userId);
  }

  function choiceFor(userId: number): ReconnectChoice | null {
    const account = store.accounts.find((a) => a.UserID === userId);
    if (!account) return null;
    // O padrão da conta é o do grupo dela, se tiver (padrões por grupo).
    const grouped = reconnectDefaultFor(store.settings?.General?.[GROUP_DEFAULTS_KEY], account.Group, reconnectDefault);
    return reconnectChoice(account.Fields, grouped.value);
  }

  /**
   * Grava a escolha (`null` = volta ao padrão) no `Fields.AutoReconnect` de
   * cada conta, uma por vez. Não fecha nem abre cliente nenhum: o backend lê o
   * campo na próxima queda.
   */
  async function saveReconnect(userIds: number[], value: boolean | null) {
    const targets = store.accounts.filter((a) => userIds.includes(a.UserID));
    if (targets.length === 0) return;
    setError(null);
    setReconnectSaving(true);
    try {
      for (const account of targets) {
        await store.updateAccount({ ...account, Fields: fieldsWithReconnect(account.Fields, value) });
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setReconnectSaving(false);
    }
  }

  function toggleAll() {
    setChecked(selected.length === runningIds.length ? new Set() : new Set(runningIds));
  }

  async function handleCancel(userId: number) {
    setError(null);
    try {
      await store.cancelAccountLaunch(userId);
    } catch (e) {
      setError(String(e));
    }
  }

  /** Pausa ou retoma a fila (ideia 52): ninguém sai do lugar, nada fecha. */
  async function handlePauseQueue(paused: boolean) {
    setError(null);
    try {
      await store.setLaunchQueuePaused(paused);
    } catch (e) {
      setError(String(e));
    }
  }

  async function handleStopQueue() {
    setError(null);
    try {
      await store.stopLaunchQueue();
    } catch (e) {
      setError(String(e));
    }
  }

  /**
   * "Tentar agora" / "Parar" / dispensar. `false` do backend: a conta já não
   * está na reconexão (a lista da tela estava velha) — avisa em vez de calar.
   */
  async function handleReconnectAction(entry: AutoReconnectEntry, action: "retry" | "stop" | "dismiss") {
    const { userId } = entry;
    if (reconnectBusy.has(userId)) return;
    const key = dropKey(entry);
    setError(null);
    setReconnectBusy((prev) => new Set(prev).add(userId));
    if (action === "dismiss") setDismissed((prev) => new Set(prev).add(key));
    // A mesma conta com o aviso de "fechou" (seção Closed, linha da lista de
    // contas): dispensar a linha da reconexão dispensa os dois — senão o
    // aviso escondido reaparecia na seção de baixo.
    if (action === "dismiss" && store.closedClients?.has(userId)) {
      void store.dismissClosedClient(userId).catch(() => {});
    }
    try {
      const ok =
        action === "retry" ? await store.retryAutoReconnect(userId) : await store.stopAutoReconnect(userId);
      if (!ok) {
        store.addToast(t("{{name}} is no longer being reconnected.", { name: nameFor(userId) }), "info");
      }
    } catch (e) {
      if (action === "dismiss") {
        setDismissed((prev) => {
          const next = new Set(prev);
          next.delete(key);
          return next;
        });
      }
      setError(String(e));
    } finally {
      setReconnectBusy((prev) => new Set([...prev].filter((id) => id !== userId)));
    }
  }

  async function handleFocus(userId: number) {
    setError(null);
    try {
      const ok = await store.focusRobloxClient(userId);
      if (!ok) setError(t("Could not bring that Roblox window to the front."));
    } catch (e) {
      setError(String(e));
    }
  }

  async function handleShowWindow(pid: number) {
    setError(null);
    try {
      const ok = await store.focusClientWindow(pid);
      if (!ok) setError(t("Could not bring that Roblox window to the front."));
    } catch (e) {
      setError(String(e));
    }
  }

  function startIdentify(client: UnidentifiedClient) {
    setError(null);
    // Se o log citou uma conta salva (ocupada), ela já vem escolhida.
    const named =
      client.userId !== null && store.accounts.some((a) => a.UserID === client.userId)
        ? String(client.userId)
        : "";
    setIdentifying({ pid: client.pid, userId: named });
  }

  async function confirmIdentify() {
    if (!identifying || !identifying.userId) return;
    setError(null);
    setBusy(true);
    try {
      await store.identifyExternalClient(identifying.pid, Number(identifying.userId));
      setIdentifying(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  /**
   * Abre o Modo AFK com as contas em jogo (as marcadas, ou todas). Não liga
   * nada: o Start de lá é que adota as contas no Auto Rejoin **sem fechar
   * nenhum cliente** — e antes dele a pessoa vê e ajusta o tempo do ciclo e as
   * contas main. Ligar direto daqui escondia onde configurar e onde parar.
   *
   * Abre nos cliques AFK (a aba padrão), a não ser que só o Auto Rejoin esteja
   * ligado.
   */
  function handleOpenAfkMode() {
    // Só as marcadas (barra das marcadas); todas em jogo é o botão da linha do resumo.
    const alvo = selected;
    if (alvo.length === 0) return;
    const onlyRejoinActive = !!store.bottingStatus?.active && !store.afkStatus?.active;
    store.openAfkMode({
      tab: onlyRejoinActive ? "rejoin" : "clicks",
      targetUserIds: alvo,
      adoptRunning: true,
    });
  }

  /** Fecha só as contas da lista (`closeRobloxClients`), nunca cliente de fora dela. */
  async function closeNow(userIds: number[]) {
    if (userIds.length === 0) return;
    setError(null);
    setArmedClose(null);
    setBusy(true);
    try {
      await store.closeRobloxClients(userIds);
      setChecked((prev) => {
        const next = new Set(prev);
        for (const id of userIds) next.delete(id);
        return next;
      });
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  /**
   * "Close all clients" e "Close selected": sempre perguntam, uma vez para o
   * lote. O diálogo lista as contas (as cinco primeiras e "and N more"), marca
   * as abertas pelo site e o botão diz quantos clientes fecha.
   */
  async function confirmAndClose(userIds: number[]) {
    if (userIds.length === 0) return;
    setError(null);
    if (await askClose(userIds)) await closeNow(userIds);
  }

  /**
   * "Close" da linha: o primeiro clique só arma ("Close?"), o segundo fecha.
   * Desarma sozinho em 4 s, no Escape ou quando o foco sai do botão.
   */
  function armClose(userId: number) {
    setArmedClose(userId);
    if (armTimer.current) clearTimeout(armTimer.current);
    armTimer.current = setTimeout(() => setArmedClose(null), 4_000);
  }

  // Lista "Em jogo" por jogo e servidor; quem precisa de atenção vai para o
  // topo (utils/sessionGroups.ts). Sem nenhuma sessão conhecida (fora do
  // Windows, ou nada entrou em jogo ainda) fica a lista simples de antes.
  const statusOf = (userId: number) =>
    runningStatus(sessions.get(userId), store.clientHealth?.get(userId), reconnectingIds.has(userId));
  // As contagens do cabeçalho do "In game" saem das mesmas linhas da lista.
  const counts: SessionCounts = { playing: 0, reconnecting: 0, notResponding: 0, dropped: 0 };
  for (const id of runningIds) {
    const status = statusOf(id);
    if (status === "playing" || status === "reconnecting" || status === "notResponding" || status === "dropped") {
      counts[status] += 1;
    }
  }
  // Filtro que ficou sem ninguém (a conta voltou ao jogo) se desfaz sozinho.
  const activeFilter = filter && counts[filter] > 0 ? filter : null;
  const shownIds = activeFilter ? runningIds.filter((id) => statusOf(id) === activeFilter) : runningIds;
  const groups = groupRunning(shownIds, sessions, statusOf);
  const grouped = sessions.size > 0 || groups.attention.length > 0;
  const listBox = contained ? "max-h-56 overflow-y-auto" : "";
  // Lista larga (página Session num monitor grande): as linhas do "Em jogo"
  // viram colunas pela largura da própria lista (`@container/ingame`), não da
  // janela — no painel estreito e na janela padrão continua uma coluna só.
  // Desde 06/12/2026 cada conta é uma linha inteira, com as colunas alinhadas
  // entre todos os grupos (`.sx-list`/`.sx-row` no index.css, pela largura da
  // própria lista, `@container ingame`). Antes eram 2–3 colunas soltas.
  const rowGrid = "sx-list";
  // Reconexão: quem ainda tem cliente aberto mostra a tentativa na própria
  // linha do "Em jogo" (uma conta, um lugar); a seção "Reconnecting" fica só
  // com quem não tem cliente aberto (fechou, desistiu). Antes as duas listas
  // repetiam as mesmas contas e empurravam o "Em jogo" para baixo.
  const runningSet = new Set(runningIds);
  // Região e tempo no ar do servidor (log do cliente): as contas do grupo estão
  // no mesmo servidor, então vale a primeira que já sabe.
  const serverInfoOf = (ids: number[]) =>
    ids.map((id) => store.clientHealth?.get(id)?.server).find((info) => info != null) ?? null;
  const reconnectInRow = new Map(
    reconnecting.filter((entry) => runningSet.has(entry.userId)).map((entry) => [entry.userId, entry] as const)
  );
  const reconnectApart = reconnecting.filter((entry) => !runningSet.has(entry.userId));

  // Mudança de estado anunciada ao leitor de tela, com calma (aria-live
  // polite): caiu, não responde, reconectando, voltou a jogar. A primeira
  // leitura não anuncia nada; a contagem regressiva não fala a cada segundo.
  const statusSignature = runningIds.map((id) => `${id}:${statusOf(id)}`).join(",");
  const previousStatus = useRef<Map<number, RunningStatus> | null>(null);
  const [announcement, setAnnouncement] = useState("");
  useEffect(() => {
    const next = new Map(runningIds.map((id) => [id, statusOf(id)] as const));
    const previous = previousStatus.current;
    previousStatus.current = next;
    if (!previous) return;
    const messages: string[] = [];
    for (const [id, status] of next) {
      const before = previous.get(id);
      if (before === undefined || before === status) continue;
      const name = nameFor(id);
      if (status === "dropped" || status === "notResponding" || status === "humanCheck") {
        const info = clientHealthLabel(store.clientHealth?.get(id), t);
        if (info) messages.push(`${name}: ${info.label}`);
      } else if (status === "reconnecting") {
        messages.push(t("{{name}} is reconnecting", { name }));
      } else if (status === "playing" && needsAttention(before)) {
        messages.push(t("{{name}} is playing again", { name }));
      }
    }
    if (messages.length > 0) setAnnouncement(messages.join(". "));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [statusSignature]);
  // Ordem das linhas como aparecem (grupos recolhidos ficam de fora).
  const visibleOrder = grouped
    ? [
        ...(collapsed.has("attention") ? [] : groups.attention),
        ...groups.games.flatMap((game) => (collapsed.has(game.key) ? [] : game.servers.flatMap((sv) => sv.userIds))),
        ...(collapsed.has("no-game") ? [] : groups.noGame),
      ]
    : shownIds;

  // Shift, Ctrl e arrastar por cima das linhas, como na lista principal: a
  // mesma seleção das outras listas de contas (hooks/useListSelection).
  const selection = useListSelection<number>({
    order: visibleOrder,
    isSelected: (id) => checked.has(id),
    apply: (ids, on) =>
      setChecked((prev) => {
        const next = new Set(prev);
        for (const id of ids) {
          if (on) next.add(id);
          else next.delete(id);
        }
        return next;
      }),
  });

  function selectionOf(ids: number[]): "all" | "some" | "none" {
    const count = ids.filter((id) => checked.has(id)).length;
    return count === 0 ? "none" : count === ids.length ? "all" : "some";
  }

  /** A caixa do grupo: marca todas as contas dele, ou desmarca se já estavam todas marcadas. */
  function toggleGroup(ids: number[]) {
    const all = ids.every((id) => checked.has(id));
    setChecked((prev) => {
      const next = new Set(prev);
      for (const id of ids) {
        if (all) next.delete(id);
        else next.add(id);
      }
      return next;
    });
  }

  function toggleCollapsed(key: string) {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }

  /**
   * A reconexão de uma conta com cliente aberto: a linha mostra só a etiqueta
   * (07/12/2026); Try now / Try again, Stop e dispensar vão para o topo do
   * menu "⋯" da linha. Mesmas ações da seção "Left the game".
   */
  function reconnectMenuItems(entry: AutoReconnectEntry): RowMenuItem[] {
    const info = autoReconnectLabel(entry, now, t);
    const lineBusy = reconnectBusy.has(entry.userId);
    const items: RowMenuItem[] = [];
    if (info.canTryNow || info.canTryAgain) {
      items.push({
        key: "retry",
        label: info.canTryNow ? t("Try now") : t("Try again"),
        icon: <RotateCw size={13} strokeWidth={1.5} aria-hidden="true" className="shrink-0 theme-muted" />,
        title: t("Reopen this account now, in the same game"),
        disabled: lineBusy,
        onSelect: () => void handleReconnectAction(entry, "retry"),
      });
    }
    if (info.tone === "pending") {
      items.push({
        key: "stop",
        label: t("Stop"),
        icon: <SquareStop size={13} strokeWidth={1.5} aria-hidden="true" className="shrink-0 theme-muted" />,
        title: t("Stop reconnecting this account (does not close any client)"),
        disabled: lineBusy,
        onSelect: () => void handleReconnectAction(entry, "stop"),
      });
    } else {
      items.push({
        key: "dismiss",
        label: t("Dismiss"),
        ariaLabel: t("Dismiss {{name}}", { name: nameFor(entry.userId) }),
        icon: <X size={13} strokeWidth={1.75} aria-hidden="true" className="shrink-0 theme-muted" />,
        title: t("Hide this line"),
        disabled: lineBusy,
        onSelect: () => void handleReconnectAction(entry, "dismiss"),
      });
    }
    return items;
  }

  /**
   * O estado da linha numa etiqueta só, na ordem de `runningStatus`:
   * reconexão > janela travada / queda / verificação > outra conta > jogando.
   * A frase inteira fica no tooltip e no texto do leitor de tela.
   */
  function renderState(userId: number, session: CurrentSession | undefined, health: ClientHealth | undefined) {
    const entry = reconnectInRow.get(userId);
    if (entry) {
      const tag = autoReconnectTag(entry, now, t, choiceFor(userId)?.effective === false);
      return (
        <RowTag
          label={tag.label}
          full={tag.full}
          tone={tag.tone}
          attempt={tag.attempt}
          timer={entry.phase === "waiting"}
          icon={<RotateCw size={11} strokeWidth={1.75} aria-hidden="true" />}
          testId="session-row-tag"
        />
      );
    }
    const healthTag = clientHealthTag(health, t);
    if (healthTag) {
      const Icon = health?.drop ? WifiOff : health?.challenge ? ShieldAlert : Hourglass;
      return (
        <RowTag
          label={healthTag.label}
          full={healthTag.full}
          tone={healthTag.tone}
          icon={<Icon size={11} strokeWidth={1.75} aria-hidden="true" />}
          testId="session-row-tag"
        />
      );
    }
    const wrong = wrongAccountTag(health, t);
    if (wrong) {
      return (
        <RowTag
          label={wrong.label}
          full={wrong.full}
          tone={wrong.tone}
          icon={<UserX size={11} strokeWidth={1.75} aria-hidden="true" />}
          testId="session-row-tag"
        />
      );
    }
    return <RunningState session={session} health={health} reconnecting={reconnectingIds.has(userId)} />;
  }

  // Barras de CPU e RAM das linhas: contra a conta mais pesada da lista (a
  // RAM, contra o limite quando há teto de memória), como o relatório da barra.
  const maxCpu = Math.max(0, ...runningIds.map((id) => store.clientUsage?.get(id)?.cpuPercent ?? 0));
  const maxRam = Math.max(0, ...runningIds.map((id) => store.clientUsage?.get(id)?.ramMb ?? 0));
  // Anti-AFK ligado sem cobrir todas: as que ficaram de fora levam um chip
  // (06/12/2026, o mesmo dado da chave da barra do topo, `afkStatus.accounts`).
  // Com o Anti-AFK desligado nenhuma linha leva o chip: seria em todas.
  const afkUncovered = new Set(afkCoverage(store.afkStatus, runningIds).uncovered);

  /**
   * Uma conta da lista "Em jogo", uma linha só e todas da mesma altura
   * (redesenho de 06/12/2026, limpo em 07/12/2026 a pedido do dono): foto e
   * nome (com a etiqueta "External" para cliente do site), o estado numa
   * etiqueta curta, o jogo só fora do grupo do jogo, tempo em jogo, CPU e RAM
   * (barra de largura fixa com o número colado; a RAM abre o menu do teto), os
   * ícones do que foge do padrão (Anti-AFK que não cobre, CPU, reconexão) e o
   * "⋯". Nada de segunda linha: as frases longas ficam nos tooltips e as ações
   * do estado no "⋯". `context` "game": a linha está no grupo do jogo e do
   * servidor, cujos cabeçalhos já dizem onde ela está.
   */
  function renderRow(userId: number, context: "game" | "full") {
    const session = sessions.get(userId);
    const health = store.clientHealth?.get(userId);
    const name = nameFor(userId);
    const choice = isWindows ? choiceFor(userId) : null;
    const account = store.accounts.find((a) => a.UserID === userId);
    const adopted = store.adoptedClients.has(userId);
    const usage = store.clientUsage?.get(userId);
    const memoryChoice =
      memoryTrim && account && !adopted
        ? memoryLimitChoice(account.Fields, memoryDefaultFor(groupDefaultsRaw, account.Group, memoryDefaultRaw).raw)
        : null;
    // Nome do grupo quando o padrão desta conta vem dele (os chips dizem de onde vem).
    const memoryGroup =
      account && memoryDefaultFor(groupDefaultsRaw, account.Group, memoryDefaultRaw).fromGroup
        ? groupLabel(account.Group, t)
        : undefined;
    const reconnectGroup =
      account && reconnectDefaultFor(groupDefaultsRaw, account.Group, reconnectDefault).fromGroup
        ? groupLabel(account.Group, t)
        : undefined;
    const showCpu = cpuControl && !!account && !adopted;
    const noAfk = afkUncovered.has(userId);
    const reconnectEntry = reconnectInRow.get(userId);
    return (
      <li
        key={userId}
        {...selection.rowProps(userId)}
        data-testid={`session-running-${userId}`}
        data-status={statusOf(userId)}
        className={`sx-row sx-row-line ${checked.has(userId) ? "session-row-selected" : ""}`}
      >
        <span className="sx-c-sel">
          <SelectBox
            label={t("Select {{name}}", { name })}
            checked={checked.has(userId)}
            onChange={(event) => selection.toggle(userId, event)}
          />
        </span>
        <span className="sx-c-who">
          <RowAvatar account={account} />
          <TruncatedName text={name} className="sx-name" />
          {adopted && (
            <span
              className="sx-tag"
              data-tone="muted"
              data-testid={`session-row-external-${userId}`}
              title={t("Opened from the Roblox website and recognized by the Roblox log")}
            >
              <Globe size={10} strokeWidth={1.75} className="shrink-0" aria-hidden="true" />
              <span className="sx-tag-text">{t("External")}</span>
            </span>
          )}
        </span>
        <span className="sx-c-state shrink-0" data-testid="session-row-state">
          {renderState(userId, session, health)}
        </span>
        <span className="sx-c-where">
          <RowWhere session={session} server={health?.server} showGame={context === "full"} />
        </span>
        <span className="sx-c-time">
          {session ? <SessionClock userId={userId} sinceMs={session.sinceMs} /> : <span className="sx-dim" aria-hidden="true">—</span>}
        </span>
        <span className="sx-c-cpu">
          {isWindows ? (
            <RowCpu userId={userId} usage={usage} maxCpu={maxCpu}>
              <OptimizationsBadge userId={userId} />
            </RowCpu>
          ) : null}
        </span>
        <span className="sx-c-ram">
          {memoryChoice ? (
            <MemoryChip
              name={name}
              choice={memoryChoice}
              memory={store.clientMemory?.get(userId)}
              defaultGroup={memoryGroup}
              disabled={memorySaving}
              onChange={(value) => void saveMemoryLimit([userId], value)}
              variant="meter"
              fallbackMaxMb={ramBarReference(maxRam)}
            />
          ) : isWindows ? (
            <RowRam usage={usage} maxRam={maxRam} />
          ) : null}
        </span>
        {/* Só o que foge do padrão, em ícones; no padrão a célula fica vazia
            (a conta muda CPU e reconexão pela barra de lote ao marcar a linha). */}
        <span data-testid="session-row-chips" className="sx-c-chips">
          {noAfk && (
            <span
              className="sx-flag"
              data-tone="warn"
              data-testid={`session-row-no-afk-${userId}`}
              title={t("Anti-AFK is on, but not for this account.")}
            >
              <KeyboardOff size={12} strokeWidth={1.75} aria-hidden="true" />
              <span className="sr-only">{t("No Anti-AFK")}</span>
            </span>
          )}
          {showCpu && <CpuChip userId={userId} name={name} cpu={store.clientCpu?.get(userId)} compact />}
          {choice && (
            <ReconnectChip
              name={name}
              choice={choice}
              defaultGroup={reconnectGroup}
              disabled={reconnectSaving}
              onChange={(value) => void saveReconnect([userId], value)}
              compact
            />
          )}
        </span>
        <span className="sx-c-menu">
          <RowActionsMenu
            name={name}
            closeArmed={armedClose === userId}
            closeDisabled={busy}
            onFocusClient={() => void handleFocus(userId)}
            onArmClose={() => armClose(userId)}
            onConfirmClose={() => void closeNow([userId])}
            onDismiss={() => setArmedClose((current) => (current === userId ? null : current))}
            extraItems={reconnectEntry ? reconnectMenuItems(reconnectEntry) : undefined}
          />
        </span>
      </li>
    );
  }
  return (
    <div className={`flex flex-col gap-3 min-h-0 ${className}`} data-testid="session-panel">
      <div data-testid="session-live" aria-live="polite" aria-atomic="true" className="sr-only">
        {announcement}
      </div>
      {error && (
        <div
          role="alert"
          className="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-[12px] text-red-400"
        >
          {error}
        </div>
      )}

      {store.launchPreparing && (
        // Clique em Entrar: a fila ainda não existe (conferindo quem está
        // online, escolhendo o servidor). Sem isto o clique ficava sem
        // resposta por alguns segundos (relato do dono, 15/10/2026).
        <div
          role="status"
          data-testid="launch-preparing"
          className="flex items-center gap-2 rounded-lg border theme-border bg-[var(--panel-soft)] px-3 py-2 text-[12px] text-[var(--panel-fg)]"
        >
          <Loader2 size={13} className="shrink-0 animate-spin text-[var(--accent-color)]" aria-hidden="true" />
          <span>
            {store.launchPreparing.step === "checking"
              ? t("Preparing to open {{count}} account(s): checking who is already online...", {
                  count: store.launchPreparing.userIds.length,
                })
              : store.launchPreparing.step === "server"
                ? t("Preparing to open {{count}} account(s): choosing the best server...", {
                    count: store.launchPreparing.userIds.length,
                  })
                : t("Starting the launch...")}
          </span>
        </div>
      )}

      {dashboard && !hideInGameList && (
        <SessionUsageStrip
          counts={counts}
          attention={runningIds.filter((id) => needsAttention(statusOf(id))).length}
          filter={activeFilter}
          onFilter={setFilter}
        />
      )}

      {/* Windows sem memória: a fila espera (commands/launch_memory.rs). */}
      <LowMemoryWaitBanner />

      {/* ── Entrando ───────────────────────────────────────────────────── */}
      {/* Fila vazia não aparece: a faixa "Nothing waiting" era uma caixa vazia
          empurrando o "Em jogo" para baixo. O número da fila fica no próprio
          cabeçalho, como as contagens dos grupos da lista de contas. */}
      {entries.length > 0 && (
        <section data-tour="session-joining" className="session-box">
          <header className="sess-head">
            <div className="sess-head-main">
              <h2 className="sess-title">{t("Joining")}</h2>
              {pending.length > 0 && (
                <span className="sess-live" style={{ ["--live" as never]: "var(--accent-color)" }}>
                  {t("{{count}} waiting", { count: pending.length })}
                </span>
              )}
              {queuePaused && pending.length > 0 && <span className="sess-live">{t("Paused")}</span>}
            </div>
            <button
              onClick={() => void handlePauseQueue(!queuePaused)}
              disabled={pending.length === 0}
              className="sidebar-btn-sm flex items-center gap-1.5 shrink-0 disabled:opacity-40 disabled:cursor-not-allowed"
              title={
                queuePaused
                  ? t("Open the next accounts again, in the same order")
                  : t("Hold the next accounts in their place; the one opening now finishes")
              }
            >
              {queuePaused ? <Play size={13} strokeWidth={1.5} /> : <Pause size={13} strokeWidth={1.5} />}
              {queuePaused ? t("Resume queue") : t("Pause queue")}
            </button>
            <button
              onClick={() => void handleStopQueue()}
              disabled={pending.length === 0}
              className="sidebar-btn-sm flex items-center gap-1.5 shrink-0 disabled:opacity-40 disabled:cursor-not-allowed"
              title={t("Remove every waiting account from the queue")}
            >
              <SquareStop size={13} strokeWidth={1.5} />
              {t("Stop queue")}
            </button>
          </header>

          {lockedEntries.length > 0 && (
            <ModeratedNotice
              locked
              accounts={lockedEntries.map((entry) => ({
                userId: entry.userId,
                name: nameFor(entry.userId),
                error: entry.error ?? "",
              }))}
              onOpenBrowser={(userId) => void store.openAccountRestriction(userId)}
              onDismiss={pending.length === 0 ? () => setDismissedKey(batchKey) : undefined}
            />
          )}
          {moderatedEntries.length > 0 && (
            <ModeratedNotice
              accounts={moderatedEntries.map((entry) => ({
                userId: entry.userId,
                name: nameFor(entry.userId),
                error: entry.error ?? "",
              }))}
              onOpenBrowser={(userId) => void store.openAccountRestriction(userId)}
              onDismiss={pending.length === 0 ? () => setDismissedKey(batchKey) : undefined}
            />
          )}
          <ul className={`${contained ? "max-h-48 overflow-y-auto " : ""}py-1`}>
            {listEntries.map((entry) => {
              const style = STATE_STYLES[entry.state] ?? STATE_STYLES.queued;
              const name = nameFor(entry.userId);
              // A tentativa da reconexão automática também passa pela fila.
              const error = entry.error ? reconnectErrorText(entry.error, t) : null;
              return (
                <li
                  key={entry.userId}
                  data-testid={`session-queue-${entry.userId}`}
                  className="flex items-center gap-2 px-3 py-1.5 text-[12px]"
                >
                  <span className={`shrink-0 w-1.5 h-1.5 rounded-full ${style.dot}`} />
                  <span className="text-[var(--panel-fg)] truncate max-w-[40%]">{name}</span>
                  <span className={`shrink-0 ${style.text}`}>{stateLabel(entry.state, t)}</span>
                  {queueMixesGames && entry.placeId ? (
                    <QueueEntryGame placeId={entry.placeId} userId={entry.userId} />
                  ) : null}
                  {error && (
                    // Na fila (o 429 do Roblox) é aviso de espera, não falha.
                    <span
                      className={`${entry.state === "queued" ? "theme-muted" : "text-red-400"} truncate`}
                      title={error}
                    >
                      {error}
                    </span>
                  )}
                  <span className="ms-auto shrink-0">
                    {entry.state === "failed" && !pending.length && (
                      <button
                        onClick={() => setDismissedKey(batchKey)}
                        aria-label={t("Dismiss")}
                        title={t("Dismiss")}
                        className="inline-flex w-6 h-6 items-center justify-center rounded-md theme-muted hover:text-red-400 hover:bg-[var(--row-hover)] transition-colors"
                      >
                        <X size={13} strokeWidth={2} />
                      </button>
                    )}
                    {isPending(entry) && (
                      <button
                        onClick={() => void handleCancel(entry.userId)}
                        aria-label={t("Cancel {{name}}", { name })}
                        title={t("Take this account out of the queue (does not close any client)")}
                        className="inline-flex w-6 h-6 items-center justify-center rounded-md theme-muted hover:text-red-400 hover:bg-[var(--row-hover)] transition-colors"
                      >
                        <X size={13} strokeWidth={2} />
                      </button>
                    )}
                  </span>
                </li>
              );
            })}
          </ul>
        </section>
      )}

      {/* ── Make Friends (grátis) e Follow a user (PRO, `batch_actions`) ── */}
      {(
        <FriendLinkPanel contained={contained} nameFor={nameFor} />
      )}

      {/* ── Saíram do jogo: reconexão sem cliente aberto e cliente que fechou ── */}
      {/* Uma seção só desde 07/12/2026 (antes "Reconnecting" e "Closed", cada
          uma uma caixa com duas frases por conta). */}
      <LeftGameSection
        reconnecting={reconnectApart}
        closedHidden={new Set([...runningIds, ...reconnecting.map((entry) => entry.userId)])}
        now={now}
        busyIds={reconnectBusy}
        turnedOff={(userId) => choiceFor(userId)?.effective === false}
        onReconnectAction={(entry, action) => void handleReconnectAction(entry, action)}
        contained={contained}
      />

      {/* hideInGameList: a página Session em modo preview mostra as contas na grade. */}
      {/* ── Em jogo ────────────────────────────────────────────────────── */}
      {!hideInGameList && (
      <section
        data-tour="session-in-game"
        data-testid="session-in-game"
        className="@container/ingame session-box"
      >
        <header className="sess-head flex-wrap justify-between gap-y-1">
          <div className="sess-head-main flex-wrap">
            {runningIds.length > 0 && (
              <SelectBox
                label={t("Select all running clients")}
                checked={selected.length === runningIds.length}
                indeterminate={selected.length > 0}
                onChange={toggleAll}
              />
            )}
            <h2 className="sess-title">{t("In game")}</h2>
            {/* O número, como no cabeçalho de grupo da lista de contas; o leitor
                de tela ouve a frase inteira. */}
            <span className="sess-count">
              <span aria-hidden="true">{runningIds.length}</span>
              <span className="sr-only">{t("{{count}} running", { count: runningIds.length })}</span>
            </span>
            {showStats && !dashboard && <SessionStats counts={counts} filter={activeFilter} onFilter={setFilter} total={runningIds.length} />}
            {unidentified.length > 0 && (
              <span className="sess-live" style={{ ["--live" as never]: "var(--status-launching-ink)" }}>
                {t("{{count}} unidentified", { count: unidentified.length })}
              </span>
            )}
          </div>
          {/* "AFK Mode" e "Close all clients" moram na linha do resumo, acima
              (`SessionNowActions`, nas três visões; dono, 07/12/2026). */}
          {runningIds.length > 0 && (
            <p className="basis-full text-[11.5px] leading-snug theme-muted">
              {t("Closing MultiAlt leaves every Roblox client running.")}
            </p>
          )}
        </header>

        {/* Cliente que entrou como outra conta: só a etiqueta "Other account"
            na linha (07/12/2026; antes também uma faixa vermelha no topo, o
            mesmo aviso duas vezes). O toast do evento já avisa na hora
            (store, `wrongAccountToast`). O app não fecha o cliente. */}
        {runningIds.length === 0 && unidentified.length === 0 ? (
          <div className="flex flex-col items-center justify-center gap-2 px-3 py-6 theme-muted">
            <Gamepad2 size={20} strokeWidth={1.5} aria-hidden="true" />
            <p className="text-[12px] text-center">
              {t("No Roblox client is running. Accounts you launch show up here.")}
            </p>
            {/* Com contas marcadas, direto para a Choose Game; sem, para a
                lista de contas, onde se escolhe quem joga. */}
            <button
              type="button"
              onClick={() => {
                store.setActivePage("accounts");
                if (store.selectedIds.size > 0) store.setChooseGameOpen(true);
              }}
              className="theme-btn inline-flex items-center gap-1.5 min-h-[28px] px-3 py-1.5 text-[12px] font-medium"
            >
              <Gamepad2 size={13} strokeWidth={1.6} aria-hidden="true" />
              {t("Choose a game")}
            </button>
          </div>
        ) : (
          <div className={`${listBox} sx-board py-1`}>
            {/* Os nomes das colunas, no mesmo gabarito das linhas; some na lista
                estreita, onde as colunas descem em linhas. */}
            {runningIds.length > 0 && (
              <div className="sx-row sx-head" aria-hidden="true" data-testid="session-row-head">
                <span className="sx-c-sel" />
                <span className="sx-c-who">{t("Account")}</span>
                <span className="sx-c-state">{t("Status")}</span>
                <span className="sx-c-where">{t("Game")}</span>
                <span className="sx-c-time" title={t("Time in game")}>{t("Time")}</span>
                <span className="sx-c-cpu">{isWindows ? t("CPU") : null}</span>
                <span className="sx-c-ram">{isWindows ? t("RAM") : null}</span>
                <span className="sx-c-chips" />
                <span className="sx-c-menu" />
              </div>
            )}
            {grouped ? (
              <>
                {groups.attention.length > 0 && (
                  <div data-testid="session-attention" className="session-group">
                    <AttentionGroupHeader
                      count={groups.attention.length}
                      selection={selectionOf(groups.attention)}
                      onSelect={() => toggleGroup(groups.attention)}
                      expanded={!collapsed.has("attention")}
                      onToggle={() => toggleCollapsed("attention")}
                    />
                    {!collapsed.has("attention") && (
                      <ul className={rowGrid}>{groups.attention.map((id) => renderRow(id, "full"))}</ul>
                    )}
                  </div>
                )}
                {groups.games.map((game) => (
                  <div key={game.key} data-testid={`session-game-${game.placeId}`} className="session-group">
                    <GameGroupHeader
                      placeId={game.placeId}
                      userId={game.userIds[0]}
                      count={game.userIds.length}
                      selection={selectionOf(game.userIds)}
                      onSelect={() => toggleGroup(game.userIds)}
                      expanded={!collapsed.has(game.key)}
                      onToggle={() => toggleCollapsed(game.key)}
                    />
                    {!collapsed.has(game.key) &&
                      game.servers.map((server) => (
                        <div key={server.key} data-testid={`session-server-${server.key}`}>
                          <ServerHeader
                            server={server}
                            selection={selectionOf(server.userIds)}
                            onSelect={() => toggleGroup(server.userIds)}
                            selectable={game.servers.length > 1}
                            info={serverInfoOf(server.userIds)}
                          />
                          <ul className={rowGrid}>{server.userIds.map((id) => renderRow(id, "game"))}</ul>
                        </div>
                      ))}
                  </div>
                ))}
                {groups.noGame.length > 0 && (
                  <div data-testid="session-no-game" className="session-group">
                    <NoGameGroupHeader
                      count={groups.noGame.length}
                      selection={selectionOf(groups.noGame)}
                      onSelect={() => toggleGroup(groups.noGame)}
                      expanded={!collapsed.has("no-game")}
                      onToggle={() => toggleCollapsed("no-game")}
                    />
                    {!collapsed.has("no-game") && (
                      <ul className={rowGrid}>{groups.noGame.map((id) => renderRow(id, "full"))}</ul>
                    )}
                  </div>
                )}
              </>
            ) : (
              <ul className={rowGrid}>{shownIds.map((id) => renderRow(id, "full"))}</ul>
            )}
            <ul>
            {unidentified.map((client) => {
              const namedAccount =
                client.userId !== null
                  ? store.accounts.find((a) => a.UserID === client.userId)
                  : undefined;
              const namedLabel =
                client.userId !== null ? accountLabel(namedAccount, store, client.userId) : "";
              const picking = identifying?.pid === client.pid ? identifying : null;
              return (
                <li
                  key={`pid-${client.pid}`}
                  data-testid={`session-unidentified-${client.pid}`}
                  data-tour="session-unidentified"
                  className="flex flex-col gap-1.5 px-3 py-1.5 text-[12px]"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <span aria-hidden="true" className="shrink-0 w-1.5 h-1.5 rounded-full bg-amber-400" />
                    {/* Em palavras simples: o que é. O PID (para quem procura no
                        Gerenciador de Tarefas) fica no tooltip. */}
                    <span className="text-[var(--panel-fg)] shrink-0" title={t("PID {{pid}}", { pid: client.pid })}>
                      {t("Roblox open, account unknown")}
                    </span>
                    <span className="theme-muted truncate" title={unidentifiedReasonLabel(client, namedLabel, t)}>
                      {unidentifiedReasonLabel(client, namedLabel, t)}
                    </span>
                    <span className="ms-auto flex items-center gap-1.5 shrink-0">
                      <button
                        onClick={() => void handleShowWindow(client.pid)}
                        title={t("Bring this client's window to the front")}
                        className="sidebar-btn-sm flex items-center gap-1.5"
                      >
                        <AppWindow size={12} strokeWidth={1.5} />
                        {t("Show window")}
                      </button>
                      {!picking && (
                        <button
                          onClick={() => startIdentify(client)}
                          title={t("Tell the app which account is playing in this client")}
                          className="sidebar-btn-sm flex items-center gap-1.5"
                        >
                          <UserCheck size={12} strokeWidth={1.5} aria-hidden="true" />
                          {t("Identify")}
                        </button>
                      )}
                    </span>
                  </div>
                  {!picking && (
                    <p className="ps-3.5 text-[11.5px] leading-snug theme-muted">
                      {t("Opened outside MultiAlt, for example from the website. Click Identify and pick the account playing in it to manage it here.")}
                    </p>
                  )}
                  {picking && (
                    <div className="flex items-center gap-1.5 ps-3.5">
                      <select
                        aria-label={t("Account for this client")}
                        value={picking.userId}
                        onChange={(e) => setIdentifying({ pid: client.pid, userId: e.target.value })}
                        className="min-w-0 flex-1 rounded-md border theme-border bg-[var(--panel-bg)] px-2 py-1 text-[12px] text-[var(--panel-fg)]"
                      >
                        <option value="">{t("Pick an account")}</option>
                        {store.accounts.map((a) => {
                          const label = accountLabel(a, store, a.UserID);
                          return (
                            <option key={a.UserID} value={String(a.UserID)}>
                              {store.launchedByProgram.has(a.UserID)
                                ? t("{{name}} (already in game)", { name: label })
                                : label}
                            </option>
                          );
                        })}
                      </select>
                      <button
                        onClick={() => void confirmIdentify()}
                        disabled={busy || !picking.userId}
                        className="sidebar-btn-sm flex items-center gap-1.5 shrink-0 disabled:opacity-40 disabled:cursor-not-allowed"
                      >
                        <Check size={12} strokeWidth={1.5} />
                        {t("Confirm")}
                      </button>
                      <button
                        onClick={() => setIdentifying(null)}
                        aria-label={t("Cancel")}
                        className="inline-flex w-6 h-6 items-center justify-center rounded-md theme-muted hover:text-[var(--panel-fg)] transition-colors shrink-0"
                      >
                        <X size={13} strokeWidth={2} />
                      </button>
                    </div>
                  )}
                </li>
              );
            })}
            </ul>
          </div>
        )}

        {/* Lote das contas marcadas, preso ao pé do cartão: aparecer não
            empurra as linhas (a faixa de antes entrava entre o cabeçalho e a
            lista). Reconexão e teto de memória nos mesmos menus das linhas; o
            teto pula os clientes abertos pelo site. */}
        {selected.length > 0 && (
          <div
            data-testid="session-bulk-bar"
            className="sticky bottom-0 z-10 flex flex-wrap items-center gap-1.5 rounded-b-lg border-t theme-border bg-[var(--panel-bg)] px-3 py-2 text-[12px] shadow-[0_-6px_16px_rgba(0,0,0,0.18)]"
          >
            <span className="font-medium text-[var(--panel-fg)] tabular-nums">
              {selected.length === 1 ? t("1 selected") : t("{{count}} selected", { count: selected.length })}
            </span>
            <button
              type="button"
              onClick={() => setChecked(new Set())}
              className="inline-flex items-center gap-1 h-6 rounded-md px-1.5 theme-muted hover:text-[var(--panel-fg)] hover:bg-[var(--row-hover)]"
            >
              <X size={12} strokeWidth={2} aria-hidden="true" />
              {t("Clear selection")}
            </button>
            <span className="ms-auto flex flex-wrap items-center gap-1.5">
              {isWindows && (
                <ReconnectBulkChip
                  count={selected.length}
                  globalDefault={reconnectDefault}
                  disabled={reconnectSaving}
                  onChange={(value) => void saveReconnect(selected, value)}
                />
              )}
              {memoryTrim && memoryBulkIds.length > 0 && (
                <MemoryBulkChip
                  count={memoryBulkIds.length}
                  defaultMb={memoryDefaultMb}
                  disabled={memorySaving}
                  onChange={(value) => void saveMemoryLimit(memoryBulkIds, value)}
                />
              )}
              {cpuControl && memoryBulkIds.length > 0 && <CpuBulkChip userIds={memoryBulkIds} />}
              <button
                type="button"
                onClick={handleOpenAfkMode}
                title={t(
                  "Opens AFK Mode with these accounts: Auto Rejoin keeps them in the cycle without closing the clients that are already open."
                )}
                className="sidebar-btn-sm !px-2 h-6 !py-0 ms-1 flex items-center gap-1"
              >
                <Coffee size={12} strokeWidth={1.5} aria-hidden="true" />
                {t("AFK Mode")}
              </button>
              <button
                type="button"
                onClick={() => void confirmAndClose(selected)}
                disabled={busy}
                className="sidebar-btn-sm !px-2 h-6 !py-0 ms-1 flex items-center gap-1 !text-red-400 disabled:opacity-40 disabled:cursor-not-allowed"
              >
                <PowerOff size={12} strokeWidth={1.5} aria-hidden="true" />
                {t("Close selected ({{count}})", { count: selected.length })}
              </button>
            </span>
          </div>
        )}
      </section>
      )}
    </div>
  );
}
