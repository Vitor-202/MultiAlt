/**
 * B02 contract: "This Roblox version is outdated" (`outdated-version-confirm`).
 * The launch waits for the choice; no answer opens the current Roblox (rule
 * nº 1: it never refuses). See
 * docs/gpl-rewrite/specs/B02-launch-multiroblox-tracking.md, §5.3 and §11.3.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

vi.mock("@tauri-apps/api/core", async () => (await import("../../../test-utils/tauriMocks")).tauriCoreMock());
vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { OutdatedVersionConfirm } from "../../OutdatedVersionConfirm";
import { emitTauriEvent, invokeMock, listenMock, resetTauriMocks } from "../../../test-utils/tauriMocks";

beforeEach(() => resetTauriMocks());
afterEach(cleanup);

async function ask(label: string | null = "My build") {
  render(<OutdatedVersionConfirm />);
  await waitFor(() => expect(listenMock).toHaveBeenCalledWith("outdated-version-confirm", expect.any(Function)));
  await act(async () =>
    emitTauriEvent("outdated-version-confirm", { versionId: "LIVE:version-old", label, current: "version-new" })
  );
}

const chose = (choice: string) =>
  waitFor(() => expect(invokeMock).toHaveBeenCalledWith("answer_outdated_version_confirm", { choice }));

describe("OutdatedVersionConfirm contract", () => {
  it("names the version with its nickname, or by id without one", async () => {
    await ask();
    expect(screen.getByRole("dialog", { name: "This Roblox version is outdated" })).toBeInTheDocument();
    expect(
      screen.getByText("The accounts are set to open My build (LIVE:version-old), but the current Roblox is version-new.")
    ).toBeInTheDocument();
    expect(screen.getByText('Roblox has banned accounts for using an old version ("disallowed version of Roblox").')).toBeInTheDocument();
    cleanup();
    await ask(null);
    expect(screen.getByText("The accounts are set to open LIVE:version-old, but the current Roblox is version-new.")).toBeInTheDocument();
  });

  // 01/12/2026: o botão de trocar diz que tira o padrão (um cliente perdeu o padrão sem perceber), e "manter esta
  // versão" para de perguntar quando um programa da pessoa precisa dela.
  it("offers the four choices, switch first and focused", async () => {
    await ask();
    const buttons = screen.getAllByRole("button").map((b) => b.textContent);
    expect(buttons).toEqual([
      "Stop using this version (removes it as the default)",
      "Use the current version this time",
      "Keep this version (my tool needs it)",
      "Open the old version anyway",
    ]);
    expect(screen.getByRole("button", { name: "Stop using this version (removes it as the default)" })).toHaveFocus();
  });

  it.each([
    ["Stop using this version (removes it as the default)", "switch"],
    ["Keep this version (my tool needs it)", "keep"],
    ["Use the current version this time", "current"],
    ["Open the old version anyway", "open-old"],
  ])("%s answers %s and closes", async (label, choice) => {
    await ask();
    fireEvent.click(screen.getByRole("button", { name: label }));
    await chose(choice);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("Escape and the backdrop open the current version this time", async () => {
    await ask();
    fireEvent.keyDown(window, { key: "Escape" });
    await chose("current");
    cleanup();
    invokeMock.mockClear();
    await ask();
    const backdrop = screen.getByRole("dialog").parentElement as HTMLElement;
    fireEvent.mouseDown(backdrop);
    fireEvent.click(backdrop);
    await chose("current");
  });
});
