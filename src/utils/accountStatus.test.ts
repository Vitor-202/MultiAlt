import { describe, expect, it } from "vitest";
import { makeAccount } from "../test-utils/renderWithStore";
import type { AutoReconnectEntry, ClosedClient } from "../types";
import type { AccountLiveState } from "./accountLiveState";
import { accountStatus, decidePlay, groupStatusCounts, localPresence, type PlayInputs } from "./accountStatus";
import type { ClientHealth } from "../types";

const NONE: AccountLiveState = { state: "none", placeId: null, sinceMs: null };
const live = (state: AccountLiveState["state"], placeId: number | null = null, sinceMs: number | null = null) => ({
  state,
  placeId,
  sinceMs,
});

const BLOX = 6516141723;
const PETS = 8737899170;

function reconnect(phase: AutoReconnectEntry["phase"]): AutoReconnectEntry {
  return {
    userId: 1,
    phase,
    attempt: 2,
    nextAttemptAtMs: Date.now() + 10_000,
    reason: null,
    error: null,
    drop: { kind: "disconnected", reason: "connectionLost", code: 277, message: null, sinceMs: 1 },
  };
}

function closed(withRejoin: boolean): ClosedClient {
  return {
    userId: 1,
    closedAtMs: 1,
    drop: { kind: "crashed", reason: null, code: null, message: null, sinceMs: 1 },
    placeId: BLOX,
    rejoin: withRejoin
      ? { placeId: BLOX, jobId: "vip:abc", launchData: "", joinVip: true, linkCode: "abc" }
      : null,
  };
}

function play(overrides: Partial<PlayInputs> = {}) {
  return decidePlay({ live: NONE, running: false, queued: false, ...overrides });
}

describe("accountStatus — what a card/row says", () => {
  const account = makeAccount({ UserID: 1, Username: "alpha" });

  it("live state wins: in game with the game and when it started", () => {
    expect(accountStatus(account, { live: live("playing", BLOX, 123), presence: 0 })).toEqual({
      kind: "ingame",
      tone: "ingame",
      placeId: BLOX,
      sinceMs: 123,
      live: true,
    });
  });

  it("maps every live state to its word and colour", () => {
    const kinds = (["joining", "reconnecting", "notResponding", "humanCheck", "dropped", "closed", "waiting"] as const).map(
      (state) => {
        const s = accountStatus(account, { live: live(state), presence: 0 });
        return [s.kind, s.tone];
      }
    );
    expect(kinds).toEqual([
      ["joining", "launching"],
      ["reconnecting", "launching"],
      ["notResponding", "launching"],
      ["humancheck", "humancheck"],
      ["dropped", "invalid"],
      ["closed", "launching"],
      ["waiting", "online"],
    ]);
  });

  it("without a live state: ban, then a dead session, then the human check mark, then presence", () => {
    const banned = { state: "banned" as const, until: null, note: null, punishment: null };
    const dead = makeAccount({ UserID: 1, Valid: false, HumanCheckAt: "2026-11-01T00:00:00Z" });
    expect(accountStatus(dead, { live: NONE, presence: 2, moderation: banned }).kind).toBe("banned");
    expect(accountStatus(dead, { live: NONE, presence: 2 }).kind).toBe("invalid");
    expect(accountStatus(makeAccount({ UserID: 1, HasCookie: false }), { live: NONE, presence: 0 }).kind).toBe("invalid");
    const checked = makeAccount({ UserID: 1, HumanCheckAt: "2026-11-01T00:00:00Z" });
    expect(accountStatus(checked, { live: NONE, presence: 2 }).kind).toBe("humancheck");
    expect(accountStatus(account, { live: NONE, presence: 3 }).kind).toBe("studio");
    expect(accountStatus(account, { live: NONE, presence: 2 })).toMatchObject({ kind: "ingame", live: false });
    expect(accountStatus(account, { live: NONE, presence: 1 }).kind).toBe("online");
    expect(accountStatus(account, { live: NONE, presence: 0 })).toMatchObject({ kind: "offline", tone: "none" });
  });

  it("a lock that asks to confirm you're human has its own status, after a ban", () => {
    const locked = { state: "locked" as const, until: null, note: null, punishment: null };
    expect(accountStatus(account, { live: NONE, presence: 2, moderation: locked })).toMatchObject({
      kind: "locked",
      tone: "humancheck",
      live: false,
    });
  });

  it("a warning (not a ban) does not turn the account red", () => {
    const warned = { state: "warned" as const, until: null, note: null, punishment: null };
    expect(accountStatus(account, { live: NONE, presence: 0, moderation: warned }).kind).toBe("offline");
  });

  it("group header counts in game, reconnecting, human check and banned", () => {
    const statuses = [
      accountStatus(account, { live: live("playing", BLOX, 1), presence: 0 }),
      accountStatus(account, { live: NONE, presence: 2 }),
      accountStatus(account, { live: live("reconnecting"), presence: 0 }),
      accountStatus(account, { live: live("humanCheck"), presence: 0 }),
      accountStatus(makeAccount({ UserID: 1, HumanCheckAt: "x" }), { live: NONE, presence: 0 }),
      accountStatus(account, {
        live: NONE,
        presence: 0,
        moderation: { state: "terminated", until: null, note: null, punishment: null },
      }),
      accountStatus(account, { live: NONE, presence: 0 }),
    ];
    expect(groupStatusCounts(statuses)).toEqual({ ingame: 2, reconnecting: 1, humancheck: 2, banned: 1 });
  });
});

