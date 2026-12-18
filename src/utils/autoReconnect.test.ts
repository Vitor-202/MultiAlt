import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { autoReconnectLabel, autoReconnectTag, fieldsWithReconnect, nextTryClock, reconnectChoice, reconnectErrorText } from "./autoReconnect";
import ptCommon from "../locales/pt/common.json";
import type { AutoReconnectEntry } from "../types";
import { reconnectWord } from "../components/accounts/AccountStatusLine";

const t = (text: string, options?: Record<string, unknown>) =>
  text.replace(/\{\{(\w+)\}\}/g, (_, key: string) => String(options?.[key] ?? ""));

const NOW = 1_700_000_000_000;

function entry(partial: Partial<AutoReconnectEntry>): AutoReconnectEntry {
  return {
    userId: 1,
    phase: "waiting",
    attempt: 1,
    nextAttemptAtMs: NOW + 30_000,
    reason: null,
    error: null,
    drop: { kind: "disconnected", reason: "connectionLost", code: 277, message: null, sinceMs: NOW },
    ...partial,
  };
}

describe("autoReconnectLabel", () => {
  it("counts down to the next attempt", () => {
    const info = autoReconnectLabel(entry({ attempt: 2 }), NOW, t);
    expect(info.label).toBe("Reconnecting in 30 s (attempt 2)");
    expect(info).toMatchObject({ tone: "pending", canTryNow: true, canTryAgain: false });
    expect(autoReconnectLabel(entry({ nextAttemptAtMs: NOW + 120_000 }), NOW, t).label).toBe(
      "Reconnecting in 2 min (attempt 1)"
    );
    // Passou da hora (a passada do backend ainda não pegou): nunca negativo.
    expect(autoReconnectLabel(entry({ nextAttemptAtMs: NOW - 5_000 }), NOW, t).label).toBe(
      "Reconnecting in 0 s (attempt 1)"
    );
  });

  it("says what is happening now", () => {
    expect(autoReconnectLabel(entry({ phase: "waitingForMemory" }), NOW, t).canTryNow).toBe(true);
    expect(autoReconnectLabel(entry({ phase: "waitingForInternet" }), NOW, t).label).toBe(
      "Waiting for the internet to come back (attempt 1)"
    );
    // Outro launch está com a fila: a tela diz o motivo e "Try now" não fura a fila.
    expect(autoReconnectLabel(entry({ phase: "waitingForLaunchQueue" }), NOW, t)).toMatchObject({
      label: "Waiting for another launch to finish (attempt 1)",
      tone: "pending",
      canTryNow: false,
    });
    expect(autoReconnectLabel(entry({ phase: "launching", attempt: 3 }), NOW, t)).toMatchObject({
      label: "Reconnecting now (attempt 3)",
      canTryNow: false,
    });
    expect(autoReconnectLabel(entry({ phase: "checking" }), NOW, t).label).toBe(
      "Reopened, checking it stays in the game (attempt 1)"
    );
  });

  it("gave up, with the last error in the tooltip and a way to try again", () => {
    const info = autoReconnectLabel(entry({ phase: "gaveUp", attempt: 5, error: "boom" }), NOW, t);
    expect(info).toMatchObject({ label: "Gave up after 5 tries", detail: "boom", tone: "final", canTryAgain: true });
  });

  it("names why it will not reconnect", () => {
    const cases: [AutoReconnectEntry["reason"], string, boolean][] = [
      ["joinedElsewhere", "Not reconnecting: the account joined somewhere else", true],
      ["closedByUser", "Not reconnecting: the client was closed", true],
      ["banned", "Not reconnecting: the account is banned", false],
      ["locked", "Not reconnecting: confirm you're human on this account in the browser", true],
      ["sessionExpired", "Not reconnecting: sign in to this account again", true],
      ["noDestination", "Not reconnecting: no game to go back to", false],
      ["openedOutsideApp", "Not reconnecting: the account is open outside the app", true],
      ["noAccess", "Not reconnecting: Roblox won't let this account back in", true],
    ];
    for (const [reason, label, canTryAgain] of cases) {
      expect(autoReconnectLabel(entry({ phase: "stopped", reason }), NOW, t)).toMatchObject({
        label,
        tone: "final",
        canTryAgain,
      });
    }
  });
});

