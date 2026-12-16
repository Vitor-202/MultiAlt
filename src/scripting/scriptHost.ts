/**
 * The page side of one script run: answers the sandbox worker's host requests
 * (invoke, HTTP, WebSocket, window, settings, modal, UI) under the script's
 * permissions, and owns what the run opened (HTTP requests, sockets).
 *
 * Nothing here touches React or the global store: the Scripts page hands a
 * `RunEnvironment` with the few things a run needs from the app.
 * Spec: docs/gpl-rewrite/specs/B07-scripts.md, sections 3 and 5.
 */
import {
  SCRIPT_ACTION_PERMISSIONS,
  SCRIPT_SECURITY_LIMITS as LIMITS,
  isSanitizedInvokeCommand,
  resolvePrivateNetworkAccess,
  assertScriptPermission as assertPermission,
  buildScriptSettingsSection as buildSettingsSection,
  normalizeScriptHttpUrl as normalizeHttpUrl,
  normalizeWebSocketUrl as normalizeWsUrl,
  sanitizeInvokeResult,
  truncateForLog,
  utf8ByteLength,
} from "./security";
import type {
  ManagedScript,
  ScriptLogLevel,
  ScriptUiElement,
  ScriptUiElementType,
  ScriptUiOption,
  ScriptWindowSnapshot,
} from "./types";

/** Commands `ram.invoke` passes straight through (get_accounts goes through its filter instead). */
export const SCRIPT_INVOKE_COMMANDS: readonly string[] = Object.freeze([
  "update_account",
  "add_account",
  "remove_account",
  "validate_cookie",
  "launch_roblox",
  "launch_multiple",
  "cmd_kill_roblox",
  "cmd_kill_all_roblox",
  "get_presence",
  "start_botting_mode",
  "stop_botting_mode",
  "get_botting_mode_status",
  "add_botting_accounts",
  "set_botting_player_accounts",
  "botting_account_action",
  "start_web_server",
  "stop_web_server",
  "start_nexus_server",
  "stop_nexus_server",
  "nexus_send_command",
  "get_theme",
]);

const PASS_THROUGH = new Set(SCRIPT_INVOKE_COMMANDS);

