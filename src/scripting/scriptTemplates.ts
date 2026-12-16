/**
 * Starter scripts offered by the New menu of the Scripts page. Each template is
 * plain JavaScript for the sandbox (no backticks or template interpolation, so
 * the text can live inside `String.raw`).
 *
 * Spec: docs/gpl-rewrite/specs/B07-scripts.md, section 7.5. The Hub Link wire
 * format (field names and message types) must stay compatible with hubs that
 * already exist.
 */
import type { ScriptPermissions } from "./types";

export type ScriptTemplateId = "blank" | "monitor" | "discord" | "hub";

export interface ScriptTemplate {
  defaultName: string;
  description: string;
  source: string;
  trusted: boolean;
  autoStart: boolean;
  /** Permissions the template turns on (everything else stays off). */
  permissions: Partial<ScriptPermissions>;
}

/** Todas as permissões ligadas, na ordem em que a tela as lista. */
function grantAll(): ScriptPermissions {
  const names = ["Invoke", "Http", "WebSocket", "Window", "Modal", "Settings", "Ui", "PrivateNetwork"];
  return Object.fromEntries(names.map((name) => [`allow${name}`, true])) as unknown as ScriptPermissions;
}

const BLANK = String.raw`ram.info("Hello from", metadata.name);
`;

const WINDOW_MONITOR = String.raw`// Window Monitor
// Needs: Window Snapshot and Custom UI (Settings tab).
// Shows how many accounts are online, refreshes on demand and keeps notes.

ram.info("Window Monitor loaded");

function countOnline(snapshot) {
  const presence = (snapshot && snapshot.presenceByUserId) || {};
  return Object.values(presence).filter((value) => Number(value) >= 1).length;
}

let notes = "";

function draw(snapshot) {
  const online = countOnline(snapshot);
  return ram.ui.set([
    { id: "online", type: "badge", text: "Online: " + online, tone: online > 0 ? "success" : "warn" },
    { id: "refresh", type: "button", text: "Refresh snapshot" },
    { id: "notes", type: "textarea", label: "Notes", value: notes, rows: 4 },
  ]);
}

ram.on("window:update", (snapshot) => {
  draw(snapshot).catch((error) => ram.warn("Could not draw the UI:", error.message));
});

ram.ui.on(async (event) => {
  if (event.id === "notes" && event.action === "change") {
    notes = String(event.value ?? "");
    return;
  }
  if (event.id === "refresh" && event.action === "click") {
    const snapshot = await ram.window.snapshot();
    ram.info("Selected user ids:", snapshot.selectedUserIds);
    await draw(snapshot);
  }
});

const first = await ram.window.snapshot();
ram.info("Accounts in the app:", first.accounts.length);

// A run ends when this top-level code returns, handlers included.
// Keep waiting so the handlers above stay active until you press Stop.
while (true) await ram.sleep(60000);
`;

