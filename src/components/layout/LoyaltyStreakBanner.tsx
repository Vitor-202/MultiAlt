import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { CalendarClock, X } from "lucide-react";
import { useTr } from "../../i18n/text";
import { localDayKey } from "../../upgrade/license";
import { currentLicenseStatus, reloadLicenseStatus, useLicenseWatch } from "../../upgrade/licenseWatch";
import { openRenewalPage } from "../../upgrade/renewalCheck";
import { loyaltyGrace, loyaltyGraceText } from "../../upgrade/loyaltyStreak";

/** Dia (local) em que a faixa foi dispensada: some até o dia seguinte. */
export const LOYALTY_NOTICE_DISMISSED_KEY = "multialt.loyaltyNoticeDismissedOn";

/** De quanto em quanto tempo a faixa relê o estado (local, sem rede) e o relógio. */
const TICK_MS = 60 * 1000;

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function dismissedToday(nowMs: number): boolean {
  try {
    return storage()?.getItem(LOYALTY_NOTICE_DISMISSED_KEY) === localDayKey(nowMs);
  } catch {
    return false;
  }
}

export function LoyaltyStreakBanner() {
  const t = useTr();
  const { i18n } = useTranslation();
  const status = useLicenseWatch();
  const [now, setNow] = useState(() => Date.now());
  const [dismissed, setDismissed] = useState(() => dismissedToday(Date.now()));

  useEffect(() => {
    if (!currentLicenseStatus()) void reloadLicenseStatus();
    const id = window.setInterval(() => {
      const at = Date.now();
      setNow(at);
      setDismissed(dismissedToday(at));
    }, TICK_MS);
    return () => window.clearInterval(id);
  }, []);

  const grace = loyaltyGrace(status, Math.floor(now / 1000));
  if (!grace || dismissed) return null;

  const dismiss = () => {
    try {
      storage()?.setItem(LOYALTY_NOTICE_DISMISSED_KEY, localDayKey(Date.now()));
    } catch {
      // Sem armazenamento, a faixa some só até a próxima abertura.
    }
    setDismissed(true);
  };

  return (
    <div className="app-banner items-center" data-tone="info" data-testid="loyalty-streak-notice" role="status">
      <CalendarClock size={14} strokeWidth={1.9} className="app-banner-icon mt-0" aria-hidden="true" />
      <span className="min-w-0 flex-1">{loyaltyGraceText(grace, i18n.language, t)}</span>
      <button
        type="button"
        className="app-banner-action"
        onClick={() => {
          void openRenewalPage("license_open_store").catch(() => undefined);
        }}
      >
        {t("Renew")}
      </button>
      <button type="button" className="app-banner-dismiss" onClick={dismiss} aria-label={t("Dismiss")} title={t("Dismiss")}>
        <X size={14} strokeWidth={2} aria-hidden="true" />
      </button>
    </div>
  );
}
