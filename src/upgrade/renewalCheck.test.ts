import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invokeMock(...a) }));
const refreshLicense = vi.fn();
vi.mock("./license", () => ({ refreshLicense: () => refreshLicense() }));
const reloadLicenseStatus = vi.fn();
vi.mock("./licenseWatch", () => ({ reloadLicenseStatus: () => reloadLicenseStatus() }));

import { RENEWAL_CHECK_FALLBACK_MS, RENEWAL_MIN_AWAY_MS, cancelRenewalCheck, openRenewalPage } from "./renewalCheck";

const flush = async () => {
  await vi.advanceTimersByTimeAsync(0);
};

describe("renewal check after opening the renew page", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    invokeMock.mockReset().mockResolvedValue(undefined);
    refreshLicense.mockReset().mockResolvedValue({});
    reloadLicenseStatus.mockReset().mockResolvedValue(undefined);
  });
  afterEach(() => {
    cancelRenewalCheck();
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it("checks once when the window comes back after being away", async () => {
    await openRenewalPage("license_open_renew_page");
    expect(invokeMock).toHaveBeenCalledWith("license_open_renew_page");
    vi.advanceTimersByTime(RENEWAL_MIN_AWAY_MS + 1);
    window.dispatchEvent(new Event("focus"));
    await flush();
    expect(refreshLicense).toHaveBeenCalledTimes(1);
    expect(reloadLicenseStatus).toHaveBeenCalledTimes(1);
    // nada de repetir: outro foco e o tempo de reserva passam sem nova checagem
    window.dispatchEvent(new Event("focus"));
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS * 2);
    expect(refreshLicense).toHaveBeenCalledTimes(1);
  });

  it("ignores the focus the browser hands back right after opening", async () => {
    await openRenewalPage("license_open_store");
    window.dispatchEvent(new Event("focus"));
    await flush();
    expect(refreshLicense).not.toHaveBeenCalled();
  });

  it("checks once after a few minutes even without the focus coming back", async () => {
    await openRenewalPage("license_open_renew_page");
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS - 1);
    expect(refreshLicense).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(2);
    expect(refreshLicense).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS * 3);
    expect(refreshLicense).toHaveBeenCalledTimes(1);
  });

  it("opening the page again restarts the wait instead of stacking checks", async () => {
    await openRenewalPage("license_open_renew_page");
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS - 1000);
    await openRenewalPage("license_open_renew_page");
    await vi.advanceTimersByTimeAsync(2000); // o 1º prazo já teria vencido
    expect(refreshLicense).not.toHaveBeenCalled();
    vi.advanceTimersByTime(RENEWAL_MIN_AWAY_MS);
    window.dispatchEvent(new Event("focus"));
    await flush();
    expect(refreshLicense).toHaveBeenCalledTimes(1);
  });

  it("does not arm anything when the page could not be opened", async () => {
    invokeMock.mockRejectedValueOnce(new Error("nope"));
    await expect(openRenewalPage("license_open_renew_page")).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS * 2);
    window.dispatchEvent(new Event("focus"));
    await flush();
    expect(refreshLicense).not.toHaveBeenCalled();
  });

  it("a refused check (key still ended) still reloads the screen and stops", async () => {
    refreshLicense.mockRejectedValueOnce("license_expired");
    await openRenewalPage("license_open_renew_page");
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS + 1);
    expect(reloadLicenseStatus).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(RENEWAL_CHECK_FALLBACK_MS * 3);
    expect(refreshLicense).toHaveBeenCalledTimes(1);
  });
});
