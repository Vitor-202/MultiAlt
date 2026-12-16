import { invoke } from "@tauri-apps/api/core";

export interface LicenseStatus {
  proBuild: boolean;

  state: "none" | "active" | "refresh_needed" | "expired" | "update_needed" | "invalid" | "blocked";
  reason: string | null;
  plan: "week" | "month" | "lifetime" | null;

  licenseExpiresAt: number | null;
  passExpiresAt: number | null;

  checkedAt: number | null;
  refreshDue: boolean;

  appUnlocked?: boolean;

  betaTester?: boolean;

  freeMode?: boolean;

  hadKey?: boolean;

  preparing?: boolean;

  endedConfirmed?: boolean;
}

export const getLicenseStatus = () => invoke<LicenseStatus>("license_status");
export const activateLicense = (key: string) => invoke<LicenseStatus>("license_activate", { key });
export const refreshLicense = () => invoke<LicenseStatus>("license_refresh");

export function activationErrorText(code: string): string {
  switch (code) {
    case "invalid_key_format":
      return "That doesn't look like a MultiAlt key. It looks like MA-XXXX-XXXX-XXXX-XXXX.";
    case "key_refused":
    case "invalid_key":
    case "key_blocked":
    case "machine_limit":
    case "license_expired":
      return "This key can't be activated on this PC. Check it for typos. If you bought it or changed PCs, contact support on Discord.";

    case "refund_requested":
      return "This key is on hold because a refund was requested. If you withdraw the request, it works again.";
    case "key_unused_expired":
      return "This key expired without being used: it had to be activated within 14 days of the purchase.";
    case "update_required":
    case "version_too_old":
      return "Update required: this version of MultiAlt is too old. Update MultiAlt first.";
    case "rate_limited":
      return "Too many attempts. Wait a few minutes and try again.";
    case "network":
      return "Couldn't reach the license server. Check your internet connection.";
    default:
      return "Couldn't activate the key. Try again in a moment.";
  }
}

export function formatLicenseDate(secs: number, language: string): string {
  const date = new Date(secs * 1000);
  try {
    return new Intl.DateTimeFormat(language || undefined, { dateStyle: "medium" }).format(date);
  } catch {
    return date.toLocaleDateString();
  }
}

export function localDayKey(nowMs: number): string {
  const d = new Date(nowMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}
