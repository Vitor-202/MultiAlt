import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { setActivity } from "../layout/activeNow";
import { createPortal } from "react-dom";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { useStore } from "../../store.tsx";
import { useTr as useText } from "../../i18n/text.ts";
import { usePrompt as usePromptDialog, useConfirm } from "../../hooks/usePrompt.tsx";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { ENABLE_PYTHON_SCRIPTS } from "../../featureFlags";
import { PageShell } from "./PageShell";
import { MenuItemView, type MenuItem } from "../menus/MenuItemView";
import { PYTHON_PAGE_INTRO, ScriptsModeSwitch, useScriptsMode } from "../python/ScriptsModeSwitch";
import { ScriptLibrary, type ScriptTemplateKind } from "../scripts/ScriptLibrary";
import { ScriptEmptyState, ScriptFooter, ScriptHeader, ScriptTabBar, type ScriptTabId } from "../scripts/ScriptDetailParts";
import { ScriptSettingsPane } from "../scripts/ScriptSettingsPane";
import { ScriptUiRenderer } from "../scripts/ScriptUiRenderer";
import { ScriptLogsPane } from "../scripts/ScriptLogsPane";
import { ScriptApiPane } from "../scripts/ScriptApiPane";
import { JsEditorProHint } from "../scripts/JsEditorProHint";
import { JsWorkspaceProHint } from "../scripts/JsWorkspaceProHint";
type JsWorkspaceApiType = any; declare const JsWorkspaceApiType: any;
import { createScriptWorker } from "../../scripting/workerSource";
import { SCRIPT_INVOKE_COMMANDS, ScriptRun, type RunEnvironment } from "../../scripting/scriptHost";
import { SCRIPT_TEMPLATES } from "../../scripting/scriptTemplates";
import {
  SANITIZED_INVOKE_COMMAND_NAMES,
  SCRIPT_SECURITY_LIMITS,
  getScriptSecuritySignature,
  sanitizeScriptSourceForSave,
  snapshotForPermissions,
  truncateForLog,
  utf8ByteLength,
} from "../../scripting/security";
import type {
  ManagedScript,
  ScriptLogEntry,
  ScriptLogLevel,
  ScriptPermissions,
  ScriptRuntimeState,
  ScriptUiElement,
  ScriptWindowSnapshot,
} from "../../scripting/types";

/*
 * The Scripts page in JavaScript mode: the script library, the editor, and the
 * runs. Each run is a sandbox worker (scripting/workerSource) answered by a
 * ScriptRun (scripting/scriptHost). The page stays mounted while the app is
 * open (App.tsx passes `active`), so scripts keep running on other pages.
 * Spec: docs/gpl-rewrite/specs/B07-scripts.md.
 */

// ---------------------------------------------------------------------------
// Public helpers (used by other modules and tests)
// ---------------------------------------------------------------------------

export { SCRIPT_INVOKE_COMMANDS };

/** Every command a script may call (the filtered get_accounts included), sorted for the API tab. */
export const SCRIPT_INVOKE_COMMAND_LIST: readonly string[] = Object.freeze(
  [...SCRIPT_INVOKE_COMMANDS, ...SANITIZED_INVOKE_COMMAND_NAMES].sort((a, b) => a.localeCompare(b))
);

const SECRET_KEY_ENDINGS = ["password", "apikey", "api_key", "secret", "token"];
const FLAG_KEY_PREFIXES = ["allow", "every", "auto", "require"];

/** A settings key that holds a credential (and is not an on/off flag about one). */
export function isSecretSettingKey(key: string): boolean {
  const lower = String(key).toLowerCase();
  return SECRET_KEY_ENDINGS.some((end) => lower.endsWith(end)) && !FLAG_KEY_PREFIXES.some((start) => lower.startsWith(start));
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

/** The app settings as scripts see them: no credentials and no Discord webhook URL. */
export function redactSecretSettings<T>(settings: T): T {
  if (!isRecord(settings)) return settings;
  const out: Record<string, unknown> = {};
  for (const [section, values] of Object.entries(settings)) {
    if (!isRecord(values)) {
      out[section] = values;
      continue;
    }
    const isWebhook = section.toLowerCase() === "webhook";
    const kept: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(values)) {
      if (isSecretSettingKey(key)) continue;
      if (isWebhook && key.toLowerCase() === "url") continue;
      kept[key] = value;
    }
    out[section] = kept;
  }
  return out as T;
}

const PRIVATE_NETWORK_SECTION = "ScriptPrivateNetwork";

/** Which scripts the user let reach localhost/LAN (RAMSettings.ini). Any failure denies everything. */
export async function loadPrivateNetworkGrants(): Promise<Record<string, boolean>> {
  try {
    const all = await tauriInvoke<Record<string, Record<string, string>>>("get_all_settings");
    const section = isRecord(all) ? all[PRIVATE_NETWORK_SECTION] : undefined;
    const grants: Record<string, boolean> = {};
    if (isRecord(section)) {
      for (const [id, value] of Object.entries(section)) grants[id] = String(value).trim().toLowerCase() === "true";
    }
    return grants;
  } catch {
    return {};
  }
}

// ---------------------------------------------------------------------------
// Script records
// ---------------------------------------------------------------------------

const DENIED = false;
const NO_PERMISSIONS: Required<ScriptPermissions> = {
  allowInvoke: DENIED,
  allowHttp: DENIED,
  allowWebSocket: DENIED,
  allowWindow: DENIED,
  allowModal: DENIED,
  allowSettings: DENIED,
  allowUi: DENIED,
  allowPrivateNetwork: DENIED,
};

const LIMITS = SCRIPT_SECURITY_LIMITS;
const LOG_LINES_PER_SCRIPT = 800;
const LOG_LEVELS: ReadonlySet<string> = new Set(["debug", "info", "warn", "error"]);
const TRUST_QUESTION = "Trusting a script allows command calls, HTTP access, and settings writes. Continue?";

function byName(a: ManagedScript, b: ManagedScript): number {
  return a.name.localeCompare(b.name);
}

function randomPart(length: number): string {
  let out = "";
  while (out.length < length) out += Math.floor(Math.random() * 36).toString(36);
  return out;
}

function newScriptId(): string {
  return `script-${Date.now()}-${randomPart(8)}`;
}

