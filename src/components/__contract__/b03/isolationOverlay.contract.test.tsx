/**
 * B03 contract: the isolation progress card (`IsolationProgressOverlay`),
 * driven by the `isolation-progress` event. Title per stage, the "skipped"
 * notice shown once until an isolation really runs, the
 * cleaned-paths chips and the auto-hide after a finished stage. See
 * docs/gpl-rewrite/specs/B03-isolation.md, §11.
 */
import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";

vi.mock("@tauri-apps/api/event", async () => (await import("../../../test-utils/tauriMocks")).tauriEventMock());

import { IsolationProgressOverlay, resetIsolationSkipNotice } from "../../IsolationProgressOverlay";
import { emitTauriEvent, listenMock, resetTauriMocks } from "../../../test-utils/tauriMocks";

function emit(stage: string, message: string, finished: boolean, pathsCleaned = 0, bytesFreed = 0) {
  act(() => emitTauriEvent("isolation-progress", { stage, message, pathsCleaned, bytesFreed, finished }));
}

async function mount() {
  render(<IsolationProgressOverlay />);
  await waitFor(() => expect(listenMock).toHaveBeenCalledWith("isolation-progress", expect.any(Function)));
}

beforeEach(() => {
  resetTauriMocks();
  resetIsolationSkipNotice();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("IsolationProgressOverlay contract — stages", () => {
  it("renders nothing until an event arrives", async () => {
    await mount();
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([
    ["starting", false, "Pre-launch isolation", "status"],
    ["wiping-cache", false, "Pre-launch isolation", "status"],
    ["finished", true, "Isolation complete", "status"],
    ["skipped", true, "Isolation skipped", "status"],
  ])("%s → title %s", async (stage, finished, title, role) => {
    await mount();
    emit(stage, `message for ${stage}`, finished as boolean);
    const card = await screen.findByRole(role as "status");
    expect(card).toHaveTextContent(title as string);
    expect(card).toHaveTextContent(`message for ${stage}`);
  });

  it("shows the cleaned paths and freed size only when there is something", async () => {
    await mount();
    emit("wiping-cache", "Wiping", false);
    await screen.findByRole("status");
    expect(screen.queryByText(/paths/)).toBeNull();
    emit("finished", "Cleaned 3 path(s), freed 5 MB", true, 3, 5 * 1024 * 1024);
    expect(await screen.findByText("3 paths")).toBeInTheDocument();
    expect(screen.getByText("5 MB")).toBeInTheDocument();
    emit("finished", "Cleaned 1 path(s)", true, 1, 3 * 1024 * 1024 * 1024);
    expect(await screen.findByText("3.00 GB")).toBeInTheDocument();
  });
});

describe("IsolationProgressOverlay contract — timing and the skip notice", () => {
  it("hides 2.5 s after a finished stage; a running stage stays", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await mount();
    emit("starting", "Preparing pre-launch isolation", false);
    act(() => {
      vi.advanceTimersByTime(10_000);
    });
    expect(screen.getByRole("status")).toBeInTheDocument();
    emit("finished", "Done", true);
    act(() => {
      vi.advanceTimersByTime(2_400);
    });
    expect(screen.getByRole("status")).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(200);
    });
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("shows `skipped` once, then again only after a real run finished", async () => {
    await mount();
    emit("skipped", "2 Roblox clients are open.", true);
    expect(await screen.findByText("Isolation skipped")).toBeInTheDocument();
    cleanup();
    // A new card (the notice flag lives in the module, not the component).
    listenMock.mockClear();

    await mount();
    emit("skipped", "3 Roblox clients are open.", true);
    expect(screen.queryByText("Isolation skipped")).toBeNull();

    emit("finished", "Done", true);
    emit("skipped", "1 Roblox client is open.", true);
    expect(await screen.findByText("Isolation skipped")).toBeInTheDocument();
  });

  it("a repeated `skipped` hides a card left on screen", async () => {
    await mount();
    emit("skipped", "1 Roblox client is open.", true);
    await screen.findByText("Isolation skipped");
    emit("starting", "Preparing pre-launch isolation", false);
    expect(await screen.findByText("Pre-launch isolation")).toBeInTheDocument();
    emit("skipped", "1 Roblox client is open.", true);
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  });
});
