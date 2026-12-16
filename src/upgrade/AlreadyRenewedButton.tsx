import { useEffect, useRef, useState } from "react";
import { useTr } from "../i18n/text";
import { Button, type ButtonSize, type ButtonVariant } from "../components/ui/Button";
import { activationErrorText, refreshLicense, type LicenseStatus } from "./license";
import { reloadLicenseStatus } from "./licenseWatch";

/** Pausa depois de cada clique: o servidor limita as perguntas, e a pessoa não precisa de mais de uma por vez. */
export const RENEWED_COOLDOWN_MS = 15_000;

/** O texto de cada recusa do "Já renovei" (texto em inglês = chave do i18n); `null` = a tela já muda sozinha. */
function messageFor(code: string, t: (text: string) => string): string | null {
  switch (code) {
    case "license_expired":
      return t("Your key still shows as ended. If you just renewed, wait a minute and try again.");
    case "key_blocked":
    case "update_required":
    case "version_too_old":
      return null;
    case "network":
    case "rate_limited":
    case "refund_requested":
      return t(activationErrorText(code));
    default:
      return t("Couldn't check your key. Try again in a moment.");
  }
}

/**
 * "Já renovei minha chave" (dono, 13/12/2026). Com o fim confirmado pelo servidor o app não pergunta mais
 * sozinho; quem renovou clica aqui. Um clique chama `license_refresh`: renovou, o PRO volta; não renovou, um
 * aviso claro. Sem pedir nem digitar a key. Fica parado por alguns segundos depois de cada clique.
 */
export function AlreadyRenewedButton({
  variant = "secondary",
  size = "md",
  className,
  onChecked,
}: {
  variant?: ButtonVariant;
  size?: ButtonSize;
  className?: string;
  onChecked?: (status: LicenseStatus | null) => void;
}) {
  const t = useTr();
  const [busy, setBusy] = useState(false);
  const [paused, setPaused] = useState(false);
  const [message, setMessage] = useState(null as string | null);
  const timer = useRef(null as ReturnType<typeof setTimeout> | null);

  useEffect(
    () => () => {
      if (timer.current) clearTimeout(timer.current);
    },
    [],
  );

  const check = async () => {
    if (busy || paused) return;
    setBusy(true);
    setMessage(null);
    try {
      await refreshLicense();
    } catch (e) {
      setMessage(messageFor(String(e), t));
    }
    const next = await reloadLicenseStatus();
    setBusy(false);
    setPaused(true);
    timer.current = setTimeout(() => setPaused(false), RENEWED_COOLDOWN_MS);
    onChecked?.(next);
  };

  return (
    <>
      <Button variant={variant} size={size} className={className} onClick={() => void check()} disabled={busy || paused} data-testid="already-renewed-button">
        {busy ? t("Checking your key...") : t("I've already renewed my key")}
      </Button>
      {message ? (
        <span className="dlg-note" role="status" data-testid="already-renewed-message">
          {message}
        </span>
      ) : null}
    </>
  );
}