describe("the countdown", () => {
  it("is seconds under a minute and minutes after", () => {
    const at = (ms: number) => autoReconnectLabel(entry({ nextAttemptAtMs: NOW + ms }), NOW, t).label;
    expect(at(9_500)).toBe("Reconnecting in 10 s (attempt 1)");
    expect(at(60_000)).toBe("Reconnecting in 1 min (attempt 1)");
    expect(at(299_000)).toBe("Reconnecting in 5 min (attempt 1)");
  });

  // Ideia 55: sem teto, a espera chega a 15 min. Longe assim, o horário da
  // próxima tentativa diz mais que uma contagem.
  it("shows the time of the next try when it is 10 minutes or more away", () => {
    const at = (ms: number) => autoReconnectLabel(entry({ attempt: 9, nextAttemptAtMs: NOW + ms }), NOW, t).label;
    expect(at(9 * 60_000)).toBe("Reconnecting in 9 min (attempt 9)");
    expect(at(15 * 60_000)).toBe(`Next try at ${nextTryClock(NOW + 15 * 60_000)} (attempt 9)`);
  });

  // Relato de 05/12/2026: a linha da conta dizia só "Reconnecting" por ~15 min
  // enquanto um lote segurava a fila. Agora diz o que ela espera.
  it("says on the account row when it waits for another launch", () => {
    expect(reconnectWord(entry({ phase: "waitingForLaunchQueue" }), NOW, t)).toBe("Reconnecting after the current launch");
    expect(reconnectWord(entry({ phase: "launching" }), NOW, t)).toBe("Reconnecting");
  });

  it("never shows a cap on the attempts", () => {
    for (const phase of [
      "waiting",
      "waitingForInternet",
      "waitingForMemory",
      "waitingForLaunchQueue",
      "launching",
      "checking",
    ] as const) {
      const label = autoReconnectLabel(entry({ phase, attempt: 37 }), NOW, t).label;
      expect(label, phase).toContain("37");
      expect(label, phase).not.toMatch(/\d+\/\d+/);
    }
  });
});

/**
 * O erro da tentativa vem do Rust em inglês (`RECONNECT_ERROR_*` em
 * commands/reconnect.rs) e aparecia cru na tela em português. A lista sai do
 * próprio fonte do Rust: frase nova lá sem tradução aqui reprova.
 */
describe("the error of an attempt", () => {
  const source = readFileSync(resolve(__dirname, "../../src-tauri/src/commands/reconnect.rs"), "utf8");
  const backendErrors = [...source.matchAll(/pub const RECONNECT_ERROR_\w+: &str = "([^"]+)";/g)].map((m) => m[1]);
  const pt = ptCommon as Record<string, string>;
  const ptT = (text: string, options?: Record<string, unknown>) => t(pt[text] ?? text, options);

  it("lists the messages the backend writes", () => {
    expect(backendErrors).toEqual(
      expect.arrayContaining(["It did not get into the game in 2 minutes", "The Roblox client did not start"])
    );
  });

  it("is translated for every message the backend writes", () => {
    for (const message of backendErrors) {
      const text = reconnectErrorText(message, ptT);
      expect(pt[message], message).toBeTruthy();
      expect(text, message).toBe(pt[message]);
      expect(text, message).not.toBe(message);
    }
  });

  it("goes translated into the reconnect line", () => {
    const info = autoReconnectLabel(
      entry({ phase: "gaveUp", attempt: 5, error: "It did not get into the game in 2 minutes" }),
      NOW,
      ptT
    );
    expect(info.detail).toBe(pt["It did not get into the game in 2 minutes"]);
  });

  it("translates the launch queue's 429 note (commands/launch_rate_limit.rs)", () => {
    const queueSource = readFileSync(resolve(__dirname, "../../src-tauri/src/commands/launch_rate_limit.rs"), "utf8");
    const note = queueSource.match(/const RATE_LIMIT_QUEUE_NOTE: &str = "([^"]+)";/)?.[1];
    expect(note).toBeTruthy();
    expect(pt[note!]).toBeTruthy();
    expect(reconnectErrorText(note!, ptT)).toBe(pt[note!]);
  });

  it("keeps an unknown message as it came", () => {
    expect(reconnectErrorText("PID não detectado", ptT)).toBe("PID não detectado");
  });
});

