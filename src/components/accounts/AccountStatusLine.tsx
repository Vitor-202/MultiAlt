import { useTr } from "../../i18n/text";
import { useEffect, useState, type MouseEvent, type ReactNode } from "react";
import { useStore } from "../../store";
import { Rocket, X } from "lucide-react";
import type { Account, AutoReconnectEntry } from "../../types";
import { timeAgo } from "../../types";
import { useAccountLiveState } from "../../hooks/useAccountLiveState";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { accountStatus, type AccountStatus, type AccountStatusKind } from "../../utils/accountStatus";
import { clientHealthLabel } from "../../utils/clientHealth";
import { closedReasonLabel } from "../../utils/closedClients";
import { formatDuration } from "../../utils/sessionHistory";
import { NEXT_TRY_CLOCK_FROM_MS, nextTryClock } from "../../utils/autoReconnect";
import { checkedAgo } from "../../utils/savedCheck";

type Translate = ReturnType<typeof useTr>;

/**
 * As peças de texto do estado de uma conta na lista (card e linha). As
 * palavras de estado ao vivo são as da página Session ("Reconnecting", "Not
 * responding"…); o resto vem de moderação, sessão, presença local e último uso.
 */

/** O estado de uma conta, com as mesmas fontes para card, linha e cabeçalho do grupo. */
export function useAccountStatus(account: Account): AccountStatus {
  const store = useStore();
  const live = useAccountLiveState(account.UserID);
  return accountStatus(account, {
    live,
    presence: store.presenceByUserId.get(account.UserID) ?? 0,
    moderation: store.moderationByUserId?.get(account.UserID) ?? null,
  });
}

/** Classe do tom do texto (tokens `--status-*-ink`). */
export const TONE_TEXT: Record<AccountStatus["tone"], string> = {
  ingame: "text-[var(--status-ingame-ink)]",
  online: "text-[var(--status-online-ink)]",
  launching: "text-[var(--status-launching-ink)]",
  humancheck: "text-[var(--status-humancheck-ink)]",
  invalid: "text-[var(--status-invalid-ink)]",
  studio: "text-[#a99cff]",
  none: "text-[var(--ink-muted)]",
};

/** "11d ago", "just now", "never used". */
export function lastSeenText(lastUse: string, t: Translate): string {
  const ago = timeAgo(lastUse);
  if (ago === "never") return t("never used");
  if (ago === "now" || ago === "just now") return t("just now");
  return t("{{time}} ago", { time: ago });
}

/** A palavra do estado (sem jogo nem tempo). */
export function statusWord(kind: AccountStatusKind, account: Account, t: Translate, terminated = false): string {
  switch (kind) {
    case "ingame":
      return t("In game");
    case "joining":
      return t("Joining");
    case "reconnecting":
      return t("Reconnecting");
    case "notResponding":
      return t("Not responding");
    case "humancheck":
      return t("Human check");
    case "dropped":
      return t("account-dropped");
    case "closed":
      return t("account-closed");
    case "waiting":
      return t("Not in a game yet");
    case "banned":
      return terminated ? t("Terminated") : t("Banned");
    case "locked":
      return t("Account locked");
    case "invalid":
      return account.HasCookie ? t("Invalid session") : t("No session");
    case "studio":
      return t("In Studio");
    case "online":
      return t("Online");
    case "offline":
    default:
      // Sem cliente neste PC não se sabe (21/12/2026): o último uso, nunca "Offline".
      return lastSeenText(account.LastUse, t);
  }
}

/** Tempo em jogo, andando sozinho ("45s", "12m", "1h 05m"). */
export function PlayTime({ sinceMs, className = "" }: { sinceMs: number; className?: string }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [sinceMs]);
  return <span className={`tabular-nums ${className}`}>{formatDuration(now - sinceMs)}</span>;
}

/**
 * "Reconnecting in 12s" (contando), "Reconnecting at 21:45" (espera longa, sem
 * teto de tentativas desde 14/11/2026) ou só "Reconnecting" fora da espera.
 */
export function reconnectWord(entry: AutoReconnectEntry | undefined, now: number, t: Translate): string {
  if (entry?.phase === "waiting" && entry.nextAttemptAtMs) {
    const ms = entry.nextAttemptAtMs - now;
    const seconds = Math.max(0, Math.ceil(ms / 1000));
    if (seconds < 60) return t("Reconnecting in {{seconds}}s", { seconds });
    if (ms < NEXT_TRY_CLOCK_FROM_MS) return t("Reconnecting in {{minutes}} min", { minutes: Math.ceil(seconds / 60) });
    return t("Reconnecting at {{time}}", { time: nextTryClock(entry.nextAttemptAtMs) });
  }
  // Um lote ou preset está com a fila de launch: sai assim que ele acabar.
  if (entry?.phase === "waitingForLaunchQueue") return t("Reconnecting after the current launch");
  return t("Reconnecting");
}

