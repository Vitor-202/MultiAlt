import { formatLicenseDate, type LicenseStatus } from "./license";

/**
 * Fidelidade da loja (docs/pro/README.md, seção 5): o tempo de PRO sem
 * interrupção dá desconto (a tabela mora no servidor, Loja › Descontos; o app não cita número), e mais de 3
 * dias sem PRO depois do fim da key zera a sequência (`LOYALTY_GRACE` em
 * server/license/src/store/pricing.ts, que conta `agora - fim <= 3 dias`).
 *
 * O app só conhece a última key guardada neste PC (o fim da licença, que o
 * `license_status` continua mandando depois que ela acaba, nas duas builds).
 * Com ela acabada há no máximo 3 dias, a tela avisa até quando renovar; depois
 * disso a sequência já foi, e não há o que lembrar. Puro e sem nada da build
 * PRO: a faixa da grátis usa o mesmo cálculo.
 */

const DAY_SECS = 86_400;

/** Os mesmos 3 dias do servidor. */
export const LOYALTY_GRACE_DAYS = 3;
export const LOYALTY_GRACE_SECS = LOYALTY_GRACE_DAYS * DAY_SECS;

export interface LoyaltyGrace {
  /** Quando a key acabou (segundos Unix). */
  endedAt: number;
  /** Até quando renovar sem perder a sequência (fim + 3 dias). */
  renewBy: number;
}

type T = (text: string, options?: Record<string, unknown>) => string;

/**
 * A key guardada acabou há no máximo 3 dias? Só com uma data de fim de
 * verdade no passado: key valendo, vitalícia, sem key, bloqueada, inválida ou
 * encerrada pelo servidor antes da data (o `lexp` ainda no futuro) não avisam.
 */
export function loyaltyGrace(status: LicenseStatus | null, nowSecs: number): LoyaltyGrace | null {
  if (!status || status.state !== "expired" || status.plan === "lifetime") return null;
  const endedAt = status.licenseExpiresAt;
  if (endedAt === null) return null;
  const since = nowSecs - endedAt;
  if (since < 0 || since > LOYALTY_GRACE_SECS) return null;
  return { endedAt, renewBy: endedAt + LOYALTY_GRACE_SECS };
}

/** "Your MultiAlt PRO ended on <data>. Renew by <data + 3 dias> to keep your loyalty discount streak." */
export function loyaltyGraceText(grace: LoyaltyGrace, language: string, t: T): string {
  return t("Your MultiAlt PRO ended on {{ended}}. Renew by {{renewBy}} to keep your loyalty discount streak.", {
    ended: formatLicenseDate(grace.endedAt, language),
    renewBy: formatLicenseDate(grace.renewBy, language),
  });
}
