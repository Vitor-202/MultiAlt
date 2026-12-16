/**
 * Shapes shared by the Scripts page, the sandbox worker protocol and the PRO
 * JavaScript workspace. Field names are part of stored data (`RAMScripts.json`)
 * and of the worker protocol, so they do not change.
 * Spec: docs/gpl-rewrite/specs/B07-scripts.md, section 1.1.
 */

export type ScriptStatus = "idle" | "running" | "stopped" | "error";

export type ScriptLogLevel = "debug" | "info" | "warn" | "error";

/** What a script may ask the app for. Every flag starts off. */
export interface ScriptPermissions {
  allowInvoke: boolean;
  allowHttp: boolean;
  allowWebSocket: boolean;
  allowWindow: boolean;
  allowModal: boolean;
  allowSettings: boolean;
  allowUi: boolean;
  /**
   * Lets HTTP/WebSocket reach localhost and the LAN. Kept in RAMSettings.ini
   * ([ScriptPrivateNetwork]), never in RAMScripts.json; missing means denied.
   */
  allowPrivateNetwork?: boolean;
}

export interface ManagedScript {
  id: string;
  name: string;
  description: string;
  language: string;
  source: string;
  permissions: ScriptPermissions;
  autoStart: boolean;
  /** Phone remote (PRO): the owner lets a paired phone start this saved script by its id. Off by default. */
  canRunFromPhone?: boolean;
  trusted: boolean;
  enabled: boolean;
  createdAtMs: number;
  updatedAtMs: number;
  /** PRO workspace only: the script's file, e.g. `scripts/farm.js`. */
  path?: string;
}

export interface ScriptLogEntry {
  id: string;
  at: number;
  level: ScriptLogLevel;
  source: "script" | "host";
  message: string;
  runId?: string;
}

export type ScriptUiElementType = "button" | "text" | "number" | "toggle" | "select" | "textarea" | "badge" | "divider";

export interface ScriptUiOption {
  label: string;
  value: string;
}

export interface ScriptUiElement {
  id: string;
  type: ScriptUiElementType;
  label?: string;
  text?: string;
  value?: string | number | boolean;
  placeholder?: string;
  min?: number;
  max?: number;
  step?: number;
  rows?: number;
  width?: number;
  options?: ScriptUiOption[];
  disabled?: boolean;
  tone?: "default" | "success" | "warn" | "error" | "accent";
}

export interface ScriptRuntimeState {
  status: ScriptStatus;
  startedAtMs: number | null;
  stoppedAtMs: number | null;
  lastError: string | null;
  uiElements: ScriptUiElement[];
}

// ---- Worker -> page messages ----

export interface WorkerHostRequest {
  type: "host-request";
  requestId: string;
  action: string;
  payload: unknown;
}

export interface WorkerHostLog {
  type: "host-log";
  level: ScriptLogLevel;
  message: string;
}

export interface WorkerScriptFinished {
  type: "script-finished";
}

export interface WorkerScriptError {
  type: "script-error";
  error: string;
}

export type WorkerIncomingMessage = WorkerHostRequest | WorkerHostLog | WorkerScriptFinished | WorkerScriptError;

// ---- Data handed to scripts ----

export interface ScriptWindowAccount {
  userId: number;
  username: string;
  alias: string;
  group: string;
  valid: boolean;
  lastUse: string;
  lastAttemptedRefresh: string;
}

/** The app state a script can read (`ram.window.*` and `window:update`). */
export interface ScriptWindowSnapshot {
  ts: number;
  placeId: string;
  jobId: string;
  launchData: string;
  selectedUserIds: number[];
  accounts: ScriptWindowAccount[];
  presenceByUserId: Record<string, number>;
  launchedUserIds: number[];
  botting: unknown;
  settings: Record<string, Record<string, string>>;
}

export interface ScriptHttpRequestInput {
  url: string;
  method?: string;
  headers?: Record<string, string>;
  body?: unknown;
  timeoutMs?: number;
}

export interface ScriptWebSocketConnectInput {
  url: string;
  connectionId?: string;
  protocols?: string[] | string;
}
