/**
 * B07 contract: the public exports of src/scripting/security.ts
 * (docs/gpl-rewrite/specs/B07-scripts.md, "Security module").
 * The page, other PRO code and stored data depend on these; they must keep
 * passing when security.ts is rewritten.
 */
import { describe, expect, it } from "vitest";
import {
  SANITIZED_INVOKE_COMMAND_NAMES,
  SCRIPT_INVOKE_SANITIZERS,
  SCRIPT_SECURITY_LIMITS,
  getScriptSecuritySignature as getSignature,
  isPrivateOrLoopbackHost,
  isSanitizedInvokeCommand,
  assertScriptPermission as assertPermission,
  buildScriptSettingsSection as buildSettingsSection,
  normalizeScriptHttpUrl as normalizeHttpUrl,
  normalizeWebSocketUrl as normalizeWsUrl,
  redactAccountSecrets,
  resolvePrivateNetworkAccess,
  sanitizeInvokeResult,
  sanitizeScriptSourceForSave,
  snapshotForPermissions,
  truncateForLog,
  utf8ByteLength,
} from "../security";
import type { ScriptPermissions, ScriptWindowSnapshot } from "../types";

// Nenhuma permissão concedida (inclusive a rede privada), uma chave por nome.
const NONE = Object.fromEntries(
  ["Invoke", "Http", "WebSocket", "Window", "Modal", "Settings", "Ui", "PrivateNetwork"].map((n) => [`allow${n}`, false]),
) as unknown as ScriptPermissions;

describe("SCRIPT_SECURITY_LIMITS", () => {
  it("keeps the documented values", () => {
    const documented: Array<[string, number]> = [
      ["maxScriptIdChars", 96], ["maxScriptNameChars", 120], ["maxScriptDescriptionChars", 2048],
      ["maxScriptSourceBytes", 262_144], ["maxLogMessageChars", 4000], ["maxPendingHostRequests", 64],
      ["maxHttpTimeoutMs", 30_000], ["maxHttpHeaders", 64], ["maxHttpHeaderNameChars", 128],
      ["maxHttpHeaderValueChars", 2048], ["maxHttpBodyBytes", 262_144], ["maxHttpResponseBytes", 524_288],
      ["maxWebSocketConnections", 8], ["maxWebSocketMessageBytes", 262_144], ["maxWebSocketProtocols", 8],
      ["maxWebSocketProtocolChars", 128], ["maxWebSocketConnectionIdChars", 96], ["maxUiElements", 80],
      ["maxUiOptionsPerElement", 120], ["maxUiTextChars", 2048], ["maxUiPatchBytes", 16_384],
      ["maxSettingsKeyChars", 80], ["maxSettingsValueChars", 4096],
    ];
    expect({ ...SCRIPT_SECURITY_LIMITS }).toEqual(Object.fromEntries(documented));
  });
});

describe("isPrivateOrLoopbackHost", () => {
  it.each([
    "localhost", "LOCALHOST", "app.localhost", "localhost.",
    "127.0.0.1", "127.255.255.254", "10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.1",
    "169.254.10.10", "0.0.0.0",
    "::1", "[::1]", "::", "fc00::1", "fd12:3456::1", "fe80::1", "febf::1", "::ffff:127.0.0.1", "::ffff:192.168.0.1",
    "fe80::1%eth0",
    // Numeric spellings that browsers resolve to an IPv4 address.
    "2130706433", "0x7f000001", "0177.0.0.1", "127.1", "0x7f.1", "1.2.3", "",
  ])("treats %j as private/loopback", (host) => {
    expect(isPrivateOrLoopbackHost(host)).toBe(true);
  });

  it.each([
    "example.com", "roblox.com", "8.8.8.8", "1.1.1.1", "172.15.0.1", "172.32.0.1", "192.169.0.1",
    "169.253.0.1", "2001:4860:4860::8888", "::ffff:8.8.8.8", "my-localhost.com",
  ])("treats %j as public", (host) => {
    expect(isPrivateOrLoopbackHost(host)).toBe(false);
  });
});

