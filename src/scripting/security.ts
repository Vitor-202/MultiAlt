/**
 * The host-side safety rules of user scripts: size limits, which network
 * targets a script may reach, permission/trust checks, secret redaction and the
 * RAMSettings.ini section each script owns.
 *
 * Spec: docs/gpl-rewrite/specs/B07-scripts.md (sections 1.2, 2.3, 3, 5.4, 5.6).
 * Every export here is pinned by src/scripting/__contract__/security.contract.test.ts.
 */
import type { ScriptPermissions, ScriptWindowSnapshot } from "./types";

// Tamanhos em bytes expressos por múltiplos de 1 KiB, para ler de relance.
const KIB = 1024;

export const SCRIPT_SECURITY_LIMITS = Object.freeze({
  // Metadados do script
  maxScriptIdChars: 12 * 8,
  maxScriptNameChars: 15 * 8,
  maxScriptDescriptionChars: 2 * KIB,
  maxScriptSourceBytes: 256 * KIB,
  // Registro e fila de pedidos ao host
  maxLogMessageChars: 4 * 1000,
  maxPendingHostRequests: 2 ** 6,
  // HTTP
  maxHttpTimeoutMs: 30 * 1000,
  maxHttpHeaders: 2 ** 6,
  maxHttpHeaderNameChars: 2 ** 7,
  maxHttpHeaderValueChars: 2 * KIB,
  maxHttpBodyBytes: 256 * KIB,
  maxHttpResponseBytes: 512 * KIB,
  // WebSocket
  maxWebSocketConnections: 2 ** 3,
  maxWebSocketMessageBytes: 256 * KIB,
  maxWebSocketProtocols: 2 ** 3,
  maxWebSocketProtocolChars: 2 ** 7,
  maxWebSocketConnectionIdChars: 12 * 8,
  // Interface do script
  maxUiElements: 10 * 8,
  maxUiOptionsPerElement: 15 * 8,
  maxUiTextChars: 2 * KIB,
  maxUiPatchBytes: 16 * KIB,
  // Configurações
  maxSettingsKeyChars: 10 * 8,
  maxSettingsValueChars: 4 * KIB,
});

const TRUNCATION_MARK = "... [truncated]";

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

export function utf8ByteLength(text: string): number {
  let bytes = 0;
  for (const ch of String(text)) {
    const cp = ch.codePointAt(0) ?? 0;
    if (cp < 0x80) bytes += 1;
    else if (cp < 0x800) bytes += 2;
    else if (cp < 0x10000) bytes += 3;
    else bytes += 4;
  }
  return bytes;
}

export function truncateForLog(value: unknown, maxChars: number = SCRIPT_SECURITY_LIMITS.maxLogMessageChars): string {
  const text = value === null || value === undefined ? "" : String(value);
  return text.length > maxChars ? text.slice(0, maxChars) + TRUNCATION_MARK : text;
}

/** One-character replacements applied to pasted code (after NFKC). */
const CHARACTER_FIXES: Array<[RegExp, string]> = [
  [/[\u2028\u2029]/g, "\n"],
  [/\u00a0/g, " "],
  [/[\u2018-\u201b]/g, "'"],
  [/[\u201c-\u201f]/g, '"'],
  [/[\u00b4\u02cb\u2032\u2035\uff40]/g, "`"],
  [/[\u2013\u2014\u2212]/g, "-"],
];

/** Characters that never belong in code: C0/C1 controls (not tab/newline), zero-width, bidi, lone surrogates. */
const INVISIBLE_CHARACTERS =
  /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200b-\u200f\u2060\ufeff\u202a-\u202e]|[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/g;

/**
 * Cleans code that was pasted from a document or chat: typographic quotes,
 * dashes, invisible characters, Windows line endings and a whole-text markdown
 * code fence. Text inside string literals that is ordinary Unicode survives.
 */
export function sanitizeScriptSourceForSave(text: string): string {
  let out = typeof text === "string" ? text : text === null || text === undefined ? "" : String(text);
  if (out.startsWith("\ufeff")) out = out.slice(1);
  out = out.normalize("NFKC");
  out = out.replace(/[\uff01-\uff5e]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) - 0xfee0));
  out = out.replace(/\r\n?/g, "\n");
  for (const [pattern, replacement] of CHARACTER_FIXES) out = out.replace(pattern, replacement);
  out = out.replace(INVISIBLE_CHARACTERS, "");
  const fenced = /^\s*```[\w+-]*[ \t]*\n([\s\S]*?)\n```[ \t]*\n?\s*$/.exec(out);
  if (fenced) out = fenced[1];
  return out;
}

