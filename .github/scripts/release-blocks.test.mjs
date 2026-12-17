import { describe, expect, it } from "vitest";
import { RELEASE_BLOCKS, blocksOf, timeoutFor, timesTable } from "./release-blocks.mjs";

describe("release blocks catalog", () => {
  it("every block has a sane range", () => {
    expect(RELEASE_BLOCKS.length).toBeGreaterThan(10);
    for (const b of RELEASE_BLOCKS) {
      expect(b.minutes[0], b.id).toBeGreaterThan(0);
      expect(b.minutes[0], b.id).toBeLessThanOrEqual(b.minutes[1]);
      expect([1, 2, 3, 4], b.id).toContain(b.phase);
    }
  });

  it("ids are unique", () => {
    const ids = RELEASE_BLOCKS.map((b) => b.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("timeout is twice the slow end", () => {
    expect(timeoutFor("build-padrao")).toBe(34);
    expect(timeoutFor("meta")).toBe(4);
  });

  it("unknown id throws", () => {
    expect(() => timeoutFor("x")).toThrow(/unknown release block/i);
  });

  it("table flags slow and failed blocks", () => {
    const slow = timesTable([{ id: "build-padrao", minutes: 20, conclusion: "success" }]);
    expect(slow).toContain("LENTO");
    expect(slow).toContain("build-padrao | previsto 8–17 | levou 20");
    expect(timesTable([{ id: "build-padrao", minutes: 5, conclusion: "failure" }])).toContain("falhou");
    expect(timesTable([{ id: "build-padrao", minutes: 9, conclusion: "success" }])).toMatch(/\| ok$/);
    expect(timesTable([{ id: "build-padrao", minutes: 9, conclusion: "success" }, { id: "meta", minutes: 1, conclusion: "success" }]).split("\n")).toHaveLength(2);
  });

  it("the single PRO edition has its build, open, stack, check and scan, and no full-edition block is left", () => {
    expect(RELEASE_BLOCKS.filter((b) => /completa/.test(b.id) || b.edition === "full")).toEqual([]);
    for (const edition of ["standard"]) {
      const suffix = "padrao";
      for (const kind of ["build", "abrir", "pilha", "canario", "scan"]) {
        const b = RELEASE_BLOCKS.find((x) => x.id === `${kind}-pro-${suffix}`);
        expect(b, `${kind}-pro-${suffix}`).toBeDefined();
        expect(b.product).toBe("pro");
        expect(b.where).toBe("runner");
        expect(b.edition).toBe(edition);
      }
    }
  });

  it("free GitHub blocks are open, PRO blocks are runner", () => {
    expect(RELEASE_BLOCKS.filter((b) => b.product === "pro").every((b) => b.where === "runner")).toBe(true);
    expect(RELEASE_BLOCKS.some((b) => b.product === "pro" && b.where === "open")).toBe(false);
    expect(blocksOf("free", "open").length).toBeGreaterThan(5);
    expect(blocksOf("free").every((b) => b.product === "free")).toBe(true);
    expect(blocksOf("pro", "runner").length).toBe(blocksOf("pro").length);
  });

  it("no private-check block runs on the open repo", () => {
    expect(RELEASE_BLOCKS.filter((b) => b.where === "open").some((b) => /canario/.test(b.id))).toBe(false);
    expect(RELEASE_BLOCKS.find((b) => b.id === "canario-gratis").where).toBe("pc");
  });
});