const DISCORD_BRIDGE = String.raw`// Discord Bridge
// Needs: Window Snapshot, HTTP Requests, Invoke Rust Commands, trusted mode,
// and Private Network for a bot on this machine. WebSocket is optional.
// Sends account presence to a local Discord bot and runs the launch/close
// actions it answers with. Configure it in this script's settings:
//   endpoint   (default http://127.0.0.1:3847/ram/bridge)
//   wsEndpoint (optional ws:// address for live actions)
//   token      (optional bearer token)
//   intervalMs (default 5000)

const endpoint = String(await ram.settings.get("endpoint", "http://127.0.0.1:3847/ram/bridge")).replace(/\/+$/, "");
const wsEndpoint = String(await ram.settings.get("wsEndpoint", "")).trim();
const token = String(await ram.settings.get("token", "")).trim();
const intervalMs = Math.max(1000, Number(await ram.settings.get("intervalMs", "5000")) || 5000);

async function runActions(actions) {
  for (const action of Array.isArray(actions) ? actions : []) {
    const userId = Number(action && action.userId);
    if (!Number.isFinite(userId)) continue;
    if (action.type === "launch") {
      await ram.invoke("launch_roblox", {
        userId,
        placeId: Number(action.placeId || 0),
        jobId: String(action.jobId || ""),
        launchData: String(action.launchData || ""),
        followUser: false, joinVip: false,
        linkCode: "", shuffleJob: false,
      });
    } else if (action.type === "close") {
      await ram.invoke("cmd_kill_roblox", { userId });
    }
  }
}

let socketId = null;
if (wsEndpoint) {
  try {
    const opened = await ram.ws.connect({ url: wsEndpoint });
    socketId = opened.connectionId;
    ram.ws.on((event) => {
      if (event.connectionId !== socketId || event.event !== "message" || !event.json) return;
      runActions(event.json.actions).catch((error) => ram.error("Bridge action failed:", error.message));
    });
  } catch (error) {
    ram.warn("WebSocket unavailable, using HTTP only:", error.message);
    socketId = null;
  }
}

while (true) {
  try {
    const snapshot = await ram.window.snapshot();
    const payload = {
      sentAt: ram.now(),
      accounts: snapshot.accounts,
      selectedUserIds: snapshot.selectedUserIds,
      presenceByUserId: snapshot.presenceByUserId,
      launchedUserIds: snapshot.launchedUserIds,
    };
    const headers = token ? { authorization: "Bearer " + token } : {};
    const response = await ram.http.post(endpoint + "/status", payload, { headers, timeoutMs: 8000 });
    if (!response.ok) {
      ram.warn("Bridge answered", response.status, response.text);
    } else if (response.json && response.json.actions) {
      await runActions(response.json.actions);
    }
    if (socketId) await ram.ws.send(socketId, { type: "status", payload });
  } catch (error) {
    ram.error("Bridge update failed:", error.message);
  }
  await ram.sleep(intervalMs);
}
`;