const HTTP_METHODS = new Set(["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]);
const HTTP_DEFAULT_TIMEOUT_MS = 10_000;
const HTTP_MIN_TIMEOUT_MS = 500;
const WS_OPEN_WAIT_MS = 5000;
const WS_CLOSE_REASON_MAX = 123;
const WS_STATES = ["CONNECTING", "OPEN", "CLOSING", "CLOSED"] as const;
const UI_ID_PATTERN = /^[A-Za-z0-9._:-]{1,64}$/;
const WS_ID_PATTERN = /^[A-Za-z0-9._:-]{1,96}$/;
const SETTINGS_KEY_PATTERN = /^[A-Za-z0-9._-]+$/;
const MODAL_TITLE_MAX = 240;
const MODAL_TEXT_MAX = 2000;
const MODAL_JSON_MAX = 12_000;

/** What a run needs from the app around it. */
export interface RunEnvironment {
  /** The script as saved right now (permissions can change while it runs). */
  currentScript(): ManagedScript | undefined;
  snapshot(): ScriptWindowSnapshot;
  invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  confirm(message: string): Promise<boolean>;
  prompt(message: string, defaultValue: string): Promise<string | null>;
  showModal(title: string, text: string): void;
  hostLog(level: ScriptLogLevel, message: string): void;
  getUi(): ScriptUiElement[];
  setUi(elements: ScriptUiElement[]): void;
}

interface PendingRequest {
  controller: AbortController | null;
  cancelled: boolean;
}

interface OpenSocket {
  id: string;
  url: string;
  socket: WebSocket;
  openWaiters: Array<{ resolve: () => void; reject: (error: Error) => void }>;
}

function asRecord(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

function messageOf(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && typeof (error as { message?: unknown }).message === "string") {
    return (error as { message: string }).message;
  }
  return String(error);
}

function stateName(socket: WebSocket): string {
  return WS_STATES[socket.readyState] ?? "CLOSED";
}

function randomSuffix(): string {
  return Math.random().toString(36).slice(2, 10).padEnd(8, "0");
}

// ---------------------------------------------------------------------------
// Custom UI normalization
// ---------------------------------------------------------------------------

const UI_TYPES: ReadonlySet<string> = new Set<ScriptUiElementType>([
  "button",
  "text",
  "number",
  "toggle",
  "select",
  "textarea",
  "badge",
  "divider",
]);
const UI_TONES: ReadonlySet<string> = new Set(["default", "success", "warn", "error", "accent"]);

function uiText(value: unknown): string | undefined {
  if (typeof value !== "string" && typeof value !== "number") return undefined;
  const text = String(value).trim();
  return text ? text.slice(0, LIMITS.maxUiTextChars) : undefined;
}

function uiNumber(value: unknown, min: number, max: number): number | undefined {
  if (typeof value !== "number" || !Number.isFinite(value)) return undefined;
  return Math.min(max, Math.max(min, value));
}

function uiOptions(value: unknown): ScriptUiOption[] {
  if (!Array.isArray(value)) return [];
  const options: ScriptUiOption[] = [];
  for (const raw of value) {
    if (options.length >= LIMITS.maxUiOptionsPerElement) break;
    const entry = typeof raw === "string" || typeof raw === "number" ? { label: raw, value: raw } : asRecord(raw);
    const label = uiText(entry.label);
    const optionValue = typeof entry.value === "string" || typeof entry.value === "number" ? String(entry.value) : undefined;
    if (label === undefined && !optionValue) continue;
    options.push({ label: label ?? String(optionValue), value: optionValue ?? String(label) });
  }
  return options;
}

/** Copies the valid display fields of `source` onto `target`; invalid ones are left out. */
function applyUiFields(target: ScriptUiElement, source: Record<string, unknown>): ScriptUiElement {
  const next: ScriptUiElement = { ...target };
  for (const key of ["label", "text", "placeholder"] as const) {
    if (key in source) {
      const text = uiText(source[key]);
      if (text === undefined) delete next[key];
      else next[key] = text;
    }
  }
  if ("value" in source) {
    const value = source.value;
    if (typeof value === "string") next.value = value.slice(0, LIMITS.maxUiTextChars);
    else if (typeof value === "number" && Number.isFinite(value)) next.value = value;
    else if (typeof value === "boolean") next.value = value;
  }
  const numeric: Array<[keyof ScriptUiElement, number, number]> = [
    ["min", -1e9, 1e9],
    ["max", -1e9, 1e9],
    ["step", 0.000001, 1e6],
    ["rows", 1, 24],
    ["width", 80, 1400],
  ];
  for (const [key, min, max] of numeric) {
    if (key in source) {
      const n = uiNumber(source[key], min, max);
      if (n !== undefined) (next as unknown as Record<string, number>)[key] = key === "rows" ? Math.round(n) : n;
    }
  }
  if (typeof source.disabled === "boolean") next.disabled = source.disabled;
  if ("tone" in source) {
    next.tone = typeof source.tone === "string" && UI_TONES.has(source.tone) ? (source.tone as ScriptUiElement["tone"]) : "default";
  }
  if ("options" in source) next.options = uiOptions(source.options);
  return next;
}

function uiId(value: unknown): string | null {
  if (typeof value !== "string" && typeof value !== "number") return null;
  const id = String(value).trim();
  return UI_ID_PATTERN.test(id) ? id : null;
}

/** Turns what `ram.ui.set` sent into the elements the UI tab can draw. */
export function normalizeUiElements(input: unknown): ScriptUiElement[] {
  if (!Array.isArray(input)) return [];
  const seen = new Set<string>();
  const out: ScriptUiElement[] = [];
  for (const raw of input) {
    if (out.length >= LIMITS.maxUiElements) break;
    const record = asRecord(raw);
    const id = uiId(record.id);
    const type = typeof record.type === "string" ? record.type.trim() : "";
    if (!id || !type || seen.has(id)) continue;
    seen.add(id);
    const element: ScriptUiElement = { id, type: (UI_TYPES.has(type) ? type : "text") as ScriptUiElementType };
    out.push(applyUiFields(element, record));
  }
  return out;
}

// ---------------------------------------------------------------------------
// A run
// ---------------------------------------------------------------------------

export class ScriptRun {
  readonly scriptId: string;
  readonly runId: string;
  readonly worker: Worker;
  private readonly env: RunEnvironment;
  private readonly pending = new Map<string, PendingRequest>();
  private readonly sockets = new Map<string, OpenSocket>();
  private live = true;

  constructor(scriptId: string, runId: string, worker: Worker, env: RunEnvironment) {
    this.scriptId = scriptId;
    this.runId = runId;
    this.worker = worker;
    this.env = env;
  }

  get isLive(): boolean {
    return this.live;
  }

  /** Sends an event to the worker (no-op once the run ended). */
  pushEvent(event: string, payload: unknown): void {
    if (!this.live) return;
    this.post({ type: "host-event", event, payload });
  }

  /**
   * Ends the run's side effects: cancels HTTP in flight, closes every socket
   * and stops answering. The caller terminates the worker.
   */
  dispose(): void {
    if (!this.live) return;
    this.live = false;
    for (const request of this.pending.values()) {
      request.cancelled = true;
      request.controller?.abort();
    }
    this.pending.clear();
    for (const entry of this.sockets.values()) this.closeSocket(entry, 1000, "script stopped");
    this.sockets.clear();
  }

  private post(message: Record<string, unknown>): void {
    try {
      this.worker.postMessage(message);
    } catch {
      // The worker is gone; nothing left to tell it.
    }
  }

  private respond(requestId: string, ok: boolean, value: unknown): void {
    if (!this.live) return;
    this.post(ok ? { type: "host-response", requestId, ok: true, result: value } : { type: "host-response", requestId, ok: false, error: value });
  }

  /** Entry point for a `host-request` message from the worker. */
  async handleRequest(message: { requestId?: unknown; action?: unknown; payload?: unknown }): Promise<void> {
    const requestId = typeof message.requestId === "string" || typeof message.requestId === "number" ? String(message.requestId) : "";
    const action = typeof message.action === "string" ? message.action : "";
    if (!requestId || !action || !this.live) return;

    if (this.pending.has(requestId)) {
      this.fail(requestId, action, `Duplicate host request id: ${requestId}`);
      return;
    }
    if (this.pending.size >= LIMITS.maxPendingHostRequests) {
      this.fail(requestId, action, `Too many pending host requests (max ${LIMITS.maxPendingHostRequests})`);
      return;
    }

    const request: PendingRequest = { controller: null, cancelled: false };
    this.pending.set(requestId, request);
    try {
      const result = await this.perform(action, message.payload, request);
      if (this.pending.get(requestId) === request) this.respond(requestId, true, result === undefined ? null : result);
    } catch (error) {
      if (this.pending.get(requestId) === request) this.fail(requestId, action, messageOf(error));
    } finally {
      if (this.pending.get(requestId) === request) this.pending.delete(requestId);
    }
  }

  /** Errors go back as the bare message (decision D3) and to the log as a host warning. */
  private fail(requestId: string, action: string, text: string): void {
    if (!this.live) return;
    this.env.hostLog("warn", `${action} -> ${text}`);
    this.respond(requestId, false, text);
  }

  /** Re-reads the script and checks the action is still allowed (permissions may change mid-request). */
  private authorize(action: string): ManagedScript {
    const rule = SCRIPT_ACTION_PERMISSIONS[action];
    const script = this.env.currentScript();
    if (!script) throw new Error("Script is no longer available");
    assertPermission(script, rule.permission, action, rule.trusted);
    return script;
  }

  private async perform(action: string, payload: unknown, request: PendingRequest): Promise<unknown> {
    if (!Object.prototype.hasOwnProperty.call(SCRIPT_ACTION_PERMISSIONS, action)) throw new Error(`Unknown action: ${action}`);
    const script = this.authorize(action);
    const input = asRecord(payload);
    switch (action) {
      case "invoke":
        return this.invoke(input);
      case "window.snapshot":
        return this.env.snapshot();
      case "window.accounts":
        return this.env.snapshot().accounts;
      case "window.selected":
        return this.env.snapshot().selectedUserIds;
      case "http.request":
        return this.httpRequest(input, request);
      case "ws.connect":
        return this.wsConnect(input);
      case "ws.send":
        return this.wsSend(input);
      case "ws.close":
        return this.wsClose(input);
      case "ws.list":
        return [...this.sockets.values()].map((entry) => ({ connectionId: entry.id, url: entry.url, state: stateName(entry.socket) }));
      case "settings.get":
      case "settings.set":
      case "settings.all":
        return this.settings(action, script, input);
      case "modal.alert":
      case "modal.confirm":
      case "modal.prompt":
      case "modal.json":
        return this.modal(action, script, payload, input);
      case "ui.set":
        this.env.setUi(normalizeUiElements(input.elements));
        return true;
      case "ui.patch":
        return this.uiPatch(input);
      case "ui.clear":
        this.env.setUi([]);
        return true;
      default:
        throw new Error(`Unknown action: ${action}`);
    }
  }

  // ---- invoke ----
  private async invoke(input: Record<string, unknown>): Promise<unknown> {
    const command = typeof input.command === "string" ? input.command.trim() : "";
    if (!command) throw new Error("Missing invoke command");
    if (!PASS_THROUGH.has(command) && !isSanitizedInvokeCommand(command)) {
      throw new Error(`Invoke command is not allowed: ${command}`);
    }
    const args = input.args !== null && typeof input.args === "object" && !Array.isArray(input.args) ? (input.args as Record<string, unknown>) : {};
    const result = await this.env.invoke(command, args);
    return sanitizeInvokeResult(command, result);
  }

  // ---- HTTP ----
  private async httpRequest(input: Record<string, unknown>, request: PendingRequest): Promise<unknown> {
    const script = this.authorize("http.request");
    const url = normalizeHttpUrl(input.url, resolvePrivateNetworkAccess(script, input.allowPrivateNetwork));

    const method = (typeof input.method === "string" && input.method.trim() ? input.method.trim() : "GET").toUpperCase();
    if (!HTTP_METHODS.has(method)) throw new Error(`HTTP method is not allowed: ${method}`);

    const rawTimeout =
      typeof input.timeoutMs === "number" ? input.timeoutMs : typeof input.timeoutMs === "string" && input.timeoutMs.trim() ? Number(input.timeoutMs) : NaN;
    const timeoutMs = Number.isFinite(rawTimeout)
      ? Math.min(LIMITS.maxHttpTimeoutMs, Math.max(HTTP_MIN_TIMEOUT_MS, Math.floor(rawTimeout)))
      : HTTP_DEFAULT_TIMEOUT_MS;

    const headers: Record<string, string> = {};
    const headerEntries = Object.entries(asRecord(input.headers));
    if (headerEntries.length > LIMITS.maxHttpHeaders) throw new Error("Too many HTTP headers");
    for (const [rawName, rawValue] of headerEntries) {
      const name = rawName.trim();
      if (!name) continue;
      if (name.length > LIMITS.maxHttpHeaderNameChars) throw new Error(`HTTP header name is too long: ${name}`);
      const value = rawValue === null || rawValue === undefined ? "" : String(rawValue);
      if (value.length > LIMITS.maxHttpHeaderValueChars) throw new Error(`HTTP header value is too long for: ${name}`);
      headers[name] = value;
    }

    let body: string | undefined;
    if (input.body !== undefined && input.body !== null) {
      if (method === "GET" || method === "HEAD") throw new Error(`HTTP ${method} requests cannot include a body`);
      if (typeof input.body === "string") {
        body = input.body;
      } else {
        let encoded: string | undefined;
        try {
          encoded = JSON.stringify(input.body);
        } catch {
          encoded = undefined;
        }
        if (typeof encoded !== "string") throw new Error("HTTP body is not JSON serializable");
        body = encoded;
        if (!Object.keys(headers).some((name) => name.toLowerCase() === "content-type")) {
          headers["content-type"] = "application/json";
        }
      }
      if (utf8ByteLength(body) > LIMITS.maxHttpBodyBytes) throw new Error(`HTTP body exceeds ${LIMITS.maxHttpBodyBytes} bytes`);
    }

    this.authorize("http.request");
    const controller = new AbortController();
    request.controller = controller;
    let timedOut = false;
    const timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);
    try {
      const response = await fetch(url, { method, headers, body, signal: controller.signal });
      const declared = Number(response.headers.get("content-length"));
      if (Number.isFinite(declared) && declared > LIMITS.maxHttpResponseBytes) {
        controller.abort();
        throw new Error(`HTTP response exceeds ${LIMITS.maxHttpResponseBytes} bytes`);
      }
      const text = await readLimitedText(response, LIMITS.maxHttpResponseBytes, controller);
      const responseHeaders: Record<string, string> = {};
      response.headers.forEach((value, name) => {
        responseHeaders[name] = value;
      });
      return {
        ok: response.ok,
        status: response.status,
        statusText: response.statusText,
        url: response.url || url,
        headers: responseHeaders,
        text,
        json: parseJsonOrNull(text),
      };
    } catch (error) {
      if (timedOut) throw new Error("HTTP request timed out");
      if (request.cancelled) throw new Error("Script request was cancelled");
      throw error;
    } finally {
      clearTimeout(timer);
      request.controller = null;
    }
  }

  // ---- WebSocket ----
  private async wsConnect(input: Record<string, unknown>): Promise<unknown> {
    const script = this.authorize("ws.connect");
    if (this.sockets.size >= LIMITS.maxWebSocketConnections) {
      throw new Error(`WebSocket limit reached (${LIMITS.maxWebSocketConnections})`);
    }
    const url = normalizeWsUrl(input.url, resolvePrivateNetworkAccess(script, input.allowPrivateNetwork));

    const askedId = typeof input.connectionId === "string" || typeof input.connectionId === "number" ? String(input.connectionId).trim() : "";
    const id = askedId || `ws-${Date.now().toString(36)}-${randomSuffix()}`;
    if (!WS_ID_PATTERN.test(id)) throw new Error("WebSocket connectionId contains unsupported characters");
    if (this.sockets.has(id)) throw new Error(`WebSocket connection already exists: ${id}`);

    const rawProtocols = typeof input.protocols === "string" ? [input.protocols] : Array.isArray(input.protocols) ? input.protocols : [];
    const protocols = rawProtocols.map((p) => String(p ?? "").trim()).filter(Boolean);
    if (protocols.length > LIMITS.maxWebSocketProtocols) throw new Error("Too many WebSocket protocols");
    if (protocols.some((p) => p.length > LIMITS.maxWebSocketProtocolChars)) throw new Error("WebSocket protocol value is too long");

    this.authorize("ws.connect");
    const socket = protocols.length > 0 ? new WebSocket(url, protocols) : new WebSocket(url);
    const entry: OpenSocket = { id, url, socket, openWaiters: [] };
    this.sockets.set(id, entry);
    this.watchSocket(entry);
    return { connectionId: id, url, state: stateName(socket) };
  }

  private isCurrentSocket(entry: OpenSocket): boolean {
    return this.live && this.sockets.get(entry.id) === entry;
  }

  private watchSocket(entry: OpenSocket): void {
    const { socket, id, url } = entry;
    const settleWaiters = (error: Error | null) => {
      const waiters = entry.openWaiters.splice(0);
      for (const waiter of waiters) (error ? waiter.reject(error) : waiter.resolve());
    };
    socket.onopen = () => {
      settleWaiters(null);
      if (!this.isCurrentSocket(entry)) return;
      this.pushEvent("ws", { event: "open", connectionId: id, url, state: stateName(socket) });
      this.env.hostLog("info", `WS open ${id} -> ${url}`);
    };
    socket.onerror = () => {
      settleWaiters(new Error(`WebSocket ${id} failed while connecting`));
      if (!this.isCurrentSocket(entry)) return;
      this.pushEvent("ws", { event: "error", connectionId: id, url, state: stateName(socket) });
      this.env.hostLog("warn", `WS error ${id}`);
    };
    socket.onclose = (event: CloseEvent) => {
      settleWaiters(new Error(`WebSocket ${id} closed before open`));
      if (!this.isCurrentSocket(entry)) return;
      this.sockets.delete(id);
      const code = event?.code;
      const reason = event?.reason ?? "";
      this.pushEvent("ws", {
        event: "close",
        connectionId: id,
        url,
        code,
        reason,
        wasClean: event?.wasClean,
        state: stateName(socket),
      });
      this.env.hostLog("info", `WS close ${id} (code=${code}${reason ? `, reason=${reason}` : ""})`);
    };
    socket.onmessage = async (event: MessageEvent) => {
      if (!this.isCurrentSocket(entry)) return;
      const read = await readSocketData(event?.data, LIMITS.maxWebSocketMessageBytes);
      if (!this.isCurrentSocket(entry)) return;
      if (read.truncated) {
        this.env.hostLog("warn", `WS message on ${id} exceeded ${LIMITS.maxWebSocketMessageBytes} bytes and was truncated`);
      }
      this.pushEvent("ws", {
        event: "message",
        connectionId: id,
        url,
        dataType: read.dataType,
        text: read.text,
        json: read.truncated || read.text === null ? null : parseJsonOrNull(read.text),
        truncated: read.truncated,
        state: stateName(socket),
      });
    };
  }

  private waitForOpen(entry: OpenSocket): Promise<void> {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        const index = entry.openWaiters.indexOf(waiter);
        if (index >= 0) entry.openWaiters.splice(index, 1);
        reject(new Error(`WebSocket ${entry.id} did not open in time`));
      }, WS_OPEN_WAIT_MS);
      const waiter = {
        resolve: () => {
          clearTimeout(timer);
          resolve();
        },
        reject: (error: Error) => {
          clearTimeout(timer);
          reject(error);
        },
      };
      entry.openWaiters.push(waiter);
    });
  }

  private async wsSend(input: Record<string, unknown>): Promise<unknown> {
    const id = typeof input.connectionId === "string" || typeof input.connectionId === "number" ? String(input.connectionId).trim() : "";
    if (!id) throw new Error("Missing WebSocket connectionId");
    const entry = this.sockets.get(id);
    if (!entry) throw new Error(`WebSocket connection not found: ${id}`);

    const data = input.data;
    let frame: string | ArrayBuffer | ArrayBufferView;
    let size: number;
    if (typeof data === "string") {
      frame = data;
      size = utf8ByteLength(data);
    } else if (data instanceof ArrayBuffer) {
      frame = data;
      size = data.byteLength;
    } else if (ArrayBuffer.isView(data)) {
      frame = data;
      size = data.byteLength;
    } else {
      let encoded: string | undefined;
      try {
        encoded = JSON.stringify(data);
      } catch {
        encoded = undefined;
      }
      if (typeof encoded !== "string") throw new Error("WebSocket payload is not serializable");
      frame = encoded;
      size = utf8ByteLength(encoded);
    }
    if (size > LIMITS.maxWebSocketMessageBytes) throw new Error(`WebSocket payload exceeds ${LIMITS.maxWebSocketMessageBytes} bytes`);

    if (entry.socket.readyState === 0) await this.waitForOpen(entry);
    this.authorize("ws.send");
    if (entry.socket.readyState !== 1) throw new Error(`WebSocket ${id} is ${stateName(entry.socket)}`);
    entry.socket.send(frame as string);
    return { connectionId: id, state: stateName(entry.socket) };
  }

  private closeSocket(entry: OpenSocket, code?: number, reason?: string): void {
    try {
      if (code === undefined) entry.socket.close();
      else if (reason === undefined) entry.socket.close(code);
      else entry.socket.close(code, reason);
    } catch {
      // Already closed or a bad code the socket refused; nothing to keep.
    }
  }

  private wsClose(input: Record<string, unknown>): true {
    let reason: string | undefined;
    if (input.reason !== undefined && input.reason !== null) {
      reason = String(input.reason);
      if (reason.length > WS_CLOSE_REASON_MAX) throw new Error(`WebSocket close reason exceeds ${WS_CLOSE_REASON_MAX} characters`);
    }
    let code: number | undefined;
    if (input.code !== undefined && input.code !== null) {
      code = Number(input.code);
      if (!Number.isInteger(code) || code < 1000 || code > 4999) {
        throw new Error("WebSocket close code must be between 1000 and 4999");
      }
    }
    const id = typeof input.connectionId === "string" || typeof input.connectionId === "number" ? String(input.connectionId).trim() : "";
    if (id) {
      const entry = this.sockets.get(id);
      if (!entry) throw new Error(`WebSocket connection not found: ${id}`);
      this.closeSocket(entry, code, reason);
    } else {
      for (const entry of this.sockets.values()) this.closeSocket(entry, code, reason);
    }
    return true;
  }

  // ---- settings ----
  private async settings(action: string, script: ManagedScript, input: Record<string, unknown>): Promise<unknown> {
    const section = buildSettingsSection(script.id);
    if (action === "settings.all") {
      const all = asRecord(await this.env.invoke("get_all_settings"));
      const own = all[section];
      return own !== null && typeof own === "object" && !Array.isArray(own) ? own : {};
    }
    const key = typeof input.key === "string" || typeof input.key === "number" ? String(input.key).trim() : "";
    if (!key) throw new Error("Missing settings key");
    if (!SETTINGS_KEY_PATTERN.test(key)) throw new Error("Settings key contains unsupported characters");
    if (key.length > LIMITS.maxSettingsKeyChars) throw new Error("Settings key is too long");

    if (action === "settings.get") {
      const stored = await this.env.invoke("get_setting", { section, key });
      if (stored === null || stored === undefined) return input.defaultValue === undefined ? null : input.defaultValue;
      return stored;
    }
    const value = input.value === null || input.value === undefined ? "" : String(input.value);
    if (utf8ByteLength(value) > LIMITS.maxSettingsValueChars) {
      throw new Error(`Settings value exceeds ${LIMITS.maxSettingsValueChars} bytes`);
    }
    this.authorize("settings.set");
    await this.env.invoke("update_setting", { section, key, value });
    return true;
  }

  // ---- modal ----
  private async modal(action: string, script: ManagedScript, payload: unknown, input: Record<string, unknown>): Promise<unknown> {
    const describePayload = (fallback: string): string => {
      if (typeof payload === "string") return payload;
      if (input.message !== undefined && input.message !== null) return String(input.message);
      if (payload === undefined || payload === null || (typeof payload === "object" && Object.keys(input).length === 0)) return fallback;
      try {
        return JSON.stringify(payload) ?? fallback;
      } catch {
        return fallback;
      }
    };
    const title = (fallback: string) => truncateForLog(input.title === undefined || input.title === null ? fallback : String(input.title), MODAL_TITLE_MAX);

    if (action === "modal.alert" || action === "modal.confirm") {
      const message = truncateForLog(describePayload(action === "modal.confirm" ? "Continue?" : ""), MODAL_TEXT_MAX);
      return Boolean(await this.env.confirm(`${title(script.name)}\n\n${message}`));
    }
    if (action === "modal.prompt") {
      const message = truncateForLog(input.message === undefined || input.message === null ? "Input" : String(input.message), MODAL_TEXT_MAX);
      const fallback = truncateForLog(input.defaultValue === undefined || input.defaultValue === null ? "" : String(input.defaultValue), MODAL_TEXT_MAX);
      const answer = await this.env.prompt(message, fallback);
      return answer === null || answer === undefined ? null : String(answer);
    }
    const data = input.data !== undefined ? input.data : payload;
    let json: string;
    try {
      json = JSON.stringify(data ?? null, null, 2) ?? "null";
    } catch {
      json = String(data);
    }
    this.env.showModal(title(`${script.name} Data`), truncateForLog(json, MODAL_JSON_MAX));
    return true;
  }

  // ---- UI ----
  private uiPatch(input: Record<string, unknown>): true {
    const id = uiId(input.id);
    if (!id) throw new Error("Missing or invalid UI element id");
    let encoded = "";
    try {
      encoded = JSON.stringify(input.patch ?? {}) ?? "";
    } catch {
      encoded = "";
    }
    if (utf8ByteLength(encoded) > LIMITS.maxUiPatchBytes) throw new Error(`UI patch exceeds ${LIMITS.maxUiPatchBytes} bytes`);
    const patch = asRecord(input.patch);
    const current = this.env.getUi();
    const index = current.findIndex((element) => element.id === id);
    if (index < 0) return true;
    let element = applyUiFields(current[index], patch);
    if (typeof patch.type === "string" && patch.type.trim()) {
      const type = patch.type.trim();
      element = { ...element, type: (UI_TYPES.has(type) ? type : "text") as ScriptUiElementType };
    }
    const next = current.slice();
    next[index] = element;
    this.env.setUi(next);
    return true;
  }
}

