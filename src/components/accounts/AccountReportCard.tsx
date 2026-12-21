import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTr } from "../../i18n/text";
import { Ban, Check, CircleHelp, Stethoscope, TriangleAlert, type LucideIcon } from "lucide-react";
import { useConfirm } from "../../hooks/usePrompt";
import { useStore } from "../../store";
import type { Account } from "../../types";
import { PanelCheckRow } from "./PanelCheckRow";
import { publishAccountReport } from "./accountReportStore";
import {
  checkedAgo,
  reportLines,
  reportVerdict,
  verdictLabel,
  type AccountReport,
  type ReportAction,
  type ReportLine,
  type ReportTone,
  type ReportVerdict,
} from "../../utils/accountReport";

/** Cor e ícone de cada tom: a cor nunca vai sozinha (ACCESSIBILITY.md). */
const TONE_INK: Record<ReportTone, string> = {
  ok: "var(--status-ingame-ink)",
  attention: "var(--status-launching-ink)",
  blocked: "var(--status-invalid-ink)",
  unknown: "var(--ink-muted)",
  info: "var(--ink)",
};

const TONE_ICON: Partial<Record<ReportTone, LucideIcon>> = {
  ok: Check,
  attention: TriangleAlert,
  blocked: Ban,
  unknown: CircleHelp,
};

const VERDICT_TONE: Record<ReportVerdict, ReportTone> = {
  ok: "ok",
  attention: "attention",
  blocked: "blocked",
  incomplete: "unknown",
};

/**
 * Um relatório por conta por vez, também do lado da tela: o painel que remonta
 * (trocar de conta e voltar, StrictMode) pega o mesmo pedido em vez de levar o
 * "already being checked" do backend.
 */
const inflight = new Map<number, Promise<AccountReport>>();

function requestReport(userId: number, fresh: boolean): Promise<AccountReport> {
  const running = inflight.get(userId);
  if (running) return running;
  const request = invoke<AccountReport>("check_account_report", { userId, fresh }).finally(() => inflight.delete(userId));
  inflight.set(userId, request);
  return request;
}

/**
 * "Check account" no painel (nasceu PRO em 13/11/2026; grátis nas duas builds
 * desde 03/12/2026): o relatório
 * geral da conta. Um botão roda ao mesmo tempo, só lendo, tudo o que o app sabe
 * conferir (`check_account_report`); o cartão mostra o veredito em cima e uma
 * linha por conferência, com o caminho quando há algo a fazer. O último
 * relatório fica no backend com a hora. Abrir o painel de uma conta nunca
 * conferida nesta sessão NÃO confere sozinho desde 21/12/2026 (pedir o mínimo
 * à Roblox): mostra "Not checked yet" e espera o botão.
 */
