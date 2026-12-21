import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  IDLE_CHECK_EVERY_MS,
  IDLE_DAYS,
  RECHECK_EVERY_DAYS,
  nextIdleCheckDelayMs,
  pickIdleAccountsToCheck,
  sessionCheckOn,
} from "./idleSessionCheck";

const DAY = 86_400_000;
const NOW = Date.UTC(2026, 11, 21, 12, 0, 0);
const iso = (daysAgo: number) => new Date(NOW - daysAgo * DAY).toISOString().replace("Z", "");

const account = (id: number, extra: Record<string, unknown> = {}) =>
  ({ UserID: id, LastUse: iso(30), Valid: true, Fields: {}, ...extra }) as never;

describe("a passada automática só confere a sessão de conta parada", () => {
  const base = { now: NOW, running: new Set<number>(), inGame: new Set<number>(), lastCheckedAt: new Map<number, number>() };

  it("pega a conta parada há 20 dias ou mais", () => {
    expect(IDLE_DAYS).toBe(20);
    expect(pickIdleAccountsToCheck([account(1), account(2, { LastUse: iso(19) })], base)).toEqual([1]);
  });

  it("pula conta com cliente aberto, em jogo, sem renovar e já marcada inválida", () => {
    const accounts = [
      account(1),
      account(2),
      account(3),
      account(4, { Fields: { NoCookieRefresh: "true" } }),
      account(5, { Valid: false }),
    ];
    const picked = pickIdleAccountsToCheck(accounts, { ...base, running: new Set([1]), inGame: new Set([2]) });
    expect(picked).toEqual([3]);
  });

  it("não repete a conta conferida há menos de 7 dias", () => {
    expect(RECHECK_EVERY_DAYS).toBe(7);
    const lastCheckedAt = new Map([
      [1, NOW - 6 * DAY],
      [2, NOW - 8 * DAY],
    ]);
    expect(pickIdleAccountsToCheck([account(1), account(2)], { ...base, lastCheckedAt })).toEqual([2]);
  });
});

/**
 * A trava do frontend (21/12/2026): renovar a sessão (`refresh_cookie`) derruba a conta
 * de todas as outras sessões e o Roblox vê isso como anômalo. Só o clique da pessoa chama.
 */
describe("o ritmo da passada automática", () => {
  it("é uma conta a cada 5 minutos, com variação de até 20% para cada lado", () => {
    expect(IDLE_CHECK_EVERY_MS).toBe(5 * 60_000);
    expect(nextIdleCheckDelayMs(0)).toBe(4 * 60_000);
    expect(nextIdleCheckDelayMs(0.5)).toBe(5 * 60_000);
    expect(nextIdleCheckDelayMs(1)).toBe(6 * 60_000);
    for (let i = 0; i < 50; i++) {
      const delay = nextIdleCheckDelayMs(Math.random());
      expect(delay).toBeGreaterThanOrEqual(4 * 60_000);
      expect(delay).toBeLessThanOrEqual(6 * 60_000);
    }
  });
});

describe("um interruptor só para a conferência de sessão", () => {
  /** 3.3.1: o antigo `AutoCookieRefresh` nasce "true" para todo mundo, então ele não pode religar quem desligou. */
  it("de fábrica (nada gravado, ou só o antigo no padrão) fica ligado", () => {
    expect(sessionCheckOn(undefined, undefined)).toBe(true);
    expect(sessionCheckOn(undefined, "true")).toBe(true);
    expect(sessionCheckOn("", "true")).toBe(true);
  });

  it("quem desligou de propósito continua com ele desligado, mesmo com o antigo ainda em true", () => {
    expect(sessionCheckOn("false", "true")).toBe(false);
    expect(sessionCheckOn("false", undefined)).toBe(false);
    expect(sessionCheckOn("false", "false")).toBe(false);
  });

  it("só o antigo desligado, sem nada no novo, também vale como desligado", () => {
    expect(sessionCheckOn(undefined, "false")).toBe(false);
    expect(sessionCheckOn("", "false")).toBe(false);
  });

  it("o novo ligado de propósito vence o antigo", () => {
    expect(sessionCheckOn("true", "false")).toBe(true);
    expect(sessionCheckOn("true", "true")).toBe(true);
  });
});

describe("nada automático na tela renova a sessão", () => {
  const files: string[] = [];
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (/\.(ts|tsx)$/.test(name) && !/\.test\.(ts|tsx)$/.test(name)) files.push(p);
    }
  };
  walk(join(__dirname, ".."));

  it("só o store chama refresh_cookie, e só em refreshCookie e refreshCookies", () => {
    const callers = files.filter((f) => /["']refresh_cookie["']/.test(readFileSync(f, "utf8")));
    expect(callers.map((f) => f.replace(/\\/g, "/").split("/src/")[1])).toEqual(["store.tsx"]);
    const store = readFileSync(join(__dirname, "..", "store.tsx"), "utf8");
    const owners = [...store.matchAll(/async function (\w+)\([^)]*\)[^{]*\{(?:(?!\nasync function |\n  async function )[\s\S])*?["']refresh_cookie["']/g)].map((m) => m[1]);
    expect(owners.sort()).toEqual(["refreshCookie", "refreshCookies"]);
  });

  it("a passada automática de cookies não chama a renovação", () => {
    const store = readFileSync(join(__dirname, "..", "store.tsx"), "utf8");
    const start = store.indexOf("// ── Conferência automática de sessão");
    const end = store.indexOf("// ── Watcher");
    expect(start).toBeGreaterThan(0);
    expect(end).toBeGreaterThan(start);
    const block = store.slice(start, end);
    expect(block).not.toMatch(/refreshCookie|refresh_cookie/);
    expect(block).toMatch(/recheck_account_session/);
  });

  it("quem chama refreshCookie (a função) é só a tela de segurança da conta", () => {
    const callers = files.filter((f) => /\brefreshCookie\(/.test(readFileSync(f, "utf8").replace(/async function refreshCookie\(/, "")));
    expect(callers.map((f) => f.replace(/\\/g, "/").split("/src/")[1])).toEqual(["components/dialogs/accountUtils/SecurityTab.tsx"]);
  });
});