// ---------------------------------------------------------------------------
// Reading bodies with a size cap
// ---------------------------------------------------------------------------

function parseJsonOrNull(text: string): unknown {
  if (!text.trim()) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

async function readLimitedText(response: Response, cap: number, controller: AbortController): Promise<string> {
  const tooBig = () => new Error(`HTTP response exceeds ${cap} bytes`);
  const stream = response.body;
  if (stream && typeof stream.getReader === "function") {
    const reader = stream.getReader();
    const chunks: Uint8Array[] = [];
    let total = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      total += value.byteLength;
      if (total > cap) {
        controller.abort();
        void reader.cancel().catch(() => {});
        throw tooBig();
      }
      chunks.push(value);
    }
    const joined = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      joined.set(chunk, offset);
      offset += chunk.byteLength;
    }
    return new TextDecoder().decode(joined);
  }
  const text = await response.text();
  if (utf8ByteLength(text) > cap) throw tooBig();
  return text;
}

interface SocketRead {
  dataType: string;
  text: string | null;
  truncated: boolean;
}

function decodeCapped(bytes: Uint8Array, cap: number): { text: string; truncated: boolean } {
  const truncated = bytes.byteLength > cap;
  return { text: new TextDecoder().decode(truncated ? bytes.subarray(0, cap) : bytes), truncated };
}

async function readSocketData(data: unknown, cap: number): Promise<SocketRead> {
  if (typeof data === "string") {
    if (utf8ByteLength(data) <= cap) return { dataType: "text", text: data, truncated: false };
    const capped = decodeCapped(new TextEncoder().encode(data), cap);
    return { dataType: "text", text: capped.text, truncated: true };
  }
  if (typeof Blob !== "undefined" && data instanceof Blob) {
    const truncated = data.size > cap;
    const text = await (truncated ? data.slice(0, cap) : data).text();
    return { dataType: "blob", text, truncated };
  }
  if (data instanceof ArrayBuffer) {
    const capped = decodeCapped(new Uint8Array(data), cap);
    return { dataType: "arrayBuffer", ...capped };
  }
  if (ArrayBuffer.isView(data)) {
    const capped = decodeCapped(new Uint8Array(data.buffer, data.byteOffset, data.byteLength), cap);
    return { dataType: "arrayBuffer", ...capped };
  }
  return { dataType: typeof data, text: null, truncated: false };
}