/** "Attempt 3": a tentativa ao lado do estado (não há mais "3/5"). */
export function reconnectAttemptLabel(entry: AutoReconnectEntry, t: Translate): string {
  return t("Attempt {{attempt}}", { attempt: entry.attempt });
}

function useTicking(active: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [active]);
  return now;
}

/** O foguete de "aberto pelo MultiAlt" (cliente do site reconhecido não ganha). */
export function LaunchedMark({ account }: { account: Account }) {
  const t = useTr();
  const store = useStore();
  const launchedLocally = store.launchedByProgram.has(account.UserID) && !store.adoptedClients.has(account.UserID);
  if (!launchedLocally) return null;
  const label = t("Launched by MultiAlt");
  return (
    <span role="img" aria-label={label} title={label} data-status="launched" className="acct-launched">
      <Rocket size={11} strokeWidth={2} aria-hidden="true" />
    </span>
  );
}

function stop(handler: () => void) {
  return (event: MouseEvent) => {
    event.stopPropagation();
    handler();
  };
}

/**
 * O estado do card: "Online · played 3h ago", "Reconnecting in 12s · Attempt 2",
 * "Human check", "11d ago"… numa linha, cortada com reticências; o texto
 * inteiro vai no tooltip. Em jogo o nome do jogo é o fato principal do card:
 * ele ganha a linha inteira e o tempo desce para a de baixo — dividindo uma
 * linha de 150 px com o foguete e o tempo, sobrava "Pet Simulator …"
 * (revisão do redesign, 13/11/2026). O mesmo para os estados com explicação
 * longa (fechou, caiu, não responde, entrando no jogo). O foguete de "aberto
 * pelo MultiAlt" virou selo do avatar (AccountRow).
 */
export function CardStatusLine({ account, status }: { account: Account; status: AccountStatus }) {
  const t = useTr();
  const store = useStore();
  const userId = account.UserID;
  const identity = useGameIdentity(status.placeId, userId);
  const game = status.placeId ? (identity?.name ?? t("Place {{placeId}}", { placeId: status.placeId })) : null;
  const reconnect = store.autoReconnect?.find((entry) => entry.userId === userId);
  const now = useTicking(status.kind === "reconnecting" && reconnect?.phase === "waiting");
  const tone = TONE_TEXT[status.tone];
  const terminated = store.moderationByUserId?.get(userId)?.state === "terminated";

  let primary: string;
  let secondary: ReactNode = null;
  let tooltip: string[] = [];
  switch (status.kind) {
    case "ingame":
      if (status.live) {
        primary = game ?? t("In game");
        secondary = status.sinceMs !== null ? <PlayTime sinceMs={status.sinceMs} /> : null;
        tooltip = [t("In game"), game ?? ""];
      } else {
        primary = t("In game");
      }
      break;
    case "online": {
      primary = t("Online");
      const ago = timeAgo(account.LastUse);
      if (ago !== "now" && ago !== "never" && ago !== "just now") secondary = t("played {{time}} ago", { time: ago });
      break;
    }
    case "joining":
      primary = t("Joining");
      secondary = game;
      break;
    case "reconnecting":
      primary = reconnectWord(reconnect, now, t);
      secondary = reconnect ? reconnectAttemptLabel(reconnect, t) : null;
      break;
    case "dropped":
    case "notResponding": {
      primary = statusWord(status.kind, account, t);
      secondary = clientHealthLabel(store.clientHealth?.get(userId), t)?.label ?? game;
      if (secondary === primary) secondary = game;
      break;
    }
    case "closed": {
      primary = statusWord("closed", account, t);
      // Embaixo vai o jogo (o fato principal do card); o motivo fica no
      // tooltip — "Closed · Closed without leaving the game" não cabia.
      const closed = store.closedClients?.get(userId);
      const reason = closed ? closedReasonLabel(closed, t) : null;
      secondary = game ?? reason;
      tooltip = [primary, reason ?? "", game ?? ""];
      break;
    }
    case "offline":
      primary = lastSeenText(account.LastUse, t);
      break;
    default: {
      primary = statusWord(status.kind, account, t, terminated);
      // Moderação gravada na conta (sobrevive a reabrir o app): diz de quando é a conferência.
      const ago = status.kind === "banned" || status.kind === "locked" ? checkedAgo(account) : null;
      if (ago) secondary = t("checked {{time}} ago", { time: ago });
    }
  }
  if (tooltip.length === 0) tooltip = [primary, typeof secondary === "string" ? secondary : ""];
  const closedEntry = status.kind === "closed" ? store.closedClients?.get(userId) : undefined;
  const stacked =
    !!secondary &&
    ((status.kind === "ingame" && status.live) ||
      status.kind === "joining" ||
      status.kind === "closed" ||
      status.kind === "dropped" ||
      status.kind === "notResponding");
  const primaryTone = status.kind === "offline" ? "" : `font-semibold ${tone}`;
  const dismiss = closedEntry ? (
    <button
      type="button"
      onClick={stop(() => void store.dismissClosedClient(userId))}
      onKeyDown={(event) => event.stopPropagation()}
      aria-label={t("Dismiss")}
      title={t("Hide this notice")}
      className="acct-mini-btn"
    >
      <X size={11} strokeWidth={2.2} aria-hidden="true" />
    </button>
  ) : null;

  return (
    <div
      data-testid={status.live ? `account-live-${userId}` : undefined}
      data-state={status.live ? status.kind : undefined}
      data-tour={status.live ? "accounts-live" : undefined}
      title={tooltip.filter(Boolean).join(" — ")}
      className={`acct-card-status ${stacked ? "is-stacked" : ""}`}
    >
      {stacked ? (
        <>
          <span className="acct-card-status-line">
            <span className={`truncate min-w-0 ${primaryTone}`}>{primary}</span>
            {dismiss}
          </span>
          <span className="acct-card-status-sub">{secondary}</span>
        </>
      ) : (
        <>
          <span className={`${secondary ? "shrink-0" : "truncate min-w-0"} ${primaryTone}`}>{primary}</span>
          {secondary && (
            <>
              <span aria-hidden="true" className="shrink-0">·</span>
              <span className="truncate min-w-0">{secondary}</span>
            </>
          )}
          {dismiss}
        </>
      )}
    </div>
  );
}

