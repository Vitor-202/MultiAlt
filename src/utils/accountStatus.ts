/**
 * O que a lista de contas diz de cada conta (card da grade e linha da lista)
 * e o que o Play dela faz. Redesign de 12/11/2026 (.impeccable/mocks/decision).
 *
 * Só junta o que o app **já sabe** — nada aqui consulta o Roblox nem decide se
 * uma conta caiu:
 * - estado ao vivo (`accountLiveState`: cliente aberto, fila, reconexão, quedas,
 *   cliente que fechou);
 * - moderação lida nesta sessão, sessão inválida/sem cookie e a marca de
 *   verificação humana que ficou sem resolver (`HumanCheckAt`);
 * - presença local (só com `General.ShowPresence`): sai dos clientes deste PC
 *   (`localPresence`), nunca de uma chamada ao Roblox;
 * - último uso (`LastUse`) e último jogo (`get_last_places`, histórico).
 */
import type { LaunchTarget } from "../store";
import type { Account, AutoReconnectEntry, ClientHealth, ClosedClient, ModerationStatus } from "../types";
import type { AccountLiveState } from "./accountLiveState";
import { rejoinLaunchTarget } from "./closedClients";
import { moderationBadge } from "./moderation";

export type AccountStatusKind =
  | "ingame"
  | "joining"
  | "reconnecting"
  | "notResponding"
  | "humancheck"
  | "dropped"
  | "closed"
  | "waiting"
  | "banned"
  | "locked"
  | "invalid"
  | "studio"
  | "online"
  | "offline";

/** A cor do ponto do avatar e do texto (tokens `--status-*` de index.css). */
export type AccountStatusTone = "ingame" | "online" | "launching" | "humancheck" | "invalid" | "studio" | "none";

export interface AccountStatus {
  kind: AccountStatusKind;
  tone: AccountStatusTone;
  /** O jogo de agora: em jogo, abrindo para ele ou o que fechou. */
  placeId: number | null;
  /** Início da sessão de agora (em jogo por um cliente que o app acompanha). */
  sinceMs: number | null;
  /**
   * `true`: vem de um cliente/fila que o app acompanha agora. `false`: presença
   * local, moderação, sessão ou marca guardada.
   */
  live: boolean;
}

export interface AccountStatusInputs {
  live: AccountLiveState;
  /**
   * Presença local (`localPresence`: 2 em jogo neste PC); 0 = não se sabe (sem
   * cliente aqui ou presença desligada). 1 e 3 não vêm mais de lugar nenhum.
   */
  presence: number;
  moderation?: ModerationStatus | null;
}

const LIVE_KIND: Record<Exclude<AccountLiveState["state"], "none">, [AccountStatusKind, AccountStatusTone]> = {
  playing: ["ingame", "ingame"],
  joining: ["joining", "launching"],
  reconnecting: ["reconnecting", "launching"],
  notResponding: ["notResponding", "launching"],
  humanCheck: ["humancheck", "humancheck"],
  dropped: ["dropped", "invalid"],
  closed: ["closed", "launching"],
  // Cliente aberto, ainda fora de um jogo: a conta está online.
  waiting: ["waiting", "online"],
};

/** A conta tem sessão? Sem cookie guardado (Quick Add por nome) não tem; `Valid=false` morreu. */
export function hasWorkingSession(account: Pick<Account, "HasCookie" | "Valid">): boolean {
  return account.HasCookie === true && account.Valid !== false;
}

export function accountStatus(account: Account, inputs: AccountStatusInputs): AccountStatus {
  const { live } = inputs;
  if (live.state !== "none") {
    const [kind, tone] = LIVE_KIND[live.state];
    return { kind, tone, placeId: live.placeId, sinceMs: live.state === "playing" ? live.sinceMs : null, live: true };
  }
  const idle = (kind: AccountStatusKind, tone: AccountStatusTone): AccountStatus => ({
    kind,
    tone,
    placeId: null,
    sinceMs: null,
    live: false,
  });
  const badge = moderationBadge(inputs.moderation ?? undefined);
  if (badge === "banned") return idle("banned", "invalid");
  // Trava "confirm you're human" do site: a sessão está viva, mas não joga até resolver.
  if (badge === "locked") return idle("locked", "humancheck");
  if (!hasWorkingSession(account)) return idle("invalid", "invalid");
  if (account.HumanCheckAt) return idle("humancheck", "humancheck");
  if (inputs.presence === 3) return idle("studio", "studio");
  if (inputs.presence >= 2) return idle("ingame", "ingame");
  if (inputs.presence === 1) return idle("online", "online");
  return idle("offline", "none");
}

