import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * 3.3.1: os dois caminhos que renovam o cookie da conta (e por isso a desconectam dos
 * outros aparelhos) só rodam depois de uma confirmação que a pessoa respondeu.
 */
describe("SecurityTab: signing out of other sessions asks first", () => {
  const source = readFileSync(path.join(process.cwd(), "src", "components", "dialogs", "accountUtils", "SecurityTab.tsx"), "utf8");
  const body = source.slice(source.indexOf("async function signOutOthers()"));

  it("asks before the first refresh", () => {
    const ask = body.indexOf("await confirm(t(\"End every other session of this account?\"))");
    const refresh = body.indexOf("store.refreshCookie(userId)");
    expect(ask).toBeGreaterThan(-1);
    expect(refresh).toBeGreaterThan(ask);
  });

  it("asks again, with the reason, before forcing it on an account that is in game", () => {
    const ask = body.indexOf("This account is in game right now. Ending its other sessions can disconnect it. Continue?");
    const forced = body.indexOf("store.refreshCookie(userId, true)");
    expect(ask).toBeGreaterThan(-1);
    expect(forced).toBeGreaterThan(ask);
    expect(body.slice(ask, forced)).toContain("if (!playing) return;");
  });
});