describe("decidePlay — what the account's Play does", () => {
  it("never launches twice: the queue or a launch in progress keeps it busy", () => {
    expect(play({ live: live("joining", BLOX) }).kind).toBe("busy");
    expect(play({ queued: true, lastPlaceId: BLOX }).kind).toBe("busy");
  });

  it("an open client is shown, never launched again (a second launch would kick that session)", () => {
    expect(play({ running: true, live: live("playing", BLOX, 1), lastPlaceId: PETS }).kind).toBe("focus");
    expect(play({ running: true, live: live("humanCheck") }).kind).toBe("focus");
    expect(play({ running: true, live: NONE }).kind).toBe("focus");
  });

  it("while reconnection waits, Play is its Try now; while it is opening, Play waits", () => {
    expect(play({ live: live("reconnecting"), reconnect: reconnect("waiting"), lastPlaceId: BLOX }).kind).toBe("retry");
    expect(play({ live: live("reconnecting"), reconnect: reconnect("waitingForInternet") }).kind).toBe("retry");
    expect(play({ live: live("reconnecting"), reconnect: reconnect("launching") }).kind).toBe("busy");
    expect(play({ live: live("reconnecting"), reconnect: reconnect("checking") }).kind).toBe("busy");
  });

  it("a client that closed mid-game goes back to the same server (the row's Rejoin)", () => {
    const action = play({ live: live("closed", BLOX), closed: closed(true), lastPlaceId: PETS });
    expect(action).toEqual({
      kind: "rejoin",
      placeId: BLOX,
      target: { placeId: String(BLOX), jobId: "vip:abc", launchData: "", joinVip: true, linkCode: "abc" },
    });
  });

  it("joins the last known game in any server, without the Choose Game fields leaking in", () => {
    expect(play({ lastPlaceId: PETS })).toEqual({
      kind: "join",
      placeId: PETS,
      target: { placeId: String(PETS), jobId: "", launchData: "" },
    });
    // Fechou sem destino conhecido: volta para o jogo, num servidor qualquer.
    expect(play({ live: live("closed", BLOX), closed: closed(false), lastPlaceId: PETS })).toMatchObject({
      kind: "join",
      placeId: BLOX,
    });
  });

  it("no game known: opens Choose Game", () => {
    expect(play().kind).toBe("choose");
    expect(play({ lastPlaceId: 0 }).kind).toBe("choose");
  });
});

// 21/12/2026: a presença das contas da pessoa não é mais lida do Roblox (o
// "Account locked" vinha das chamadas que ligam as contas). Sai só do que roda
// neste PC: cliente acompanhado pelo app e o log dizendo que está num jogo.
describe("localPresence", () => {
  const health = (patch: Partial<ClientHealth> = {}): ClientHealth => ({ pid: 1, logFound: true, drop: null, ...patch });

  it("marks in game (2) only the accounts whose local client is in a game", () => {
    const map = localPresence(
      new Set([1, 2, 3, 4, 5]),
      new Map([
        [1, health({ inGame: true })],
        [2, health({ inGame: false })],
        [3, health({ inGame: true, notResponding: true })],
        [4, health({ inGame: true, drop: { kind: "disconnected", reason: null, code: null, message: null, sinceMs: 1 } })],
      ])
    );
    expect([...map]).toEqual([[1, 2]]);
  });

  it("has no entry for an account without a client on this PC, even with a stale health row", () => {
    const map = localPresence(new Set<number>(), new Map([[9, health({ inGame: true })]]));
    expect(map.size).toBe(0);
  });
});
