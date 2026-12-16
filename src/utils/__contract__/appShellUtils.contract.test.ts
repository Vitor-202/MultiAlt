/**
 * B15 contract: the small, fully inherited helpers of the app shell
 * (docs/gpl-rewrite/specs/B15-app-shell.md §3): `isWindowsPlatform`,
 * `isMultiRobloxCloseProcessError` and the build-time feature flags.
 */
import { afterEach, describe, expect, it, vi } from "vitest";

import { isWindowsPlatform } from "../platform";
import { isMultiRobloxCloseProcessError } from "../robloxErrors";
import type { PlatformCapabilities } from "../../types";

const caps = (os: string) => ({ os }) as unknown as PlatformCapabilities;

describe("isWindowsPlatform", () => {
  const realAgent = navigator.userAgent;
  function setAgent(value: string) {
    Object.defineProperty(navigator, "userAgent", { value, configurable: true });
  }
  afterEach(() => setAgent(realAgent));

  it("trusts the backend's os when it reports one", () => {
    setAgent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    expect(isWindowsPlatform(caps("windows"))).toBe(true);
    expect(isWindowsPlatform(caps("macos"))).toBe(false);
    expect(isWindowsPlatform(caps("linux"))).toBe(false);
  });

  it("falls back to the user agent while the capabilities are unknown", () => {
    setAgent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    expect(isWindowsPlatform(null)).toBe(true);
    expect(isWindowsPlatform(caps(""))).toBe(true);
    setAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)");
    expect(isWindowsPlatform(null)).toBe(false);
  });

  it("matches the os exactly (no case folding)", () => {
    expect(isWindowsPlatform(caps("Windows"))).toBe(false);
  });
});

describe("isMultiRobloxCloseProcessError", () => {
  it("recognises the backend's multi Roblox failures, in any case", () => {
    expect(isMultiRobloxCloseProcessError("Failed to enable Multi Roblox: mutex held")).toBe(true);
    expect(isMultiRobloxCloseProcessError("FAILED TO ENABLE MULTI ROBLOX")).toBe(true);
    expect(
      isMultiRobloxCloseProcessError("Multi Roblox is unavailable. Close all Roblox processes and try again.")
    ).toBe(true);
  });

  it("needs both halves of the second phrase", () => {
    expect(isMultiRobloxCloseProcessError("Multi Roblox is on")).toBe(false);
    expect(isMultiRobloxCloseProcessError("Close all Roblox processes")).toBe(false);
  });

  it("is false for empty or unrelated messages", () => {
    expect(isMultiRobloxCloseProcessError(null)).toBe(false);
    expect(isMultiRobloxCloseProcessError(undefined)).toBe(false);
    expect(isMultiRobloxCloseProcessError("")).toBe(false);
    expect(isMultiRobloxCloseProcessError("Invalid cookie")).toBe(false);
  });
});

describe("feature flags (VITE_ENABLE_*)", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.resetModules();
  });

  async function load(env: Record<string, string>) {
    vi.resetModules();
    for (const [key, value] of Object.entries(env)) vi.stubEnv(key, value);
    return import("../../featureFlags");
  }

  it("keeps the documented defaults when nothing is set", async () => {
    const flags = await load({
      VITE_ENABLE_NEXUS: "",
      VITE_ENABLE_WEBSERVER: "",
      VITE_ENABLE_AVATAR_BATCH: "",
      VITE_ENABLE_HELP_BUTTON: "",
      VITE_ENABLE_GROUPS: "",
    });
    expect(flags.ENABLE_NEXUS).toBe(true);
    expect(flags.ENABLE_WEBSERVER).toBe(true);
    expect(flags.ENABLE_AVATAR_BATCH).toBe(true);
    expect(flags.ENABLE_HELP_BUTTON).toBe(true);
    expect(flags.ENABLE_GROUPS).toBe(true);
  });

  it.each(["0", "false", "no", "off", " OFF "])("reads %j as off", async (value) => {
    const flags = await load({ VITE_ENABLE_NEXUS: value });
    expect(flags.ENABLE_NEXUS).toBe(false);
  });

  it("keeps the default for an unrecognised value", async () => {
    const flags = await load({ VITE_ENABLE_NEXUS: "maybe" });
    expect(flags.ENABLE_NEXUS).toBe(true);
  });
});