// ---------------------------------------------------------------------------
// Network targets
// ---------------------------------------------------------------------------

function parseStrictIpv4(host: string): number[] | null {
  const parts = host.split(".");
  if (parts.length !== 4) return null;
  const octets: number[] = [];
  for (const part of parts) {
    if (!/^(0|[1-9]\d{0,2})$/.test(part)) return null;
    const value = Number(part);
    if (value > 255) return null;
    octets.push(value);
  }
  return octets;
}

function ipv4IsPrivate([a, b]: number[]): boolean {
  return (
    a === 0 ||
    a === 10 ||
    a === 127 ||
    (a === 169 && b === 254) ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168)
  );
}

/** Hosts a browser would still read as an IPv4 address (2130706433, 0x7f.1, 0177.0.0.1, 127.1...). */
function isLooseNumericIpv4(host: string): boolean {
  if (/^[\d.]+$/.test(host)) return true;
  const parts = host.split(".");
  if (parts.length < 1 || parts.length > 4) return false;
  return parts.every((part) => /^(0x[0-9a-f]*|0[0-7]*|[1-9]\d*)$/.test(part));
}

/** Expands an IPv6 literal into 8 groups, or null when it is not one. */
function parseIpv6(text: string): number[] | null {
  let host = text;
  if (host.includes(".")) {
    // Dotted IPv4 tail (::ffff:1.2.3.4): rewrite it as two hex groups first.
    const cut = host.lastIndexOf(":");
    const v4 = parseStrictIpv4(host.slice(cut + 1));
    if (!v4) return null;
    const high = ((v4[0] << 8) | v4[1]).toString(16);
    const low = ((v4[2] << 8) | v4[3]).toString(16);
    host = `${host.slice(0, cut + 1)}${high}:${low}`;
  }
  const halves = host.split("::");
  if (halves.length > 2) return null;
  const readGroups = (part: string): number[] | null => {
    if (part === "") return [];
    const groups: number[] = [];
    for (const piece of part.split(":")) {
      if (!/^[0-9a-f]{1,4}$/.test(piece)) return null;
      groups.push(parseInt(piece, 16));
    }
    return groups;
  };
  const head = readGroups(halves[0]);
  const tail = halves.length === 2 ? readGroups(halves[1]) : [];
  if (!head || !tail) return null;
  if (halves.length === 1) return head.length === 8 ? head : null;
  const missing = 8 - head.length - tail.length;
  if (missing < 1) return null;
  return [...head, ...new Array<number>(missing).fill(0), ...tail];
}

function ipv6IsPrivate(groups: number[]): boolean {
  const allZeroUntil = (n: number) => groups.slice(0, n).every((g) => g === 0);
  if (allZeroUntil(8)) return true; // ::
  if (allZeroUntil(7) && groups[7] === 1) return true; // ::1
  if ((groups[0] & 0xfe00) === 0xfc00) return true; // fc00::/7
  if ((groups[0] & 0xffc0) === 0xfe80) return true; // fe80::/10
  if (allZeroUntil(5) && groups[5] === 0xffff) {
    return ipv4IsPrivate([groups[6] >> 8, groups[6] & 0xff, groups[7] >> 8, groups[7] & 0xff]);
  }
  return false;
}

/** True for localhost, loopback, link-local and private-range hosts (and anything ambiguous). */
export function isPrivateOrLoopbackHost(hostname: string): boolean {
  let host = String(hostname ?? "").trim().toLowerCase();
  if (host.endsWith(".")) host = host.slice(0, -1);
  if (host.startsWith("[") && host.endsWith("]")) host = host.slice(1, -1);
  if (host === "") return true;
  if (host === "localhost" || host.endsWith(".localhost")) return true;
  if (host.includes("%")) return true;

  const v4 = parseStrictIpv4(host);
  if (v4) return ipv4IsPrivate(v4);
  if (isLooseNumericIpv4(host)) return true;

  if (host.includes(":")) {
    const v6 = parseIpv6(host);
    return v6 ? ipv6IsPrivate(v6) : true;
  }
  return false;
}

interface UrlRules {
  protocols: string[];
  missing: string;
  invalid: string;
  wrongProtocol: string;
  privateBlocked: string;
}