function clockLabel(at: number): string {
  const d = new Date(at);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

/** A script as it came from the backend, with defaults filled in and the INI grant applied. */
function normalizeLoaded(raw: Partial<ManagedScript>, privateNetwork: boolean, path?: string): ManagedScript {
  const now = Date.now();
  const permissions = { ...NO_PERMISSIONS };
  const incoming: Record<string, unknown> = isRecord(raw.permissions) ? raw.permissions : {};
  for (const key of Object.keys(NO_PERMISSIONS) as Array<keyof ScriptPermissions>) {
    if (key !== "allowPrivateNetwork") permissions[key] = incoming[key] === true;
  }
  permissions.allowPrivateNetwork = privateNetwork;
  const script: ManagedScript = {
    id: String(raw.id ?? ""),
    name: String(raw.name ?? "").trim() || "Unnamed Script",
    description: String(raw.description ?? ""),
    language: raw.language ? String(raw.language) : "javascript",
    source: String(raw.source ?? ""),
    enabled: raw.enabled !== false,
    trusted: raw.trusted === true,
    autoStart: raw.autoStart === true,
    canRunFromPhone: raw.canRunFromPhone === true,
    permissions,
    createdAtMs: typeof raw.createdAtMs === "number" ? raw.createdAtMs : now,
    updatedAtMs: typeof raw.updatedAtMs === "number" ? raw.updatedAtMs : now,
  };
  const filePath = path ?? raw.path;
  if (filePath) script.path = filePath;
  return script;
}

/** Cleans and checks a script before it is written. Throws on what the backend would refuse anyway. */
function prepareForSave(input: ManagedScript): ManagedScript {
  const id = String(input.id ?? "").trim().slice(0, LIMITS.maxScriptIdChars);
  if (!id) throw new Error("Script id is required");
  const name = String(input.name ?? "").trim().slice(0, LIMITS.maxScriptNameChars) || "Unnamed Script";
  const source = sanitizeScriptSourceForSave(input.source);
  if (utf8ByteLength(source) > LIMITS.maxScriptSourceBytes) {
    throw new Error(`Script source exceeds ${LIMITS.maxScriptSourceBytes} bytes`);
  }
  const prepared: ManagedScript = {
    ...input,
    id,
    name,
    description: String(input.description ?? "").trim().slice(0, LIMITS.maxScriptDescriptionChars),
    language: "javascript",
    source,
    permissions: { ...NO_PERMISSIONS, ...input.permissions },
  };
  return prepared;
}

function idleRuntime(): ScriptRuntimeState {
  return { status: "idle", startedAtMs: null, stoppedAtMs: null, lastError: null, uiElements: [] };
}

function exportFileName(name: string): string {
  const safe = name.replace(/[^a-zA-Z0-9-_]/g, "_");
  return `${safe || "script"}.js`;
}

const API_SNIPPET = [
  "// Read the app state (needs Window Snapshot).",
  "const snapshot = await ram.window.snapshot();",
  'ram.info("Accounts:", snapshot.accounts.length);',
  "",
  "// Call an app command (needs Invoke Rust Commands and trusted mode).",
  'const presence = await ram.invoke("get_presence", { userIds: snapshot.selectedUserIds });',
  "ram.info(presence);",
  "",
  "// React to the app while the script keeps running.",
  'ram.on("window:update", (next) => ram.debug("selected", next.selectedUserIds));',
  "while (true) await ram.sleep(1000);",
  "",
].join("\n");

type WorkspaceApi = typeof JsWorkspaceApiType;
type Backend = "pending" | "classic" | "workspace";

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

export function ScriptsPage({ active, onLeave }: { active: boolean; onLeave: () => void }) {
  const store = useStore();
  const t = useText();
  const prompt = usePromptDialog();
  const confirm = useConfirm();
  const [mode, setMode] = useScriptsMode();

  // Latest values for callbacks that outlive a render (workers, timers).
  const storeRef = useRef(store);
  storeRef.current = store;
  const dialogsRef = useRef({ prompt, confirm });
  dialogsRef.current = { prompt, confirm };

  const [backend, setBackend] = useState<Backend>("classic");
  const backendRef = useRef<Backend>(backend);
  const workspaceApiRef = useRef<WorkspaceApi | null>(null);

  const [scripts, setScripts] = useState<ManagedScript[]>([]);
  const scriptsRef = useRef<ManagedScript[]>([]);
  const [loaded, setLoaded] = useState(false);

  const [runtimeByScript, setRuntimeByScript] = useState<Record<string, ScriptRuntimeState>>({});
  const runtimeRef = useRef<Record<string, ScriptRuntimeState>>({});
  const [logsByScript, setLogsByScript] = useState<Record<string, ScriptLogEntry[]>>({});
  const [, setRunLabels] = useState<Record<string, string>>({});
  const runsRef = useRef(new Map<string, ScriptRun>());
  const lastRunIdRef = useRef(new Map<string, string>());
  const logCounterRef = useRef(0);
  const autoStartDoneRef = useRef(false);

  // Classic screen: what is open and its unsaved edits (kept here so they survive leaving the page).
  const [selectedId, setSelectedId] = useState(null as string | null);
  const selectedIdRef = useRef<string | null>(null);
  const [draft, setDraft] = useState<ManagedScript | null>(null);
  const [dirty, setDirtyState] = useState(false);
  const dirtyRef = useRef(false);
  const [saving, setSaving] = useState(false);

  const setDirty = useCallback((next: boolean) => {
    dirtyRef.current = next;
    setDirtyState(next);
  }, []);

  const selectScript = useCallback(
    (id: string | null) => {
      if (id !== selectedIdRef.current) setDirty(false);
      selectedIdRef.current = id;
      setSelectedId(id);
    },
    [setDirty]
  );

  // ---- logs and runtime state ----
  const appendLog = useCallback((scriptId: string, level: ScriptLogLevel, source: "script" | "host", message: unknown, runId?: string) => {
    logCounterRef.current += 1;
    const at = Date.now();
    const entry: ScriptLogEntry = {
      id: `${at.toString(36)}-${logCounterRef.current}`,
      at,
      level,
      source,
      message: truncateForLog(message),
      runId: runId ?? lastRunIdRef.current.get(scriptId),
    };
    setLogsByScript((prev) => {
      const list = prev[scriptId] ?? [];
      const next = list.length >= LOG_LINES_PER_SCRIPT ? list.slice(list.length - LOG_LINES_PER_SCRIPT + 1) : list.slice();
      next.push(entry);
      return { ...prev, [scriptId]: next };
    });
  }, []);

  const updateRuntime = useCallback(
    (scriptId: string, change: Partial<ScriptRuntimeState> | ((prev: ScriptRuntimeState) => ScriptRuntimeState)) => {
      const prev = runtimeRef.current[scriptId] ?? idleRuntime();
      const next = typeof change === "function" ? change(prev) : { ...prev, ...change };
      runtimeRef.current = { ...runtimeRef.current, [scriptId]: next };
      setRuntimeByScript(runtimeRef.current);
    },
    []
  );

  const buildSnapshot = useCallback((): ScriptWindowSnapshot => {
    const s = storeRef.current;
    const presence: Record<string, number> = {};
    s.presenceByUserId?.forEach((value: number, key: number) => {
      presence[String(key)] = value;
    });
    return {
      ts: Date.now(),
      placeId: String(s.placeId ?? ""),
      jobId: String(s.jobId ?? ""),
      launchData: String(s.launchData ?? ""),
      selectedUserIds: [...(s.selectedIds ?? [])],
      accounts: (s.accounts ?? []).map((account) => ({
        userId: account.UserID,
        username: account.Username,
        alias: account.Alias,
        group: account.Group,
        valid: account.Valid,
        lastUse: account["LastUse"],
        lastAttemptedRefresh: account["LastAttemptedRefresh"],
      })),
      presenceByUserId: presence,
      launchedUserIds: [...(s.launchedByProgram ?? [])],
      botting: s.bottingStatus ?? null,
      settings: redactSecretSettings(s.settings ?? {}),
    };
  }, []);

  const findScript = useCallback((id: string) => scriptsRef.current.find((script) => script.id === id), []);

  // A run the phone asked for sees the accounts the phone picked as its selection (never the PC's own selection).
  const phoneSelectionRef = useRef(new Map<string, number[]>());
  const snapshotFor = useCallback(
    (scriptId: string): ScriptWindowSnapshot => {
      const base = buildSnapshot();
      const picked = phoneSelectionRef.current.get(scriptId);
      return picked ? { ...base, selectedUserIds: [...picked] } : base;
    },
    [buildSnapshot]
  );

  // ---- runs ----
  /** Ends a run that the worker finished (or that failed). */
  const finishRun = useCallback(
    (scriptId: string, run: ScriptRun, status: "stopped" | "error", error: string | null) => {
      run.dispose();
      try {
        run.worker.terminate();
      } catch {
        // Already gone.
      }
      if (runsRef.current.get(scriptId) === run) runsRef.current.delete(scriptId);
      updateRuntime(scriptId, { status, stoppedAtMs: Date.now(), lastError: error, uiElements: [] });
    },
    [updateRuntime]
  );

  /** Stops the current run of a script. `logged` writes "Script stopped" (a user's Stop). */
  const stopRun = useCallback(
    (scriptId: string, logged: boolean) => {
      const run = runsRef.current.get(scriptId);
      if (!run) return;
      runsRef.current.delete(scriptId);
      run.dispose();
      try {
        run.worker.postMessage({ type: "stop" });
      } catch {
        // The worker may already be closed.
      }
      try {
        run.worker.terminate();
      } catch {
        // Already gone.
      }
      if (logged) appendLog(scriptId, "info", "host", "Script stopped", run.runId);
      updateRuntime(scriptId, { status: "stopped", stoppedAtMs: Date.now(), lastError: null, uiElements: [] });
    },
    [appendLog, updateRuntime]
  );

  const stopAllRuns = useCallback(
    (logged: boolean) => {
      for (const id of [...runsRef.current.keys()]) stopRun(id, logged);
    },
    [stopRun]
  );

  const handleWorkerMessage = useCallback(
    (scriptId: string, run: ScriptRun, data: unknown) => {
      // A worker that was replaced (Restart) or stopped is no longer heard.
      if (runsRef.current.get(scriptId) !== run || !isRecord(data)) return;
      switch (data.type) {
        case "host-log": {
          const level = typeof data.level === "string" && LOG_LEVELS.has(data.level) ? (data.level as ScriptLogLevel) : "info";
          appendLog(scriptId, level, "script", data.message ?? "", run.runId);
          break;
        }
        case "host-request":
          void run.handleRequest(data);
          break;
        case "script-finished":
          appendLog(scriptId, "info", "host", "Script finished", run.runId);
          finishRun(scriptId, run, "stopped", null);
          break;
        case "script-error": {
          const text = String(data.error ?? "Script error");
          appendLog(scriptId, "error", "host", text, run.runId);
          finishRun(scriptId, run, "error", text);
          break;
        }
        default:
          break;
      }
    },
    [appendLog, finishRun]
  );

  const startScript = useCallback(
    async (scriptId: string, origin: "user" | "auto" | "phone"): Promise<boolean> => {
      const script = findScript(scriptId);
      if (!script) return false;
      if (!script.enabled) {
        if (origin === "user") storeRef.current.addToast(t("Enable the script before running"));
        else appendLog(scriptId, "warn", "host", "Cannot start disabled script");
        return false;
      }

      let code: string;
      let libs: Array<{ path: string; code: string }> | null = null;
      const api = workspaceApiRef.current;
      if (script.path && backendRef.current === "workspace" && api) {
        try {
          const bundle = await api.runBundle(script.path);
          code = String(bundle?.source ?? "");
          libs = (Array.isArray(bundle?.libs) ? bundle.libs : []).map((lib: any) => ({ path: lib.path, code: lib.source }));
        } catch (error) {
          const text = String(error);
          appendLog(scriptId, "error", "host", text);
          updateRuntime(scriptId, { status: "error", lastError: text, stoppedAtMs: Date.now(), uiElements: [] });
          return false;
        }
      } else {
        code = sanitizeScriptSourceForSave(script.source);
      }

      if (utf8ByteLength(code) > LIMITS.maxScriptSourceBytes) {
        const text = `Script source exceeds ${LIMITS.maxScriptSourceBytes} bytes and was blocked`;
        appendLog(scriptId, "error", "host", text);
        updateRuntime(scriptId, { status: "error", lastError: text, stoppedAtMs: Date.now(), uiElements: [] });
        return false;
      }

      stopRun(scriptId, false);
      // Only a phone-started run sees the phone's accounts as its selection.
      if (origin !== "phone") phoneSelectionRef.current.delete(scriptId);
      const startedAt = Date.now();
      const runId = `run-${startedAt.toString(36)}-${randomPart(6)}`;
      const worker = createScriptWorker();
      const env: RunEnvironment = {
        currentScript: () => findScript(scriptId),
        snapshot: () => snapshotFor(scriptId),
        invoke: (command, args) => (args === undefined ? tauriInvoke(command) : tauriInvoke(command, args)),
        confirm: (message) => dialogsRef.current.confirm(message, false),
        prompt: (message, defaultValue) => dialogsRef.current.prompt(message, defaultValue),
        showModal: (title, text) => storeRef.current.showModal(title, text),
        hostLog: (level, message) => appendLog(scriptId, level, "host", message, runId),
        getUi: () => runtimeRef.current[scriptId]?.uiElements ?? [],
        setUi: (elements) => {
          if (runsRef.current.get(scriptId) !== run) return;
          updateRuntime(scriptId, (prev) => ({ ...prev, uiElements: elements }));
        },
      };
      const run = new ScriptRun(scriptId, runId, worker, env);
      runsRef.current.set(scriptId, run);
      lastRunIdRef.current.set(scriptId, runId);
      worker.onmessage = (event: MessageEvent) => handleWorkerMessage(scriptId, run, event?.data);
      worker.onerror = (event: ErrorEvent) => {
        event?.preventDefault?.();
        if (runsRef.current.get(scriptId) !== run) return;
        const text = event?.message || "Worker crashed";
        appendLog(scriptId, "error", "host", text, runId);
        finishRun(scriptId, run, "error", text);
      };

      setRunLabels((prev) => ({ ...prev, [scriptId]: `${script.name} ${clockLabel(startedAt)}` }));
      appendLog(scriptId, "info", "host", `Starting ${script.name}`, runId);
      updateRuntime(scriptId, { status: "running", startedAtMs: startedAt, stoppedAtMs: null, lastError: null, uiElements: [] });

      const { allowPrivateNetwork: _grant, ...permissions } = script.permissions;
      worker.postMessage({
        type: "start",
        code,
        metadata: { id: script.id, name: script.name, trusted: script.trusted, permissions: { ...permissions, allowPrivateNetwork: _grant === true } },
        ...(libs ? { libs } : {}),
      });
      run.pushEvent("window:update", snapshotForPermissions(snapshotFor(scriptId), script.permissions));
      return true;
    },
    [appendLog, snapshotFor, findScript, finishRun, handleWorkerMessage, stopRun, t, updateRuntime]
  );

  const restartScript = useCallback(
    (scriptId: string) => {
      stopRun(scriptId, false);
      void startScript(scriptId, "user");
    },
    [startScript, stopRun]
  );

  // ---- the script list ----
  /** Installs a new list and stops runs it no longer allows. */
  const applyScripts = useCallback(
    (next: ManagedScript[]) => {
      const before = new Map(scriptsRef.current.map((script) => [script.id, script]));
      const sorted = next.slice().sort(byName);
      scriptsRef.current = sorted;
      setScripts(sorted);
      for (const scriptId of [...runsRef.current.keys()]) {
        const now = sorted.find((script) => script.id === scriptId);
        if (!now) {
          stopRun(scriptId, false);
          continue;
        }
        const previous = before.get(scriptId);
        if (previous && getScriptSecuritySignature(previous) !== getScriptSecuritySignature(now)) {
          appendLog(scriptId, "warn", "host", "Script trust/permissions changed, stopping runtime");
          stopRun(scriptId, false);
          continue;
        }
        if (!now.enabled) stopRun(scriptId, true);
      }
    },
    [appendLog, stopRun]
  );

  const loadScripts = useCallback(async () => {
    try {
      const grants = await loadPrivateNetworkGrants();
      let raw: Array<Partial<ManagedScript>>;
      const api = workspaceApiRef.current;
      if (backendRef.current === "workspace" && api) {
        try {
          raw = await api.listScripts();
        } catch (error) {
          storeRef.current.addToast(String(error), "warn");
          backendRef.current = "classic";
          setBackend("classic");
          raw = await tauriInvoke<ManagedScript[]>("get_scripts");
        }
      } else {
        raw = await tauriInvoke<ManagedScript[]>("get_scripts");
      }
      const list = (Array.isArray(raw) ? raw : []).map((entry) => normalizeLoaded(entry, grants[String(entry.id)] === true));
      applyScripts(list);
      if (!selectedIdRef.current || !list.some((script) => script.id === selectedIdRef.current)) {
        selectScript(list.length > 0 ? list[0].id : null);
      }
      return list;
    } catch (error) {
      storeRef.current.setError(String(error));
      return null;
    } finally {
      setLoaded(true);
    }
  }, [applyScripts, selectScript]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      let next: Backend = "classic";
      if (cancelled) return;
      backendRef.current = next;
      setBackend(next);
      const list = await loadScripts();
      if (cancelled || !list || autoStartDoneRef.current) return;
      autoStartDoneRef.current = true;
      for (const script of list) {
        if (script.enabled && script.autoStart) void startScript(script.id, "auto");
      }
    })();
    return () => {
      cancelled = true;
      stopAllRuns(false);
    };
    // Mount only: the callbacks read refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The phone remote (PRO) asks for a saved script by id: it runs here, in the usual sandbox, and only when the
  // owner turned on "Can run from the phone" for that script. A missing or off script answers "failed".
  const phoneRunRef = useRef<(scriptId: string, userIds: number[]) => Promise<"started" | "failed" | "busy">>(async () => "failed");
  phoneRunRef.current = async (scriptId, userIds) => {
    const script = findScript(scriptId);
    if (!script || script.canRunFromPhone !== true || !script.enabled) return "failed";
    // Already running here: never restart the owner's run (the phone gets "busy").
    if (runsRef.current.has(scriptId)) return "busy";
    // Read locally again (the phone's word is never enough): every account must still exist here.
    const known = new Set((storeRef.current.accounts ?? []).map((account) => account.UserID));
    if (!userIds.every((id) => known.has(id))) return "failed";
    phoneSelectionRef.current.set(scriptId, userIds);
    appendLog(scriptId, "info", "host", "Started from a paired phone");
    return (await startScript(scriptId, "phone")) ? "started" : "failed";
  };
  useEffect(() => {
    return;
  }, []);

  // Push the app state to every running script when it changes.
  useEffect(() => {
    if (runsRef.current.size === 0) return;
    for (const [scriptId, run] of runsRef.current) {
      const script = findScript(scriptId);
      run.pushEvent("window:update", snapshotForPermissions(snapshotFor(scriptId), script?.permissions ?? { allowWindow: false }));
    }
  }, [
    snapshotFor,
    findScript,
    store.placeId,
    store.jobId,
    store.launchData,
    store.selectedIds,
    store.accounts,
    store.presenceByUserId,
    store.launchedByProgram,
    store.bottingStatus,
    store.settings,
  ]);

  // The draft follows the selected script unless it has unsaved edits.
  useEffect(() => {
    const saved = selectedId ? scripts.find((script) => script.id === selectedId) : undefined;
    if (!saved) {
      setDraft(null);
      return;
    }
    setDraft((prev) => (prev && prev.id === saved.id && dirtyRef.current ? prev : { ...saved }));
  }, [scripts, selectedId]);

  // ---- writes ----
  const persist = useCallback(
    async (input: ManagedScript): Promise<ManagedScript | null> => {
      try {
        const prepared = prepareForSave(input);
        const grant = prepared.permissions.allowPrivateNetwork === true;
        const api = workspaceApiRef.current;
        let returned: Partial<ManagedScript>;
        if (prepared.path && backendRef.current === "workspace" && api) {
          const meta = await api.saveScriptMeta(prepared.path, {
            id: prepared.id,
            description: prepared.description,
            enabled: prepared.enabled,
            trusted: prepared.trusted,
            autoStart: prepared.autoStart,
            canRunFromPhone: prepared.canRunFromPhone === true,
            permissions: prepared.permissions,
            createdAtMs: prepared.createdAtMs,
          });
          const previous = findScript(prepared.id) ?? prepared;
          returned = { ...previous, ...(isRecord(meta) ? meta : {}), path: prepared.path };
        } else {
          returned = await tauriInvoke<ManagedScript>("save_script", { script: prepared });
        }
        await tauriInvoke("update_setting", { section: PRIVATE_NETWORK_SECTION, key: prepared.id, value: grant ? "true" : "false" });
        const saved = normalizeLoaded(isRecord(returned) ? returned : prepared, grant, prepared.path);
        applyScripts([...scriptsRef.current.filter((script) => script.id !== saved.id), saved]);
        return saved;
      } catch (error) {
        storeRef.current.setError(String(error));
        return null;
      }
    },
    [applyScripts, findScript]
  );

  /** Copies trust/enabled flags of a saved script into the open draft, so a later Save keeps them. */
  const syncDraftFlags = useCallback((saved: ManagedScript) => {
    setDraft((prev) =>
      prev && prev.id === saved.id ? { ...prev, trusted: saved.trusted, enabled: saved.enabled, updatedAtMs: saved.updatedAtMs } : prev
    );
  }, []);

  const setTrusted = useCallback(
    async (script: ManagedScript, next: boolean) => {
      if (next && !(await dialogsRef.current.confirm(TRUST_QUESTION, true))) return;
      const saved = await persist({ ...script, trusted: next, updatedAtMs: Date.now() });
      if (!saved) return;
      syncDraftFlags(saved);
      appendLog(saved.id, "info", "host", next ? "Trusted mode enabled" : "Trusted mode disabled");
    },
    [appendLog, persist, syncDraftFlags]
  );

  const setEnabled = useCallback(
    async (script: ManagedScript, next: boolean) => {
      const saved = await persist({ ...script, enabled: next, updatedAtMs: Date.now() });
      if (saved) syncDraftFlags(saved);
    },
    [persist, syncDraftFlags]
  );

  const saveDraft = useCallback(async (): Promise<ManagedScript | null> => {
    if (!draft) return null;
    setSaving(true);
    try {
      const saved = await persist({ ...draft, source: sanitizeScriptSourceForSave(draft.source), updatedAtMs: Date.now() });
      if (!saved) return null;
      setDirty(false);
      setDraft({ ...saved });
      appendLog(saved.id, "info", "host", "Script saved");
      storeRef.current.addToast(t("Script saved"));
      return saved;
    } finally {
      setSaving(false);
    }
  }, [appendLog, draft, persist, setDirty, t]);

  const runSelected = useCallback(async () => {
    if (!draft) return;
    if (dirtyRef.current) {
      const saved = await saveDraft();
      if (!saved) return;
      await startScript(saved.id, "user");
      return;
    }
    await startScript(draft.id, "user");
  }, [draft, saveDraft, startScript]);

  const createScript = useCallback(
    async (kind: ScriptTemplateKind) => {
      const template = SCRIPT_TEMPLATES[kind];
      const answer = await dialogsRef.current.prompt("Script name", template.defaultName);
      if (answer === null || answer === undefined || !answer.trim()) return;
      const now = Date.now();
      const saved = await persist({
        id: newScriptId(),
        name: answer.trim().slice(0, LIMITS.maxScriptNameChars) || "New Script",
        description: template.description,
        language: "javascript",
        source: template.source,
        enabled: true,
        trusted: template.trusted,
        autoStart: template.autoStart,
        permissions: { ...NO_PERMISSIONS, ...template.permissions },
        createdAtMs: now,
        updatedAtMs: now,
      });
      if (saved) selectScript(saved.id);
    },
    [persist, selectScript]
  );

  const duplicateScript = useCallback(
    async (script: ManagedScript) => {
      const now = Date.now();
      const { path: _path, ...rest } = script;
      const saved = await persist({
        ...rest,
        id: newScriptId(),
        name: `${script.name} Copy`,
        trusted: false,
        enabled: false,
        autoStart: false,
        createdAtMs: now,
        updatedAtMs: now,
      });
      if (!saved) return;
      selectScript(saved.id);
      appendLog(saved.id, "info", "host", "Script duplicated");
    },
    [appendLog, persist, selectScript]
  );

  const deleteScript = useCallback(
    async (script: ManagedScript) => {
      if (!(await dialogsRef.current.confirm(`Delete script "${script.name}"?`, true))) return;
      try {
        stopRun(script.id, false);
        await tauriInvoke("delete_script", { scriptId: script.id });
        try {
          await tauriInvoke("update_setting", { section: PRIVATE_NETWORK_SECTION, key: script.id, value: "false" });
        } catch {
          // A grant left behind is harmless: it is reset on the next save with this id.
        }
        applyScripts(scriptsRef.current.filter((entry) => entry.id !== script.id));
        setLogsByScript((prev) => {
          const { [script.id]: _gone, ...rest } = prev;
          return rest;
        });
        const { [script.id]: _state, ...remaining } = runtimeRef.current;
        runtimeRef.current = remaining;
        setRuntimeByScript(remaining);
        if (selectedIdRef.current === script.id) selectScript(scriptsRef.current[0]?.id ?? null);
      } catch (error) {
        storeRef.current.setError(String(error));
      }
    },
    [applyScripts, selectScript, stopRun]
  );

  const exportScript = useCallback(
    async (script: ManagedScript) => {
      const fileName = exportFileName(script.name);
      const picker = (window as unknown as { showSaveFilePicker?: (options: unknown) => Promise<FileSystemFileHandle> })
        .showSaveFilePicker;
      if (typeof picker === "function") {
        try {
          const handle = await picker({
            suggestedName: fileName,
            types: [{ description: "JavaScript", accept: { "text/javascript": [".js"] } }],
          });
          const writable = await handle.createWritable();
          await writable.write(script.source);
          await writable.close();
          storeRef.current.addToast(t("Script exported"));
          return;
        } catch (error) {
          if (String(error).toLowerCase().includes("abort")) return;
        }
      }
      try {
        const url = URL.createObjectURL(new Blob([script.source], { type: "text/javascript;charset=utf-8" }));
        const link = document.createElement("a");
        link.href = url;
        link.download = fileName;
        link.click();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
        storeRef.current.addToast(t("Script export started"));
        return;
      } catch {
        // Fall back to the clipboard below.
      }
      try {
        await navigator.clipboard.writeText(script.source);
        storeRef.current.addToast(t("Export fallback: source copied to clipboard"));
        storeRef.current.showModal(`${script.name} Export`, script.source);
      } catch (error) {
        storeRef.current.setError(String(error));
      }
    },
    [t]
  );

  const importScript = useCallback(
    async (file: File) => {
      try {
        const text = await file.text();
        const now = Date.now();
        const saved = await persist({
          id: newScriptId(),
          name: file.name.replace(/\.[^.]*$/, "").trim() || "Imported Script",
          description: "Imported from file",
          language: "javascript",
          source: sanitizeScriptSourceForSave(text),
          enabled: true,
          trusted: false,
          autoStart: false,
          permissions: { ...NO_PERMISSIONS },
          createdAtMs: now,
          updatedAtMs: now,
        });
        if (saved) selectScript(saved.id);
      } catch (error) {
        storeRef.current.setError(String(error));
      }
    },
    [persist, selectScript]
  );

  const sendUiEvent = useCallback((scriptId: string, payload: Record<string, unknown>) => {
    runsRef.current.get(scriptId)?.pushEvent("ui", payload);
  }, []);

  const setUiState = useCallback(
    (scriptId: string, elements: ScriptUiElement[]) => {
      updateRuntime(scriptId, (prev) => ({ ...prev, uiElements: elements }));
    },
    [updateRuntime]
  );

  const clearLogs = useCallback((scriptId?: string) => {
    if (scriptId === undefined) {
      setLogsByScript({});
      return;
    }
    setLogsByScript((prev) => ({ ...prev, [scriptId]: [] }));
  }, []);

  // A barra lateral mostra o ponto verde em Scripts enquanto algum script roda.
  const anyRunning = Object.values(runtimeByScript).some((r) => r?.status === "running");
  useEffect(() => {
    setActivity("scripts", anyRunning);
  }, [anyRunning]);
  useEffect(() => () => setActivity("scripts", false), []);

  // ---- render ----
  if (!active) return null;

  const showModeSwitch = ENABLE_PYTHON_SCRIPTS || true;
  const description: ReactNode =
    mode === "python" ? (
      PYTHON_PAGE_INTRO
    ) : (
      <>
        <span className="block text-[var(--panel-fg)] opacity-80">
          {t("JavaScript automation that runs inside MultiAlt. It automates the app and does not touch the Roblox client.")}
        </span>
        <span className="block mt-0.5">
          {t(
            "Scripts run in a sandboxed Web Worker and talk to the app through the ram.* API. They cannot inject code into the Roblox client and never receive account cookies or passwords."
          )}
        </span>
      </>
    );

  let body: ReactNode = null;
  if (mode === "python") {
    body = null;
  } else if (backend === "classic") {
    const selected = selectedId ? scripts.find((script) => script.id === selectedId) ?? null : null;
    body = (
      <ClassicScripts
        scripts={scripts}
        loaded={loaded}
        runtimeByScript={runtimeByScript}
        logsByScript={logsByScript}
        selected={selected}
        draft={draft}
        dirty={dirty}
        saving={saving}
        onSelect={selectScript}
        onDraftChange={(updater) => {
          setDraft((prev) => (prev ? updater(prev) : prev));
          setDirty(true);
        }}
        onSave={() => void saveDraft()}
        onRun={() => void runSelected()}
        onRunScript={(id) => void startScript(id, "user")}
        onStop={(id) => stopRun(id, true)}
        onRestart={restartScript}
        onSetEnabled={(script, next) => void setEnabled(script, next)}
        onSetTrusted={(script, next) => void setTrusted(script, next)}
        onCreate={(kind) => void createScript(kind)}
        onDuplicate={(script) => void duplicateScript(script)}
        onDelete={(script) => void deleteScript(script)}
        onExport={(script) => void exportScript(script)}
        onImport={(file) => void importScript(file)}
        onClearLogs={(id) => clearLogs(id)}
        onUiEvent={sendUiEvent}
        onUiStateChange={setUiState}
      />
    );
  }

  return (
    <PageShell
      title={t("Scripts")}
      description={description}
      toolbar={showModeSwitch ? <ScriptsModeSwitch mode={mode} onChange={setMode} /> : undefined}
      onLeave={onLeave}
      bodyClassName="flex"
      dataTour="scripts-page"
      tour="scripts"
    >
      {body}
    </PageShell>
  );
}

