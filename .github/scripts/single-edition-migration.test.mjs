// Uma edição só (3.3.0, decisão do dono de 16/12/2026): toda versão grátis instalada, Padrão ou Completa, em
// `stable` ou `beta`, consulta um `<canal>/latest.json` congelado. A publicação da edição única tem de escrever
// os quatro com o MESMO instalador e a mesma assinatura. Os endereços vêm do arquivo que o teste do updater
// (Rust) e o do servidor de licenças também leem.
import { describe, expect, it } from "vitest";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  ALL_UPDATE_MANIFEST_CHANNELS,
  buildEditionManifest,
  rebuildBaseManifest,
  updateManifestChannels,
  writeChannelManifests,
} from "./update-manifest-platforms.mjs";
import { EDITIONS } from "./generate-update-manifest.mjs";

const LEGACY = JSON.parse(
  readFileSync(new URL("../../src-tauri/src/commands/__contract__/fixtures/legacy_update_endpoints.json", import.meta.url), "utf8"),
);
const FREE = LEGACY.installed.filter((i) => i.manifest);
const TAG = "v3.3.0";
const REPO = "luanmacea/MultiAlt";

function publishInto(dir) {
  const entries = EDITIONS.map((edition) => ({
    edition,
    manifest: buildEditionManifest({
      base: rebuildBaseManifest({ edition, repository: REPO, tag: TAG, signature: "SIG-3.3.0", publishedAt: "2026-12-19T12:00:00Z" }),
      repository: REPO,
      tag: TAG,
      release: { body: "Removed features." },
    }),
  }));
  return entries.flatMap(({ edition, manifest }) => writeChannelManifests(dir, updateManifestChannels(edition), manifest));
}

describe("single edition: every installed free build reaches 3.3.0", () => {
  it("the fixture covers standard and nexus-ws on stable and beta, under the public manifest root", () => {
    expect(FREE.map((i) => `${i.edition}/${i.release}`).sort()).toEqual(
      ["nexus-ws/beta", "nexus-ws/stable", "standard/beta", "standard/stable"],
    );
    for (const i of FREE) expect(i.url).toBe(`${LEGACY.freeManifestRoot}/${i.manifest}`);
  });

  it("publishes one edition only", () => {
    expect(EDITIONS).toEqual(["standard"]);
  });

  it("writes every legacy address with the same installer, version and signature", () => {
    const dir = mkdtempSync(path.join(tmpdir(), "single-edition-"));
    try {
      const written = publishInto(dir);
      expect([...written].sort()).toEqual(FREE.map((i) => i.manifest).sort());
      expect([...ALL_UPDATE_MANIFEST_CHANNELS].sort()).toEqual(FREE.map((i) => i.manifest.split("/")[0]).sort());
      const texts = FREE.map((i) => readFileSync(path.join(dir, i.manifest), "utf8"));
      expect(new Set(texts).size).toBe(1);
      const m = JSON.parse(texts[0]);
      expect(m.version).toBe("3.3.0");
      expect(Object.keys(m.platforms)).toEqual(["windows-x86_64-msi"]);
      expect(m.platforms["windows-x86_64-msi"]).toEqual({
        signature: "SIG-3.3.0",
        url: `https://github.com/${REPO}/releases/download/${TAG}/MultiAlt-Setup.msi`,
      });
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("no longer knows a separate full edition", () => {
    expect(() => updateManifestChannels("full")).toThrow(/edition/i);
  });
});
