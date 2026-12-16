import { CircleHelp, PlayCircle } from "lucide-react";
import { useTr } from "../../i18n/text";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";

/**
 * Perguntas frequentes locais (onda 8 do lote RAM+): texto fixo do app, sem
 * rede. Abre pelo botão Help da barra lateral (o que estava escondido atrás de
 * `ENABLE_HELP_BUTTON`). O passo a passo da primeira vez continua a um clique,
 * aqui embaixo e em Settings › App.
 */
const FAQ: Array<{ title: string; description: string }> = [
  {
    title: "How do I add an account?",
    description: "Use Add on the Accounts page: sign in with the browser, paste a cookie, import a file or create new accounts.",
  },
  {
    title: "How do I play with several accounts at once?",
    description: "Select the accounts, pick a game and press Play. MultiAlt opens them one by one and never closes a window that is already open.",
  },
  {
    title: "An account turned invalid. What now?",
    description: "Roblox ended that session. Sign in again from the account panel; the password you saved is kept.",
  },
  {
    title: "Where are my accounts stored?",
    description: "In a file on this PC, encrypted. Nothing leaves the computer except the calls to Roblox that the app makes for you.",
  },
  {
    title: "Something is not working. Where do I look?",
    description: "Open the Console page for the step-by-step launch log, or press Check what's wrong on the red bar.",
  },
  {
    title: "How do I change how the app looks?",
    description: "Open the Theme page: ready-made looks, accent colour, fonts, animations and effects.",
  },
];

export function FaqDialog({ open, onClose, onReplayWalkthrough }: { open: boolean; onClose: () => void; onReplayWalkthrough: () => void }) {
  const t = useTr();
  useEscapeStack(open, onClose);
  if (!open) return null;
  return (
    <Dialog
      title={t("Help and FAQ")}
      icon={<CircleHelp size={16} aria-hidden="true" />}
      size="md"
      onClose={onClose}
      testId="faq-dialog"
      footerStart={
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            onClose();
            onReplayWalkthrough();
          }}
        >
          <PlayCircle size={14} aria-hidden="true" />
          {t("Replay the walkthrough")}
        </Button>
      }
    >
      <dl className="flex flex-col gap-3">
        {FAQ.map((item) => (
          <div key={item.title}>
            <dt className="text-[13px] font-semibold">{t(item.title)}</dt>
            <dd className="mt-0.5 text-[12.5px] theme-muted">{t(item.description)}</dd>
          </div>
        ))}
      </dl>
    </Dialog>
  );
}
