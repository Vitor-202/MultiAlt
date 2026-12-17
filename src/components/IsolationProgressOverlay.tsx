import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { CircleCheck, Info, LoaderCircle, Shield } from "lucide-react";
import { useTr } from "../i18n/text";

/**
 * Cartão do isolamento pré-launch (evento `isolation-progress`, emitido por
 * `apply_pre_launch`). Mostra a etapa e a frase do backend; some 2,5 s depois
 * de uma etapa final. Ver docs/features/isolation.md.
 *
 * "Pulado" (cliente aberto) é a regra, não um problema: aparece uma vez e
 * depois fica quieto até um isolamento rodar de verdade. A marca vive no
 * módulo para sobreviver a uma remontagem do cartão.
 */

interface IsolationProgressEvent {
  stage: string;
  message: string;
  pathsCleaned: number;
  bytesFreed: number;
  finished: boolean;
}

type Tone = "skipped" | "done" | "running";

const HIDE_AFTER_MS = 2500;
const MB = 1024 * 1024;

let skipNoticeShown = false;

/** Só para testes: esquece que o aviso de "pulado" já apareceu. */
export function resetIsolationSkipNotice() {
  skipNoticeShown = false;
}

function toneOf(event: IsolationProgressEvent): Tone {
  if (event.stage === "skipped") return "skipped";
  if (event.finished) return "done";
  return "running";
}

const TITLE: Record<Tone, string> = {
  skipped: "Isolation skipped",
  done: "Isolation complete",
  running: "Pre-launch isolation",
};

function sizeLabel(bytes: number): string {
  if (bytes <= 0) return "—";
  const mb = bytes / MB;
  return mb < 1024 ? `${Math.round(mb)} MB` : `${(mb / 1024).toFixed(2)} GB`;
}

function ToneIcon({ tone }: { tone: Tone }) {
  if (tone === "done") return <CircleCheck size={16} strokeWidth={2.2} />;
  if (tone === "skipped") return <Info size={16} strokeWidth={2.2} />;
  return (
    <>
      <Shield size={15} strokeWidth={2.2} />
      <LoaderCircle size={30} strokeWidth={1.6} className="iso-toast-spinner animate-spin" />
    </>
  );
}

export function IsolationProgressOverlay() {
  const t = useTr();
  const [current, setCurrent] = useState<IsolationProgressEvent | null>(null);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    const stopTimer = () => {
      if (hideTimer.current) {
        clearTimeout(hideTimer.current);
        hideTimer.current = null;
      }
    };

    const onProgress = (event: IsolationProgressEvent) => {
      stopTimer();
      if (event.stage === "skipped") {
        if (skipNoticeShown) {
          setCurrent(null);
          return;
        }
        skipNoticeShown = true;
      } else if (event.finished) {
        // Um isolamento que rodou: o próximo "pulado" volta a aparecer.
        skipNoticeShown = false;
      }
      setCurrent(event);
      if (event.finished) {
        hideTimer.current = setTimeout(() => {
          hideTimer.current = null;
          setCurrent(null);
        }, HIDE_AFTER_MS);
      }
    };

    let unlisten: (() => void) | null = null;
    let disposed = false;
    void listen<IsolationProgressEvent>("isolation-progress", (message) => onProgress(message.payload)).then(
      (stop) => {
        if (disposed) stop();
        else unlisten = stop;
      }
    );
    return () => {
      disposed = true;
      stopTimer();
      unlisten?.();
    };
  }, []);

  if (!current) return null;

  const tone = toneOf(current);
  const showTotals = current.pathsCleaned > 0 || current.bytesFreed > 0;

  return (
    <div className="pointer-events-none fixed inset-x-0 top-12 z-[60] flex justify-center px-4">
      <div
        role="status"
        aria-live="polite"
        data-tone={tone}
        className="iso-toast pointer-events-auto animate-scale-in"
      >
        <span className="iso-toast-icon" aria-hidden="true">
          <ToneIcon tone={tone} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="iso-toast-title">{t(TITLE[tone])}</div>
          <div className="iso-toast-message">{current.message}</div>
          {showTotals ? (
            <div className="mt-2 flex flex-wrap gap-1.5">
              <span className="ui-chip">{t("{{count}} paths", { count: current.pathsCleaned })}</span>
              <span className="ui-chip">{sizeLabel(current.bytesFreed)}</span>
            </div>
          ) : null}
        </div>
        {tone === "running" ? <span className="iso-toast-track" aria-hidden="true" /> : null}
      </div>
    </div>
  );
}