/** Mesma regra de `reconnect_enabled` (commands/reconnect.rs). */
describe("reconnectChoice", () => {
  it("follows the default without a field on the account", () => {
    expect(reconnectChoice({}, true)).toEqual({
      own: null,
      globalDefault: true,
      effective: true,
    });
    expect(reconnectChoice(undefined, false).effective).toBe(false);
  });

  it("the account's field wins over the default", () => {
    expect(reconnectChoice({ AutoReconnect: "false" }, true)).toMatchObject({ own: false, effective: false });
    expect(reconnectChoice({ AutoReconnect: "true" }, false)).toMatchObject({ own: true, effective: true });
  });

  // 3.3.0 (16/12/2026): o Nexus saiu; nada mais liga a reconexão por cima da escolha da conta.
  it("nothing forces it on over the account's choice", () => {
    expect(reconnectChoice({ AutoReconnect: "false" }, false)).toMatchObject({ own: false, effective: false });
    expect("nexusForced" in reconnectChoice({}, true)).toBe(false);
  });

  it("an unknown value counts as no choice", () => {
    expect(reconnectChoice({ AutoReconnect: "yes" }, true).own).toBeNull();
  });
});

describe("fieldsWithReconnect", () => {
  it("writes the choice and keeps the other fields", () => {
    expect(fieldsWithReconnect({ RobloxVersion: "LIVE:abc" }, false)).toEqual({
      RobloxVersion: "LIVE:abc",
      AutoReconnect: "false",
    });
  });

  it("null removes the field (back to the default) without touching the original", () => {
    const original = { AutoReconnect: "true", Other: "x" };
    expect(fieldsWithReconnect(original, null)).toEqual({ Other: "x" });
    expect(original.AutoReconnect).toBe("true");
  });
});

/** A etiqueta curta da reconexão (Session, 07/12/2026): a tentativa à parte, o resto no tooltip. */
describe("autoReconnectTag", () => {
  it("says what is happening in a word or two and keeps the attempt apart while it still tries", () => {
    const waiting = autoReconnectTag(
      entry({ phase: "waiting", attempt: 2, nextAttemptAtMs: NOW + 12_000, error: "The client was closed" }),
      NOW,
      t
    );
    expect(waiting).toMatchObject({ label: "Reconnecting", attempt: 2, tone: "warn" });
    expect(waiting.full).toBe("Reconnecting in 12 s (attempt 2). The client was closed");
    expect(autoReconnectTag(entry({ phase: "waitingForInternet" }), NOW, t).label).toBe("No internet");
    expect(autoReconnectTag(entry({ phase: "waitingForMemory" }), NOW, t).label).toBe("Low memory");
    expect(autoReconnectTag(entry({ phase: "waitingForLaunchQueue" }), NOW, t).label).toBe("Queued");
  });

  it("a finished reconnect has no attempt number and is red", () => {
    expect(autoReconnectTag(entry({ phase: "gaveUp", attempt: 5 }), NOW, t)).toMatchObject({
      label: "Gave up",
      attempt: null,
      tone: "bad",
    });
    expect(autoReconnectTag(entry({ phase: "stopped", reason: "banned" }), NOW, t).label).toBe("Banned");
    expect(autoReconnectTag(entry({ phase: "stopped", reason: "joinedElsewhere" }), NOW, t).label).toBe("Elsewhere");
    expect(autoReconnectTag(entry({ phase: "stopped", reason: "sessionExpired" }), NOW, t).label).toBe("Stopped");
  });

  it("a reconnect turned off mid-attempt says so in the full text only", () => {
    const tag = autoReconnectTag(entry({ phase: "launching", attempt: 3 }), NOW, t, true);
    expect(tag.label).toBe("Reconnecting");
    expect(tag.full).toContain("Turned off: it stops after the attempt in progress.");
  });
});
