import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
vi.mock("../../hooks/usePrompt", async () => (await import("../../test-utils/promptMocks")).promptModuleMock());
// Uma build com `VITE_ENABLE_AVATAR_BATCH=false` (a edição única leva o lote desde a 3.3.0).
vi.mock("../../featureFlags", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../featureFlags")>()),
  ENABLE_AVATAR_BATCH: false,
}));

import { AvatarsPage } from "./AvatarsPage";
import { makeAccount, setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks, setInvokeMap } from "../../test-utils/tauriMocks";
import { resetPromptMocks } from "../../test-utils/promptMocks";
import { walkTour } from "../../test-utils/tourHelpers";

const SAVED = {
  id: "av_1",
  name: "Ninja",
  items: [{ id: 101, kind: "Asset" as const, typeId: 11, name: "Shirt", collectibleItemId: "c-101" }],
  skinColor: 1030,
};

beforeEach(() => {
  resetTauriMocks();
  resetPromptMocks();
  setInvokeMap({
    avatar_free_catalog: [],
    avatar_list_saved: [SAVED],
    batch_thumbnails: [],
  });
});

afterEach(cleanup);

function renderPage() {
  const store = setStore({ accounts: [makeAccount({ UserID: 11, Username: "alpha" })] });
  render(<AvatarsPage active onLeave={() => {}} />);
  return store;
}

describe("AvatarsPage — build sem distribuição em lote", () => {
  it("não mostra a aba Distribute nem oferece outra edição", async () => {
    renderPage();
    expect(await screen.findByRole("tab", { name: /Build/ })).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: /Distribute/ })).not.toBeInTheDocument();
    expect(screen.queryByText(/complete edition/i)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Apply avatars" })).not.toBeInTheDocument();
  });

  it("não consulta o estado do lote, que esta build não tem", async () => {
    renderPage();
    await screen.findByRole("tab", { name: /Build/ });
    expect(invokeMock.mock.calls.some(([cmd]) => cmd === "get_avatar_batch_state")).toBe(false);
  });

  it("o tutorial da página termina sem passar pela aba Distribute", async () => {
    renderPage();
    await walkTour("avatars", { invoke: invokeMock });
    expect(screen.queryByRole("tab", { name: /Distribute/ })).not.toBeInTheDocument();
  });
});
