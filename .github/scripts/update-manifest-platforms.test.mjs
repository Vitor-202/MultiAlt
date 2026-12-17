import { describe, expect, it } from "vitest";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  ALL_UPDATE_MANIFEST_CHANNELS,
  STABLE_MSI_NAME,
  msiOnlyPlatforms,
  updateManifestChannels,
  writeChannelManifests,
} from "./update-manifest-platforms.mjs";

const MSI = { signature: "sig-msi", url: "https://example/app.msi" };
const NSIS = { signature: "sig-nsis", url: "https://example/app-setup.exe" };

describe("msiOnlyPlatforms", () => {
  it("keeps only the msi key", () => {
    expect(
      msiOnlyPlatforms({
        "windows-x86_64": MSI,
        "windows-x86_64-msi": MSI,
        "windows-x86_64-nsis": NSIS,
      })
    ).toEqual({ "windows-x86_64-msi": MSI });
  });

  it("drops the generic key even when it points at the msi", () => {
    // A chave generica e a que um app sem formato conhecido (portatil, ou um
    // NSIS antigo sem a chave dele) usaria: mandar o MSI para ele instalaria
    // uma segunda copia ao lado da atual.
    expect(Object.keys(msiOnlyPlatforms({ "windows-x86_64": MSI, "windows-x86_64-msi": MSI }))).toEqual([
      "windows-x86_64-msi",
    ]);
  });

  it("takes the generic key as the msi when only it exists and it is an .msi", () => {
    expect(msiOnlyPlatforms({ "windows-x86_64": MSI })).toEqual({ "windows-x86_64-msi": MSI });
  });

  it("refuses a manifest without the msi", () => {
    expect(() => msiOnlyPlatforms({ "windows-x86_64": NSIS, "windows-x86_64-nsis": NSIS })).toThrow(/msi/i);
  });

  it("refuses an msi entry pointing at something that is not an .msi", () => {
    expect(() => msiOnlyPlatforms({ "windows-x86_64-msi": NSIS })).toThrow(/\.msi/);
  });
});

describe("STABLE_MSI_NAME", () => {
  it("is the fixed name the README download button links to", () => {
    expect(STABLE_MSI_NAME).toBe("MultiAlt-Setup.msi");
  });
});

/**
 * Um setup só na release (pedido do dono, 03/10/2026): o `MultiAlt_<v>_x64_en-US.msi`
 * que o tauri-action sobe é o mesmo arquivo do `MultiAlt-Setup.msi` (mesmo
 * sha256), então ele sai da release e o updater passa a baixar o de nome fixo.
 * A assinatura é a do conteúdo, então continua valendo.
 */
describe("msiOnlyPlatforms aponta o updater para o setup de nome fixo", () => {
  const versioned = {
    signature: "sig-msi",
    url: "https://github.com/luanmacea/MultiAlt/releases/download/v1.0.0/MultiAlt_1.0.0_x64_en-US.msi",
  };

  it("troca o nome do arquivo e mantém a tag e a assinatura", () => {
    expect(msiOnlyPlatforms({ "windows-x86_64-msi": versioned })).toEqual({
      "windows-x86_64-msi": {
        signature: "sig-msi",
        url: "https://github.com/luanmacea/MultiAlt/releases/download/v1.0.0/MultiAlt-Setup.msi",
      },
    });
  });

  it("deixa como está o MSI da versão completa (outro arquivo)", () => {
    const full = {
      signature: "sig-full",
      url: "https://github.com/luanmacea/MultiAlt/releases/download/v1.0.0/MultiAlt_1.0.0_Full-Setup.msi",
    };
    expect(msiOnlyPlatforms({ "windows-x86_64-msi": full })).toEqual({ "windows-x86_64-msi": full });
  });
});

/**
 * Toda release escreve os quatro manifestos (15/11/2026). Desde a 3.3.0 há uma
 * edição só, e ela escreve os quatro, inclusive os `-nexus-ws` que a antiga
 * completa instalada lê (migração por canal em single-edition-migration.test.mjs).
 */