describe("normalizeHttpUrl", () => {
  it("returns the parsed absolute URL", () => {
    expect(normalizeHttpUrl("  https://Example.com/a?b=1  ", false)).toBe("https://example.com/a?b=1");
    expect(normalizeHttpUrl("http://example.com", false)).toBe("http://example.com/");
  });

  it("rejects empty, unparsable and non-http URLs with fixed messages", () => {
    expect(() => normalizeHttpUrl("   ", false)).toThrow("Missing request URL");
    expect(() => normalizeHttpUrl("not a url", false)).toThrow("Invalid request URL");
    expect(() => normalizeHttpUrl("ftp://example.com/", true)).toThrow(
      "Request URL must start with http:// or https://"
    );
    expect(() => normalizeHttpUrl("file:///c:/x", true)).toThrow("Request URL must start with http:// or https://");
  });

  it("blocks private targets unless private network access is granted", () => {
    expect(() => normalizeHttpUrl("http://127.0.0.1:3847/x", false)).toThrow(
      /Private-network and localhost HTTP targets are blocked by default/
    );
    expect(() => normalizeHttpUrl("http://[::1]/", false)).toThrow(/blocked by default/);
    expect(normalizeHttpUrl("http://127.0.0.1:3847/x", true)).toBe("http://127.0.0.1:3847/x");
  });
});

describe("normalizeWsUrl", () => {
  it("accepts ws/wss and returns the parsed URL", () => {
    expect(normalizeWsUrl(" wss://example.com/sock ", false)).toBe("wss://example.com/sock");
  });

  it("rejects bad input with fixed messages", () => {
    expect(() => normalizeWsUrl("", false)).toThrow("WebSocket URL is required");
    expect(() => normalizeWsUrl("::nope::", false)).toThrow("Invalid WebSocket URL");
    expect(() => normalizeWsUrl("https://example.com/", true)).toThrow(
      "WebSocket URL must start with ws:// or wss://"
    );
  });

  it("blocks private targets unless granted", () => {
    expect(() => normalizeWsUrl("ws://localhost:1/", false)).toThrow(
      /Private-network and localhost WebSocket targets are blocked by default/
    );
    expect(normalizeWsUrl("ws://localhost:1/", true)).toBe("ws://localhost:1/");
  });
});

describe("resolvePrivateNetworkAccess", () => {
  it("follows only the user's grant, never what the script asks for", () => {
    expect(resolvePrivateNetworkAccess({ permissions: { ...NONE } }, true)).toBe(false);
    expect(resolvePrivateNetworkAccess({ permissions: { ...NONE, allowPrivateNetwork: true } }, false)).toBe(true);
    const { allowPrivateNetwork: _drop, ...withoutField } = NONE;
    expect(resolvePrivateNetworkAccess({ permissions: withoutField }, true)).toBe(false);
  });
});

describe("assertPermission", () => {
  it("checks the permission flag first, then trust", () => {
    expect(() => assertPermission({ trusted: true, permissions: NONE }, "allowHttp", "http.request", true)).toThrow(
      "Permission denied for http.request"
    );
    expect(() =>
      assertPermission({ trusted: false, permissions: { ...NONE, allowHttp: true } }, "allowHttp", "http.request", true)
    ).toThrow("Action http.request requires trusted mode");
    expect(() =>
      assertPermission({ trusted: false, permissions: { ...NONE, allowUi: true } }, "allowUi", "ui.set", false)
    ).not.toThrow();
    expect(() =>
      assertPermission({ trusted: true, permissions: { ...NONE, allowHttp: true } }, "allowHttp", "http.request", true)
    ).not.toThrow();
  });
});

