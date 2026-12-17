import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, screen } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// A build grátis: Follow a user em lote é PRO (`batch_actions`) e o progresso
// dele no Painel de Sessão não existe. Make Friends em lote é grátis desde
// 03/12/2026 (decisão do dono): o progresso dele aparece.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));

import { SessionPanel } from "./SessionPanel";
import { makeAccount, renderWithStore } from "../../test-utils/renderWithStore";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";

const ACCOUNTS = [makeAccount({ UserID: 1, Username: "alpha" }), makeAccount({ UserID: 2, Username: "bravo" })];

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  setInvokeMap({});
});
afterEach(cleanup);

describe("Session panel in the free build — batch actions", () => {
  it("shows the Make Friends progress but no Follow progress, even with a state lying around", () => {
    renderWithStore(<SessionPanel />, {
      accounts: ACCOUNTS,
      friendLinkState: {
        active: true,
        phase: "linking",
        processed: 1,
        total: 2,
        mode: "mesh",
        mainUserId: null,
        accounts: [
          { userId: 1, state: "processing", error: null },
          { userId: 2, state: "pending", error: null },
        ],
      },
      followUserState: {
        active: true,
        processed: 1,
        total: 2,
        targetUserId: 9999,
        targetName: "starplayer",
        accounts: [{ userId: 1, state: "followed", error: null }],
      },
    });
    expect(screen.getByTestId("friend-link-panel")).toBeInTheDocument();
    expect(screen.getByTestId("friend-link-1")).toBeInTheDocument();
    expect(screen.queryByTestId("follow-user-panel")).toBeNull();
  });
});