const HTTP_RULES: UrlRules = {
  protocols: ["http:", "https:"],
  missing: "Missing request URL",
  invalid: "Invalid request URL",
  wrongProtocol: "Request URL must start with http:// or https://",
  privateBlocked:
    "Private-network and localhost HTTP targets are blocked by default. Set allowPrivateNetwork: true to override.",
};

const WEBSOCKET_RULES: UrlRules = {
  protocols: ["ws:", "wss:"],
  missing: "WebSocket URL is required",
  invalid: "Invalid WebSocket URL",
  wrongProtocol: "WebSocket URL must start with ws:// or wss://",
  privateBlocked:
    "Private-network and localhost WebSocket targets are blocked by default. Set allowPrivateNetwork: true to override.",
};

function checkUrl(input: unknown, allowPrivateNetwork: boolean, rules: UrlRules): string {
  const text = String(input ?? "").trim();
  if (!text) throw new Error(rules.missing);
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    throw new Error(rules.invalid);
  }
  if (!rules.protocols.includes(url.protocol)) throw new Error(rules.wrongProtocol);
  if (!allowPrivateNetwork && isPrivateOrLoopbackHost(url.hostname)) throw new Error(rules.privateBlocked);
  return url.toString();
}

export function normalizeScriptHttpUrl(input: unknown, allowPrivateNetwork: boolean): string {
  return checkUrl(input, allowPrivateNetwork, HTTP_RULES);
}

export function normalizeWebSocketUrl(input: unknown, allowPrivateNetwork: boolean): string {
  return checkUrl(input, allowPrivateNetwork, WEBSOCKET_RULES);
}

/**
 * Whether this script may reach localhost/LAN. Only the user's grant counts;
 * what the script itself asks for (`_requestedByScript`) is ignored on purpose.
 */
export function resolvePrivateNetworkAccess(
  script: { permissions: Partial<ScriptPermissions> },
  _requestedByScript?: unknown
): boolean {
  return script.permissions?.allowPrivateNetwork === true;
}

// ---------------------------------------------------------------------------
// Permissions
// ---------------------------------------------------------------------------

export type ScriptPermissionKey = Exclude<keyof ScriptPermissions, "allowPrivateNetwork">;

/**
 * What each host action needs: the permission flag and whether the script must
 * also be trusted. The page enforces exactly this table (and the API catalog
 * test reads it), so it is the single source of truth for section 3.1.
 */
export const SCRIPT_ACTION_PERMISSIONS: Readonly<Record<string, { permission: ScriptPermissionKey; trusted: boolean }>> =
  Object.freeze({
    invoke: { permission: "allowInvoke", trusted: true },
    "http.request": { permission: "allowHttp", trusted: true },
    "ws.connect": { permission: "allowWebSocket", trusted: true },
    "ws.send": { permission: "allowWebSocket", trusted: true },
    "ws.close": { permission: "allowWebSocket", trusted: true },
    "ws.list": { permission: "allowWebSocket", trusted: false },
    "window.snapshot": { permission: "allowWindow", trusted: false },
    "window.accounts": { permission: "allowWindow", trusted: false },
    "window.selected": { permission: "allowWindow", trusted: false },
    "settings.get": { permission: "allowSettings", trusted: false },
    "settings.all": { permission: "allowSettings", trusted: false },
    "settings.set": { permission: "allowSettings", trusted: true },
    "modal.alert": { permission: "allowModal", trusted: false },
    "modal.confirm": { permission: "allowModal", trusted: false },
    "modal.prompt": { permission: "allowModal", trusted: false },
    "modal.json": { permission: "allowModal", trusted: false },
    "ui.set": { permission: "allowUi", trusted: false },
    "ui.patch": { permission: "allowUi", trusted: false },
    "ui.clear": { permission: "allowUi", trusted: false },
  });

export function assertScriptPermission(
  script: { trusted: boolean; permissions: Partial<ScriptPermissions> },
  permission: keyof ScriptPermissions,
  action: string,
  trustRequired: boolean
): void {
  if (script.permissions?.[permission] !== true) throw new Error(`Permission denied for ${action}`);
  if (trustRequired && script.trusted !== true) throw new Error(`Action ${action} requires trusted mode`);
}

const SIGNATURE_FLAGS: Array<keyof ScriptPermissions> = [
  "allowInvoke",
  "allowHttp",
  "allowWebSocket",
  "allowWindow",
  "allowModal",
  "allowSettings",
  "allowUi",
  "allowPrivateNetwork",
];

