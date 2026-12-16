import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());
/** Exe instalado: grátis por padrão; um teste liga o PRO (PRO padrão). */
const proFlag = vi.hoisted(() => ({ on: false }));
vi.mock("../../upgrade/compiledEdition", () => ({
  get PRO_COMPILED() {
    return proFlag.on;
  },
}));
// Edição padrão: o build sai com `VITE_ENABLE_NEXUS=false` e `VITE_ENABLE_WEBSERVER=false`.
vi.mock("../../featureFlags", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../featureFlags")>()),
  ENABLE_NEXUS: false,
  ENABLE_WEBSERVER: false,
}));

import { FullEditionLocked } from "./FullEditionLocked";
import { NavSidebar } from "../layout/NavSidebar";
import { TAB_ORDER } from "../settings/tabs";
import { setStore } from "../../test-utils/renderWithStore";
import { invokeMock, resetTauriMocks } from "../../test-utils/tauriMocks";

beforeEach(() => {
  proFlag.on = false;
  localStorage.clear();
  resetTauriMocks();
});
afterEach(cleanup);

/**
 * Dono, 03/12/2026: "na versão sem nexus nem aparece o botao da tela dele entao pode ter pessoas que queriam essa
 * funcionalidade mas nem sabem que existe". Na edição padrão o Nexus e o Web Server aparecem na barra, com o selo
 * da versão completa (grátis, não PRO), e a página só explica o que é e leva à troca de edição.
 */
describe("Edição padrão: Nexus e Web Server aparecem e levam à versão completa", () => {
  it("a barra lateral mostra Nexus e Web Server com o selo Full, sem o selo PRO", async () => {
    const store = setStore({});
    render(<NavSidebar />);
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    for (const [page, label] of [
      ["nexus", "Nexus"],
      ["webserver", "Web Server"],
    ] as const) {
      const button = within(nav)
        .getAllByRole("button")
        .find((b) => b.getAttribute("data-nav") === page)!;
      expect(button).toBeDefined();
      expect(within(button).getByText(label)).toBeInTheDocument();
      expect(within(button).getByTestId("full-edition-badge")).toHaveTextContent("FULL");
      expect(within(button).queryByTestId("pro-badge")).not.toBeInTheDocument();
      await userEvent.click(button);
      expect(store.setActivePage).toHaveBeenLastCalledWith(page);
    }
  });

  it("Settings lista a seção Web Server também na padrão", () => {
    expect(TAB_ORDER).toContain("webserver");
  });

  it.each([
    ["nexus", "Nexus", /Nexus\.lua/],
    ["webserver", "Web Server", /local HTTP API/],
  ] as const)("a página %s explica o que é, avisa do antivírus e só depois oferece a troca", (feature, title, what) => {
    setStore({});
    render(<FullEditionLocked feature={feature} />);
    expect(screen.getByRole("heading", { name: new RegExp(`^${title}`) })).toBeInTheDocument();
    expect(screen.getByText(what)).toBeInTheDocument();
    expect(screen.getByText("Free in the full version. To use this, switch to the full version.")).toBeInTheDocument();
    const warning = screen.getByText(/they only come in the full edition/);
    const button = screen.getByRole("button", { name: "Switch to the full version" });
    // O aviso vem antes do botão, para a pessoa decidir sabendo.
    expect(warning.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByTestId("full-edition-badge")).toBeInTheDocument();
    expect(screen.queryByTestId("pro-badge")).not.toBeInTheDocument();
    // Nada que soe como exploit (regra do dono).
    expect(document.body.textContent ?? "").not.toMatch(/executor|exploit|inject|bypass/i);
  });

  it("o botão troca para a versão completa pelo atualizador do app, sem abrir o navegador", async () => {
    const store = setStore({});
    render(<FullEditionLocked feature="nexus" />);
    await userEvent.click(screen.getByRole("button", { name: "Switch to the full version" }));
    expect(store.switchToCompleteEdition).toHaveBeenCalledTimes(1);
    expect(invokeMock.mock.calls.some(([cmd]) => /open|browser|url/i.test(String(cmd)))).toBe(false);
  });

  it("na PRO padrão a completa é a PRO completa: o botão leva a Settings › Updates › Edition", async () => {
    proFlag.on = true;
    const store = setStore({});
    render(<FullEditionLocked feature="webserver" />);
    await userEvent.click(screen.getByRole("button", { name: "Switch to the full version" }));
    expect(store.switchToCompleteEdition).not.toHaveBeenCalled();
    expect(store.setActivePage).toHaveBeenCalledWith("settings");
    expect(store.openSettingsSection).toHaveBeenCalledWith("updates");
  });

  it("a página não chama nenhum comando do Nexus nem do Web Server (eles não existem nesta edição)", () => {
    setStore({});
    render(<FullEditionLocked feature="nexus" />);
    cleanup();
    render(<FullEditionLocked feature="webserver" />);
    expect(invokeMock.mock.calls.some(([cmd]) => /nexus|web_?server/i.test(String(cmd)))).toBe(false);
  });
});
