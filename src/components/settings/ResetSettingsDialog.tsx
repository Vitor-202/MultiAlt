import { RotateCcw } from "lucide-react";
import { Dialog } from "../ui/Dialog";
import { Button } from "../ui/Button";
import { useModalClose } from "../../hooks/useModalClose.ts";
import { useTr } from "../../i18n/text.ts";

/**
 * Confirmação do "Reset to default" da página Settings. Diz em palavras simples
 * o que volta ao padrão e o que fica — a lista exata de chaves mora em
 * `src-tauri/src/data/settings/reset_keys.json` (docs/features/settings.md).
 */
export const RESET_GOES_BACK = [
  "Every option in Launch, Keep in game, Accounts, App, Developer, Watcher, Isolation, Versions and Optimization",
  "Name hiding in Privacy & security and the update check in Updates",
  "The web server port and permissions",
] as const;

export const RESET_KEPT = [
  "Language",
  "App lock, password and encryption",
  "Update channel and edition",
  "Web server password and other keys you typed",
  "Accounts, groups, favorites, presets, scripts, themes, Discord alerts and every other page",
] as const;

export function ResetSettingsDialog({
  open,
  busy,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const t = useTr();
  const { visible, closing, handleClose } = useModalClose(open, onCancel);
  if (!visible) return null;

  return (
    <Dialog
      size="md"
      layer="prompt"
      role="alertdialog"
      icon={<RotateCcw size={16} strokeWidth={2.2} />}
      title={t("Reset settings to default?")}
      describedBy="reset-settings-summary"
      closing={closing}
      onClose={busy ? undefined : handleClose}
      testId="reset-settings-dialog"
      footer={
        <>
          <Button variant="ghost" onClick={handleClose} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button variant="danger" onClick={onConfirm} disabled={busy}>
            {t("Reset to default")}
          </Button>
        </>
      }
    >
      <p id="reset-settings-summary" className="prm-message">
        {t("The options on this page go back to how they were when the app was installed.")}
      </p>
      <h3 className="mt-3.5 text-[12px] font-semibold text-[var(--ink-muted)]">{t("Goes back to default")}</h3>
      <ul className="mt-1 list-disc ps-5 text-[12.5px] leading-[1.5] text-[var(--ink)]">
        {RESET_GOES_BACK.map((line) => (
          <li key={line}>{t(line)}</li>
        ))}
      </ul>
      <h3 className="mt-3 text-[12px] font-semibold text-[var(--ink-muted)]">{t("Kept as it is")}</h3>
      <ul className="mt-1 list-disc ps-5 text-[12.5px] leading-[1.5] text-[var(--ink)]">
        {RESET_KEPT.map((line) => (
          <li key={line}>{t(line)}</li>
        ))}
        {<li>{t("PRO options")}</li>}
      </ul>
      <p className="prm-note">
        {t("A copy of your settings is saved first, so you can undo it right after. Open Roblox windows are not touched.")}
      </p>
    </Dialog>
  );
}
