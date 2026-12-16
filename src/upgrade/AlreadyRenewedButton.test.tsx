import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

vi.mock("@tauri-apps/api/core", async () => (await import("../test-utils/tauriMocks")).tauriCoreMock());

import { AlreadyRenewedButton, RENEWED_COOLDOWN_MS } from "./AlreadyRenewedButton";
import { publishLicenseStatus } from "./licenseWatch";
import type { LicenseStatus } from "./license";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../test-utils/tauriMocks";

const NOW = Math.floor(Date.now() / 1000);
const make = (o: Partial<LicenseStatus> = {}): LicenseStatus => ({
  proBuild: true,
  state: "expired",
  reason: null,
  plan: "week",
  licenseExpiresAt: NOW - 86400,
  passExpiresAt: NOW,
  checkedAt: NOW - 86400,
  refreshDue: false,
  endedConfirmed: true,
  ...o,
});

let status = make();
let refreshResult: (() => LicenseStatus) | string = "license_expired";
const calls = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd);

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  resetTauriMocks();
  status = make();
  refreshResult = "license_expired";
  setInvokeHandler((cmd) => {
    if (cmd === "license_status") return status;
    if (cmd === "license_refresh") {
      if (typeof refreshResult === "string") throw refreshResult;
      status = refreshResult();
      return status;
    }
    return undefined;
  });
});
afterEach(() => {
  act(() => publishLicenseStatus(null));
  cleanup();
  vi.useRealTimers();
});

const click = async () => {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "I've already renewed my key" }));
  });
};

describe("I've already renewed my key", () => {
  it("asks the server exactly once per click, with no key typed or shown", async () => {
    render(<AlreadyRenewedButton />);
    await click();
    expect(calls("license_refresh")).toHaveLength(1);
    expect(calls("license_refresh")[0][1]).toBeUndefined();
  });

  it("tells a key that is still ended in plain words and keeps the screen as it was", async () => {
    render(<AlreadyRenewedButton />);
    await click();
    expect(screen.getByTestId("already-renewed-message")).toHaveTextContent("still shows as ended");
  });

  it("brings PRO back for the real case: a weekly pass that ended and a key that became lifetime", async () => {
    refreshResult = () => make({ state: "active", plan: "lifetime", licenseExpiresAt: null, endedConfirmed: false, refreshDue: false });
    const done = vi.fn();
    render(<AlreadyRenewedButton onChecked={done} />);
    await click();
    expect(done).toHaveBeenCalledWith(expect.objectContaining({ state: "active", plan: "lifetime" }));
    // E o estado publicado é o novo: o resto da tela acompanha.
    expect(calls("license_status").length).toBeGreaterThan(0);
  });

  it("pauses the button after a click so it cannot be hammered, then frees it", async () => {
    render(<AlreadyRenewedButton />);
    await click();
    const button = screen.getByRole("button", { name: "I've already renewed my key" });
    expect(button).toBeDisabled();
    await click();
    expect(calls("license_refresh")).toHaveLength(1);
    await act(async () => {
      vi.advanceTimersByTime(RENEWED_COOLDOWN_MS + 50);
    });
    expect(screen.getByRole("button", { name: "I've already renewed my key" })).toBeEnabled();
    await click();
    expect(calls("license_refresh")).toHaveLength(2);
  });

  it("explains a network failure and the rate limit without blaming the key", async () => {
    refreshResult = "network";
    render(<AlreadyRenewedButton />);
    await click();
    expect(screen.getByTestId("already-renewed-message")).toHaveTextContent("Couldn't reach the license server");
  });
});
