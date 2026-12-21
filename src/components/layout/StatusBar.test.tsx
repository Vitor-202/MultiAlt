import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

vi.mock("../../store", async () => (await import("../../test-utils/renderWithStore")).storeModuleMock());

import { StatusBar } from "./StatusBar";
import {
  defaultSettings,
  groupAccounts,
  makeAccount,
  makeBottingStatus,
  setStore,
} from "../../test-utils/renderWithStore";
import { TONE_STYLES } from "../../utils/toastTone";
import type { StoreValue } from "../../store";

const ACCOUNTS = [
  makeAccount({ UserID: 1, Username: "ann" }),
  makeAccount({ UserID: 2, Username: "bob" }),
  makeAccount({ UserID: 3, Username: "cid" }),
];

function renderBar(overrides: Partial<StoreValue> = {}) {
  setStore({ accounts: ACCOUNTS, ...overrides });
  render(<StatusBar />);
}

/** Reads the text of the element that directly holds `value`. */
function lineWith(value: string): string {
  const el = screen.getAllByText(value)[0];
  return (el.parentElement?.textContent ?? "").replace(/\s+/g, " ").trim();
}

/** Texto do contador que termina exatamente com `label` (ex.: "2 in game"). */
function counter(label: string): string {
  const exact = new RegExp(String.raw`^\d+ ${label}$`);
  const matches = screen.getAllByText((_, node) =>
    exact.test((node?.textContent ?? "").replace(/\s+/g, " ").trim())
  );
  // O span do contador e o unico com esse texto exato; ancestrais tem mais.
  return (matches[0]?.textContent ?? "").replace(/\s+/g, " ").trim();
}

/** Liga ShowPresence e monta a barra com o mapa de presenca informado. */
function renderPresence(presence: Array<[number, number]>) {
  const settings = defaultSettings();
  settings.General.ShowPresence = "true";
  renderBar({ settings, presenceByUserId: new Map(presence) });
}

afterEach(cleanup);

describe("StatusBar", () => {
  it("shows the total account count", () => {
    renderBar();
    expect(lineWith("3")).toContain("3 accounts");
  });

  it("uses the singular form for one account", () => {
    setStore({ accounts: [ACCOUNTS[0]] });
    render(<StatusBar />);
    expect(lineWith("1")).toContain("1 account");
  });

  it("shows filtered / total while a search is active", () => {
    renderBar({ searchQuery: "an", groups: groupAccounts([ACCOUNTS[0]]) });
    expect(lineWith("1")).toContain("1 / 3 accounts");
  });

  it("shows the selected count only when something is selected", () => {
    renderBar({ selectedIds: new Set([1, 2]) });
    expect(screen.getByText("selected")).toBeInTheDocument();
    expect(lineWith("2")).toContain("2 selected");
  });

  it("hides the online/in-game counters when ShowPresence is off", () => {
    renderBar({ presenceByUserId: new Map([[1, 2]]) });
    // Only the legend entry remains — no counter.
    expect(screen.getAllByText("online")).toHaveLength(1);
    expect(screen.getAllByText("in game")).toHaveLength(1);
  });

  // 21/12/2026: a presença sai só dos clientes deste PC (nada do Roblox), então
  // "online" e "studio" não têm mais de onde vir: a barra conta só quem está em jogo.
  it("counts only the accounts in game on this PC, with no online or studio counter", () => {
    renderPresence([
      [1, 2],
      [2, 2],
    ]);
    expect(counter("in game")).toBe("2 in game");
    expect(screen.queryAllByText((_, node) => /^\d+ online$/.test((node?.textContent ?? "").replace(/\s+/g, " ").trim()))).toHaveLength(0);
    expect(screen.queryAllByText((_, node) => /^\d+ studio$/.test((node?.textContent ?? "").replace(/\s+/g, " ").trim()))).toHaveLength(0);
  });

  it("drops the studio entry from the legend (nothing local can say Studio)", () => {
    renderPresence([]);
    expect(screen.queryByText("studio")).not.toBeInTheDocument();
    expect(counter("in game")).toBe("0 in game");
  });

  it("reports how many clients this app launched", () => {
    renderBar({ launchedByProgram: new Set([1, 2]) });
    expect(lineWith("2")).toContain("2 launched");
  });

  it("stays silent about botting while it is not running", () => {
    renderBar({ bottingStatus: makeBottingStatus({ active: false }) });
    expect(screen.queryByText("auto rejoin")).not.toBeInTheDocument();
  });

  it("counts down to the next botting restart", () => {
    renderBar({
      bottingStatus: makeBottingStatus({
        active: true,
        userIds: [1],
        accounts: [
          {
            userId: 1,
            isPlayer: false,
            disconnected: false,
            phase: "waiting",
            retryCount: 0,
            nextRestartAtMs: Date.now() + 90_000,
            playerGraceUntilMs: null,
            lastError: null,
          },
        ],
      }),
    });
    expect(screen.getByText("auto rejoin")).toBeInTheDocument();
    expect(screen.getByText(/next 1:(29|30)/)).toBeInTheDocument();
  });

  it("shows a dash when botting has no scheduled restart", () => {
    renderBar({ bottingStatus: makeBottingStatus({ active: true, userIds: [1] }) });
    expect(screen.getByText("next -")).toBeInTheDocument();
  });

  it("always shows the status-dot legend", () => {
    renderBar();
    for (const label of ["invalid", "idle 20d+", "launched", "online", "in game"]) {
      expect(screen.getAllByText(label).length).toBeGreaterThan(0);
    }
  });

  it("adds the moderation badges to the legend only when an account has one", () => {
    renderBar();
    expect(screen.queryByText("banned")).not.toBeInTheDocument();
    expect(screen.queryByText("warned")).not.toBeInTheDocument();
    cleanup();
    renderBar({
      moderationByUserId: new Map([
        [1, { state: "terminated", until: null, note: null, punishment: "Delete" }],
        [2, { state: "warned", until: null, note: null, punishment: "Warn" }],
      ]),
    });
    expect(document.querySelector('[data-testid="status-legend"] [data-status="banned"]')).not.toBeNull();
    expect(document.querySelector('[data-testid="status-legend"] [data-status="warned"]')).not.toBeNull();
  });

  it("names the aging criterion instead of the bare word 'aged'", () => {
    renderBar();
    expect(screen.queryByText("aged")).not.toBeInTheDocument();
    expect(screen.getByText("idle 20d+")).toBeInTheDocument();
  });
});

