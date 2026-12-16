import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { CalendarClock, X } from "lucide-react";
import { useTr } from "../../i18n/text";
import { formatLicenseDate, type LicenseStatus } from "../../upgrade/license";
import { currentLicenseStatus, reloadLicenseStatus, useLicenseWatch } from "../../upgrade/licenseWatch";
import { openRenewalPage } from "../../upgrade/renewalCheck";
import { loyaltyGrace } from "../../upgrade/loyaltyStreak";
import { AlreadyRenewedButton } from "../../upgrade/AlreadyRenewedButton";

/** O fim (segundos Unix) da key cujo aviso já apareceu: uma vez por key. */
export const LICENSE_ENDED_NOTICE_SEEN_KEY = "multialt.licenseEndedNoticeSeen";

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function readSeen(): string | null {
  try {
    return storage()?.getItem(LICENSE_ENDED_NOTICE_SEEN_KEY) ?? null;
  } catch {
    return null;
  }
}

export function licenseEndedAt(status: LicenseStatus | null, nowSecs: number): number | null {
  if (!status || status.proBuild !== false || status.state !== "expired" || status.plan === "lifetime") return null;
  const endedAt = status.licenseExpiresAt;
  if (endedAt === null || endedAt > nowSecs) return null;
  if (loyaltyGrace(status, nowSecs)) return null;
  return endedAt;
}

export function LicenseEndedNotice() {
  const t = useTr();
  const { i18n } = useTranslation();
  const status = useLicenseWatch();
  const [seenAtStart] = useState(readSeen);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    if (!currentLicenseStatus()) void reloadLicenseStatus();
  }, []);

  const endedAt = licenseEndedAt(status, Math.floor(Date.now() / 1000));
  const show = endedAt !== null && !dismissed && seenAtStart !== String(endedAt);

  // Apareceu: na próxima abertura, não aparece de novo.
  useEffect(() => {
    if (!show || endedAt === null) return;
    try {
      storage()?.setItem(LICENSE_ENDED_NOTICE_SEEN_KEY, String(endedAt));
    } catch {
      // Sem armazenamento: aparece de novo na próxima abertura, e só.
    }
  }, [show, endedAt]);

  if (!show || endedAt === null) return null;

  return (
    <div className="app-banner items-center" data-tone="info" data-testid="license-ended-notice" role="status">
      <CalendarClock size={14} strokeWidth={1.9} className="app-banner-icon mt-0" aria-hidden="true" />
      <span className="min-w-0 flex-1">{t("Your PRO ended on {{date}}.", { date: formatLicenseDate(endedAt, i18n.language) })}</span>
      <button
        type="button"
        className="app-banner-action"
        onClick={() => {
          void openRenewalPage("license_open_store").catch(() => undefined);
        }}
      >
        {t("Renew")}
      </button>
      <AlreadyRenewedButton variant="ghost" size="sm" />
      <button type="button" className="app-banner-dismiss" onClick={() => setDismissed(true)} aria-label={t("Dismiss")} title={t("Dismiss")}>
        <X size={14} strokeWidth={2} aria-hidden="true" />
      </button>
    </div>
  );
}