/** A fingerprint of everything that decides what a script may do; compared only with itself. */
export function getScriptSecuritySignature(script: {
  trusted: boolean;
  permissions: Partial<ScriptPermissions>;
}): string {
  const bits = SIGNATURE_FLAGS.map((flag) => (script.permissions?.[flag] === true ? "1" : "0")).join("");
  return `${script.trusted === true ? "T" : "U"}:${bits}`;
}

// ---------------------------------------------------------------------------
// Per-script settings section (stored data: must stay byte-for-byte stable)
// ---------------------------------------------------------------------------

function fnv1aOverUtf16(text: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

function utf8Bytes(text: string): number[] {
  const out: number[] = [];
  for (const ch of text) {
    let cp = ch.codePointAt(0) ?? 0;
    if (cp >= 0xd800 && cp <= 0xdfff) cp = 0xfffd; // lone surrogate, as TextEncoder does
    if (cp < 0x80) out.push(cp);
    else if (cp < 0x800) out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    else if (cp < 0x10000) out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    else out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
  }
  return out;
}

/** The RAMSettings.ini section `ram.settings` reads and writes for a script. */
export function buildScriptSettingsSection(scriptId: string): string {
  const raw = String(scriptId ?? "").trim();
  if (/^[A-Za-z0-9._-]{1,96}$/.test(raw)) return `Script.${raw}`;
  let hex = "";
  for (const byte of utf8Bytes(raw)) {
    if (hex.length >= 48) break;
    hex += byte.toString(16).padStart(2, "0");
  }
  const digest = fnv1aOverUtf16(raw).toString(16).padStart(8, "0");
  return `Script.id-${digest}-${hex || "empty"}`;
}

// ---------------------------------------------------------------------------
// Redaction of what scripts receive
// ---------------------------------------------------------------------------

// O backend nao manda mais credencial no `get_accounts` (A-03, 19/11/2026); este
// filtro fica como segunda trava. `passwordhistory` entrou junto: antes dele o
// historico de senhas chegava ao script.
const ACCOUNT_SECRET_KEYS = new Set(["securitytoken", "password", "passwordhistory", "cookie", "roblosecurity"]);
const SECRET_FIELD_HINTS = ["password", "cookie", "secret", "token", "apikey", "api_key"];

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function redactOneAccount(account: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(account)) {
    const lower = key.toLowerCase();
    if (ACCOUNT_SECRET_KEYS.has(lower)) continue;
    if (lower === "fields" && isPlainRecord(value)) {
      const fields: Record<string, unknown> = {};
      for (const [name, fieldValue] of Object.entries(value)) {
        const lowerName = name.toLowerCase();
        if (SECRET_FIELD_HINTS.some((hint) => lowerName.includes(hint))) continue;
        fields[name] = fieldValue;
      }
      out[key] = fields;
      continue;
    }
    out[key] = value;
  }
  return out;
}

/** Strips cookies, passwords and secret-looking free-form fields from account data. */
export function redactAccountSecrets(value: unknown): unknown {
  if (Array.isArray(value)) return value.map((item) => redactAccountSecrets(item));
  if (isPlainRecord(value)) return redactOneAccount(value);
  return value;
}

/** Commands a script may call only through a filter, and the filter of each. */
export const SCRIPT_INVOKE_SANITIZERS: Readonly<Record<string, (result: unknown) => unknown>> = Object.freeze({
  get_accounts: (result: unknown) => redactAccountSecrets(result),
});

export const SANITIZED_INVOKE_COMMAND_NAMES: readonly string[] = Object.freeze(Object.keys(SCRIPT_INVOKE_SANITIZERS));

export function isSanitizedInvokeCommand(command: string): boolean {
  return Object.prototype.hasOwnProperty.call(SCRIPT_INVOKE_SANITIZERS, command);
}

export function sanitizeInvokeResult(command: string, result: unknown): unknown {
  return isSanitizedInvokeCommand(command) ? SCRIPT_INVOKE_SANITIZERS[command](result) : result;
}

/** What a script gets of the window snapshot: everything with allowWindow, only `ts` and `settings` without. */
export function snapshotForPermissions(
  snapshot: ScriptWindowSnapshot,
  permissions: Pick<ScriptPermissions, "allowWindow"> | Partial<ScriptPermissions>
): ScriptWindowSnapshot {
  if (permissions?.allowWindow === true) return snapshot;
  return {
    ...snapshot,
    placeId: "",
    jobId: "",
    launchData: "",
    selectedUserIds: [],
    accounts: [],
    presenceByUserId: {},
    launchedUserIds: [],
    botting: null,
  };
}
