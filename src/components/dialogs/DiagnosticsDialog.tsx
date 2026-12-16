import { useRef, useState, useMemo, useEffect, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, CheckCircle2, RefreshCw, Wrench, X, XCircle } from "lucide-react";
import { useBackdropClose } from "../../hooks/useBackdropClose";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { useTr } from "../../i18n/text";
import { diagnosticText, overallStatus, type DiagnosticCheck, type DiagnosticStatus } from "../../utils/diagnostics";
import { TaskChecklist } from "../ui/TaskChecklist";
import { useTaskPacing } from "../ui/useTaskPacing";
import { browserCheckSteps, launchCheckSteps, withCheckResults } from "./checkSteps";
import { ModalPortal } from "../ui/ModalPortal";

/** `launch` (o padrão) ou `browser`: o navegador de login e de criação de contas. */
type CheckKind = "launch" | "browser";

interface DiagnosticsDialogProps {
  open: boolean;
  onClose: () => void;
  kind?: CheckKind;
}

/** As frases de cada checagem, com `t()` literal para o extrator de chaves achar. */
function kindCopy(kind: CheckKind, t: (text: string) => string) {
  return kind === "browser"
    ? {
        command: "run_browser_diagnostics",
        title: t("Login browser check"),
        intro: t(
          "Checks the browser used for logins and account creation: which one opens, whether it answers and whether the Roblox page loads. It opens a test window for a few seconds and downloads nothing."
        ),
        problem: t("Found a problem that stops the login browser."),
        steps: browserCheckSteps(t),
      }
    : {
        command: "run_launch_diagnostics",
        title: t("Launch check"),
        intro: t("Checks the usual reasons a launch does nothing. It only looks; it never closes a Roblox window."),
        problem: t("Found a problem that stops launches."),
        steps: launchCheckSteps(t),
      };
}

/**
 * O navegador de login pede o Reparar (relato de 04/12/2026: o criador em
 * about:blank): a página do Roblox não carregou ou o navegador não respondeu.
 */
export function needsBrowserRepair(checks: DiagnosticCheck[] | null): boolean {
  return (checks ?? []).some(
    (c) => (c.id === "browserRoblox" && c.status === "problem") || (c.id === "browserStart" && c.reason === "didNotOpen")
  );
}

/** O Reparar recusado devolve um código (`chromium/diagnose.rs`); a frase sai daqui. */
function repairErrorText(error: string, t: (text: string) => string): string {
  if (error.includes("repairRefusedSignup")) return t("An account creation is running. Stop it first, then repair.");
  if (error.includes("repairRefusedLoginWindow")) return t("A login window is open. Close it first, then repair.");
  return error;
}

const STATUS_ICON: Record<DiagnosticStatus, { icon: typeof CheckCircle2; className: string }> = {
  ok: { icon: CheckCircle2, className: "text-emerald-400" },
  warn: { icon: AlertTriangle, className: "text-amber-400" },
  problem: { icon: XCircle, className: "text-red-400" },
};

/**
 * "O launch não faz nada" (ideia 16): roda as checagens do backend
 * (`run_launch_diagnostics`) e mostra uma linha por item, com o que fazer. Só
 * lê — nenhum botão aqui fecha cliente ou mexe em arquivo do Roblox.
 */