export function AccountReportCard({ account }: { account: Account }) {
  const confirm = useConfirm();
  const t = useTr();
  const store = useStore();
  const userId = account.UserID;
  const [report, setReport] = useState<AccountReport | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<null | string>(null);
  const [acceptingTerms, setAcceptingTerms] = useState(false);
  const [now, setNow] = useState(() => new Date());

  async function run(fresh: boolean, isCurrent: () => boolean = () => true) {
    setChecking(true);
    setError(null);
    try {
      const next = await requestReport(userId, fresh);
      if (!isCurrent()) return;
      setReport(next);
      publishAccountReport(next);
      setNow(new Date());
      // O backend acertou o `Valid` da conta (200 = válida, 401 = inválida).
      const valid = next.session.value === "valid" ? true : next.session.value === "invalid" ? false : null;
      if (valid !== null && valid !== account.Valid) void store.loadAccounts().catch(() => {});
    } catch (e) {
      if (isCurrent()) setError(String(e));
    } finally {
      if (isCurrent()) setChecking(false);
    }
  }

  useEffect(() => {
    let current = true;
    setReport(null);
    setError(null);
    invoke<AccountReport | null>("get_account_report", { userId })
      .then((cached) => {
        if (!current) return;
        if (cached) {
          setReport(cached);
          publishAccountReport(cached);
        }
        // Sem relatório guardado não confere sozinho (21/12/2026): eram 12
        // leituras com o cookie só por selecionar a conta. Só junta-se a uma
        // conferência que o usuário já pediu e ainda está rodando (painel que
        // remontou no meio).
        else if (inflight.has(userId)) void run(false, () => current);
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
    // `run` lê o estado mais novo; só a troca de conta reinicia.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [userId]);

  // "checked 3 min ago" anda sozinho.
  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  async function act(action: ReportAction) {
    switch (action) {
      case "signIn": {
        const ok = await confirm(
          t(
            "{{count}} account(s) need to sign in again. A browser window opens for each one, one at a time, with the username and password filled in when they are saved. You solve the CAPTCHA, and the new session goes into the same account.",
            { count: 1 }
          )
        );
        if (ok) await store.reloginAccounts([userId]);
        return;
      }
      case "appeals":
        await store.openAccountAppeals(userId);
        return;
      case "acceptTerms": {
        if (!(await confirm(t("You accept Roblox's updated Terms for {{count}} account(s).", { count: 1 })))) return;
        setAcceptingTerms(true);
        try {
          await store.acceptTerms(userId);
        } finally {
          setAcceptingTerms(false);
        }
        return;
      }
      default:
        await store.openAccountBrowser(userId);
    }
  }

  const lines = report
    ? reportLines(report, t, now, {
        moderation: store.moderationByUserId?.get(userId),
        terms: store.termsByUserId.get(userId),
        hideBalance: store.hideUsernames,
      })
    : [];
  const health = lines.filter((l) => l.tone !== "info");
  const details = lines.filter((l) => l.tone === "info");
  const verdict = report ? reportVerdict(lines) : null;

  return (
    <PanelCheckRow
      testId="account-report-card"
      icon={<Stethoscope size={15} strokeWidth={1.75} />}
      label={t("Account report")}
      stackActions
      actions={
        <button
          onClick={() => void run(true)}
          disabled={checking}
          className="ui-btn ui-btn-secondary ui-btn-sm"
          title={t("Checks the session, bans, account status, terms and account details at once. Read-only: it doesn't sign anything out.")}
        >
          {checking ? t("Checking...") : report ? t("Check again") : t("Check account")}
        </button>
      }
    >
      {verdict && report && (
        <div className="acct-report-verdict" data-testid="account-report-verdict" data-verdict={verdict}>
          <ToneMark tone={VERDICT_TONE[verdict]} />
          <span style={{ color: TONE_INK[VERDICT_TONE[verdict]] }}>{verdictLabel(verdict, t)}</span>
          <span className="acct-report-when">{checkedAgo(report.checkedAt, t, now)}</span>
        </div>
      )}
      {!report && !error && (
        <div className="acct-pcheck-muted">{checking ? t("Checking this account...") : t("Not checked yet")}</div>
      )}
      {error && (
        <div className="acct-pcheck-muted" data-testid="account-report-error">
          {t("Couldn't check: {{error}}", { error })}
        </div>
      )}
      {report && (
        <>
          <ul className="acct-report-lines" aria-label={t("Account report")}>
            {health.map((line) => (
              <ReportRow key={line.id} line={line} onAction={act} busy={line.action === "acceptTerms" && acceptingTerms} />
            ))}
          </ul>
          <div className="acct-report-sub">{t("Account details")}</div>
          <ul className="acct-report-lines" aria-label={t("Account details")}>
            {details.map((line) => (
              <ReportRow key={line.id} line={line} onAction={act} busy={false} />
            ))}
          </ul>
        </>
      )}
    </PanelCheckRow>
  );
}

function ToneMark({ tone }: { tone: ReportTone }) {
  const Icon = TONE_ICON[tone];
  return (
    <span className="acct-report-mark" style={{ color: TONE_INK[tone] }} aria-hidden="true">
      {Icon ? <Icon size={12} strokeWidth={2.25} /> : null}
    </span>
  );
}

const ACTION_LABEL: Record<ReportAction, string> = {
  signIn: "Sign in again",
  openBrowser: "Open in browser",
  appeals: "See violations",
  acceptTerms: "Accept terms",
};

function ReportRow({ line, onAction, busy }: { line: ReportLine; onAction: (a: ReportAction) => void; busy: boolean }) {
  const t = useTr();
  return (
    <li className="acct-report-line" data-testid={`account-report-${line.id}`} data-tone={line.tone}>
      <ToneMark tone={line.tone} />
      <span className="acct-report-label">{line.label}</span>
      <span className="acct-report-value" style={{ color: TONE_INK[line.tone] }}>
        {line.value}
        {line.note && <span className="acct-report-note">{line.note}</span>}
        {line.action && (
          <button className="acct-panel-link" disabled={busy} onClick={() => onAction(line.action!)}>
            {busy ? t("Accepting...") : t(ACTION_LABEL[line.action])}
          </button>
        )}
      </span>
    </li>
  );
}
