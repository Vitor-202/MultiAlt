import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

// O painel de criação (PRO) tem testes próprios: aqui só importa que o diálogo o mostra
// e o que ele faz com o pedido de abrir as Settings.
vi.mock("../signup/SignupPanel", () => ({
  SignupPanel: ({
    onOpenLoginSettings,
    onRunningChange,
  }: {
    onOpenLoginSettings: () => void;
    onRunningChange: (running: boolean) => void;
  }) => (
    <div data-testid="signup-panel">
      <button type="button" onClick={onOpenLoginSettings}>
        open login settings
      </button>
      <button type="button" onClick={() => onRunningChange(true)}>
        start running
      </button>
    </div>
  ),
}));

import { GeneratorDialog } from "./GeneratorDialog";
import { setStore } from "../../test-utils/renderWithStore";
import { resetTauriMocks } from "../../test-utils/tauriMocks";

function renderDialog(open = true) {
  const store = setStore({});
  const onClose = vi.fn();
  const utils = render(<GeneratorDialog open={open} onClose={onClose} />);
  return { store, onClose, ...utils };
}

beforeEach(() => resetTauriMocks());
afterEach(cleanup);

describe("GeneratorDialog (New Accounts)", () => {
  it("renders nothing while closed", () => {
    const { container } = renderDialog(false);
    expect(container).toBeEmptyDOMElement();
  });

  it("closes from the X button and from a click on the backdrop, not from a click inside", async () => {
    const { onClose } = renderDialog();
    await userEvent.click(screen.getByText("New Accounts"));
    expect(onClose).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    // O fundo é a camada montada no <body> (ModalPortal), não filha do container do teste.
    await userEvent.click(document.querySelector(".modal-layer") as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});
