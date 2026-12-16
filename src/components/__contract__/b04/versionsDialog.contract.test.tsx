/**
 * B04 contract: the Roblox Versions dialog (`VersionsDialog`). Which commands
 * it calls, with exactly which arguments, when, and what it shows. See
 * docs/gpl-rewrite/specs/B04-versions-windows-optimization.md, §9. Must keep
 * passing after the rewrite.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

vi.mock("../../../store", async () => (await import("../../../test-utils/renderWithStore")).storeModuleMock());
vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { VersionsDialog } from "../../dialogs/VersionsDialog";
import { PromptProvider } from "../../../hooks/usePrompt";
import { setStore } from "../../../test-utils/renderWithStore";
import { emitTauriEvent, invokeMock, resetTauriMocks, setInvokeHandler } from "../../../test-utils/tauriMocks";

const ENTRY = {
  channel: "LIVE",
  versionHash: "version-abcdef0123456789",
  binaryType: "WindowsPlayer",
  displayVersion: "0.700.1" as string | null,
  installPath: "C:/v/LIVE/version-abcdef0123456789",
  installSizeBytes: 3 * 1024 * 1024 * 1024,
  installedAt: null,
  lastLaunchedAt: null,
  userLabel: null as string | null,
};

const REMOTE = {
  current: [
    { binaryType: "WindowsPlayer", versionHash: "version-1111111111111111", displayVersion: "0.701.0", deployDate: "1/1", channel: "LIVE" },
    { binaryType: "MacPlayer", versionHash: "version-mac0000000000000", displayVersion: "0.701.0-mac", deployDate: null, channel: "LIVE" },
  ],
  past: [],
};

let installed: (typeof ENTRY)[] = [];

function backend(extra: Record<string, (args?: unknown) => unknown> = {}) {
  setInvokeHandler((cmd, args) => {
    if (cmd in extra) return extra[cmd](args);
    if (cmd === "versions_list_installed") return installed;
    if (cmd === "get_all_settings") return { Versions: { DefaultVersion: "" } };
    if (cmd === "versions_list_remote") return REMOTE;
    return undefined;
  });
}

const calls = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd);

function open() {
  const store = setStore({});
  // D6 (16/11/2026): o desinstalar pergunta pelo diálogo do app (`useConfirm`).
  render(
    <PromptProvider>
      <VersionsDialog open onClose={vi.fn()} />
    </PromptProvider>
  );
  return store;
}

beforeEach(() => {
  resetTauriMocks();
  installed = [];
  backend();
});

afterEach(cleanup);

describe("VersionsDialog contract — opening", () => {
  it("reads the installed list and the default version, and not the remote catalog", async () => {
    open();
    await waitFor(() => expect(calls("versions_list_installed")).toHaveLength(1));
    expect(calls("get_all_settings")).toHaveLength(1);
    expect(calls("versions_list_remote")).toHaveLength(0);
    expect(screen.getByRole("dialog", { name: "Roblox Versions" })).toBeInTheDocument();
    for (const tab of ["Installed", "Browse", "Manual install"]) {
      expect(screen.getByRole("button", { name: tab })).toBeInTheDocument();
    }
  });

  it("links no third-party list and shows no credits", () => {
    open();
    expect(screen.queryAllByRole("link")).toHaveLength(0);
    expect(screen.queryByText(/adapted from/)).toBeNull();
  });

  it("shows nickname, else reported version, else the short hash", async () => {
    installed = [
      { ...ENTRY, userLabel: "Mine" },
      { ...ENTRY, versionHash: "version-2222222222222222", displayVersion: "0.699.0" },
      { ...ENTRY, versionHash: "version-3333333333333333", displayVersion: null },
    ];
    open();
    expect(await screen.findByText("Mine")).toBeInTheDocument();
    expect(screen.getByText("0.699.0")).toBeInTheDocument();
    expect(screen.getByText("33333333")).toBeInTheDocument();
    expect(screen.getAllByText("3.00 GB")).toHaveLength(3);
  });
});

describe("VersionsDialog contract — commands", () => {
  it("default, label, folder and uninstall use channel + versionHash", async () => {
    installed = [ENTRY];
    open();
    await screen.findByText("0.700.1");

    await userEvent.click(screen.getByTitle("Set as default"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("versions_set_default", { versionId: "LIVE:version-abcdef0123456789" })
    );
    await userEvent.click(screen.getByTitle("Unset as default"));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("versions_set_default", { versionId: null }));

    await userEvent.click(screen.getByTitle("Rename"));
    await userEvent.type(screen.getByPlaceholderText("Nickname"), "   ");
    await userEvent.keyboard("{Enter}");
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("versions_set_label", {
        channel: "LIVE",
        versionHash: "version-abcdef0123456789",
        label: null,
      })
    );

    await userEvent.click(screen.getByTitle("Open folder"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("versions_open_folder", {
        channel: "LIVE",
        versionHash: "version-abcdef0123456789",
      })
    );

    await userEvent.click(screen.getByTitle("Uninstall"));
    const question = await screen.findByRole("alertdialog");
    expect(within(question).getByText("Delete version-abcdef0123456789?")).toBeInTheDocument();
    await userEvent.click(within(question).getByRole("button", { name: "Uninstall" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("versions_uninstall", {
        channel: "LIVE",
        versionHash: "version-abcdef0123456789",
      })
    );
  });

  it("a refused uninstall shows the backend message as a toast", async () => {
    installed = [{ ...ENTRY, userLabel: "Mine" }];
    backend({
      versions_uninstall: () => {
        throw "Cannot uninstall: this Roblox version is currently running. Close all accounts using it first.";
      },
    });
    const store = open();
    await screen.findByText("Mine");
    await userEvent.click(screen.getByTitle("Uninstall"));
    const question = await screen.findByRole("alertdialog");
    expect(within(question).getByText("Delete Mine?")).toBeInTheDocument();
    await userEvent.click(within(question).getByRole("button", { name: "Uninstall" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith(
        "Cannot uninstall: this Roblox version is currently running. Close all accounts using it first."
      )
    );
  });
});

describe("VersionsDialog contract — browse and install", () => {
  it("fetches the catalog once, on the first Browse visit, and lists only Windows builds", async () => {
    open();
    await userEvent.click(screen.getByRole("button", { name: "Browse" }));
    expect(await screen.findByText("0.701.0")).toBeInTheDocument();
    expect(screen.queryByText("0.701.0-mac")).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Installed" }));
    await userEvent.click(screen.getByRole("button", { name: "Browse" }));
    expect(calls("versions_list_remote")).toHaveLength(1);
    await userEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(calls("versions_list_remote")).toHaveLength(2));
  });

  it("sends the full install payload with a fresh install id", async () => {
    open();
    await userEvent.click(screen.getByRole("button", { name: "Browse" }));
    await screen.findByText("0.701.0");
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls("versions_install")).toHaveLength(1));
    const args = calls("versions_install")[0][1] as Record<string, unknown>;
    // 20/11/2026 (E2E B04, de propósito): o número que o Browse mostra vai junto
    // (`displayVersion`), para a linha e o seletor não ficarem só com o hash.
    expect(Object.keys(args).sort()).toEqual(["channel", "displayVersion", "installId", "label", "versionHash"]);
    expect(args).toMatchObject({
      channel: "LIVE",
      versionHash: "version-1111111111111111",
      label: null,
      displayVersion: "0.701.0",
    });
    expect(String(args.installId)).toMatch(/^install-\d+-[a-z0-9]{1,6}$/);
  });

  it("manual install: blank channel means LIVE, hash and nickname are trimmed", async () => {
    open();
    await userEvent.click(screen.getByRole("button", { name: "Manual install" }));
    const channel = screen.getByPlaceholderText("LIVE");
    expect(channel).toHaveValue("LIVE");
    await userEvent.clear(channel);
    await userEvent.type(screen.getByPlaceholderText("version-abcdef0123456789"), "  version-9999999999999999 ");
    await userEvent.type(screen.getByPlaceholderText("Pre-Hyperion"), "  Old  ");
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls("versions_install")).toHaveLength(1));
    expect(calls("versions_install")[0][1]).toMatchObject({
      channel: "LIVE",
      versionHash: "version-9999999999999999",
      label: "Old",
    });
  });

  it("manual install: the number comes from the Browse catalog when it lists that hash, else null", async () => {
    open();
    await userEvent.click(screen.getByRole("button", { name: "Browse" }));
    await screen.findByText("0.701.0");
    await userEvent.click(screen.getByRole("button", { name: "Manual install" }));
    await userEvent.type(screen.getByPlaceholderText("version-abcdef0123456789"), "version-1111111111111111");
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls("versions_install")).toHaveLength(1));
    expect(calls("versions_install")[0][1]).toMatchObject({ displayVersion: "0.701.0" });

    await userEvent.type(screen.getByPlaceholderText("version-abcdef0123456789"), "version-9999999999999999");
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls("versions_install")).toHaveLength(2));
    expect(calls("versions_install")[1][1]).toMatchObject({ displayVersion: null });
  });

  it("refuses a hash without the version- prefix before calling anything", async () => {
    const store = open();
    await userEvent.click(screen.getByRole("button", { name: "Manual install" }));
    await userEvent.type(screen.getByPlaceholderText("version-abcdef0123456789"), "abcdef");
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() =>
      expect(store.addToast).toHaveBeenCalledWith("Version hash must look like version-<16 hex chars>")
    );
    expect(calls("versions_install")).toHaveLength(0);
  });

  it("the ready progress event refreshes the installed list", async () => {
    open();
    await waitFor(() => expect(calls("versions_list_installed")).toHaveLength(1));
    installed = [ENTRY];
    await act(async () => {
      emitTauriEvent("version-install-progress", {
        installId: "install-1",
        channel: "LIVE",
        versionHash: ENTRY.versionHash,
        stage: "ready",
        package: null,
        current: 30,
        total: 30,
        message: null,
      });
    });
    await waitFor(() => expect(calls("versions_list_installed")).toHaveLength(2));
    expect(await screen.findByText("0.700.1")).toBeInTheDocument();
  });

  it("a failed install says so in a toast", async () => {
    backend({
      versions_install: () => {
        throw "HTTP 404 for x";
      },
    });
    const store = open();
    await userEvent.click(screen.getByRole("button", { name: "Manual install" }));
    await userEvent.type(screen.getByPlaceholderText("version-abcdef0123456789"), "version-9999999999999999");
    await userEvent.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() => expect(store.addToast).toHaveBeenCalledWith("Install failed: HTTP 404 for x"));
  });
});
