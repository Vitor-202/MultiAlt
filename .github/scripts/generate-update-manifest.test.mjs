import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { pushManifests } from "./generate-update-manifest.mjs";
import { ALL_UPDATE_MANIFEST_CHANNELS } from "./update-manifest-platforms.mjs";

const manifest = (version, file) => ({
  version,
  notes: "n",
  pub_date: "2026-11-27T10:00:00Z",
  platforms: { "windows-x86_64-msi": { signature: "s", url: `https://github.com/o/r/releases/download/v${version}/${file}` } },
});
const entries = (version) => [{ edition: "standard", manifest: manifest(version, "MultiAlt-Setup.msi") }];

/** Repositório "remoto" de mentira: uma pasta bare em disco. */
function withRemote(run) {
  const dir = mkdtempSync(path.join(tmpdir(), "multialt-remote-"));
  try {
    const bare = path.join(dir, "remote.git");
    execFileSync("git", ["init", "--quiet", "--bare", "-b", "main", bare]);
    return run(bare, dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
/**
 * Um remoto que já tem a 3.0.1 publicada, feito uma vez só: cada `pushManifests` são ~10 processos do git, e repetir a
 * primeira publicação em cada teste fazia a pasta estourar os 15 s com a máquina cheia. Os testes que precisam do
 * ponto de partida copiam a pasta em vez de publicar de novo.
 */
let seeded;
beforeAll(() => {
  seeded = mkdtempSync(path.join(tmpdir(), "multialt-seed-"));
  const bare = path.join(seeded, "remote.git");
  execFileSync("git", ["init", "--quiet", "--bare", "-b", "main", bare]);
  pushManifests({ remote: bare, version: "3.0.1", entries: entries("3.0.1") });
});
afterAll(() => rmSync(seeded, { recursive: true, force: true }));

/** Como `withRemote`, mas o remoto já começa com a 3.0.1. */
function withSeededRemote(run) {
  const dir = mkdtempSync(path.join(tmpdir(), "multialt-remote-"));
  try {
    const bare = path.join(dir, "remote.git");
    cpSync(path.join(seeded, "remote.git"), bare, { recursive: true });
    return run(bare, dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
const git = (bare, ...args) => execFileSync("git", ["--git-dir", bare, ...args], { encoding: "utf8" });

describe("pushManifests", () => {
  it("writes the four channels in ONE commit and ONE push", () =>
    withRemote((bare) => {
      pushManifests({ remote: bare, version: "3.0.1", entries: entries("3.0.1") });
      const log = git(bare, "log", "--format=%s", "update-manifests").trim().split("\n");
      expect(log).toHaveLength(1);
      expect(log[0]).toContain("3.0.1");
      const files = git(bare, "ls-tree", "-r", "--name-only", "update-manifests").trim().split("\n");
      for (const channel of ALL_UPDATE_MANIFEST_CHANNELS) expect(files).toContain(`${channel}/latest.json`);
      // A antiga completa instalada lê o `-nexus-ws`: recebe o instalador da edição única.
      const full = JSON.parse(git(bare, "show", "update-manifests:stable-nexus-ws/latest.json"));
      expect(full.platforms["windows-x86_64-msi"].url).toMatch(/MultiAlt-Setup\.msi$/);
      const std = JSON.parse(git(bare, "show", "update-manifests:beta/latest.json"));
      expect(std.platforms["windows-x86_64-msi"].url).toMatch(/MultiAlt-Setup\.msi$/);
    }));

  it("is idempotent: the same manifests again make no commit", () =>
    withSeededRemote((bare) => {
      pushManifests({ remote: bare, version: "3.0.1", entries: entries("3.0.1") });
      expect(git(bare, "rev-list", "--count", "update-manifests").trim()).toBe("1");
    }));

  it("a new version adds exactly one more commit touching all four channels", () =>
    withSeededRemote((bare) => {
      pushManifests({ remote: bare, version: "3.0.2", entries: entries("3.0.2") });
      expect(git(bare, "rev-list", "--count", "update-manifests").trim()).toBe("2");
      const changed = git(bare, "diff", "--name-only", "update-manifests~1", "update-manifests").trim().split("\n");
      expect(changed.sort()).toEqual(ALL_UPDATE_MANIFEST_CHANNELS.map((c) => `${c}/latest.json`).sort());
    }));

  it("a failing push (remote gone) throws, so the workflow step fails", () => {
    expect(() => pushManifests({ remote: path.join(tmpdir(), "multialt-does-not-exist.git"), version: "3.0.1", entries: entries("3.0.1") })).toThrow();
  });
});
