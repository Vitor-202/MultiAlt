import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
// A build grátis: conferir as sessões sozinho (session_watch) é grátis desde 03/12/2026.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));

import { AccountsTab } from "./AccountsTab";
import { useSettings } from "../../hooks/useSettings";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";

function Harness() {
  const s = useSettings();
  useEffect(() => {
    void s.load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (!s.loaded) return <div>Loading settings...</div>;
  return <AccountsTab s={s} />;
}

beforeEach(() => {
  resetTauriMocks();
  setInvokeHandler((cmd) => (cmd === "get_all_settings" ? { General: {} } : undefined));
});
afterEach(() => cleanup());

describe("Settings › Accounts in the free build", () => {
  // Dono, 03/12/2026: "pode deixar isso no gratuito tbm".
  it("has the automatic session check working, on by default, with its interval and no PRO lock", async () => {
    render(<Harness />);
    const toggle = await screen.findByRole("switch", { name: "Check sessions on their own" });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(toggle).not.toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("textbox", { name: "Session check interval" })).toHaveValue("10080");
    expect(screen.queryByTestId("pro-locked-setting-session_watch")).toBeNull();
    expect(document.querySelector('[data-pro-locked="session_watch"]')).toBeNull();
    expect(screen.getByRole("switch", { name: "Show Presence" })).toBeInTheDocument();
  });
});

/**
 * Seção "Automatic checks" (lote RAM+, onda 6; regra 1 do lote, decisão D1):
 * uma linha por checagem, liga/desliga + intervalo, cada uma dizendo o que lê
 * e que nunca desloga nem atrasa launch. Só a de sessão nasce ligada.
 */
describe("Settings › Accounts › Automatic checks", () => {
  const ROWS = [
    { name: "Check sessions on their own", interval: "Session check interval", reads: /still signed in/ },
    { name: "Check pending terms on their own", interval: "Terms check interval", reads: /terms to accept/ },
    { name: "Scan accounts on a schedule", interval: "Account scan interval", reads: /session and ban status/ },
  ];

  it("groups the three checks under one section, only the session check on by default", async () => {
    render(<Harness />);
    const section = await screen.findByRole("region", { name: "Automatic checks" });
    for (const row of ROWS) {
      const toggle = within(section).getByRole("switch", { name: row.name });
      expect(toggle).toHaveAttribute("aria-checked", row.name === "Check sessions on their own" ? "true" : "false");
      expect(within(section).getByRole("textbox", { name: row.interval })).toBeInTheDocument();
    }
    expect(within(section).getByRole("textbox", { name: "Terms check interval" })).toHaveValue("360");
    expect(within(section).getByRole("textbox", { name: "Account scan interval" })).toHaveValue("1440");
  });

  it("each row says what it reads, and the same sentence that it never signs out nor delays a launch", async () => {
    render(<Harness />);
    const section = await screen.findByRole("region", { name: "Automatic checks" });
    for (const row of ROWS) {
      const toggle = within(section).getByRole("switch", { name: row.name });
      const text = toggle.closest("[data-auto-check]")?.textContent ?? "";
      expect(text).toMatch(row.reads);
      expect(text).toContain("Read-only: never signs an account out and never delays a launch.");
    }
  });

  it("turning a new check on saves true, and its interval stays within 60 to 10080 minutes", async () => {
    render(<Harness />);
    const terms = await screen.findByRole("switch", { name: "Check pending terms on their own" });
    await userEvent.click(terms);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "General", key: "AutoTermsCheck", value: "true" })
    );
    await userEvent.click(screen.getByRole("switch", { name: "Scan accounts on a schedule" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", { section: "General", key: "AutoAccountScan", value: "true" })
    );
    const scan = screen.getByRole("textbox", { name: "Account scan interval" });
    await userEvent.clear(scan);
    await userEvent.type(scan, "5{Enter}");
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_setting", {
        section: "General",
        key: "AutoAccountScanMinutes",
        value: "60",
      })
    );
  });
});
