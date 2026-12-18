/**
 * O texto da reconexão automática de uma conta (Sessão e painel da conta).
 * Só o que o backend mandou (`commands/reconnect.rs`): nada aqui decide se
 * reconecta.
 */
import type { TOptions } from "i18next";
import type { AutoReconnectEntry } from "../types";
import { launchErrorText } from "./robloxErrors";

type Translate = (text: string, options?: TOptions) => string;

export interface AutoReconnectLabel {
  label: string;
  /** O erro da última tentativa, para o tooltip. */
  detail: string;
  /** `pending`: ainda vai tentar; `final`: parou (desistiu ou não reconecta). */
  tone: "pending" | "final";
  /** Botões que fazem sentido agora. */
  canTryNow: boolean;
  canTryAgain: boolean;
}

/** A partir disto a espera aparece como horário ("às 21:45"), não contagem. */
export const NEXT_TRY_CLOCK_FROM_MS = 10 * 60_000;

/** O horário da próxima tentativa, no relógio da pessoa ("21:45"). */
export function nextTryClock(atMs: number): string {
  return new Date(atMs).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/**
 * "em 30 s" / "em 2 min" / "às 21:45" até a próxima tentativa (nunca negativo).
 * Sem teto de tentativas desde 14/11/2026 (ideia 55): a espera chega a 15 min,
 * e aí o horário diz mais que uma contagem.
 */
function waitingLabel(ms: number, atMs: number, attempt: number, t: Translate): string {
  const seconds = Math.max(0, Math.ceil(ms / 1000));
  if (seconds < 60) {
    return t("Reconnecting in {{seconds}} s (attempt {{attempt}})", { seconds, attempt });
  }
  if (ms < NEXT_TRY_CLOCK_FROM_MS) {
    return t("Reconnecting in {{minutes}} min (attempt {{attempt}})", { minutes: Math.ceil(seconds / 60), attempt });
  }
  return t("Next try at {{time}} (attempt {{attempt}})", { time: nextTryClock(atMs), attempt });
}

/**
 * O erro da tentativa na língua da tela. As frases que o backend escreve
 * (`RECONNECT_ERROR_*` em commands/reconnect.rs) chegam em inglês; o teste lê
 * a lista do fonte do Rust. Outro texto (erro do launch) passa por
 * `launchErrorText`, que só traduz as frases que conhece.
 */
export function reconnectErrorText(error: string, t: Translate): string {
  switch (error) {
    case "The client was closed":
      return t("The client was closed");
    case "It did not get into the game in 2 minutes":
      return t("It did not get into the game in 2 minutes");
    case "The old client did not close":
      return t("The old client did not close");
    case "The Roblox client did not start":
      return t("The Roblox client did not start");
    case "Roblox refused the join, so the next tries wait longer":
      return t("Roblox refused the join, so the next tries wait longer");
    case "Joining the game failed":
      return t("Joining the game failed");
    // Fila de launch: 429 do ticket, a conta espera a vez de novo (launch_rate_limit.rs).
    case "Roblox is limiting logins from this connection, so the queue is slowing down":
      return t("Roblox is limiting logins from this connection, so the queue is slowing down");
    case "The client stopped responding for 5 minutes":
      return t("The client stopped responding for 5 minutes");
    case "The client closed while loading the game":
      return t("The client closed while loading the game");
    default:
      return launchErrorText(error, t);
  }
}

export function autoReconnectLabel(entry: AutoReconnectEntry, nowMs: number, t: Translate): AutoReconnectLabel {
  const counts = { attempt: entry.attempt };
  const detail = entry.error ? reconnectErrorText(entry.error, t) : "";
  switch (entry.phase) {
    case "waiting":
      return {
        label: waitingLabel((entry.nextAttemptAtMs ?? nowMs) - nowMs, entry.nextAttemptAtMs ?? nowMs, entry.attempt, t),
        detail,
        tone: "pending",
        canTryNow: true,
        canTryAgain: false,
      };
    case "waitingForInternet":
      return {
        label: t("Waiting for the internet to come back (attempt {{attempt}})", counts),
        detail,
        tone: "pending",
        canTryNow: true,
        canTryAgain: false,
      };
    case "waitingForMemory":
      return {
        label: t("Waiting for Windows to free some memory (attempt {{attempt}})", counts),
        detail,
        tone: "pending",
        canTryNow: true,
        canTryAgain: false,
      };
    // Outro launch (um lote, um preset) está com a fila: duas sequências não
    // rodam juntas, então "Try now" não fura a fila; sai sozinha quando ela soltar.
    case "waitingForLaunchQueue":
      return {
        label: t("Waiting for another launch to finish (attempt {{attempt}})", counts),
        detail,
        tone: "pending",
        canTryNow: false,
        canTryAgain: false,
      };
    case "launching":
      return {
        label: t("Reconnecting now (attempt {{attempt}})", counts),
        detail,
        tone: "pending",
        canTryNow: false,
        canTryAgain: false,
      };
    case "checking":
      return {
        label: t("Reopened, checking it stays in the game (attempt {{attempt}})", counts),
        detail,
        tone: "pending",
        canTryNow: false,
        canTryAgain: false,
      };
    // Não sai mais do backend (sem teto de tentativas); fica para um estado antigo.
    case "gaveUp":
      return {
        label: t("Gave up after {{count}} tries", { count: entry.attempt }),
        detail,
        tone: "final",
        canTryNow: false,
        canTryAgain: true,
      };
    case "stopped":
    default:
      return {
        label: stopLabel(entry, t),
        detail,
        tone: "final",
        canTryNow: false,
        // Banida não tem tentativa; sem destino, não há para onde voltar.
        canTryAgain: entry.reason !== "banned" && entry.reason !== "noDestination",
      };
  }
}

/** Campo da conta lido por `commands/reconnect.rs` (`"true"`/`"false"`; sem ele, o padrão). */
export const AUTO_RECONNECT_FIELD = "AutoReconnect";

/** O que vale para uma conta, e de onde vem. */
export interface ReconnectChoice {
  /** Escolha da própria conta; `null` = segue o padrão. */
  own: boolean | null;
  /** O padrão de todas as contas (`General.AutoReconnect`). */
  globalDefault: boolean;
  /** Se a conta reconecta: a escolha da conta, ou o padrão. */
  effective: boolean;
}

/** Mesma regra de `reconnect_enabled` (commands/reconnect.rs). */
export function reconnectChoice(
  fields: Record<string, string> | undefined,
  globalDefault: boolean
): ReconnectChoice {
  const field = fields?.[AUTO_RECONNECT_FIELD];
  const own = field === "true" ? true : field === "false" ? false : null;
  return { own, globalDefault, effective: own ?? globalDefault };
}

/** Os campos da conta com a escolha gravada (`null` apaga: volta ao padrão). */
export function fieldsWithReconnect(
  fields: Record<string, string> | undefined,
  value: boolean | null
): Record<string, string> {
  const next = { ...(fields || {}) };
  if (value === null) delete next[AUTO_RECONNECT_FIELD];
  else next[AUTO_RECONNECT_FIELD] = value ? "true" : "false";
  return next;
}

function stopLabel(entry: AutoReconnectEntry, t: Translate): string {
  switch (entry.reason) {
    case "joinedElsewhere":
      return t("Not reconnecting: the account joined somewhere else");
    case "closedByUser":
      return t("Not reconnecting: the client was closed");
    case "banned":
      return t("Not reconnecting: the account is banned");
    case "locked":
      return t("Not reconnecting: confirm you're human on this account in the browser");
    case "sessionExpired":
      return t("Not reconnecting: sign in to this account again");
    case "noDestination":
      return t("Not reconnecting: no game to go back to");
    case "openedOutsideApp":
      return t("Not reconnecting: the account is open outside the app");
    case "noAccess":
      return t("Not reconnecting: Roblox won't let this account back in");
    default:
      return t("Not reconnecting");
  }
}

/**
 * A etiqueta curta da reconexão (Session, 07/12/2026): o que acontece em duas
 * palavras, a tentativa à parte (sem teto desde 14/11/2026, então não há "de
 * quantas"). A frase inteira — contagem regressiva, a causa e o "desligada,
 * para depois desta" — vai em `full`, para o tooltip e o leitor de tela.
 */
export interface AutoReconnectTag {
  label: string;
  /** A tentativa, quando ainda tenta (a etiqueta mostra o número ao lado). */
  attempt: number | null;
  full: string;
  tone: "warn" | "bad";
}

export function autoReconnectTag(
  entry: AutoReconnectEntry,
  nowMs: number,
  t: Translate,
  turnedOff = false
): AutoReconnectTag {
  const info = autoReconnectLabel(entry, nowMs, t);
  const full = [
    info.label,
    info.detail,
    info.tone === "pending" && turnedOff ? t("Turned off: it stops after the attempt in progress.") : "",
  ]
    .filter(Boolean)
    .join(". ");
  const pending = info.tone === "pending";
  let label: string;
  switch (entry.phase) {
    case "waitingForInternet":
      label = t("No internet");
      break;
    case "waitingForMemory":
      label = t("Low memory");
      break;
    case "waitingForLaunchQueue":
      label = t("Queued");
      break;
    case "waiting":
    case "launching":
    case "checking":
      label = t("Reconnecting");
      break;
    case "gaveUp":
      label = t("Gave up");
      break;
    default:
      label =
        entry.reason === "banned"
          ? t("Banned")
          : entry.reason === "joinedElsewhere"
            ? t("Elsewhere")
            : entry.reason === "closedByUser"
              ? t("Closed")
              : t("Stopped");
  }
  return { label, attempt: pending ? entry.attempt : null, full, tone: pending ? "warn" : "bad" };
}