/**
 * Célula "Status" da lista para conta sem estado ao vivo: ponto + palavra. Sem
 * nada a dizer (`offline`: nenhum cliente neste PC, e o Roblox não é mais
 * perguntado desde 21/12/2026) fica neutra, um traço apagado — nunca "Offline".
 */
export function IdleStatusCell({ account, status }: { account: Account; status: AccountStatus }) {
  const t = useTr();
  const store = useStore();
  if (status.kind === "offline") {
    return (
      <span className="acct-status-cell min-w-0">
        <span className="text-[var(--ink-dim)]">—</span>
      </span>
    );
  }
  const terminated = store.moderationByUserId?.get(account.UserID)?.state === "terminated";
  const word = statusWord(status.kind, account, t, terminated);
  const ago = status.kind === "banned" || status.kind === "locked" ? checkedAgo(account) : null;
  const color =
    status.tone === "none" ? "var(--status-idle)" : status.tone === "studio" ? "var(--status-studio)" : `var(--status-${status.tone})`;
  return (
    <span className="acct-status-cell min-w-0" title={ago ? `${word} · ${t("checked {{time}} ago", { time: ago })}` : undefined}>
      <span aria-hidden="true" className="acct-status-dot" style={{ background: color }} />
      <span className={`truncate font-semibold ${TONE_TEXT[status.tone]}`}>
        {word}
      </span>
    </span>
  );
}

/** Célula "Game": o jogo de agora, ou o último (apagado); sem nenhum, "—". */
export function GameCell({ userId, placeId, current }: { userId: number; placeId: number | null; current: boolean }) {
  const t = useTr();
  const identity = useGameIdentity(placeId, userId);
  if (!placeId) return <span className="text-[var(--ink-dim)]">—</span>;
  const name = identity?.name ?? t("Place {{placeId}}", { placeId });
  return (
    <span className={`acct-game ${current ? "" : "acct-game-past"}`} title={current ? name : t("Last played: {{game}}", { game: name })}>
      {identity?.iconUrl ? (
        <img src={identity.iconUrl} alt="" loading="lazy" draggable={false} className="acct-game-icon" />
      ) : (
        <span aria-hidden="true" className="acct-game-icon acct-game-icon-empty" />
      )}
      <span className="truncate min-w-0">{name}</span>
    </span>
  );
}