// ---------------------------------------------------------------------------
// Classic screen: library | open script
// ---------------------------------------------------------------------------

interface ClassicScriptsProps {
  scripts: ManagedScript[];
  loaded: boolean;
  runtimeByScript: Record<string, ScriptRuntimeState>;
  logsByScript: Record<string, ScriptLogEntry[]>;
  selected: ManagedScript | null;
  draft: ManagedScript | null;
  dirty: boolean;
  saving: boolean;
  onSelect: (id: string) => void;
  onDraftChange: (updater: (prev: ManagedScript) => ManagedScript) => void;
  onSave: () => void;
  onRun: () => void;
  onRunScript: (id: string) => void;
  onStop: (id: string) => void;
  onRestart: (id: string) => void;
  onSetEnabled: (script: ManagedScript, next: boolean) => void;
  onSetTrusted: (script: ManagedScript, next: boolean) => void;
  onCreate: (kind: ScriptTemplateKind) => void;
  onDuplicate: (script: ManagedScript) => void;
  onDelete: (script: ManagedScript) => void;
  onExport: (script: ManagedScript) => void;
  onImport: (file: File) => void;
  onClearLogs: (id: string) => void;
  onUiEvent: (scriptId: string, payload: Record<string, unknown>) => void;
  onUiStateChange: (scriptId: string, elements: ScriptUiElement[]) => void;
}

