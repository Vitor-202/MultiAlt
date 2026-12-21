import type { Account } from "../types";
import { parseAccountDate } from "../types";

/** Conta parada há tantos dias entra na conferência automática. */
export const IDLE_DAYS = 20;
/** Cada conta é conferida no máximo uma vez neste intervalo. */
export const RECHECK_EVERY_DAYS = 7;

const DAY_MS = 86_400_000;

/** Uma conta por volta, a cada 5 minutos (dono, 21/12/2026: tempo grande entre as conferências). */
export const IDLE_CHECK_EVERY_MS = 5 * 60_000;
/** Variação de cada espera, para cima ou para baixo. */
const IDLE_CHECK_JITTER = 0.2;
/** Depois de um "unknown" (429, rede, 5xx) a passada espera isto antes de perguntar de novo. */
export const IDLE_CHECK_UNKNOWN_PAUSE_MS = 30 * 60_000;
/** A conta que deu erro nesta sessão do app só entra de novo depois disto. */
export const IDLE_CHECK_FAILED_RETRY_MS = 60 * 60_000;

/** A espera até a próxima volta: 5 min ± 20% (`random` em 0..1). */
export function nextIdleCheckDelayMs(random: number): number {
  const r = Math.min(1, Math.max(0, random));
  return Math.round(IDLE_CHECK_EVERY_MS * (1 - IDLE_CHECK_JITTER + 2 * IDLE_CHECK_JITTER * r));
}

/**
 * O interruptor único da conferência de sessão. `AutoSessionCheck` manda: "false" desliga e
 * "true" liga, seja qual for o antigo `AutoCookieRefresh` (que nasce "true" para todo mundo e
 * por isso não pode religar quem desligou, 3.3.1). Sem nada no novo, vale o antigo: só o
 * "false" explícito dele desliga. A tela grava os dois juntos.
 */
export function sessionCheckOn(sessionCheck: string | undefined, legacyIdleCheck: string | undefined): boolean {
  const current = (sessionCheck ?? "").trim();
  if (current === "false") return false;
  if (current === "true") return true;
  return (legacyIdleCheck ?? "").trim() !== "false";
}

export interface IdleCheckState {
  now: number;
  /** Contas com cliente aberto pelo app nesta sessão. */
  running: ReadonlySet<number>;
  /** Contas que a presença diz estarem em jogo. */
  inGame: ReadonlySet<number>;
  /** Quando cada conta foi conferida pela última vez (ms). */
  lastCheckedAt: ReadonlyMap<number, number>;
}

/**
 * Quais contas a passada automática confere agora. A passada **só lê** a sessão
 * (`recheck_account_session`): renovar (`refresh_cookie`) derruba a conta de todas as
 * outras sessões, e uma renovação em sequência de contas paradas, do mesmo IP, foi
 * a maior suspeita do "Account locked" (auditoria de 21/12/2026). Renovar é só do
 * botão que a pessoa clica.
 */
export function pickIdleAccountsToCheck(accounts: readonly Account[], state: IdleCheckState): number[] {
  const picked: number[] = [];
  for (const account of accounts) {
    if (account.Fields?.NoCookieRefresh === "true") continue;
    if (state.running.has(account.UserID) || state.inGame.has(account.UserID)) continue;
    // Já marcada para "Entrar de novo": o "Re-check signed-out accounts" cuida dela.
    if (account.Valid === false) continue;
    const idleDays = (state.now - parseAccountDate(account.LastUse).getTime()) / DAY_MS;
    if (idleDays < IDLE_DAYS) continue;
    const last = state.lastCheckedAt.get(account.UserID);
    if (last !== undefined && (state.now - last) / DAY_MS < RECHECK_EVERY_DAYS) continue;
    picked.push(account.UserID);
  }
  return picked;
}
