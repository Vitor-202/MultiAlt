import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../test-utils/tauriMocks")).tauriEventMock());

// O exe instalado é a build PRO (o resto do arquivo muda por teste).
const edition = vi.hoisted(() => ({ pro: true }));
vi.mock("../../upgrade/compiledEdition", () => ({
  get PRO_COMPILED() {
    return edition.pro;
  },
}));

import { UpdateDialog } from "./UpdateDialog";
import i18n, { DEFAULT_LANGUAGE } from "../../i18n/index";
import { setStore } from "../../test-utils/renderWithStore";
import { resetTauriMocks } from "../../test-utils/tauriMocks";

/**
 * 14/12/2026 (dono): o "What's new" da build PRO mostra as notas **completas
 * da PRO** (as do `publish:pro --notes`, com as funções PRO e o "Now also in
 * the free version"), nunca as da release pública. O corpo do manifesto PRO
 * não tem "## What's Changed" nem "## Contributors"; antes a janela tratava
 * isso como "notas incompletas", buscava a release do repositório aberto,
 * trocava o texto por ela e ainda anexava a lista de commits dele.
 */
const PRO_BODY = [
  "<!-- release-kind: mixed -->",
  "**📦 General update**",
  "",
  "### 🎁 Now also in the free version",
  "- Avatars",
  "",
  "- New: Remote access from your phone (PRO)",
].join("\n");

const PUBLIC_BODY = "## What's Changed\n- Bug fixes\n\n## Contributors\n[@luanmacea](https://github.com/luanmacea)";

const INFO = {
  version: "3.2.1",
  currentVersion: "3.2.0",
  date: "",
  body: PRO_BODY,
  releaseChannel: "stable" as const,
  featureChannel: "standard" as const,
};

/** O GitHub aberto responde com a release e os commits públicos. */
function publicGithub() {
  return vi.fn(async (url: string) => {
    if (/releases\/tags\//.test(url)) return { ok: true, json: async () => ({ body: PUBLIC_BODY }) };
    if (/\/compare\//.test(url)) {
      return { ok: true, json: async () => ({ commits: [{ sha: "abcdef1234567", commit: { message: "Bug fixes" } }] }) };
    }
    return { ok: false, json: async () => ({}) };
  });
}

describe("UpdateDialog — notas da build PRO", () => {
  beforeEach(async () => {
    await i18n.changeLanguage(DEFAULT_LANGUAGE);
    resetTauriMocks();
    localStorage.clear();
    edition.pro = true;
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("na PRO mostra só o corpo do manifesto PRO e nunca busca o GitHub aberto", async () => {
    const fetchMock = publicGithub();
    vi.stubGlobal("fetch", fetchMock);
    setStore({ updateDialogOpen: true, updateInfo: INFO });
    render(<UpdateDialog />);

    expect(await screen.findByText(/Remote access from your phone/)).toBeInTheDocument();
    expect(screen.getByText(/Now also in the free version/)).toBeInTheDocument();
    expect(screen.getByText(/Avatars/)).toBeInTheDocument();
    // Dá tempo de qualquer busca atrasada chegar e trocar o texto.
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(fetchMock).not.toHaveBeenCalled();
    expect(screen.getByText(/Remote access from your phone/)).toBeInTheDocument();
    expect(screen.queryByText(/All Commit Messages/)).toBeNull();
    expect(screen.queryByText(/Bug fixes/)).toBeNull();
  });

  it("na grátis continua completando as notas com a release pública", async () => {
    edition.pro = false;
    vi.stubGlobal("fetch", publicGithub());
    setStore({ updateDialogOpen: true, updateInfo: { ...INFO, body: "<!-- release-kind: fix -->\n**🩹 Hotfix**", featureChannel: "standard" as const } });
    render(<UpdateDialog />);
    await waitFor(() => expect(screen.getAllByText(/Bug fixes/).length).toBeGreaterThan(0));
  });

  it("a build PRO que recebe a edição grátis (sem key) lê a release pública como a grátis", async () => {
    const fetchMock = publicGithub();
    vi.stubGlobal("fetch", fetchMock);
    setStore({
      updateDialogOpen: true,
      updateInfo: { ...INFO, body: "<!-- release-kind: fix -->\n**🩹 Hotfix**", featureChannel: "nexus-ws" as const, toFreeEdition: true },
    });
    render(<UpdateDialog />);
    await waitFor(() => expect(screen.getAllByText(/Bug fixes/).length).toBeGreaterThan(0));
    expect(fetchMock).toHaveBeenCalled();
  });
});
