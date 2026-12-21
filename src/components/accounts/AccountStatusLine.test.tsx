import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());

import { IdleStatusCell } from "./AccountStatusLine";
import { makeAccount, setStore } from "../../test-utils/renderWithStore";
import type { AccountStatus } from "../../utils/accountStatus";

afterEach(cleanup);

const idle = (kind: AccountStatus["kind"], tone: AccountStatus["tone"]): AccountStatus => ({
  kind,
  tone,
  placeId: null,
  sinceMs: null,
  live: false,
});

// 21/12/2026: a presença não vem mais do Roblox. Conta sem cliente neste PC não
// se sabe: a célula fica neutra, sem a palavra "Offline" nem o ponto de estado.
describe("IdleStatusCell", () => {
  it("shows a neutral dash, no Offline word and no status dot, for an account with no client here", () => {
    setStore({});
    const { container } = render(<IdleStatusCell account={makeAccount({ UserID: 1 })} status={idle("offline", "none")} />);
    expect(screen.queryByText("Offline")).not.toBeInTheDocument();
    expect(container.querySelector(".acct-status-dot")).toBeNull();
    expect(container).toHaveTextContent("—");
  });

  it("keeps the word and dot for what the app does know (a dead session)", () => {
    setStore({});
    const { container } = render(
      <IdleStatusCell account={makeAccount({ UserID: 1, HasCookie: true, Valid: false })} status={idle("invalid", "invalid")} />
    );
    expect(screen.getByText("Invalid session")).toBeInTheDocument();
    expect(container.querySelector(".acct-status-dot")).not.toBeNull();
  });
});
