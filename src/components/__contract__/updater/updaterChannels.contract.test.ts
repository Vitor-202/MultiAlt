/**
 * B12 contract: the updater channel vocabulary on the front
 * (`src/updaterChannels.ts`) and the updater configuration the signature check
 * depends on (`src-tauri/tauri.conf.json`). See
 * docs/gpl-rewrite/specs/B12-updater.md, §3 and §4. Must keep passing after
 * the rewrite.
 */
import { describe, expect, expectTypeOf, it } from "vitest";
import { readFileSync } from "node:fs";
import path from "node:path";

import * as channels from "../../../updaterChannels";
import {
  UPDATER_RELEASE_CHANNEL,
  getUpdaterSkipVersionKey,
  isProEdition,
  normalizeAppEdition,
  normalizeUpdaterFeatureChannel,
  normalizeUpdaterReleaseChannel,
  type AppEdition,
  type ProEdition,
  type UpdaterFeatureChannel,
  type UpdaterReleaseChannel,
} from "../../../updaterChannels";

describe("updaterChannels — exported surface", () => {
  it("exports exactly the names other modules import", () => {
    expect(Object.keys(channels).sort()).toEqual(
      [
        "UPDATER_RELEASE_CHANNEL",
        "getUpdaterSkipVersionKey",
        "isProEdition",
        "normalizeAppEdition",
        "normalizeUpdaterFeatureChannel",
        "normalizeUpdaterReleaseChannel",
      ].sort()
    );
  });

  // 3.3.0 (16/12/2026): one edition, free or PRO.
  it("keeps the channel and edition types", () => {
    expectTypeOf<UpdaterReleaseChannel>().toEqualTypeOf<"beta" | "stable">();
    expectTypeOf<UpdaterFeatureChannel>().toEqualTypeOf<"standard">();
    expectTypeOf<ProEdition>().toEqualTypeOf<"pro">();
    expectTypeOf<AppEdition>().toEqualTypeOf<"standard" | "pro">();
  });
});

describe("release channel", () => {
  it("is always beta (the channel that also reads stable)", () => {
    expect(UPDATER_RELEASE_CHANNEL).toBe("beta");
  });

  it.each([
    ["stable", "stable"],
    ["STABLE", "stable"],
    ["Stable", "stable"],
    ["beta", "beta"],
    ["", "beta"],
    [null, "beta"],
    [undefined, "beta"],
    ["nightly", "beta"],
    [" stable", "beta"], // not trimmed
  ])("normalizeUpdaterReleaseChannel(%j) = %s", (input, expected) => {
    expect(normalizeUpdaterReleaseChannel(input as string | null | undefined)).toBe(expected);
  });
});

describe("feature channel (the single free edition)", () => {
  it.each([
    ["standard"],
    // The old complete edition reads as the single one.
    ["nexus-ws"],
    ["NEXUS-WS"],
    ["nexus"],
    ["full"],
    [""],
    [null],
    [undefined],
    ["whatever"],
    // A PRO edition never reaches the free channel vocabulary.
    ["pro"],
    ["pro-standard"],
    ["pro-full"],
  ])("normalizeUpdaterFeatureChannel(%j) = standard", (input) => {
    expect(normalizeUpdaterFeatureChannel(input as string | null | undefined)).toBe("standard");
  });

  it("the skipped version is stored per release and feature channel pair", () => {
    expect(getUpdaterSkipVersionKey("beta", "standard")).toBe("skipped-update-version:beta:standard");
    expect(getUpdaterSkipVersionKey("stable", "standard")).toBe("skipped-update-version:stable:standard");
  });
});

describe("the two editions (free and PRO)", () => {
  it("knows which is PRO", () => {
    expect(isProEdition("pro")).toBe(true);
    expect(isProEdition("standard")).toBe(false);
  });

  it.each([
    ["pro", "pro"],
    ["PRO", "pro"],
    // The old PRO standard edition and the backend's aliases are the single PRO edition.
    ["pro-standard", "pro"],
    ["Pro-Standard", "pro"],
    ["pro-full", "pro"],
    ["PRO-NEXUS-WS", "pro"],
    ["nexus-ws", "standard"],
    ["nexus", "standard"],
    ["full", "standard"],
    ["standard", "standard"],
    ["", "standard"],
    [null, "standard"],
    [undefined, "standard"],
    [" pro", "standard"], // not trimmed
  ])("normalizeAppEdition(%j) = %s", (input, expected) => {
    expect(normalizeAppEdition(input as string | null | undefined)).toBe(expected);
  });
});

/**
 * The signature check is done by the Tauri updater plugin against the public
 * key in tauri.conf.json; the app never sets a key of its own. Endpoints stay
 * empty there because the backend sets them per check (B12 spec §4, §5).
 */
describe("updater configuration the signature check depends on", () => {
  const conf = JSON.parse(
    readFileSync(path.resolve(__dirname, "../../../../src-tauri/tauri.conf.json"), "utf8")
  ) as {
    bundle: { createUpdaterArtifacts?: unknown };
    plugins: { updater: { pubkey: string; endpoints: unknown[]; windows?: { installMode?: string } } };
  };

  it("carries this project's minisign public key", () => {
    const decoded = Buffer.from(conf.plugins.updater.pubkey, "base64").toString("utf8");
    const [comment, key] = decoded.trim().split("\n");
    expect(comment).toBe("untrusted comment: minisign public key: AD1DD89E1B8A1055");
    expect(key).toMatch(/^RW[A-Za-z0-9+/]{54}$/);
  });

  it("has no static endpoint (the backend chooses one per check)", () => {
    expect(conf.plugins.updater.endpoints).toEqual([]);
  });

  it("installs quietly and publishes signed update artifacts", () => {
    expect(conf.plugins.updater.windows?.installMode).toBe("quiet");
    expect(conf.bundle.createUpdaterArtifacts).toBe(true);
  });
});
