/**
 * B12 contract: the update window (`UpdateDialog`) as the person and the
 * backend see it — release notes from GitHub, the download/install phases, the
 * skip/remind buttons and the edition switch that installs by itself
 * (docs/gpl-rewrite/specs/B12-updater.md, §7). Must keep passing after the
 * rewrite. The older `UpdateDialog.test.tsx` stays too.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

// Estes testes são da janela da build GRÁTIS: as notas se completam com a release
// pública do GitHub. Na build PRO o corpo do manifesto é o texto final
// (UpdateDialog.proNotes.test.tsx). O Vitest compila como PRO por padrão.
vi.mock("../../../upgrade/compiledEdition", () => ({ PRO_COMPILED: false }));

import { INSTALL_HANDOFF_DELAY_MS, UpdateDialog, notesForUpdateDialog } from "../../dialogs/UpdateDialog";
import { notesForUpdateDialog as sharedNotes } from "../../../releaseNotes";
import i18n, { DEFAULT_LANGUAGE } from "../../../i18n/index";
import { setStore } from "../../../test-utils/renderWithStore";
import { emitTauriEvent, invokeMock, listenMock, resetTauriMocks, setInvokeMap } from "../../../test-utils/tauriMocks";
import { UPDATE_HANDOFF_KEY } from "../../../updateHandoff";
import { REPO_API_URL, REPO_URL } from "../../../repo";

type Info = {
  version: string; currentVersion: string;
  date: string; body: string;
  releaseChannel: "stable" | "beta";
  featureChannel: "nexus-ws" | "standard";
  autoInstall?: boolean;
};

const INFO: Info = {
  version: "0.1.7",
  currentVersion: "0.1.6",
  date: "", body: "",
  releaseChannel: "beta", featureChannel: "standard",
};

type FetchReply = { ok: boolean; body?: unknown } | Error;
let replies: { release: FetchReply; compare: FetchReply };
const fetchMock = vi.fn(async (url: string, _init?: RequestInit) => {
  const reply = /\/releases\/tags\//.test(url) ? replies.release : /\/compare\//.test(url) ? replies.compare : { ok: false };
  if (reply instanceof Error) throw reply;
  return { ok: reply.ok, json: async () => reply.body ?? {} } as Response;
});

function fetchedUrls(): string[] {
  return fetchMock.mock.calls.map((c) => String(c[0]));
}

function calls(cmd: string) {
  return invokeMock.mock.calls.filter((c) => c[0] === cmd);
}

function deferred() {
  let resolve!: () => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function open(info: Partial<Info> = {}) {
  const store = setStore({ updateDialogOpen: true, updateInfo: { ...INFO, ...info }, setUpdateDialogOpen: vi.fn() });
  return { store, view: render(<UpdateDialog />) };
}

function notesBox(): HTMLElement {
  return screen.getByText("Release Notes").nextElementSibling as HTMLElement;
}

beforeEach(async () => {
  await i18n.changeLanguage(DEFAULT_LANGUAGE);
  resetTauriMocks();
  localStorage.clear();
  fetchMock.mockClear();
  replies = { release: { ok: false }, compare: { ok: false } };
  vi.stubGlobal("fetch", fetchMock);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("UpdateDialog — surface", () => {
  it("re-exports the shared notesForUpdateDialog and keeps the 1.5 s install hand-off", () => {
    expect(notesForUpdateDialog).toBe(sharedNotes);
    expect(INSTALL_HANDOFF_DELAY_MS).toBe(1500);
  });

  it("renders nothing while closed or without update info", () => {
    setStore({ updateDialogOpen: false, updateInfo: INFO });
    const a = render(<UpdateDialog />);
    expect(a.container).toBeEmptyDOMElement();
    a.unmount();
    setStore({ updateDialogOpen: true, updateInfo: null });
    const b = render(<UpdateDialog />);
    expect(b.container).toBeEmptyDOMElement();
  });

  it("shows the title, the new version and the three actions of an ordinary update", () => {
    open();
    expect(screen.getByRole("dialog")).toHaveAccessibleName("Update Available");
    expect(screen.getByText("v0.1.7")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Skip this version" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Ask me later" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Download Update" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(screen.getByText("Release Notes")).toBeInTheDocument();
  });

  it("names the edition switches", () => {
    setInvokeMap({ download_selected_update: () => new Promise(() => {}) });
    const a = open({ version: "0.1.6", featureChannel: "nexus-ws", autoInstall: true });
    expect(screen.getByRole("dialog")).toHaveAccessibleName("Getting the complete edition");
    a.view.unmount();
    open({ version: "0.1.6", featureChannel: "standard", autoInstall: true });
    expect(screen.getByRole("dialog")).toHaveAccessibleName("Switching to the standard edition");
  });

  it("speaks Portuguese", async () => {
    await i18n.changeLanguage("pt");
    open();
    expect(screen.getByRole("dialog")).toHaveAccessibleName("Atualização disponível");
    expect(screen.getByRole("button", { name: "Pular esta versão" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Lembrar depois" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Baixar atualização" })).toBeInTheDocument();
    expect(screen.getByText("Não foi possível carregar as notas da versão")).toBeInTheDocument();
  });
});

describe("UpdateDialog — release notes from GitHub", () => {
  it("asks GitHub for the release by tag and the commits between the two versions", async () => {
    open({ version: " 0.1.7 ", currentVersion: "v0.1.6" });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    expect(fetchedUrls()).toEqual([
      `${REPO_API_URL}/releases/tags/v0.1.7`,
      `${REPO_API_URL}/compare/${encodeURIComponent("v0.1.6")}...${encodeURIComponent("v0.1.7")}`,
    ]);
    expect(REPO_API_URL).toBe("https://api.github.com/repos/luanmacea/MultiAlt");
    for (const call of fetchMock.mock.calls) {
      const init = call[1] as RequestInit;
      expect(init.headers).toEqual({ Accept: "application/vnd.github+json" });
      expect(init.signal).toBeInstanceOf(AbortSignal);
    }
  });

  it("skips the release lookup when the manifest notes already have What's Changed and Contributors", async () => {
    open({ body: "## What's Changed\n- New menu\n\n## Contributors\n[@a](https://github.com/a)" });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));
    expect(fetchedUrls()[0]).toMatch(/\/compare\//);
  });

  it("skips the commit lookup when the notes already list the commits, or the versions are the same", async () => {
    const a = open({ body: "## All Commit Messages\n- x" });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));
    expect(fetchedUrls()[0]).toMatch(/\/releases\/tags\/v0\.1\.7$/);
    a.view.unmount();
    fetchMock.mockClear();
    open({ version: "0.1.6", currentVersion: "0.1.6" });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));
    expect(fetchedUrls()[0]).toMatch(/\/releases\/tags\/v0\.1\.6$/);
  });

  it("shows the manifest notes (without the Download section) until GitHub answers", () => {
    open({ body: "## Download\n### [⬇ Download](https://example.test/x.msi)\n\n## What's Changed\n- New menu on the left" });
    expect(screen.getByText("New menu on the left").tagName).toBe("LI");
    expect(screen.queryByText(/⬇ Download/)).toBeNull();
  });

  it("uses the final release text from GitHub when it has one", async () => {
    replies.release = {
      ok: true,
      body: { body: "## Download\n### [⬇ Download](https://example.test/x.msi)\n\n## What's Changed\n- From GitHub" },
    };
    open({ body: "Channel: Beta" });
    expect(await screen.findByText("From GitHub")).toBeInTheDocument();
    expect(screen.queryByText(/Channel:/)).toBeNull();
    expect(screen.queryByText(/⬇ Download/)).toBeNull();
  });

  it("keeps the manifest notes when GitHub fails, answers an error, or has an empty text", async () => {
    for (const release of [new Error("offline"), { ok: false }, { ok: true, body: { body: "   " } }, { ok: true, body: {} }] as FetchReply[]) {
      replies.release = release;
      replies.compare = { ok: false };
      fetchMock.mockClear();
      const { view } = open({ body: "## What's Changed\n- From the manifest" });
      await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
      await act(async () => {});
      expect(screen.getByText("From the manifest")).toBeInTheDocument();
      view.unmount();
    }
  });

  it("appends the commit list, first line only, linked to each commit", async () => {
    replies.compare = {
      ok: true,
      body: {
        commits: [
          { sha: "abc1234def5678900000", commit: { message: "Bug fixes\n\nlong body" } },
          { sha: "", commit: { message: "no sha is skipped" } },
          { sha: "fff0000aaa", commit: { message: "   " } },
          { sha: "1234567890abcdef", commit: { message: "Design improvements\r\nmore" } },
        ],
      },
    };
    open({ body: "## What's Changed\n- Item" });
    expect(await screen.findByText("All Commit Messages")).toBeInTheDocument();
    const box = notesBox();
    expect(Array.from(box.querySelectorAll("p")).some((p) => p.textContent === "Range: v0.1.6...v0.1.7")).toBe(true);
    expect(within(box).getByRole("link", { name: "abc1234" })).toHaveAttribute("href", `${REPO_URL}/commit/abc1234def5678900000`);
    expect(within(box).getByRole("link", { name: "1234567" })).toHaveAttribute("href", `${REPO_URL}/commit/1234567890abcdef`);
    expect(within(box).queryByText(/no sha is skipped|long body|more/)).toBeNull();
    const items = within(box).getAllByRole("listitem").map((li) => li.textContent);
    expect(items).toEqual(["Item", "Bug fixes (abc1234)", "Design improvements (1234567)"]);
  });

  it("an empty commit list adds nothing", async () => {
    replies.compare = { ok: true, body: { commits: [] } };
    open({ body: "## What's Changed\n- Item" });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    await act(async () => {});
    expect(screen.queryByText("All Commit Messages")).toBeNull();
  });

  it("the commit list alone is shown when there are no notes at all", async () => {
    replies.compare = { ok: true, body: { commits: [{ sha: "abc1234ffff", commit: { message: "Only commit" } }] } };
    open({ body: "" });
    expect(screen.getByText("Could not get the release notes")).toBeInTheDocument();
    expect(await screen.findByText("All Commit Messages")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "abc1234" })).toBeInTheDocument();
  });

  it("stops listening to GitHub once the window closes", async () => {
    let resolveRelease!: (v: Response) => void;
    fetchMock.mockImplementationOnce(
      (_url: string, init?: RequestInit) =>
        new Promise<Response>((resolve) => {
          resolveRelease = resolve;
          expect(init?.signal).toBeDefined();
        })
    );
    const { view } = open({ body: "## What's Changed\n- Manifest" });
    const signal = (fetchMock.mock.calls[0][1] as RequestInit).signal as AbortSignal;
    setStore({ updateDialogOpen: false, updateInfo: INFO });
    view.rerender(<UpdateDialog />);
    expect(signal.aborted).toBe(true);
    resolveRelease({ ok: true, json: async () => ({ body: "- Late text" }) } as Response);
  });
});

describe("UpdateDialog — kind of release", () => {
  const marked = (kind: string) => `<!-- release-kind: ${kind} -->\n## What's Changed\n- Fixed: x`;

  it("comes from the manifest text", () => {
    open({ body: marked("feature") });
    expect(document.querySelector("[data-release-kind]")).toHaveAttribute("data-release-kind", "feature");
  });

  it("a marker in the final GitHub text wins over the manifest", async () => {
    replies.release = { ok: true, body: { body: marked("fix") } };
    open({ body: marked("feature") });
    await waitFor(() => expect(document.querySelector("[data-release-kind]")).toHaveAttribute("data-release-kind", "fix"));
  });

  it("the manifest marker stays when the GitHub text has none", async () => {
    replies.release = { ok: true, body: { body: "## What's Changed\n- New thing" } };
    open({ body: marked("fix") });
    await screen.findByText("New thing");
    expect(document.querySelector("[data-release-kind]")).toHaveAttribute("data-release-kind", "fix");
  });

  it("without any marker, the GitHub list decides; with nothing, no badge", async () => {
    replies.release = { ok: true, body: { body: "## What's Changed\n- Fixed: one\n- Fixed: two" } };
    const { view } = open({ body: "Channel: Beta" });
    await waitFor(() => expect(document.querySelector("[data-release-kind]")).toHaveAttribute("data-release-kind", "fix"));
    view.unmount();
    replies.release = { ok: false };
    open({ body: "" });
    await act(async () => {});
    expect(document.querySelector("[data-release-kind]")).toBeNull();
  });
});

describe("UpdateDialog — download", () => {
  it("downloads only on click, with no arguments, and listens to the progress event", async () => {
    const download = deferred();
    setInvokeMap({ download_selected_update: () => download.promise });
    open();
    await act(async () => {});
    expect(calls("download_selected_update")).toHaveLength(0);

    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    expect(calls("download_selected_update")).toHaveLength(1);
    expect(calls("download_selected_update")[0][1]).toBeUndefined();
    await waitFor(() => expect(listenMock.mock.calls.some((c) => c[0] === "update-download-progress")).toBe(true));
    // Busy: no way to close, and the only footer action is a disabled "Downloading update...".
    expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Skip this version" })).toBeNull();
    expect(screen.getByRole("button", { name: "Downloading update..." })).toBeDisabled();

    const bar = screen.getByRole("progressbar", { name: "Downloading update..." });
    expect(bar).toHaveAttribute("aria-valuemin", "0");
    expect(bar).toHaveAttribute("aria-valuemax", "100");
    expect(bar).not.toHaveAttribute("aria-valuenow");
    expect(screen.getByText("0 B")).toBeInTheDocument();

    act(() => emitTauriEvent("update-download-progress", { downloaded: 300, total: null }));
    expect(await screen.findByText("300 B")).toBeInTheDocument();

    act(() => emitTauriEvent("update-download-progress", { downloaded: 512 * 1024, total: 1024 * 1024 }));
    expect(await screen.findByText("50% — 512.0 KB / 1.0 MB")).toBeInTheDocument();
    expect(bar).toHaveAttribute("aria-valuenow", "50");
    // A speed appears once two samples exist.
    expect(screen.getByText(/^\d+(\.\d)? (B|KB|MB)\/s$/)).toBeInTheDocument();

    await act(async () => download.resolve());
    expect(await screen.findByRole("button", { name: "Install and reopen" })).toBeInTheDocument();
    expect(screen.getByText("100% — 1.0 MB / 1.0 MB")).toBeInTheDocument();
    expect(screen.queryByText(/\/s$/)).toBeNull();
    // Ready: closable again, no skip/remind.
    expect(screen.getByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Ask me later" })).toBeNull();
  });

  it("formats sizes in B, KB and MB with one decimal", async () => {
    const download = deferred();
    setInvokeMap({ download_selected_update: () => download.promise });
    open();
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    await waitFor(() => expect(listenMock).toHaveBeenCalled());
    for (const [downloaded, text] of [
      [1023, "1023 B"],
      [1024, "1.0 KB"],
      [1536, "1.5 KB"],
      [1024 * 1024 - 1, "1024.0 KB"],
      [5 * 1024 * 1024 + 300 * 1024, "5.3 MB"],
    ] as const) {
      act(() => emitTauriEvent("update-download-progress", { downloaded, total: null }));
      expect(await screen.findByText(text)).toBeInTheDocument();
    }
  });

  it("a finished download without a known size shows the bytes received", async () => {
    const download = deferred();
    setInvokeMap({ download_selected_update: () => download.promise });
    open();
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    await waitFor(() => expect(listenMock).toHaveBeenCalled());
    act(() => emitTauriEvent("update-download-progress", { downloaded: 2048, total: null }));
    await act(async () => download.resolve());
    expect(await screen.findByText("100% — 2.0 KB / 2.0 KB")).toBeInTheDocument();
  });

  it("a failed download shows the backend message and offers to download again", async () => {
    setInvokeMap({ download_selected_update: () => Promise.reject("Failed to download update: signature mismatch") });
    open();
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Failed to download update: signature mismatch");
    expect(screen.getByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Skip this version" })).toBeNull();

    setInvokeMap({ download_selected_update: undefined });
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    expect(await screen.findByRole("button", { name: "Install and reopen" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(calls("download_selected_update")).toHaveLength(2);
  });

  it("closing resets the window: reopening starts from the first step", async () => {
    setInvokeMap({ download_selected_update: () => Promise.reject("boom") });
    const { view } = open();
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    await screen.findByRole("alert");
    setStore({ updateDialogOpen: false, updateInfo: INFO });
    view.rerender(<UpdateDialog />);
    await waitFor(() => expect(view.container).toBeEmptyDOMElement());
    setStore({ updateDialogOpen: true, updateInfo: INFO });
    view.rerender(<UpdateDialog />);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("button", { name: "Download Update" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Skip this version" })).toBeInTheDocument();
  });
});

describe("UpdateDialog — install", () => {
  it("shows the installing screen, writes the hand-off, waits, then installs", async () => {
    setInvokeMap({ download_selected_update: undefined, install_selected_update: () => new Promise(() => {}) });
    vi.spyOn(Date, "now").mockReturnValue(1_700_000_000_000);
    open();
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    const started = performance.now();
    await userEvent.click(await screen.findByRole("button", { name: "Install and reopen" }));

    expect(screen.getByRole("dialog")).toHaveAccessibleName("Updating MultiAlt");
    expect(screen.getByRole("status")).toHaveTextContent("Installing v0.1.7");
    expect(screen.getByText("MultiAlt will close and open again by itself in a few seconds.")).toBeInTheDocument();
    expect(screen.getByText("Your accounts and settings stay where they are.")).toBeInTheDocument();
    expect(screen.queryByText("v0.1.7")).toBeNull();
    expect(screen.queryByText("Release Notes")).toBeNull();
    expect(screen.queryByRole("button")).toBeNull();
    expect(JSON.parse(localStorage.getItem(UPDATE_HANDOFF_KEY) ?? "null")).toEqual({
      from: "0.1.6",
      to: "0.1.7",
      at: 1_700_000_000_000,
    });
    expect(calls("install_selected_update")).toHaveLength(0);
    await waitFor(() => expect(calls("install_selected_update")).toHaveLength(1), { timeout: 4000 });
    expect(calls("install_selected_update")[0][1]).toBeUndefined();
    expect(performance.now() - started).toBeGreaterThanOrEqual(INSTALL_HANDOFF_DELAY_MS - 50);
    vi.restoreAllMocks();
  });

  it("a failed install removes the hand-off and shows the error", async () => {
    setInvokeMap({
      download_selected_update: undefined,
      install_selected_update: () => Promise.reject("Failed to install update: boom"),
    });
    open();
    await userEvent.click(screen.getByRole("button", { name: "Download Update" }));
    await userEvent.click(await screen.findByRole("button", { name: "Install and reopen" }));
    expect(await screen.findByRole("alert", {}, { timeout: 4000 })).toHaveTextContent("Failed to install update: boom");
    expect(localStorage.getItem(UPDATE_HANDOFF_KEY)).toBeNull();
    expect(screen.getByRole("dialog")).toHaveAccessibleName("Update Available");
  });
});

describe("UpdateDialog — skip and remind", () => {
  it("Skip This Version remembers the version for this channel pair and closes", async () => {
    const { store } = open({ releaseChannel: "beta", featureChannel: "nexus-ws" });
    await userEvent.click(screen.getByRole("button", { name: "Skip this version" }));
    expect(localStorage.getItem("skipped-update-version:beta:nexus-ws")).toBe("0.1.7");
    expect(store.setUpdateDialogOpen).toHaveBeenCalledWith(false);
  });

  it("Remind Me Later and the X close without remembering anything", async () => {
    const { store } = open();
    await userEvent.click(screen.getByRole("button", { name: "Ask me later" }));
    await userEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(store.setUpdateDialogOpen).toHaveBeenNthCalledWith(1, false);
    expect(store.setUpdateDialogOpen).toHaveBeenNthCalledWith(2, false);
    expect(Object.keys(localStorage)).toEqual([]);
  });
});

describe("UpdateDialog — edition switch installs by itself", () => {
  it("downloads once on open, then installs when ready", async () => {
    const download = deferred();
    setInvokeMap({ download_selected_update: () => download.promise, install_selected_update: () => new Promise(() => {}) });
    open({ version: "0.1.6", featureChannel: "nexus-ws", autoInstall: true });
    await waitFor(() => expect(calls("download_selected_update")).toHaveLength(1));
    await act(async () => download.resolve());
    expect(await screen.findByText("Installing v0.1.6")).toBeInTheDocument();
    await waitFor(() => expect(calls("install_selected_update")).toHaveLength(1), { timeout: 4000 });
    expect(calls("download_selected_update")).toHaveLength(1);
  });

  it("a failed download is shown and not retried by itself", async () => {
    setInvokeMap({ download_selected_update: () => Promise.reject("no network") });
    open({ version: "0.1.6", featureChannel: "standard", autoInstall: true });
    expect(await screen.findByRole("alert")).toHaveTextContent("no network");
    await act(async () => {});
    expect(calls("download_selected_update")).toHaveLength(1);
    expect(calls("install_selected_update")).toHaveLength(0);
  });
});