const HUB_LINK = String.raw`// Hub Link
// Links this MultiAlt to a remote hub so it can be watched and controlled
// from the web and from Discord. Pair it from the UI tab with the code the
// hub shows. Everything it stores lives in this script's own settings.

const RAM_VERSION = "4";

function flag(value, fallback) {
  const text = String(value ?? "").trim().toLowerCase();
  if (["1", "true", "yes", "on"].includes(text)) return true;
  if (["0", "false", "no", "off"].includes(text)) return false;
  return fallback;
}

function trimSlashes(url) {
  return String(url ?? "").trim().replace(/\/+$/, "");
}

function agentSocketUrl(hubUrl) {
  const base = trimSlashes(hubUrl);
  if (base.startsWith("https://")) return "wss://" + base.slice("https://".length) + "/agent";
  if (base.startsWith("http://")) return "ws://" + base.slice("http://".length) + "/agent";
  return "";
}

function intervalFrom(value) {
  const n = Math.floor(Number(value));
  if (!Number.isFinite(n) || n <= 0) return 4000;
  return Math.min(60000, Math.max(1000, n));
}

function text(error) {
  return error && error.message ? error.message : String(error);
}

const read = async (key, fallback) => {
  const value = await ram.settings.get(key, fallback);
  return value === null || value === undefined ? fallback : value;
};

const cfg = {
  hubUrl: trimSlashes(await read("hubUrl", "")),
  wsUrl: String(await read("wsUrl", "")).trim(),
  deviceId: String(await read("deviceId", "")).trim(),
  deviceToken: String(await read("deviceToken", "")).trim(),
  instanceId: String(await read("instanceId", "")).trim(),
  publishIntervalMs: intervalFrom(await read("publishIntervalMs", "")),
  enabled: flag(await read("enabled", ""), true),
  pauseActions: flag(await read("pauseActions", ""), false),
};
if (!cfg.deviceId) {
  cfg.deviceId = "dev-" + ram.randomId();
  await ram.settings.set("deviceId", cfg.deviceId);
}
if (!cfg.wsUrl && cfg.hubUrl) cfg.wsUrl = agentSocketUrl(cfg.hubUrl);

const link = {
  connectionId: null,
  state: "CLOSED",
  helloSent: false,
  attempts: 0,
  retryTimer: null,
  lastPush: 0,
  lastError: "",
  pairingCode: "",
  handled: new Map(),
};

// ---- UI ----
function draw() {
  const paired = Boolean(cfg.deviceToken);
  const tone = link.state === "OPEN" ? "success" : link.state === "ERROR" ? "error" : "warn";
  const elements = [
    { id: "hub_state", type: "badge", text: "Hub: " + link.state, tone },
    { id: "hub_instance", type: "badge", text: "Instance: " + (cfg.instanceId || "unpaired"), tone: "accent" },
    { id: "hub_push", type: "badge", text: "Last push: " + (link.lastPush ? new Date(link.lastPush).toLocaleTimeString() : "never") },
    { id: "hub_error", type: "badge", text: "Last error: " + (link.lastError || "none"), tone: link.lastError ? "error" : "default" },
    { id: "hub_divider", type: "divider" },
  ];
  if (!paired) {
    elements.push(
      { id: "hub_url", type: "text", label: "Hub URL", value: cfg.hubUrl, placeholder: "https://your-hub.example" },
      { id: "pairing_code", type: "text", label: "Pairing code", value: link.pairingCode },
      { id: "pair", type: "button", text: "Pair with hub", tone: "accent" }
    );
  } else {
    elements.push(
      { id: "pause_actions", type: "toggle", label: "Pause remote actions", value: cfg.pauseActions },
      { id: "reconnect", type: "button", text: "Reconnect" },
      { id: "unpair", type: "button", text: "Unpair", tone: "error" }
    );
  }
  ram.ui.set(elements).catch(() => {});
}

// ---- Socket ----
async function sendToHub(message) {
  if (!link.connectionId) return false;
  try {
    await ram.ws.send(link.connectionId, message);
    return true;
  } catch (error) {
    link.lastError = text(error);
    return false;
  }
}

function retryLater() {
  if (link.retryTimer || !cfg.enabled || !cfg.deviceToken || !cfg.wsUrl) return;
  const base = Math.min(30000, 1000 * Math.pow(2, link.attempts));
  const jitter = Math.min(1000, Math.max(100, Math.random() * base * 0.2));
  link.attempts += 1;
  link.retryTimer = setTimeout(() => {
    link.retryTimer = null;
    connect();
  }, base + jitter);
}

async function connect() {
  if (link.retryTimer) {
    clearTimeout(link.retryTimer);
    link.retryTimer = null;
  }
  if (!cfg.enabled || !cfg.deviceToken || !cfg.wsUrl || link.connectionId) return;
  link.helloSent = false;
  try {
    const opened = await ram.ws.connect({ url: cfg.wsUrl, connectionId: "hub-" + ram.randomId() });
    link.connectionId = opened.connectionId;
    link.state = opened.state;
  } catch (error) {
    link.state = "ERROR";
    link.lastError = text(error);
    retryLater();
  }
  draw();
}

async function disconnect(reason) {
  const id = link.connectionId;
  link.connectionId = null;
  link.state = "CLOSED";
  if (id) await ram.ws.close(id, { code: 1000, reason }).catch(() => {});
}

// ---- Status ----
async function buildStatus(trigger, full) {
  const snapshot = await ram.window.snapshot();
  const presence = snapshot.presenceByUserId || {};
  const launched = new Set(snapshot.launchedUserIds || []);
  return {
    type: "status",
    full,
    trigger,
    ts: ram.now(),
    instanceId: cfg.instanceId,
    placeId: snapshot.placeId,
    jobId: snapshot.jobId,
    botting: snapshot.botting,
    accounts: snapshot.accounts.map((account) => {
      const state = Number(presence[String(account.userId)] ?? 0);
      return {
        userId: account.userId,
        username: account.username,
        alias: account.alias,
        group: account.group,
        valid: account.valid,
        lastUse: account.lastUse,
        presence: state,
        online: state >= 1,
        launched: launched.has(account.userId),
      };
    }),
  };
}

async function publish(trigger, full) {
  if (!link.connectionId || link.state !== "OPEN") return;
  try {
    if (await sendToHub(await buildStatus(trigger, full))) {
      link.lastPush = ram.now();
      link.lastError = "";
    }
  } catch (error) {
    link.lastError = text(error);
  }
  draw();
}

// ---- Commands from the hub ----
function ids(args) {
  const list = Array.isArray(args.userIds) ? args.userIds : args.userId !== undefined ? [args.userId] : [];
  return list.map(Number).filter(Number.isFinite);
}

function bounded(value, fallback, min, max) {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

const ACCOUNT_ACTIONS = ["disconnect", "close", "closeDisconnect", "restartClient", "restartLoop"];

async function moveToGroup(userIds, group) {
  const accounts = await ram.invoke("get_accounts");
  let moved = 0;
  for (const userId of userIds) {
    const account = (accounts || []).find((entry) => entry.UserID === userId);
    if (!account) continue;
    await ram.invoke("update_account", { account: { ...account, Group: group } });
    moved += 1;
  }
  return moved;
}

async function execute(name, args) {
  switch (name) {
    case "ping":
      return { pong: true };
    case "list_accounts":
      return { accounts: await ram.invoke("get_accounts") };
    case "add_account_cookie": {
      const cookie = String(args.cookie ?? "").trim();
      if (!cookie) throw new Error("cookie is required");
      const info = await ram.invoke("validate_cookie", { cookie });
      await ram.invoke("add_account", {
        securityToken: cookie,
        username: info.name,
        userId: info.user_id,
        password: args.password ? String(args.password) : null,
      });
      if (args.group) await moveToGroup([info.user_id], String(args.group));
      return { userId: info.user_id, username: info.name };
    }
    case "remove_account":
      return { removed: await ram.invoke("remove_account", { userId: Number(args.userId) }) };
    case "move_to_group":
      return { moved: await moveToGroup(ids(args), String(args.group ?? "")) };
    case "start_botting":
      return ram.invoke("start_botting_mode", {
        userIds: ids(args),
        placeId: String(args.placeId ?? ""),
        jobId: String(args.jobId ?? ""),
        launchData: String(args.launchData ?? ""),
        playerUserIds: (Array.isArray(args.playerUserIds) ? args.playerUserIds : []).map(Number).filter(Number.isFinite),
        intervalMinutes: Math.max(1, Number(args.intervalMinutes) || 30),
        launchDelaySeconds: Math.max(0, Number(args.launchDelaySeconds ?? 10) || 0),
        playerGraceMinutes: Math.max(0, Number(args.playerGraceMinutes ?? 10) || 0),
      });
    case "stop_botting":
      await ram.invoke("stop_botting_mode", { closeBotAccounts: Boolean(args.closeBotAccounts) });
      return { ok: true };
    case "add_botting_accounts":
      return ram.invoke("add_botting_accounts", { userIds: ids(args) });
    case "set_botting_players": {
      const source = Array.isArray(args.playerUserIds) ? args.playerUserIds : args.userIds;
      const playerUserIds = (Array.isArray(source) ? source : []).map(Number).filter(Number.isFinite);
      return ram.invoke("set_botting_player_accounts", { playerUserIds });
    }
    case "botting_account_action": {
      const raw = String(args.action ?? "");
      // Only the first letter is case-insensitive ("CloseDisconnect" -> "closeDisconnect").
      const action = raw.charAt(0).toLowerCase() + raw.slice(1);
      if (!ACCOUNT_ACTIONS.includes(action)) throw new Error("invalid action");
      return ram.invoke("botting_account_action", { userId: Number(args.userId), action });
    }
    default:
      throw new Error("unsupported command: " + name);
  }
}

function remember(id) {
  link.handled.set(id, ram.now());
  if (link.handled.size <= 5000) return;
  const cutoff = ram.now() - 30 * 60 * 1000;
  for (const [key, at] of link.handled) if (at < cutoff) link.handled.delete(key);
}

async function onCommand(message) {
  const id = String(message.id ?? "");
  if (id && link.handled.has(id)) return;
  if (id) remember(id);
  if (cfg.pauseActions) {
    await sendToHub({ type: "result", id, ok: false, error: "actions paused" });
    return;
  }
  try {
    const result = await execute(String(message.name ?? ""), message.args && typeof message.args === "object" ? message.args : {});
    await sendToHub({ type: "result", id, ok: true, result });
  } catch (error) {
    await sendToHub({ type: "result", id, ok: false, error: text(error) });
  }
  await publish("command", true);
}

async function unpair() {
  cfg.deviceToken = "";
  cfg.instanceId = "";
  await ram.settings.set("deviceToken", "");
  await ram.settings.set("instanceId", "");
  await disconnect("unpair");
  draw();
}

async function onHubMessage(message) {
  if (!message || typeof message !== "object") return;
  if (message.type === "helloAck") {
    if (message.ok === false) {
      link.lastError = "pairing rejected: " + (message.error || "unknown");
      await unpair();
      return;
    }
    if (message.instanceId) {
      cfg.instanceId = String(message.instanceId);
      await ram.settings.set("instanceId", cfg.instanceId);
    }
    draw();
  } else if (message.type === "ping") {
    await sendToHub({ type: "pong", t: ram.now() });
  } else if (message.type === "command") {
    await onCommand(message);
  }
}

ram.ws.on(async (event) => {
  if (!event || event.connectionId !== link.connectionId) return;
  if (event.event === "open") {
    link.attempts = 0;
    link.state = "OPEN";
    if (!link.helloSent) {
      link.helloSent = true;
      await sendToHub({
        type: "hello",
        deviceToken: cfg.deviceToken,
        deviceId: cfg.deviceId,
        instanceId: cfg.instanceId,
        ramVersion: RAM_VERSION,
        capabilities: ["status", "commands"],
      });
    }
    await publish("open", true);
  } else if (event.event === "error") {
    link.state = "ERROR";
    draw();
  } else if (event.event === "close") {
    link.connectionId = null;
    link.state = "CLOSED";
    draw();
    retryLater();
  } else if (event.event === "message") {
    await onHubMessage(event.json);
  }
});

// ---- Pairing and the UI tab ----
async function pair() {
  if (!cfg.hubUrl) throw new Error("set the hub URL first");
  const code = link.pairingCode.trim();
  if (!code) throw new Error("enter a pairing code");
  const response = await ram.http.post(
    cfg.hubUrl + "/agent/pair",
    { code, deviceId: cfg.deviceId, deviceName: "RAM", ramVersion: RAM_VERSION },
    { timeoutMs: 15000 }
  );
  const body = response.json || {};
  if (!body.deviceToken) throw new Error("pairing failed: " + (body.error || response.status));
  cfg.deviceToken = String(body.deviceToken);
  cfg.instanceId = String(body.instanceId || "");
  cfg.wsUrl = String(body.wsUrl || "") || agentSocketUrl(cfg.hubUrl);
  await ram.settings.set("deviceToken", cfg.deviceToken);
  await ram.settings.set("instanceId", cfg.instanceId);
  await ram.settings.set("wsUrl", cfg.wsUrl);
  link.pairingCode = "";
  link.lastError = "";
  draw();
  await connect();
}

ram.ui.on(async (event) => {
  try {
    if (event.id === "hub_url" && event.action === "change") {
      cfg.hubUrl = trimSlashes(event.value);
      await ram.settings.set("hubUrl", cfg.hubUrl);
    } else if (event.id === "pairing_code" && event.action === "change") {
      link.pairingCode = String(event.value ?? "");
    } else if (event.id === "pair" && event.action === "click") {
      await pair();
    } else if (event.id === "unpair" && event.action === "click") {
      await unpair();
    } else if (event.id === "pause_actions" && event.action === "change") {
      cfg.pauseActions = Boolean(event.value);
      await ram.settings.set("pauseActions", cfg.pauseActions ? "true" : "false");
      draw();
    } else if (event.id === "reconnect" && event.action === "click") {
      await disconnect("manual");
      await connect();
    }
  } catch (error) {
    link.lastError = text(error);
    draw();
  }
});

draw();
await connect();

// The run lasts while this loop does: it publishes the status on a timer.
while (true) {
  await ram.sleep(cfg.publishIntervalMs);
  await publish("interval", false);
}
`;

export const SCRIPT_TEMPLATES: Readonly<Record<ScriptTemplateId, ScriptTemplate>> = Object.freeze({
  blank: {
    defaultName: "New Script",
    description: "",
    source: BLANK,
    trusted: false,
    autoStart: false,
    permissions: {},
  },
  monitor: {
    defaultName: "Window Monitor",
    description:
      "Watches the app state, reacts to its own UI and calls commands. Turn on Window Snapshot and Custom UI in Settings.",
    source: WINDOW_MONITOR,
    trusted: false,
    autoStart: false,
    permissions: {},
  },
  discord: {
    defaultName: "Discord Bridge",
    description: "Sends account presence to a local Discord bot and runs the launch/close actions it sends back.",
    source: DISCORD_BRIDGE,
    trusted: false,
    autoStart: false,
    permissions: {},
  },
  hub: {
    defaultName: "Hub Link",
    description: "Links this app to a remote hub, so it can be watched and controlled from the web and from Discord.",
    source: HUB_LINK,
    trusted: true,
    autoStart: true,
    permissions: grantAll(),
  },
});
