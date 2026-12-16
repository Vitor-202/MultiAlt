import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
// A build grátis: as páginas PRO continuam na barra, com o selo.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));

import { NavSidebar } from "./NavSidebar";
import { setStore } from "../../test-utils/renderWithStore";

afterEach(cleanup);

function nav(page: string): HTMLElement {
  return document.querySelector(`[data-nav="${page}"]`) as HTMLElement;
}

describe("NavSidebar in the free build", () => {
  // Dono, 07/12/2026: o selo PRO cortava o nome ("Remote acce…"). Na barra o item fica só com o nome (o leitor de tela
  // ainda ouve que é PRO); o selo e o bloqueio continuam dentro de cada página PRO (src/upgrade/proSurfaces.test.ts).
  it("keeps Live, Remote access, Groups and Notifications visible, named in full, without the PRO badge", () => {
    setStore();
    render(<NavSidebar />);
    for (const page of ["live", "remote", "groups", "discord"]) {
      expect(within(nav(page)).queryByTestId("pro-badge")).toBeNull();
      expect(nav(page)).toHaveAccessibleName(/PRO feature/);
    }
    expect(within(nav("remote")).getByText("Remote access")).not.toHaveClass("sr-only");
    expect(screen.getByRole("button", { name: /^Live/ })).toBeInTheDocument();
  });

  it("does not badge the free pages", () => {
    setStore();
    render(<NavSidebar />);
    // Avatars é grátis desde 03/12/2026 (dono).
    for (const page of ["accounts", "session", "avatars", "settings"]) {
      expect(within(nav(page)).queryByTestId("pro-badge")).toBeNull();
    }
  });

  // Dono, 07/12/2026: o botão "Star on GitHub" juntou-se ao ícone do GitHub na barra de título
  // (titlebar/AppLinks.test.tsx). Na barra lateral da grátis fica só o cartão que pede a estrela, de vez em quando.
  it("no longer has a Star on GitHub button in the sidebar", () => {
    setStore();
    render(<NavSidebar />);
    expect(screen.queryByRole("button", { name: "Star on GitHub" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Discord" })).toBeNull();
  });
});
