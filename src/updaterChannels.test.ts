import { describe, expect, it } from "vitest";
import * as channels from "./updaterChannels";
import {
  getUpdaterSkipVersionKey,
  normalizeUpdaterFeatureChannel,
  normalizeUpdaterReleaseChannel,
  isProEdition,
  normalizeAppEdition,
  UPDATER_RELEASE_CHANNEL,
} from "./updaterChannels";

describe("normalizeUpdaterReleaseChannel", () => {
  it("only recognizes 'stable', case-insensitively", () => {
    expect(normalizeUpdaterReleaseChannel("stable")).toBe("stable");
    expect(normalizeUpdaterReleaseChannel("STABLE")).toBe("stable");
  });

  it("defaults everything else to beta", () => {
    expect(normalizeUpdaterReleaseChannel("beta")).toBe("beta");
    expect(normalizeUpdaterReleaseChannel("nightly")).toBe("beta");
    expect(normalizeUpdaterReleaseChannel("")).toBe("beta");
    expect(normalizeUpdaterReleaseChannel(null)).toBe("beta");
    expect(normalizeUpdaterReleaseChannel(undefined)).toBe("beta");
    expect(normalizeUpdaterReleaseChannel(" stable ")).toBe("beta");
  });
});

/**
 * Uma edição só desde a 3.3.0 (decisão do dono, 16/12/2026). Um INI antigo pode
 * guardar a escolha da antiga completa (`nexus-ws`, `nexus`, `full`): ela vira a
 * edição única, e o app nunca mais consulta o canal `-nexus-ws`.
 */
describe("single edition", () => {
  it("reads every old free edition name as the single edition", () => {
    for (const raw of ["nexus-ws", "nexus", "full", "FULL", "standard", "whatever", "", null, undefined]) {
      expect(normalizeUpdaterFeatureChannel(raw)).toBe("standard");
    }
  });

  it("never lets a PRO edition into the free updater channel", () => {
    expect(normalizeUpdaterFeatureChannel("pro")).toBe("standard");
    expect(normalizeUpdaterFeatureChannel("pro-standard")).toBe("standard");
  });

  it("reads both old PRO edition names as the single PRO edition", () => {
    for (const raw of ["pro", "PRO", "pro-standard", "pro-full", "pro-nexus-ws"]) {
      expect(normalizeAppEdition(raw)).toBe("pro");
    }
    for (const raw of ["nexus-ws", "full", "", undefined]) expect(normalizeAppEdition(raw)).toBe("standard");
    expect(isProEdition("pro")).toBe(true);
    expect(isProEdition("standard")).toBe(false);
  });

  it("has no edition choice left", () => {
    const exported = Object.keys(channels);
    for (const gone of ["APP_EDITIONS", "editionSwitchKind", "installedProEdition", "isFullEdition", "resolveUpdaterFeatureChannel"]) {
      expect(exported).not.toContain(gone);
    }
  });
});

describe("getUpdaterSkipVersionKey", () => {
  it("namespaces the skipped version per channel pair", () => {
    expect(getUpdaterSkipVersionKey("beta", "standard")).toBe("skipped-update-version:beta:standard");
    expect(getUpdaterSkipVersionKey("stable", "standard")).toBe("skipped-update-version:stable:standard");
  });
});

describe("UPDATER_RELEASE_CHANNEL", () => {
  // Sem Beta × Stable na tela, quem tinha escolhido stable ficaria preso nele.
  // O beta também lê o stable (fica com a mais nova).
  it("is beta, the channel that also reads stable", () => {
    expect(UPDATER_RELEASE_CHANNEL).toBe("beta");
  });
});