export function DiagnosticsDialog({ open, onClose, kind = "launch" }: DiagnosticsDialogProps) {

  const t = useTr();
  const copy = kindCopy(kind, t);
  const backdropClose = useBackdropClose(onClose);
  const [checks, setChecks] = useState<DiagnosticCheck[] | null>(null);
  const [error, setError] = useState<null | string>(null);
  const [running, setRunning] = useState(false);
  const runId = useRef(0);
  const total = copy.steps.length;
  // A lista de tarefas anda no seu passo; o backend devolve tudo de uma vez.
  const pacing = useTaskPacing({ total, active: open && (running || checks !== null), resolved: checks !== null, halted: error !== null });
  const resetPacing = pacing.reset;
  const steps = useMemo(() => withCheckResults(copy.steps, checks), [copy.steps, checks]);

  useEscapeStack(open, onClose);

  // O `t` muda de identidade a cada render: lido por ref para a checagem não
  // rodar de novo sozinha.
  const tRef = useRef(t);
  tRef.current = t;
  // `command`: a checagem, ou o `repair_login_browser` (repara e checa de novo).
  const runCommand = useCallback((command: string) => {
    const id = ++runId.current;
    setRunning(true);
    setError(null);
    setChecks(null);
    resetPacing();
    invoke<DiagnosticCheck[]>(command)
      .then((result) => {
        if (runId.current === id) setChecks(Array.isArray(result) ? result : []);
      })
      .catch((e) => {
        if (runId.current === id) setError(repairErrorText(String(e), tRef.current));
      })
      .finally(() => {
        if (runId.current === id) setRunning(false);
      });
  }, [resetPacing]);
  const run = useCallback(() => runCommand(copy.command), [runCommand, copy.command]);
  const repair = useCallback(() => runCommand("repair_login_browser"), [runCommand]);

  useEffect(() => {
    if (!open) {
      runId.current++;
      setChecks(null);
      setRunning(false);
      resetPacing();
      return;
    }
    run();
  }, [open, run, resetPacing]);

  if (!open) return null;

  const marking = running || (checks !== null && pacing.index < total);
  const overall = checks && !marking ? overallStatus(checks) : null;

  return (
    <ModalPortal>
      <div
        className="modal-layer z-[80] bg-black/60 backdrop-blur-sm animate-fade-in"
        {...backdropClose}
      >
        <div
          role="dialog"
          aria-modal="true"
          aria-label={copy.title}
          className="theme-modal-scope theme-panel theme-border border rounded-2xl shadow-2xl w-[520px] max-w-[calc(100vw-24px)] max-h-[var(--modal-max-h)] overflow-y-auto animate-scale-in"
          onClick={(e) => e.stopPropagation()}
        >
          <div className="flex items-center justify-between px-4 py-3 border-b theme-border">
            <h2 className="text-sm font-semibold text-[var(--panel-fg)]">{copy.title}</h2>
            <button onClick={onClose} className="theme-muted hover:opacity-100 transition-opacity" aria-label={t("Close")}>
              <X size={16} strokeWidth={2} />
            </button>
          </div>

          <div className="px-4 py-3 space-y-3">
            <p className="text-[12px] theme-muted">
              {copy.intro}
            </p>

            {(marking || error !== null) && (
              <TaskChecklist
                steps={steps}
                current={pacing.index}
                failedAt={error !== null ? Math.min(pacing.index, total - 1) : undefined}
                showProgress
                ariaLabel={t("Check progress")}
                testId="check-progress"
              />
            )}

            {overall && (
              <p role="status" className="text-[13px] font-medium text-[var(--panel-fg)]">
                {overall === "ok"
                  ? t("Nothing wrong found.")
                  : overall === "warn"
                    ? t("Something here may be in the way.")
                    : copy.problem}
              </p>
            )}

            {error && (
              <p className="rounded-lg border border-red-500/20 bg-red-500/10 px-3 py-2 text-[12px] text-red-400">
                {t("The check could not run: {{error}}", { error })}
              </p>
            )}

            {checks && !marking && (
              <ul className="space-y-1.5" aria-label={t("Check results")}>
                {checks.map((check) => {
                  const { icon: Icon, className } = STATUS_ICON[check.status] ?? STATUS_ICON.warn;
                  const text = diagnosticText(check, t);
                  return (
                    <li
                      key={check.id}
                      data-status={check.status}
                      className="flex items-start gap-2.5 rounded-lg border theme-border px-3 py-2"
                    >
                      <Icon size={15} strokeWidth={1.9} className={`mt-0.5 shrink-0 ${className}`} aria-hidden="true" />
                      <span className="min-w-0">
                        <span className="block text-[13px] text-[var(--panel-fg)]">{text.title}</span>
                        {text.paths && <span className="block mt-0.5 text-[12px] theme-muted">{text.paths}</span>}
                        {text.detail && <span className="block mt-0.5 text-[12px] theme-muted">{text.detail}</span>}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}

            <div className="flex justify-end gap-2 pt-1">
              {kind === "browser" && !marking && needsBrowserRepair(checks) && (
                <button
                  type="button"
                  onClick={repair}
                  title={t("Closes only MultiAlt's own browser windows, clears the profile locks and checks again.")}
                  className="flex items-center gap-1.5 rounded-lg border theme-border px-3 py-1.5 text-[12px] text-[var(--panel-fg)] hover:bg-[var(--panel-soft)] transition-colors"
                >
                  <Wrench size={13} strokeWidth={1.8} />
                  {t("Repair")}
                </button>
              )}
              <button
                type="button"
                onClick={run}
                disabled={marking}
                className="flex items-center gap-1.5 rounded-lg border theme-border px-3 py-1.5 text-[12px] text-[var(--panel-fg)] hover:bg-[var(--panel-soft)] transition-colors disabled:opacity-50"
              >
                <RefreshCw size={13} strokeWidth={1.8} className={marking ? "animate-spin" : undefined} />
                {t("Check again")}
              </button>
            </div>
          </div>
        </div>
      </div>
    </ModalPortal>
  );
}
