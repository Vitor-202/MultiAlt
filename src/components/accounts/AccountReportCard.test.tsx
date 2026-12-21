import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());

import { AccountReportCard } from "./AccountReportCard";
import { makeAccount, setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeHandler } from "../../test-utils/tauriMocks";
import { promptAnswers, resetPromptMocks } from "../../test-utils/promptMocks";
import type { AccountReport } from "../../utils/accountReport";

const A = makeAccount({ UserID: 7, Username: "ann", Valid: true });

function report(overrides: Partial<AccountReport> = {}): AccountReport {
  return {
    userId: 7,
    checkedAt: new Date(Date.now() - 3 * 60_000).toISOString(),
    session: { value: "valid", error: null },
    moderation: { value: { state: "clean", until: null, note: null, punishment: null }, error: null },
    standing: { value: { status: "all_good", description: null }, error: null },
    terms: { value: { pending: [] }, error: null },
    humanCheckAt: null,
    email: { value: { present: true, verified: true }, error: null },
    phone: { value: null, error: "status 500" },
    twoStep: { value: { enabled: true, methods: ["Authenticator"] }, error: null },
    premium: { value: false, error: null },
    created: { value: "2024-01-01T00:00:00Z", error: null },
    ...overrides,
  };
}

function backend(cached: AccountReport | null, fresh: AccountReport | (() => never) = report()) {
  setInvokeHandler((cmd) => {
    if (cmd === "get_account_report") return cached;
    if (cmd === "check_account_report") return typeof fresh === "function" ? fresh() : fresh;
    return undefined;
  });
}

function commands(): string[] {
  return invokeMock.mock.calls.map((c) => c[0] as string);
}

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
});
afterEach(cleanup);

describe("AccountReportCard", () => {
  it("shows the cached report with its time and never calls Roblox again on open", async () => {
    backend(report());
    setStore({ accounts: [A] });
    render(<AccountReportCard account={A} />);

    expect(await screen.findByTestId("account-report-verdict")).toHaveTextContent("All good");
    expect(screen.getByTestId("account-report-verdict")).toHaveTextContent("Checked 3 min ago");
    expect(commands()).not.toContain("check_account_report");
    expect(screen.getByRole("button", { name: "Check again" })).toBeInTheDocument();
  });

  it("never calls Roblox on open when the account was never checked: it waits for the button", async () => {
    backend(null);
    setStore({ accounts: [A] });
    render(<AccountReportCard account={A} />);

    await waitFor(() => expect(commands()).toContain("get_account_report"));
    expect(await screen.findByText("Not checked yet")).toBeInTheDocument();
    // Dá tempo a um efeito atrasado aparecer antes de afirmar que nada saiu.
    await new Promise((r) => setTimeout(r, 30));
    expect(commands()).not.toContain("check_account_report");

    await userEvent.click(screen.getByRole("button", { name: "Check account" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("check_account_report", { userId: 7, fresh: true }));
    expect(await screen.findByTestId("account-report-verdict")).toHaveTextContent("All good");
    expect(commands().filter((c) => c === "check_account_report")).toHaveLength(1);
  });

  it("the button checks again from scratch", async () => {
    backend(report());
    setStore({ accounts: [A] });
    render(<AccountReportCard account={A} />);
    await userEvent.click(await screen.findByRole("button", { name: "Check again" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("check_account_report", { userId: 7, fresh: true }));
  });

  it("a failed line says it couldn't check and the others still show", async () => {
    backend(report());
    setStore({ accounts: [A] });
    render(<AccountReportCard account={A} />);

    expect(await screen.findByTestId("account-report-phone")).toHaveTextContent("Couldn't check: status 500");
    expect(screen.getByTestId("account-report-email")).toHaveTextContent("Verified");
    expect(screen.getByTestId("account-report-twoStep")).toHaveTextContent("On (Authenticator)");
    expect(screen.getByTestId("account-report-session")).toHaveTextContent("Signed in");
  });

  it("a locked account is blocked, with the way out to the browser", async () => {
    const store = setStore({ accounts: [A] });
    backend(report({ moderation: { value: { state: "locked", until: null, note: null, punishment: null }, error: null } }));
    render(<AccountReportCard account={A} />);

    expect(await screen.findByTestId("account-report-verdict")).toHaveTextContent("Blocked");
    const row = screen.getByTestId("account-report-moderation");
    expect(row).toHaveTextContent("Locked — confirm you're human on roblox.com");
    await userEvent.click(within(row).getByRole("button", { name: "Open in browser" }));
    expect(store.openAccountBrowser).toHaveBeenCalledWith(7);
  });

  it("pending terms need attention and are accepted only after the confirmation", async () => {
    const store = setStore({ accounts: [A] });
    backend(report({ terms: { value: { pending: [{ id: "a-1", title: "Terms of Use" }] }, error: null } }));
    render(<AccountReportCard account={A} />);

    expect(await screen.findByTestId("account-report-verdict")).toHaveTextContent("Needs attention");
    const row = screen.getByTestId("account-report-terms");
    promptAnswers.confirm = false;
    await userEvent.click(within(row).getByRole("button", { name: "Accept terms" }));
    expect(store.acceptTerms).not.toHaveBeenCalled();
    promptAnswers.confirm = true;
    await userEvent.click(within(row).getByRole("button", { name: "Accept terms" }));
    await waitFor(() => expect(store.acceptTerms).toHaveBeenCalledWith(7));
  });

  it("a dead session offers to sign in again and refreshes the account list", async () => {
    const store = setStore({ accounts: [A] });
    backend(null, report({ session: { value: "invalid", error: null } }));
    render(<AccountReportCard account={A} />);
    await userEvent.click(await screen.findByRole("button", { name: "Check account" }));

    const row = await screen.findByTestId("account-report-session");
    expect(screen.getByTestId("account-report-verdict")).toHaveTextContent("Blocked");
    await waitFor(() => expect(store.loadAccounts).toHaveBeenCalled());
    promptAnswers.confirm = true;
    await userEvent.click(within(row).getByRole("button", { name: "Sign in again" }));
    await waitFor(() => expect(store.reloginAccounts).toHaveBeenCalledWith([7]));
  });

  it("a panel that remounts mid-check joins the running check instead of starting another", async () => {
    let finish: (r: AccountReport) => void = () => {};
    setInvokeHandler((cmd) => {
      if (cmd === "get_account_report") return null;
      if (cmd === "check_account_report") return new Promise<AccountReport>((resolve) => (finish = resolve));
      return undefined;
    });
    setStore({ accounts: [A] });
    const first = render(<AccountReportCard account={A} />);
    await userEvent.click(await screen.findByRole("button", { name: "Check account" }));
    await waitFor(() => expect(commands()).toContain("check_account_report"));
    first.unmount();
    render(<AccountReportCard account={A} />);
    await waitFor(() => expect(commands().filter((c) => c === "get_account_report")).toHaveLength(2));
    finish(report());

    expect(await screen.findByTestId("account-report-verdict")).toHaveTextContent("All good");
    expect(commands().filter((c) => c === "check_account_report")).toHaveLength(1);
  });

  it("says why when the whole check failed, instead of a good account", async () => {
    setStore({ accounts: [A] });
    backend(null, () => {
      throw "This account is already being checked.";
    });
    render(<AccountReportCard account={A} />);
    await userEvent.click(await screen.findByRole("button", { name: "Check account" }));

    expect(await screen.findByTestId("account-report-error")).toHaveTextContent("This account is already being checked.");
    expect(screen.queryByTestId("account-report-verdict")).toBeNull();
  });
});
