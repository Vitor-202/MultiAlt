import { useState } from "react";
import { X } from "lucide-react";
import { useStore as useAppStore } from "../../store";
import { ProBadge } from "../../upgrade/ProBadge";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { useModalClose } from "../../hooks/useModalClose.ts";
import { useBackdropClose } from "../../hooks/useBackdropClose";
import { useTr as useText } from "../../i18n/text.ts";
import { Button } from "../ui/Button";
import { UnsavedAccountsNotice } from "../layout/UnsavedAccountsNotice";
import { ModalPortal } from "../ui/ModalPortal";

export function GeneratorDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const t = useText();
  const store = useAppStore();
  const modal = useModalClose(open, onClose);
  const { visible, closing, handleClose } = modal;
  const backdropClose = useBackdropClose(handleClose);

  // O selo do cabeçalho acompanha a criação de contas no navegador (o painel avisa).
  const [signupActive, setSignupActive] = useState(false);

  if (!visible) return null;

  const openLoginSettings = () => {
    handleClose();
    store.openSettingsSection("accounts");
  };

  return (
    <ModalPortal>
      <div
        className={`modal-layer z-[70] bg-black/60 backdrop-blur-sm ${closing ? "animate-fade-out" : "animate-fade-in"}`}
        {...backdropClose}
      >
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby="generator-dialog-title"
          className={`theme-modal-scope theme-panel flex w-[900px] max-w-[calc(100vw-24px)] h-[640px] max-h-[var(--modal-max-h)] flex-col overflow-hidden ${
            closing ? "animate-scale-out" : "animate-scale-in"
          }`}
          onClick={(event) => event.stopPropagation()}
        >
          <header className="flex shrink-0 items-center justify-between gap-3 border-b border-[var(--hairline)] px-5 py-3">
            <h2 id="generator-dialog-title" className="flex items-center gap-2 text-[15px] font-semibold">
              {t("New Accounts")}
              <ProBadge feature="account_creator" />
            </h2>
            <div className="flex items-center gap-2">
              {signupActive ? (
                <span className="animate-pulse rounded-full bg-emerald-500/15 px-2 py-0.5 text-[11px] font-bold tracking-wider text-emerald-400">
                  {t("RUNNING")}
                </span>
              ) : (
                <span className="rounded-full bg-[var(--hairline)] px-2 py-0.5 text-[11px] font-bold tracking-wider text-[var(--ink-muted)]">
                  {t("IDLE")}
                </span>
              )}
              <Button variant="ghost" size="sm" iconOnly aria-label={t("Close")} onClick={handleClose}>
                <X size={15} aria-hidden="true" />
              </Button>
            </div>
          </header>

          {/* F-08: conta criada e não guardada. O diálogo cobre o aviso do alto do app. */}
          <div className="shrink-0">
            <UnsavedAccountsNotice />
          </div>

          <div className="min-h-0 flex-1 overflow-y-auto">
            <SignupArea onOpenLoginSettings={openLoginSettings} onRunningChange={setSignupActive} />
          </div>
        </div>
      </div>
    </ModalPortal>
  );
}

/** The PRO panel, or in the free build a locked button. */
function SignupArea({}: {
  onOpenLoginSettings: () => void;
  onRunningChange: (running: boolean) => void;
}) {
  const t = useText();
  {
    return (
      <div className="flex h-full items-center justify-center p-8">
        <Button variant="tinted" onClick={() => openUpgradeDialog("account_creator")}>
          {t("Fill sign-up form")}
          <ProBadge feature="account_creator" />
        </Button>
      </div>
    );
  }
}