describe("updateManifestChannels", () => {
  it("a edição única escreve os quatro canais, sem repetir", () => {
    expect(updateManifestChannels("standard")).toEqual(["stable", "beta", "stable-nexus-ws", "beta-nexus-ws"]);
    expect([...ALL_UPDATE_MANIFEST_CHANNELS].sort()).toEqual(["beta", "beta-nexus-ws", "stable", "stable-nexus-ws"]);
  });

  it("recusa edição desconhecida em vez de escrever num canal errado", () => {
    expect(() => updateManifestChannels("")).toThrow(/edition/i);
    expect(() => updateManifestChannels("beta")).toThrow(/edition/i);
    expect(() => updateManifestChannels("full")).toThrow(/edition/i);
  });
});

describe("writeChannelManifests", () => {
  it("grava o mesmo latest.json em cada canal", () => {
    const dir = mkdtempSync(path.join(tmpdir(), "manifests-test-"));
    try {
      const manifest = { version: "3.0.0", notes: "n", pub_date: "2026-11-15T00:00:00Z", platforms: {} };
      const written = writeChannelManifests(dir, ["stable", "beta"], manifest);
      expect(written).toEqual(["stable/latest.json", "beta/latest.json"]);
      for (const channel of ["stable", "beta"]) {
        const text = readFileSync(path.join(dir, channel, "latest.json"), "utf8");
        expect(JSON.parse(text)).toEqual(manifest);
        expect(text.endsWith("\n")).toBe(true);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("não aceita lista vazia (nada escrito pareceria sucesso)", () => {
    expect(() => writeChannelManifests(tmpdir(), [], {})).toThrow(/channel/i);
  });
});

describe("manifest for a release that was a draft", () => {
  const TAG = "v3.0.1-beta";
  it("rewrites the draft untagged URLs to the final public ones (and the stable MSI name)", async () => {
    const { buildEditionManifest } = await import("./update-manifest-platforms.mjs");
    const base = {
      version: "3.0.1",
      pub_date: "2026-11-27T10:00:00Z",
      platforms: {
        "windows-x86_64-msi": { signature: "s", url: "https://github.com/o/r/releases/download/untagged-abc123/MultiAlt_3.0.1_x64_en-US.msi" },
        "windows-x86_64": { signature: "s", url: "https://github.com/o/r/releases/download/untagged-abc123/MultiAlt_3.0.1_x64_en-US.msi" },
      },
    };
    const m = buildEditionManifest({ base, repository: "o/r", tag: TAG, release: { body: "notes" } });
    expect(m.version).toBe("3.0.1-beta");
    expect(m.notes).toBe("notes");
    expect(Object.keys(m.platforms)).toEqual(["windows-x86_64-msi"]);
    expect(m.platforms["windows-x86_64-msi"].url).toBe(`https://github.com/o/r/releases/download/${TAG}/MultiAlt-Setup.msi`);
    expect(JSON.stringify(m)).not.toMatch(/untagged/);
  });

  it("keeps the full edition installer name", async () => {
    const { buildEditionManifest } = await import("./update-manifest-platforms.mjs");
    const base = { platforms: { "windows-x86_64-msi": { signature: "s", url: "https://github.com/o/r/releases/download/v3.0.1/MultiAlt_3.0.1_Full-Setup.msi" } } };
    const m = buildEditionManifest({ base, repository: "o/r", tag: "v3.0.1", release: {} });
    expect(m.platforms["windows-x86_64-msi"].url).toBe("https://github.com/o/r/releases/download/v3.0.1/MultiAlt_3.0.1_Full-Setup.msi");
  });

  it("rebuilds the manifest from the signature the published release keeps", async () => {
    const { rebuildBaseManifest, signatureAssetName, buildEditionManifest } = await import("./update-manifest-platforms.mjs");
    expect(signatureAssetName("standard", TAG)).toBe("zz-MultiAlt_3.0.1_x64_en-US.msi.sig");
    const std = buildEditionManifest({ base: rebuildBaseManifest({ edition: "standard", repository: "o/r", tag: TAG, signature: " sig ", publishedAt: "2026-11-27T12:00:00Z" }), repository: "o/r", tag: TAG, release: { body: "b" } });
    expect(std.platforms["windows-x86_64-msi"]).toEqual({ signature: "sig", url: `https://github.com/o/r/releases/download/${TAG}/MultiAlt-Setup.msi` });
    expect(std.pub_date).toBe("2026-11-27T12:00:00Z");
    expect(() => signatureAssetName("full", TAG)).toThrow(/edition/i);
  });

});