describe("getScriptSecuritySignature", () => {
  it("encodes trusted and every permission, so any change is detected", () => {
    const base = { trusted: false, permissions: { ...NONE } };
    const seen = new Set([getSignature(base)]);
    seen.add(getSignature({ ...base, trusted: true }));
    for (const key of Object.keys(NONE) as Array<keyof ScriptPermissions>) {
      seen.add(getSignature({ ...base, permissions: { ...NONE, [key]: true } }));
    }
    expect(seen.size).toBe(1 + 1 + Object.keys(NONE).length);
  });

  it("is stable for equal input and ignores everything else", () => {
    const a = getSignature({ trusted: true, permissions: { ...NONE, allowUi: true } });
    const b = getSignature({ trusted: true, permissions: { ...NONE, allowUi: true } });
    expect(a).toBe(b);
    expect(typeof a).toBe("string");
  });

  it("treats a missing private-network flag like false", () => {
    const { allowPrivateNetwork: _drop, ...withoutField } = NONE;
    expect(getSignature({ trusted: false, permissions: withoutField })).toBe(
      getSignature({ trusted: false, permissions: NONE })
    );
  });
});

/** Reference for the INI section name of a script (stored data, must not change). */
function referenceSection(scriptId: string): string {
  const raw = String(scriptId || "").trim();
  if (/^[A-Za-z0-9._-]{1,96}$/.test(raw)) return `Script.${raw}`;
  const bytes = new TextEncoder().encode(raw);
  let hex = "";
  for (let i = 0; i < bytes.length && hex.length < 48; i += 1) hex += bytes[i].toString(16).padStart(2, "0");
  if (!hex) hex = "empty";
  let hash = 0x811c9dc5;
  for (let i = 0; i < raw.length; i += 1) {
    hash ^= raw.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return `Script.id-${(hash >>> 0).toString(16).padStart(8, "0")}-${hex}`;
}

describe("buildSettingsSection (RAMSettings.ini section of each script)", () => {
  it("uses Script.<id> for safe ids", () => {
    expect(buildSettingsSection("script-1700000000000-abc12345")).toBe("Script.script-1700000000000-abc12345");
    expect(buildSettingsSection("  my.script_v2  ")).toBe("Script.my.script_v2");
  });

  it("uses the hashed form for every other id, byte-for-byte as before", () => {
    expect(buildSettingsSection("")).toBe("Script.id-811c9dc5-empty");
    for (const id of ["has space", "ação", "a/b", "x".repeat(97), "日本語", "😀"]) {
      expect(buildSettingsSection(id), id).toBe(referenceSection(id));
    }
    expect(buildSettingsSection("has space")).toMatch(/^Script\.id-[0-9a-f]{8}-686173207370616365$/);
  });

  it("caps the hex part at 48 characters", () => {
    const section = buildSettingsSection("é".repeat(40));
    expect(section.split("-").pop()).toHaveLength(48);
  });
});

describe("account redaction for scripts", () => {
  const account = {
    UserID: 1,
    Username: "alt",
    Alias: "a",
    Group: "g",
    SecurityToken: "COOKIE",
    Password: "pw",
    cookie: "c",
    ROBLOSECURITY: "r",
    Fields: { note: "keep", apiKey: "x", MyPassword: "y", sessionToken: "z", secretThing: "w", Cookie2: "v" },
  };

  it("drops credentials and secret-looking free-form fields", () => {
    expect(redactAccountSecrets(account)).toEqual({
      UserID: 1,
      Username: "alt",
      Alias: "a",
      Group: "g",
      Fields: { note: "keep" },
    });
  });

  /**
   * Auditoria de 19/11/2026, A-03. O backend nao manda mais credencial no
   * `get_accounts`; o filtro continua como segunda trava, e passa a cortar
   * tambem o historico de senhas (antes `PasswordHistory` chegava ao script).
   * Os indicadores nao sao segredo e ficam.
   */
  it("drops the password history too and keeps the indicators the backend sends", () => {
    const fromBackend = {
      UserID: 1,
      Username: "alt",
      HasCookie: true,
      HasPassword: true,
      PasswordHistoryCount: 2,
      PasswordHistory: ["old-1", "old-2"],
      passwordhistory: ["old-3"],
    };
    expect(redactAccountSecrets(fromBackend)).toEqual({
      UserID: 1,
      Username: "alt",
      HasCookie: true,
      HasPassword: true,
      PasswordHistoryCount: 2,
    });
  });

  it("works on lists and leaves non-objects alone", () => {
    expect(redactAccountSecrets([account, account])).toHaveLength(2);
    expect((redactAccountSecrets([account]) as Array<Record<string, unknown>>)[0]).not.toHaveProperty("SecurityToken");
    expect(redactAccountSecrets(null)).toBeNull();
    expect(redactAccountSecrets(5)).toBe(5);
  });

  it("routes get_accounts (and only it) through the filter", () => {
    expect(SANITIZED_INVOKE_COMMAND_NAMES).toEqual(["get_accounts"]);
    expect(Object.keys(SCRIPT_INVOKE_SANITIZERS)).toEqual(["get_accounts"]);
    expect(isSanitizedInvokeCommand("get_accounts")).toBe(true);
    expect(isSanitizedInvokeCommand("launch_roblox")).toBe(false);
    expect(isSanitizedInvokeCommand("toString")).toBe(false);
    expect(sanitizeInvokeResult("get_accounts", [account])).toEqual([redactAccountSecrets(account)]);
    expect(sanitizeInvokeResult("get_theme", { SecurityToken: "kept" })).toEqual({ SecurityToken: "kept" });
  });
});

describe("snapshotForPermissions", () => {
  const snapshot: ScriptWindowSnapshot = {
    ts: 42,
    placeId: "1",
    jobId: "j",
    launchData: "d",
    selectedUserIds: [1],
    accounts: [
      { userId: 1, username: "u", alias: "", group: "", valid: true, lastUse: "", lastAttemptedRefresh: "" },
    ],
    presenceByUserId: { "1": 2 },
    launchedUserIds: [1],
    botting: { running: true },
    settings: { General: { Theme: "dark" } },
  };

  it("passes everything with allowWindow", () => {
    expect(snapshotForPermissions(snapshot, { allowWindow: true })).toEqual(snapshot);
  });

  it("keeps only ts and settings without allowWindow", () => {
    expect(snapshotForPermissions(snapshot, { allowWindow: false })).toEqual({
      ts: 42,
      placeId: "",
      jobId: "",
      launchData: "",
      selectedUserIds: [],
      accounts: [],
      presenceByUserId: {},
      launchedUserIds: [],
      botting: null,
      settings: { General: { Theme: "dark" } },
    });
  });
});

describe("text helpers", () => {
  it("counts UTF-8 bytes", () => {
    expect(utf8ByteLength("abc")).toBe(3);
    expect(utf8ByteLength("ç")).toBe(2);
    expect(utf8ByteLength("😀")).toBe(4);
  });

  it("truncates log text at 4000 characters by default with a marker", () => {
    expect(truncateForLog("x".repeat(4000))).toBe("x".repeat(4000));
    expect(truncateForLog("x".repeat(4001))).toBe("x".repeat(4000) + "... [truncated]");
    expect(truncateForLog("abcdef", 3)).toBe("abc... [truncated]");
    expect(truncateForLog(12)).toBe("12");
    expect(truncateForLog(null)).toBe("");
  });
});

describe("sanitizeScriptSourceForSave", () => {
  it("cleans pasted text the way saved scripts expect", () => {
    expect(sanitizeScriptSourceForSave("\ufeffa\r\nb\rc")).toBe("a\nb\nc");
    expect(sanitizeScriptSourceForSave("a\u200bb\u202ec\u0007d\u0000")).toBe("abcd");
    expect(sanitizeScriptSourceForSave("\u201cq\u201d \u2018s\u2019 \u2013 \u2014 \u2212 \u2032")).toBe("\"q\" 's' - - - `");
    expect(sanitizeScriptSourceForSave("\tindent\n")).toBe("\tindent\n");
    expect(sanitizeScriptSourceForSave("\uff41")).toBe("a");
  });

  it("unwraps a whole-text markdown code fence", () => {
    expect(sanitizeScriptSourceForSave("```js\nram.info(1);\n```")).toBe("ram.info(1);");
    expect(sanitizeScriptSourceForSave("```\nram.info(2);\n```\n")).toBe("ram.info(2);");
    expect(sanitizeScriptSourceForSave("const s = '```';")).toBe("const s = '```';");
  });

  it("coerces non-strings", () => {
    expect(sanitizeScriptSourceForSave(undefined as unknown as string)).toBe("");
  });
});