/**
 * A presença das contas da pessoa, só com o que roda NESTE PC (21/12/2026). O
 * Roblox não é mais perguntado: as chamadas de presença ligavam as contas umas
 * às outras e o "Account locked" vinha disso. Conta com cliente acompanhado pelo
 * app (aberto ou adotado) e o log dizendo que está num jogo — sem queda e
 * respondendo — vale 2 (em jogo). Sem cliente aqui, a conta fica sem entrada:
 * não se sabe, e a tela não diz "Offline".
 */
export function localPresence(
  running: ReadonlySet<number>,
  health: ReadonlyMap<number, ClientHealth> | undefined
): Map<number, number> {
  const out = new Map<number, number>();
  for (const userId of running) {
    const h = health?.get(userId);
    if (h?.inGame && !h.drop && !h.notResponding) out.set(userId, 2);
  }
  return out;
}

/** Os números do cabeçalho do grupo ("2 in game · 1 reconnecting"…). */
export interface GroupStatusCounts {
  ingame: number;
  reconnecting: number;
  humancheck: number;
  banned: number;
}

export function groupStatusCounts(statuses: Iterable<AccountStatus>): GroupStatusCounts {
  const counts: GroupStatusCounts = { ingame: 0, reconnecting: 0, humancheck: 0, banned: 0 };
  for (const status of statuses) {
    if (status.kind === "ingame") counts.ingame += 1;
    else if (status.kind === "reconnecting") counts.reconnecting += 1;
    else if (status.kind === "humancheck" || status.kind === "locked") counts.humancheck += 1;
    else if (status.kind === "banned") counts.banned += 1;
  }
  return counts;
}

/**
 * O que o Play de uma conta faz, do mais seguro para o mais genérico:
 *
 * - `busy`: a fila já está abrindo esta conta (ou ela espera a vez), ou a
 *   reconexão está abrindo agora — um segundo launch seria duplicado;
 * - `focus`: há cliente aberto para ela. Outro launch da mesma conta derrubaria
 *   a sessão que está aberta ("entrou de outro lugar"), então o Play traz a
 *   janela do jogo para a frente;
 * - `retry`: a reconexão espera a próxima tentativa — o "Tentar agora" da Sessão;
 * - `rejoin`: o cliente fechou no meio do jogo e o backend sabe o servidor — o
 *   "Entrar novamente" da linha;
 * - `join`: o último jogo conhecido (o que fechou, ou a última entrada do
 *   histórico), num servidor qualquer — o servidor velho pode não existir mais;
 * - `choose`: nenhum jogo conhecido: abre a Choose Game com a conta.
 */
export type PlayAction =
  | { kind: "busy" }
  | { kind: "focus" }
  | { kind: "retry" }
  | { kind: "rejoin"; placeId: number; target: LaunchTarget }
  | { kind: "join"; placeId: number; target: LaunchTarget }
  | { kind: "choose" };

export interface PlayInputs {
  live: AccountLiveState;
  /** `store.launchedByProgram` tem a conta (aberta pelo app ou adotada do site). */
  running: boolean;
  /** Na fila de launch, esperando ou abrindo (`isPendingInQueue`). */
  queued: boolean;
  reconnect?: AutoReconnectEntry | null;
  closed?: ClosedClient | null;
  /** Último jogo do histórico (`get_last_places`). */
  lastPlaceId?: number | null;
}

/** Fases da reconexão em que "Tentar agora" vale (mesma regra de `autoReconnectLabel`). */
const RETRYABLE: ReadonlySet<string> = new Set(["waiting", "waitingForInternet", "waitingForMemory"]);

export function decidePlay(input: PlayInputs): PlayAction {
  if (input.live.state === "joining" || input.queued) return { kind: "busy" };
  if (input.running) return { kind: "focus" };
  if (input.live.state === "reconnecting") {
    return input.reconnect && RETRYABLE.has(input.reconnect.phase) ? { kind: "retry" } : { kind: "busy" };
  }
  if (input.closed?.rejoin) {
    return { kind: "rejoin", placeId: input.closed.rejoin.placeId, target: rejoinLaunchTarget(input.closed.rejoin) };
  }
  const placeId = [input.closed?.placeId, input.lastPlaceId].find((id): id is number => !!id && id > 0);
  if (placeId) {
    // Job ID e launch data vazios de propósito: o que estiver nos campos da
    // Choose Game é de outro jogo e não pode vazar para este launch.
    return { kind: "join", placeId, target: { placeId: String(placeId), jobId: "", launchData: "" } };
  }
  return { kind: "choose" };
}