const FOLLOW_LOGS_SLACK_PX = 28;

function ClassicScripts(props: ClassicScriptsProps) {
  const { scripts, runtimeByScript, logsByScript, selected, draft } = props;
  const t = useText();
  const store = useStore();

  const [query, setQuery] = useState("");
  const [runningOnly, setRunningOnly] = useState(false);
  const [newMenuOpen, setNewMenuOpen] = useState(false);
  const newMenuRef = useRef<HTMLDivElement | null>(null);
  const importRef = useRef<HTMLInputElement | null>(null);
  const [menu, setMenu] = useState<{ scriptId: string; x: number; y: number } | null>(null);
  const [tab, setTab] = useState<ScriptTabId>("editor");
  const [showUnsafe, setShowUnsafe] = useState<boolean>(false);
  const [logQuery, setLogQuery] = useState("");
  const [logLevel, setLogLevel] = useState<ScriptLogLevel | "all">("all");
  const [apiSearch, setApiSearch] = useState("");
  const logBoxRef = useRef<HTMLDivElement | null>(null);
  const followLogsRef = useRef(true);
  const [showJump, setShowJump] = useState(false);

  useEscapeStack(newMenuOpen, () => setNewMenuOpen(false));

  useEffect(() => {
    if (!newMenuOpen) return;
    const onDown = (event: MouseEvent) => {
      if (newMenuRef.current && !newMenuRef.current.contains(event.target as Node)) setNewMenuOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [newMenuOpen]);

  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return scripts
      .filter((script) => {
        if (runningOnly && runtimeByScript[script.id]?.status !== "running") return false;
        if (!needle) return true;
        return script.name.toLowerCase().includes(needle) || script.description.toLowerCase().includes(needle);
      })
      .sort(byName);
  }, [query, runningOnly, runtimeByScript, scripts]);

  const selectedId = selected?.id ?? null;
  const runtime = selectedId ? runtimeByScript[selectedId] ?? null : null;
  const running = runtime?.status === "running";
  const logs = selectedId ? logsByScript[selectedId] ?? [] : [];

  const shownLogs = useMemo(() => {
    const needle = logQuery.trim().toLowerCase();
    return logs.filter(
      (entry) => (logLevel === "all" || entry.level === logLevel) && (!needle || entry.message.toLowerCase().includes(needle))
    );
  }, [logLevel, logQuery, logs]);

  const scrollLogsToEnd = useCallback(() => {
    const box = logBoxRef.current;
    if (box) box.scrollTop = box.scrollHeight;
  }, []);

  // Opening the Logs tab (or another script) jumps to the newest line and follows it again.
  useEffect(() => {
    if (tab !== "logs") return;
    followLogsRef.current = true;
    setShowJump(false);
    scrollLogsToEnd();
  }, [scrollLogsToEnd, selectedId, tab]);

  useEffect(() => {
    if (tab === "logs" && followLogsRef.current) scrollLogsToEnd();
  }, [scrollLogsToEnd, shownLogs, tab]);

  const onLogScroll = useCallback(() => {
    const box = logBoxRef.current;
    if (!box) return;
    const fromEnd = box.scrollHeight - box.scrollTop - box.clientHeight;
    const follow = fromEnd <= FOLLOW_LOGS_SLACK_PX;
    followLogsRef.current = follow;
    setShowJump(!follow);
  }, []);

  const copyText = useCallback(
    async (text: string, toast: string) => {
      try {
        await navigator.clipboard.writeText(text);
        store.addToast(toast);
      } catch (error) {
        store.setError(String(error));
      }
    },
    [store]
  );

  const commands = useMemo(() => {
    const needle = apiSearch.trim().toLowerCase();
    return SCRIPT_INVOKE_COMMAND_LIST.filter((command) => !needle || command.toLowerCase().includes(needle));
  }, [apiSearch]);

  const menuScript = menu ? scripts.find((script) => script.id === menu.scriptId) ?? null : null;

  let pane: ReactNode = null;
  if (draft && selected) {
    if (tab === "editor") {
      pane = (
        <div className="scr-pane">
          {(
            <>
              <textarea
                aria-label={t("Code")}
                spellCheck={false}
                value={draft.source}
                onChange={(event) => {
                  const text = event.target.value;
                  props.onDraftChange((prev) => ({ ...prev, source: text }));
                }}
                className="scr-code"
              />
              <JsEditorProHint />
            </>
          )}
        </div>
      );
    } else if (tab === "settings") {
      pane = (
        <div className="scr-pane">
          <ScriptSettingsPane
            draft={draft}
            onDraftChange={props.onDraftChange}
            showUnsafe={showUnsafe}
            onShowUnsafeChange={setShowUnsafe}
          />
        </div>
      );
    } else if (tab === "ui") {
      pane = (
        <div className="scr-pane">
          <p className="scr-hint">{t("UI defined by script via ram.ui.set(...) appears here.")}</p>
          <ScriptUiRenderer
            scriptId={selected.id}
            elements={runtime?.uiElements ?? []}
            onEvent={props.onUiEvent}
            onStateChange={(next) => props.onUiStateChange(selected.id, next)}
          />
        </div>
      );
    } else if (tab === "logs") {
      pane = (
        <div className="scr-pane">
          <ScriptLogsPane
            logs={shownLogs}
            query={logQuery}
            onQueryChange={setLogQuery}
            level={logLevel}
            onLevelChange={setLogLevel}
            onClear={() => props.onClearLogs(selected.id)}
            containerRef={logBoxRef}
            onScroll={onLogScroll}
            showJump={showJump}
            onJump={() => {
              followLogsRef.current = true;
              setShowJump(false);
              scrollLogsToEnd();
            }}
          />
        </div>
      );
    } else {
      pane = (
        <div className="scr-pane">
          <ScriptApiPane
            trusted={selected.trusted}
            onCopySnippet={() => void copyText(API_SNIPPET, t("Snippet copied"))}
            search={apiSearch}
            onSearchChange={setApiSearch}
            commands={commands}
            onCopyCommand={(command) => void copyText(command, t("Copied {{name}}", { name: command }))}
          />
        </div>
      );
    }
  }

  return (
    <div className="scr-classic">
      <JsWorkspaceProHint />
      <div className="scr-body">
        <ScriptLibrary
          scripts={visible}
          runtimeByScript={runtimeByScript}
          loaded={props.loaded}
          selectedId={selectedId}
          onSelect={props.onSelect}
          onContextMenu={(scriptId, x, y) => {
            props.onSelect(scriptId);
            setMenu({ scriptId, x, y });
          }}
          query={query}
          onQueryChange={setQuery}
          runningOnly={runningOnly}
          onRunningOnlyChange={setRunningOnly}
          newMenuOpen={newMenuOpen}
          onNewMenuOpenChange={setNewMenuOpen}
          newMenuRef={newMenuRef}
          onCreate={(kind) => {
            setTab("editor");
            props.onCreate(kind);
          }}
          importRef={importRef}
          onImportFile={props.onImport}
        />

        <section data-tour="scripts-editor" className="scr-detail">
          {draft && selected ? (
            <>
              <ScriptHeader
                name={draft.name}
                description={draft.description}
                onNameChange={(name) => props.onDraftChange((prev) => ({ ...prev, name }))}
                onDescriptionChange={(value) => props.onDraftChange((prev) => ({ ...prev, description: value }))}
                enabled={selected.enabled}
                onEnabledChange={(next) => props.onSetEnabled(selected, next)}
                running={running}
                onRun={props.onRun}
                onStop={() => props.onStop(selected.id)}
                onRestart={() => props.onRestart(selected.id)}
              />
              <ScriptTabBar
                tab={tab}
                onTabChange={setTab}
                trusted={selected.trusted}
                onTrustToggle={() => props.onSetTrusted(selected, !selected.trusted)}
                onExport={() => props.onExport(selected)}
                onDelete={() => props.onDelete(selected)}
              />
              {pane}
              <ScriptFooter
                runtime={runtime}
                dirty={props.dirty}
                saving={props.saving}
                updatedAtMs={selected.updatedAtMs}
                onSave={props.onSave}
              />
            </>
          ) : (
            <ScriptEmptyState />
          )}
        </section>
      </div>

      {menu && menuScript ? (
        <ScriptContextMenu
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          items={[
            runtimeByScript[menuScript.id]?.status === "running"
              ? { label: "Stop", action: () => props.onStop(menuScript.id) }
              : { label: "Run", action: () => props.onRunScript(menuScript.id) },
            { label: "Restart", action: () => props.onRestart(menuScript.id) },
            { label: "", separator: true },
            menuScript.enabled
              ? { label: "Disable", action: () => props.onSetEnabled(menuScript, false) }
              : { label: "Enable", action: () => props.onSetEnabled(menuScript, true) },
            menuScript.trusted
              ? { label: "Stop trusting script", action: () => props.onSetTrusted(menuScript, false) }
              : { label: "Trust script", action: () => props.onSetTrusted(menuScript, true) },
            { label: "", separator: true },
            { label: "Duplicate", action: () => props.onDuplicate(menuScript) },
            { label: "Export", action: () => props.onExport(menuScript) },
            { label: "Delete", tone: "danger", action: () => props.onDelete(menuScript) },
          ]}
        />
      ) : null}
    </div>
  );
}