/**
 * `actionStatus` é o canal do "está acontecendo agora" — progresso de download,
 * conta N de M, Settings saved. Dezesseis chamadas escreviam nele e nenhum
 * componente lia: a mensagem nunca chegava à tela.
 */
describe("StatusBar — actionStatus", () => {
  const status = (overrides: Partial<NonNullable<StoreValue["actionStatus"]>> = {}) => ({
    message: "Downloading the new Roblox version...",
    tone: "info" as const,
    at: Date.now(),
    ...overrides,
  });

  it("stays out of the way while there is no action running", () => {
    renderBar();
    expect(screen.queryByTestId("action-status")).not.toBeInTheDocument();
  });

  it("shows the current action message", () => {
    renderBar({ actionStatus: status({ message: "Opening account 2 of 5..." }) });
    expect(screen.getByTestId("action-status")).toHaveTextContent("Opening account 2 of 5...");
  });

  it("paints the dot with the tone of the message", () => {
    renderBar({ actionStatus: status({ message: "New Roblox version installed", tone: "success" }) });
    expect(screen.getByTestId("action-status").className).toContain(TONE_STYLES.success.text);
    expect(
      screen.getByTestId("action-status").querySelector(`.${CSS.escape(TONE_STYLES.success.dot)}`)
    ).not.toBeNull();

    cleanup();
    renderBar({ actionStatus: status({ message: "Auto Rejoin failed on 4", tone: "warn" }) });
    expect(
      screen.getByTestId("action-status").querySelector(`.${CSS.escape(TONE_STYLES.warn.dot)}`)
    ).not.toBeNull();
  });
});

describe("StatusBar — legend icons", () => {
  it("shows an icon next to each color in the legend", () => {
    renderBar();
    for (const kind of ["invalid", "aged", "launched", "online", "ingame"]) {
      const badge = document.querySelector(`[data-testid="status-legend"] [data-status="${kind}"]`);
      expect(badge, kind).not.toBeNull();
      expect(badge!.querySelector("svg"), kind).not.toBeNull();
    }
  });
});