const MENU_MARGIN_PX = 8;

/** Right-click menu of a library row, drawn on the body and kept inside the window. */
function ScriptContextMenu({ x, y, items, onClose }: { x: number; y: number; items: MenuItem[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement | null>(null);
  const [position, setPosition] = useState({ left: x, top: y });

  useEscapeStack(true, onClose);

  useLayoutEffect(() => {
    const el = ref.current;
    const width = el?.offsetWidth || 220;
    const height = el?.offsetHeight || 280;
    setPosition({
      left: Math.max(MENU_MARGIN_PX, Math.min(x, window.innerWidth - width - MENU_MARGIN_PX)),
      top: Math.max(MENU_MARGIN_PX, Math.min(y, window.innerHeight - height - MENU_MARGIN_PX)),
    });
  }, [x, y]);

  useEffect(() => {
    const onDown = (event: MouseEvent) => {
      if (ref.current && !ref.current.contains(event.target as Node)) onClose();
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [onClose]);

  return createPortal(
    <div
      ref={ref}
      role="menu"
      className="ui-menu ui-menu-floating ui-menu-capped scr-context animate-scale-in"
      style={{ left: position.left, top: position.top, maxHeight: `calc(100vh - ${2 * MENU_MARGIN_PX}px)` }}
      onContextMenu={(event) => event.preventDefault()}
    >
      {/* Cabe na janela e rola por dentro; os submenus saem da lista (MenuItemView). */}
      <div role="none" className="ui-menu-scroll">
        {items.map((item, index) => (
          <MenuItemView key={index} item={item} close={onClose} />
        ))}
      </div>
    </div>,
    document.body
  );
}
