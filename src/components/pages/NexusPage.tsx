import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { ChevronRight, Copy, Plus, Send, Trash2, UsersRound } from "lucide-react";
import { useStore } from "../../store.tsx";
import { useTr as useText } from "../../i18n/text.ts";
import { useAccountLabel } from "../../hooks/useAccountLabel";
import { useListSelection } from "../../hooks/useListSelection";
import { applyToSet, selectWithModifiers } from "../../utils/listSelection";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { setActivity } from "../layout/activeNow";
import { PageShell } from "./PageShell";
import { ModeStatusBar, BAR_DANGER_ACTION, TURN_ON_ACTION } from "../afk-mode/ModeStatusBar";
import { Button } from "../ui/Button";
import { Toggle } from "../ui/Toggle.tsx";
import { NumberField } from "../ui/NumberField.tsx";
import { NumericInput } from "../ui/NumericInput";
import { Select } from "../ui/Select.tsx";
import { SectionLabel } from "../ui/SectionLabel";
import { Divider } from "../ui/Divider";
import { GameBadge } from "../ui/GameBadge";
import { SettingRow, SettingsCallout, SettingsPane } from "../settings/settingsLayout";
import { TextField } from "../ui/TextField.tsx";
import {
  NexusDiagnosisList,
  NexusSetup,
  NO_NEXUS_LUA_STATE,
  loadNexusSetupMarks,
  readNexusDiagnosis,
  type NexusDiagnosis,
  exportNexusLua,
  nexusLuaWarning,
  noteNexusSetupState,
  readNexusLuaState,
  type NexusLuaState,
} from "../nexus/NexusSetup";
import { addNexusAccounts, parseUsernames } from "../nexus/nexusAccounts";
import { NexusScripts, type NexusScript } from "../nexus/NexusScripts";

/* ------------------------------------------------------------------ */
/* What the backend sends (commands of src-tauri/src/commands/services.rs) */
/* ------------------------------------------------------------------ */

interface NexusStatus {
  running: boolean;
  port: number | null;
  connected_count: number;
}

interface NexusAccount
  extends Record<"username" | "auto_execute" | "job_id" | "status" | "in_game_job_id", string>,
    Record<"place_id" | "relaunch_delay", number>,
    Record<"auto_relaunch" | "is_checked", boolean> {
  /** Library scripts (ids) that run when the account connects (01/12/2026). Absent in older backends. */
  auto_scripts?: string[];
}

interface NexusElement {
  name: string;
  element_type: string;
  content: string;
  size: [number, number] | null;
  margin: [number, number, number, number] | null;
  decimal_places: number | null;
  increment: string | null;
  value: string;
  is_newline: boolean;
}

const POLL_MS = 2000;
/** Quanto tempo o aviso "Only X selected · Undo" fica na lista. */
const UNDO_NOTICE_MS = 6000;
/** Lines of Output the page keeps, the same cap as the backend (`LOG_LINES`, ideia 71). */
export const NEXUS_LOG_LINES = 2000;
const STOPPED: NexusStatus = { running: false, port: null, connected_count: 0 };
const NEXUS_EVENTS = [
  "nexus-log",
  "nexus-account-connected",
  "nexus-account-disconnected",
  "nexus-element-created",
  "nexus-element-newline",
] as const;

/** Reading/help column width (wideLayout.test.ts lists it as allowed). */
const NARROW_COLUMN = "max-w-[760px] 2xl:max-w-[920px]";

type Tab = "setup" | "control" | "settings";
type Toast = (message: string) => void;

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function updateAccount(account: NexusAccount): Promise<unknown> {
  return invoke("update_nexus_account", { account });
}

/* ------------------------------------------------------------------ */
/* Page                                                                 */
/* ------------------------------------------------------------------ */

export function NexusPage({ active, onLeave }: { active: boolean; onLeave: () => void }) {
  // Mounted all the time; the body (polling, listeners) only while active.
  return active ? <NexusPageBody onLeave={onLeave} /> : null;
}

function NexusPageBody({ onLeave }: { onLeave: () => void }) {
  const t = useText();
  const { addToast, settings } = useStore();
  // A primeira aba sai do que já foi feito: quem ainda não terminou o setup cai nele (dono, 01/12/2026).
  const [tab, setTab] = useState<Tab | null>(null);
  const [status, setStatus] = useState<NexusStatus>(STOPPED);
  const [accounts, setAccounts] = useState<NexusAccount[]>([]);
  const [elements, setElements] = useState<NexusElement[]>([]);
  const [log, setLog] = useState<string[]>([]);
  const [scriptState, setScriptState] = useState<NexusLuaState>(NO_NEXUS_LUA_STATE);
  const [diagnosis, setDiagnosis] = useState<NexusDiagnosis | null>(null);
  const tabRef = useRef<Tab | null>(null);
  tabRef.current = tab;
  // A cópia da pasta autoexec (portão de bb5a7d33): conferida ao abrir e depois de mudar a porta ou a senha, nunca no
  // laço de 2 s; arquivo apagado não volta, só aparece o aviso.
  const [autoexecMissing, setAutoexecMissing] = useState(false);
  const syncAutoexec = useCallback(async () => {
    try {
      const reply = await invoke<{ path?: string; missing?: boolean } | null>("sync_nexus_lua_autoexec");
      setAutoexecMissing(Boolean(reply?.path) && Boolean(reply?.missing));
    } catch {
      // Sem a feature ou pasta que não respondeu: fica o que estava.
    }
  }, []);
  // [AccountControl], read once when the page opens.
  const [config, setConfig] = useState<Record<string, string>>(() => ({ ...(settings?.AccountControl ?? {}) }));
  // As marcas do Setup desta pasta de dados (não do localStorage, que é do PC inteiro).
  useState(() => loadNexusSetupMarks(settings?.AccountControl));

  const refresh = useCallback(async () => {
    try {
      const [nextStatus, nextAccounts, nextElements, nextLog] = await Promise.all([
        invoke<NexusStatus>("get_nexus_status"),
        invoke<NexusAccount[]>("get_nexus_accounts"),
        invoke<NexusElement[]>("get_nexus_elements"),
        invoke<string[]>("get_nexus_log"),
      ]);
      setStatus(nextStatus ?? STOPPED);
      // O ponto verde da barra lateral acompanha a hora em que liga ou desliga, sem esperar a leitura do menu.
      setActivity("nexus", nextStatus?.running === true);
      const list = Array.isArray(nextAccounts) ? nextAccounts : [];
      setAccounts(list);
      // Lista com conta = o Nexus já está em uso: abre no Control (quem já usava o Nexus não pode cair num setup com
      // passos pendentes; ajuste do dono, 01/12/2026). Lista vazia abre no Setup.
      setTab((current) => current ?? (noteNexusSetupState(list.length) ? "control" : "setup"));
      setElements(Array.isArray(nextElements) ? nextElements : []);
      setLog(Array.isArray(nextLog) ? nextLog : []);
    } catch {
      // The next poll tries again.
    }
    setScriptState(await readNexusLuaState());
    // Só com as abas que o mostram (Setup e Control).
    setDiagnosis(tabRef.current === "setup" || tabRef.current === "control" ? await readNexusDiagnosis() : null);
  }, []);

  // Abriu o Setup: o diagnóstico vem na hora, sem esperar a próxima leitura.
  useEffect(() => {
    if (tab === "setup" || tab === "control") void readNexusDiagnosis().then(setDiagnosis);
  }, [tab]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);

  useEffect(() => {
    let alive = true;
    const unlisteners: UnlistenFn[] = [];
    for (const name of NEXUS_EVENTS) {
      void listen<{ message?: string }>(name, (event) => {
        if (name === "nexus-log") {
          const message = event.payload?.message;
          if (typeof message === "string") setLog((lines) => [...lines, message].slice(-NEXUS_LOG_LINES));
        } else {
          void refresh();
        }
      }).then((unlisten) => {
        // Closed before the subscription came back: drop it right away.
        if (alive) unlisteners.push(unlisten);
        else unlisten();
      });
    }
    return () => {
      alive = false;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [refresh]);

  async function toggleServer() {
    try {
      if (status.running) {
        await invoke("stop_nexus_server");
        addToast(t("Nexus is off"));
      } else {
        const port = await invoke<number>("start_nexus_server");
        addToast(t("Nexus started on port {{port}}", { port }));
      }
    } catch (error) {
      addToast(t("Error: {{error}}", { error: errorText(error) }));
    }
    await refresh();
  }

  // Ao abrir e quando a porta ou a senha mudam (espera a gravação da setting).
  useEffect(() => {
    const timer = window.setTimeout(() => void syncAutoexec(), 800);
    return () => window.clearTimeout(timer);
  }, [config.NexusPort, config.NexusPassword, syncAutoexec]);

  async function stopKeeping() {
    try {
      await invoke("forget_executor_folder");
    } catch (error) {
      addToast(t("Error: {{error}}", { error: errorText(error) }));
    }
    setAutoexecMissing(false);
    setScriptState(await readNexusLuaState());
  }

  const configuredPort = Number.parseInt(config.NexusPort ?? "", 10) || 5242;
  const livePort = status.running && status.port ? status.port : configuredPort;
  const scriptWarning = nexusLuaWarning(scriptState, configuredPort, t);
  // A porta mudou com o Nexus ligado: o servidor continua na velha até reiniciar, e o Nexus.lua novo não conecta.
  const listeningElsewhere = status.running && status.port != null && status.port !== configuredPort;

  async function restartServer() {
    try {
      await invoke("stop_nexus_server");
      const port = await invoke<number>("start_nexus_server");
      addToast(t("Nexus started on port {{port}}", { port }));
    } catch (error) {
      addToast(t("Error: {{error}}", { error: errorText(error) }));
    }
    await refresh();
  }

  async function saveScriptAgain() {
    try {
      const path = await exportNexusLua();
      addToast(path ? t("Nexus.lua saved in {{path}}", { path }) : t("Nexus.lua saved in the app folder"));
    } catch (error) {
      addToast(t("Could not save Nexus.lua: {{error}}", { error: errorText(error) }));
    }
    setScriptState(await readNexusLuaState());
  }

  const tabs: Array<[Tab, string]> = [
    ["setup", t("Setup")],
    ["control", t("Control")],
    ["settings", t("Settings")],
  ];

  function saveConfig(key: string, value: string) {
    setConfig((current) => ({ ...current, [key]: value }));
    void invoke("update_setting", { section: "AccountControl", key, value }).catch(() => {});
  }

  return (
    <PageShell
      title={t("Nexus")}
      description={t("Connect other tools and automations to MultiAlt")}
      dataTour="nexus-page"
      onLeave={onLeave}
      bodyClassName={tab === "control" ? "flex overflow-hidden" : "nx-pane"}
      toolbar={
        <div className="nx-tabs">
          {/* O liga/desliga é o cartão padrão (o do Discord alerts e do Modo AFK; revisão do dono, 07/12/2026). */}
          <div className="nx-bar">
            <ModeStatusBar
              testId="nexus-status"
              running={status.running}
              title={status.running ? t("Nexus is on") : t("Nexus is off")}
              facts={[
                status.running
                  ? t("Port {{port}}: {{count}} connected", { port: status.port ?? livePort, count: status.connected_count })
                  : t("Offline"),
              ]}
              actions={
                status.running ? (
                  <button type="button" onClick={() => void toggleServer()} className={BAR_DANGER_ACTION}>
                    {t("Turn off Nexus")}
                  </button>
                ) : (
                  <button type="button" onClick={() => void toggleServer()} className={TURN_ON_ACTION}>
                    {t("Turn on Nexus")}
                  </button>
                )
              }
            />
          </div>
          <div className="ui-seg">
            {tabs.map(([id, label]) => (
              <button
                key={id}
                type="button"
                className="ui-seg-item"
                aria-pressed={tab === id}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </div>
          {listeningElsewhere ? (
            <div className="nx-stale" data-testid="nexus-port-restart">
              <SettingsCallout>
                <span>
                  {t("Nexus is still listening on port {{old}}. Restart it to use port {{port}}.", {
                    old: status.port,
                    port: configuredPort,
                  })}
                </span>{" "}
                <Button size="sm" variant="tinted" onClick={() => void restartServer()}>
                  {t("Restart Nexus")}
                </Button>
              </SettingsCallout>
            </div>
          ) : null}
          {scriptWarning ? (
            <div className="nx-stale" data-testid="nexus-lua-stale">
              <SettingsCallout>
                <span>{scriptWarning}</span>{" "}
                <Button size="sm" variant="tinted" onClick={() => void saveScriptAgain()}>
                  {t("Save Nexus.lua again")}
                </Button>
              </SettingsCallout>
            </div>
          ) : null}
        </div>
      }
    >
      {tab === "control" && (
        <ControlPanel
          accounts={accounts}
          elements={elements}
          log={log}
          setLog={setLog}
          refresh={refresh}
          toast={addToast}
          port={livePort}
          onOpenSetup={() => setTab("setup")}
          running={status.running}
          diagnosis={diagnosis}
        />
      )}
      {tab === "setup" && (
        <div className="nx-pane-inner pt-5">
          <NexusSetup
            running={status.running}
            port={livePort}
            connected={status.connected_count}
            accounts={accounts}
            startWithApp={config.StartOnLaunch === "true"}
            hasPassword={Boolean(config.NexusPassword)}
            onToggleServer={toggleServer}
            onStartWithApp={(on) => saveConfig("StartOnLaunch", on ? "true" : "false")}
            refresh={refresh}
            toast={addToast}
            onOpenControl={() => setTab("control")}
            onScriptSaved={() => {
              void readNexusLuaState().then(setScriptState);
              void syncAutoexec();
            }}
            autoexecMissing={autoexecMissing}
            onStopKeeping={stopKeeping}
            autoexecPath={scriptState.autoexec_path ?? ""}
            diagnosis={diagnosis}
            scriptExported={scriptState.exported}
            onCreatePassword={async (password) => {
              // Grava de verdade antes de o Setup anunciar a senha (portão de 35712ce1).
              await invoke("update_setting", { section: "AccountControl", key: "NexusPassword", value: password });
              setConfig((current) => ({ ...current, NexusPassword: password }));
            }}
          />
        </div>
      )}
      {tab === "settings" && (
        <div className="nx-pane-inner pt-5">
          <SettingsTab config={config} setConfig={setConfig} />
        </div>
      )}
    </PageShell>
  );
}

/* ------------------------------------------------------------------ */
/* Collapsible group                                                   */
/* ------------------------------------------------------------------ */

function Collapsible({
  title,
  defaultOpen = false,
  actions,
  className = "",
  children,
}: {
  title: string;
  defaultOpen?: boolean;
  actions?: ReactNode;
  /** Classes of the outer block (`nx-section`, `nx-section-fill`...). */
  className?: string;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  // Closing lets the content fade before it leaves the page.
  const [shown, setShown] = useState(defaultOpen);
  const timer = useRef<number | null>(null);

  useEffect(() => () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
  }, []);

  function toggle() {
    if (timer.current !== null) window.clearTimeout(timer.current);
    if (open) {
      setOpen(false);
      timer.current = window.setTimeout(() => setShown(false), 150);
    } else {
      setShown(true);
      setOpen(true);
    }
  }

  return (
    <div className={className}>
      <div className="nx-disclosure-head">
        <button type="button" aria-expanded={open} onClick={toggle} className="nx-disclosure-button">
          <ChevronRight size={14} aria-hidden="true" />
          {title}
        </button>
        {actions ? <div className="nx-disclosure-actions">{actions}</div> : null}
      </div>
      {shown && (
        <div className={`nx-disclosure-body transition-opacity duration-150 ${open ? "opacity-100" : "opacity-0"}`}>
          {children}
        </div>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Control panel                                                        */
/* ------------------------------------------------------------------ */

interface MenuState {
  x: number;
  y: number;
  username: string;
}

function ControlPanel({
  accounts,
  elements,
  log,
  setLog,
  refresh,
  toast,
  port,
  onOpenSetup,
  running = false,
  diagnosis = null,
}: {
  accounts: NexusAccount[];
  elements: NexusElement[];
  log: string[];
  setLog: (lines: string[]) => void;
  refresh: () => Promise<void>;
  toast: Toast;
  port: number;
  onOpenSetup: () => void;
  running?: boolean;
  diagnosis?: NexusDiagnosis | null;
}) {
  const t = useText();
  const label = useAccountLabel();
  const store = useStore();
  const [adding, setAdding] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  const [command, setCommand] = useState("");
  const [menu, setMenu] = useState<MenuState | null>(null);
  // A biblioteca de scripts (abas do editor e Auto Execute de cada conta).
  const [scripts, setScripts] = useState<NexusScript[]>([]);
  const reloadScripts = useCallback(async () => {
    try {
      const list = await invoke<NexusScript[]>("get_nexus_scripts");
      const next = Array.isArray(list) ? list : [];
      setScripts(next);
      return next;
    } catch {
      return [];
    }
  }, []);
  useEffect(() => {
    void reloadScripts();
  }, [reloadScripts]);

  const accountsRef = useRef(accounts);
  accountsRef.current = accounts;
  const nameOf = useCallback((username: string) => label({ Username: username, Alias: "" }), [label]);
  const selectedAccount = accounts.find((a) => a.username === selected) ?? null;

  /** Writes `is_checked` for the accounts whose state differs, one by one. */
  /**
   * Deixa marcadas exatamente `usernames` (para onde vão os comandos), numa chamada só: intervalo, "todas" e clique na
   * linha mudam várias contas de uma vez, e uma chamada por conta em sequência era lenta (dono, 01/12/2026).
   */
  //
  // As marcadas ficam num conjunto local, atualizado na hora (auditoria B1, 02/12/2026): arrastar ou dar Ctrl+cliques
  // seguidos calculava cada conjunto a partir do que o backend devolveu da vez anterior, ainda velho, e a última
  // gravação vencia com uma base velha (arrastar de alice a dave deixava só dave). As gravações vão em fila, na ordem;
  // o conjunto volta a seguir o backend quando a fila esvazia (e um instante depois, para um refresh já em voo não
  // trazer o estado de antes).
  const [ticked, setTickedState] = useState<Set<string>>(
    () => new Set(accounts.filter((a) => a.is_checked).map((a) => a.username))
  );
  const tickedRef = useRef(ticked);
  // Aviso do clique simples na linha, que troca a seleção salva por só ela (dono, 06/12/2026): guarda a seleção
  // anterior para o Undo e some sozinho depois de uns segundos ou na próxima mudança de seleção.
  const [undoNotice, setUndoNotice] = useState<{ name: string; previous: string[] } | null>(null);
  useEffect(() => {
    if (!undoNotice) return;
    const timer = setTimeout(() => setUndoNotice(null), UNDO_NOTICE_MS);
    return () => clearTimeout(timer);
  }, [undoNotice]);
  const pendingWrites = useRef(0);
  const lastWriteDone = useRef(0);
  const writeChain = useRef<Promise<void>>(Promise.resolve());

  useEffect(() => {
    if (pendingWrites.current > 0 || Date.now() - lastWriteDone.current < 1000) return;
    const fromBackend = new Set(accounts.filter((a) => a.is_checked).map((a) => a.username));
    tickedRef.current = fromBackend;
    setTickedState(fromBackend);
  }, [accounts]);

  const setTicked = useCallback(
    (usernames: string[]) => {
      // Qualquer mudança de seleção encerra o aviso "Only X selected · Undo".
      setUndoNotice(null);
      const next = new Set(usernames);
      tickedRef.current = next;
      setTickedState(next);
      pendingWrites.current++;
      writeChain.current = writeChain.current.then(async () => {
        try {
          await invoke("set_nexus_ticked", { usernames });
        } catch (error) {
          toast(t("Error: {{error}}", { error: errorText(error) }));
        }
        pendingWrites.current--;
        if (pendingWrites.current === 0) {
          lastWriteDone.current = Date.now();
          await refresh();
        }
      });
      return writeChain.current;
    },
    [refresh, t, toast]
  );

  const tickedNow = () => accountsRef.current.map((a) => a.username).filter((name) => tickedRef.current.has(name));
  const allTicked = accounts.length > 0 && accounts.every((a) => ticked.has(a.username));

  /** Passa `usernames` para o estado `on` e mantém o resto como está. */
  const tick = useCallback(
    async (usernames: string[], on: boolean) => {
      const next = applyToSet(new Set(tickedNow()), usernames, on);
      await setTicked(accountsRef.current.map((a) => a.username).filter((name) => next.has(name)));
    },
    [setTicked]
  );

  const order = useMemo(() => accounts.map((a) => a.username), [accounts]);
  // Âncora do Shift: a última conta clicada (linha ou caixinha).
  const anchor = useRef<string | null>(null);
  // O "change" da caixinha não traz o Shift: vale o do mousedown na linha.
  const shiftAtMouseDown = useRef(false);

  /**
   * Clique na linha, como na lista principal de contas: só ela fica marcada (e abre no painel); Ctrl/Cmd liga ou
   * desliga só ela; Shift marca o intervalo desde a última clicada. A caixinha marca e desmarca só aquela conta (com
   * Shift, soma o intervalo) e **nunca desmarca as outras** (dono, 02/12/2026); a área de toque dela (`nx-check-hit`,
   * a borda em volta) vale como ela, para um clique que erra a caixinha por pouco não virar clique na linha.
   */
  function clickAccount(username: string, event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }, box = false) {
    const previous = tickedNow();
    const plain = !box && !event.ctrlKey && !event.metaKey && !event.shiftKey;
    const result = selectWithModifiers(order, previous, anchor.current, username, {
      ctrl: box || event.ctrlKey || event.metaKey,
      shift: event.shiftKey,
    });
    anchor.current = result.anchor;
    if (event.shiftKey) window.getSelection?.()?.removeAllRanges();
    void setTicked(result.selected);
    const changed = previous.length !== result.selected.length || previous.some((name, i) => name !== result.selected[i]);
    if (plain && changed) setUndoNotice({ name: nameOf(username), previous });
  }
  function undoSelection() {
    if (!undoNotice) return;
    anchor.current = null;
    void setTicked(undoNotice.previous);
  }
  const selection = useListSelection<string>({
    order,
    isSelected: (username) => tickedRef.current.has(username),
    apply: (usernames, on) => void tick(usernames, on),
  });

  /**
   * Uma conta ou várias de uma vez (nomes colados separados por espaço, vírgula ou linha; dono, 01/12/2026).
   * `rejected`: pedaços digitados que não eram username (só a contagem: podem ser senhas coladas). */
  async function addMany(names: string[], rejected = 0) {
    if (adding) return;
    if (rejected > 0) toast(t("Left out, not a Roblox username (3 to 20 letters, numbers or _): {{count}}", { count: rejected }));
    if (names.length === 0) {
      if (rejected > 0) setNewName("");
      return;
    }
    setAdding(true);
    const listed = new Set(accountsRef.current.map((a) => a.username));
    const result = await addNexusAccounts(names, listed, (username) => invoke("add_nexus_account", { username }));
    await refresh();
    setAdding(false);
    if (result.error) toast(t("Error: {{error}}", { error: result.error }));
    else if (result.added === 0) toast(t("These accounts are already on the list"));
    else if (names.length > 1) toast(t("Accounts added to Nexus: {{count}}", { count: result.added }));
    if (!result.error) setNewName("");
  }

  const myNames = store.accounts.map((a) => a.Username).filter(Boolean);
  const addAccount = () => {
    const parsed = parseUsernames(newName, myNames);
    return addMany(parsed.names, parsed.rejected);
  };
  // O Roblox não diferencia maiúsculas: "Alpha" na lista já cobre "alpha".
  const listedLower = new Set(accounts.map((a) => a.username.toLowerCase()));
  const missingMine = myNames.filter((name) => !listedLower.has(name.toLowerCase())).length;
  const tickedAccounts = accounts.filter((a) => ticked.has(a.username));
  const tickedOnline = tickedAccounts.filter((a) => a.status === "Online").length;

  async function removeTicked() {
    const names = tickedAccounts.map((a) => a.username);
    if (names.length === 0) return;
    try {
      await invoke("remove_nexus_accounts", { usernames: names });
    } catch (error) {
      toast(t("Error: {{error}}", { error: errorText(error) }));
    }
    if (selected && names.includes(selected)) setSelected(null);
    await refresh();
  }

  async function sendCommand() {
    if (!command.trim()) return;
    try {
      await invoke("nexus_send_command", { message: command });
      setCommand("");
    } catch (error) {
      toast(t("Error: {{error}}", { error: errorText(error) }));
    }
  }

  async function removeAccount(username: string) {
    try {
      await invoke("remove_nexus_accounts", { usernames: [username] });
    } catch (error) {
      toast(t("Error: {{error}}", { error: errorText(error) }));
    }
    if (selected === username) setSelected(null);
    await refresh();
  }

  function clearLog() {
    void invoke("clear_nexus_log").catch(() => {});
    setLog([]);
  }

  const menuAccount = menu ? accounts.find((a) => a.username === menu.username) : undefined;

  return (
    <div className="nx-control">
      <aside aria-label={t("Accounts")} className="nx-accounts">
        <div className="nx-accounts-head">
          <input
            type="checkbox"
            className="nx-check"
            aria-label={t("Select all")}
            checked={allTicked}
            onChange={() => void tick(order, !allTicked)}
          />
          <span className="nx-accounts-title">{t("Accounts")}</span>
          <span className="nx-count">{accounts.length}</span>
          <div className="nx-accounts-tools">
            <Button
              size="sm"
              variant="ghost"
              disabled={tickedAccounts.length === 0}
              title={t("Untick every account")}
              onClick={() => {
                anchor.current = null;
                void setTicked([]);
              }}
            >
              {t("Deselect all")}
            </Button>
            {tickedAccounts.length > 0 ? (
              <Button
                size="sm"
                variant="ghost"
                iconOnly
                aria-label={t("Remove the {{count}} ticked", { count: tickedAccounts.length })}
                title={t("Remove the {{count}} ticked", { count: tickedAccounts.length })}
                onClick={() => void removeTicked()}
              >
                <Trash2 size={14} aria-hidden="true" />
              </Button>
            ) : null}
            {missingMine > 0 ? (
              <Button
                size="sm"
                variant="ghost"
                disabled={adding}
                title={t("Add all my accounts ({{count}})", { count: missingMine })}
                onClick={() => void addMany(myNames)}
              >
                <UsersRound size={14} aria-hidden="true" />
                {t("Add all")}
              </Button>
            ) : null}
          </div>
        </div>

        <div
          className="nx-list"
          // Focável pelo clique numa linha: Ctrl+A marca todas (dono, 01/12/2026).
          tabIndex={-1}
          onKeyDown={(event) => {
            if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a" && order.length > 0) {
              event.preventDefault();
              anchor.current = order[0] ?? null;
              void setTicked(order);
            }
          }}
        >
          {accounts.length === 0 ? (
            <div className="nx-empty">
              <p>{t("No account here yet")}</p>
              <Button size="sm" variant="tinted" onClick={onOpenSetup}>
                {t("Open Setup")}
              </Button>
            </div>
          ) : (
            accounts.map((account) => {
              const online = account.status === "Online";
              const name = nameOf(account.username);
              return (
                <div
                  key={account.username}
                  {...selection.rowProps(account.username)}
                  onMouseDown={(event) => {
                    // Shift+clique não pinta o texto do intervalo.
                    shiftAtMouseDown.current = event.shiftKey;
                    if (event.shiftKey) event.preventDefault();
                    selection.rowProps(account.username).onMouseDown(event);
                  }}
                  onClick={(event) => {
                    // O clique que fecha um arrasto não é clique (auditoria B2).
                    if (selection.isClickAfterDrag()) return;
                    setSelected(account.username);
                    clickAccount(account.username, event);
                  }}
                  onContextMenu={(event) => {
                    event.preventDefault();
                    setSelected(account.username);
                    setMenu({ x: event.clientX, y: event.clientY, username: account.username });
                  }}
                  className="nx-row"
                  data-selected={selected === account.username ? "true" : undefined}
                >
                  {/* A área de toque da caixinha: o clique nela (o rótulo repassa à caixinha) não chega à linha. */}
                  <label className="nx-check-hit" onClick={(event) => event.stopPropagation()}>
                    <input
                      type="checkbox"
                      className="nx-check"
                      aria-label={name}
                      checked={ticked.has(account.username)}
                      onChange={() => {
                        const shiftKey = shiftAtMouseDown.current;
                        shiftAtMouseDown.current = false;
                        clickAccount(account.username, { ctrlKey: false, metaKey: false, shiftKey }, true);
                      }}
                    />
                  </label>
                  <span
                    aria-hidden="true"
                    className={`h-2 w-2 shrink-0 rounded-full ${online ? "bg-emerald-400" : "bg-transparent"}`}
                  />
                  <span className="nx-row-name">{name}</span>
                  {online && account.in_game_job_id ? (
                    <span className="nx-row-job">{account.in_game_job_id.slice(0, 8)}</span>
                  ) : null}
                </div>
              );
            })
          )}
        </div>

        {undoNotice ? (
          <div role="status" data-testid="nx-undo" className="nx-undo">
            <span>{t("Only {{name}} selected", { name: undoNotice.name })}</span>
            <span aria-hidden="true">·</span>
            <button type="button" className="nx-undo-button" onClick={undoSelection}>
              {t("Undo")}
            </button>
          </div>
        ) : null}

        <div className="nx-add">
          <input
            type="text"
            value={newName}
            aria-label={t("Usernames")}
            placeholder={t("Add usernames")}
            title={t("One or more, separated by commas")}
            onChange={(event) => setNewName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void addAccount();
            }}
            className="ui-field ui-field-sm min-w-0 flex-1"
          />
          <Button size="sm" disabled={adding} onClick={() => void addAccount()}>
            <Plus size={14} aria-hidden="true" />
            {t("Add")}
          </Button>
        </div>
      </aside>

      <div className="nx-main">
        {selectedAccount && (
          <AccountEditor
            key={selectedAccount.username}
            account={selectedAccount}
            label={nameOf(selectedAccount.username)}
            refresh={refresh}
            scripts={scripts}
          />
        )}

        <div className={`nx-command${selectedAccount ? " mt-4" : ""}`}>
          <input
            type="text"
            value={command}
            aria-label={t("Command")}
            placeholder={t("Command")}
            onChange={(event) => setCommand(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void sendCommand();
            }}
            className="ui-field min-w-0 flex-1"
          />
          <Button variant="tinted" onClick={() => void sendCommand()}>
            <Send size={14} aria-hidden="true" />
            {t("Send")}
          </Button>
        </div>

        <p className="nx-target" aria-live="polite">
          {tickedAccounts.length === 0
            ? t("Tick the accounts on the left to send them commands.")
            : t("Goes to the ticked accounts that are online: {{online}} of {{count}}.", {
                online: tickedOnline,
                count: tickedAccounts.length,
              })}
        </p>

        {/* Com o setup pronto o diagnóstico ficava escondido no Setup (teste no exe, 02/12/2026). */}
        {running && diagnosis ? (
          <Collapsible title={t("Not connecting?")} className="nx-section mt-2">
            <NexusDiagnosisList diagnosis={diagnosis} nameOf={nameOf} busy={adding} onAdd={(name) => void addMany([name])} />
          </Collapsible>
        ) : null}

        <Collapsible title={t("Commands")} className="nx-section mt-2">
          <dl className="nx-commands">
            {CLIENT_COMMANDS.map(([syntax, description]) => (
              <div key={description} className="contents">
                <dt>{syntax}</dt>
                <dd>{t(description)}</dd>
              </div>
            ))}
          </dl>
          <p className="nx-help-text mt-2">
            <span>{t("Clients connect to")}</span>{" "}
            <code className="nx-code">{t("ws://localhost:{{port}}/Nexus", { port })}</code>
          </p>
        </Collapsible>

        <Collapsible title={t("Scripts")} defaultOpen className="nx-section">
          <NexusScripts
            scripts={scripts}
            accounts={accounts.map((a) => ({ username: a.username, label: nameOf(a.username), auto_scripts: a.auto_scripts ?? [] }))}
            reloadScripts={reloadScripts}
            refreshAccounts={refresh}
            toast={toast}
            targets={tickedOnline}
          />
        </Collapsible>

        {elements.length > 0 && (
          <div className="nx-section">
            <ClientControls elements={elements} />
          </div>
        )}

        <Collapsible
          title={t("Output")}
          defaultOpen
          className="nx-section nx-section-fill"
          actions={
            <Button size="sm" variant="ghost" onClick={clearLog}>
              {t("Clear")}
            </Button>
          }
        >
          <OutputLog lines={log} />
        </Collapsible>
      </div>

      {menu &&
        createPortal(
          <AccountMenu
            x={menu.x}
            y={menu.y}
            onClose={() => setMenu(null)}
            items={[
              {
                label: t("Copy the Job ID"),
                icon: <Copy size={14} aria-hidden="true" />,
                run: () => {
                  const job = menuAccount?.in_game_job_id;
                  if (job) void navigator.clipboard?.writeText(job).catch(() => {});
                },
              },
              {
                label: t("Remove"),
                icon: <Trash2 size={14} aria-hidden="true" />,
                run: () => void removeAccount(menu.username),
              },
            ]}
          />,
          document.body
        )}
    </div>
  );
}

/** Right-click menu of an account row, kept inside the window. */
function AccountMenu({
  x,
  y,
  items,
  onClose,
}: {
  x: number;
  y: number;
  items: Array<{ label: string; icon: ReactNode; run: () => void }>;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const margin = 8;
    const box = ref.current?.getBoundingClientRect();
    const width = box?.width ?? 0;
    const height = box?.height ?? 0;
    setPosition({
      left: Math.max(margin, Math.min(x, window.innerWidth - width - margin)),
      top: Math.max(margin, Math.min(y, window.innerHeight - height - margin)),
    });
  }, [x, y]);

  useEffect(() => {
    const close = () => onClose();
    window.addEventListener("click", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("blur", close);
    };
  }, [onClose]);

  return (
    <div
      ref={ref}
      role="menu"
      style={{ position: "fixed", left: position.left, top: position.top }}
      className="ui-popover z-[1000] min-w-[160px] p-1"
    >
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          className="ui-menu-item w-full"
          onClick={() => {
            item.run();
            onClose();
          }}
        >
          {item.icon}
          {item.label}
        </button>
      ))}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Selected account                                                     */
/* ------------------------------------------------------------------ */

type DraftField = "place" | "job" | "auto";

function placeText(placeId: number): string {
  return placeId ? String(placeId) : "";
}

/**
 * Place ID, Job ID and Auto Execute of the selected account. A field the user
 * is in (focused or typed into) is never overwritten by the 2-second refresh:
 * it is saved when the user leaves it, and only then follows the backend
 * again (decision D8).
 */
function AccountEditor({
  account,
  label,
  refresh,
  scripts,
}: {
  account: NexusAccount;
  label: string;
  refresh: () => Promise<void>;
  scripts: NexusScript[];
}) {
  const t = useText();
  const [drafts, setDrafts] = useState<Record<DraftField, string>>(() => ({
    place: placeText(account.place_id),
    job: account.job_id,
    auto: account.auto_execute,
  }));
  const editing = useRef(new Set<DraftField>());
  const latest = useRef(account);
  latest.current = account;
  const game = useGameIdentity(drafts.place);

  useEffect(() => {
    const fromBackend: Record<DraftField, string> = {
      place: placeText(account.place_id),
      job: account.job_id,
      auto: account.auto_execute,
    };
    setDrafts((current) => {
      const next = { ...current };
      for (const field of Object.keys(fromBackend) as DraftField[]) {
        if (!editing.current.has(field)) next[field] = fromBackend[field];
      }
      return next;
    });
  }, [account.place_id, account.job_id, account.auto_execute]);

  function edit(field: DraftField, value: string) {
    editing.current.add(field);
    setDrafts((current) => ({ ...current, [field]: value }));
  }

  async function save(field: DraftField) {
    const value = drafts[field];
    const base = latest.current;
    const next =
      field === "place"
        ? { ...base, place_id: Number.parseInt(value, 10) || 0 }
        : field === "job"
          ? { ...base, job_id: value }
          : { ...base, auto_execute: value };
    try {
      await updateAccount(next);
    } catch {
      // The field keeps what was typed; the next refresh shows the backend.
    }
    await refresh();
    editing.current.delete(field);
  }

  /** Liga ou desliga um script da biblioteca para rodar quando esta conta conectar. */
  //
  // Os scripts da conta vão pelo comando próprio, a partir de uma cópia local atualizada na hora (auditoria R2,
  // 02/12/2026): o update da conta inteira com uma cópia velha desfazia a escolha feita logo antes.
  const scriptIds = useRef<string[]>(account.auto_scripts ?? []);
  const scriptWrites = useRef(0);
  useEffect(() => {
    if (scriptWrites.current === 0) scriptIds.current = account.auto_scripts ?? [];
  }, [account.auto_scripts]);

  async function toggleAutoScript(id: string, on: boolean) {
    const current = scriptIds.current.filter((known) => known !== id);
    const next = on ? [...current, id] : current;
    scriptIds.current = next;
    scriptWrites.current++;
    try {
      await invoke("set_nexus_account_scripts", { username: account.username, ids: next });
    } catch {
      // Shown as it is on the next refresh.
    }
    scriptWrites.current--;
    await refresh();
  }

  async function toggleAutoRelaunch() {
    try {
      await updateAccount({ ...latest.current, auto_relaunch: !latest.current.auto_relaunch });
    } catch {
      // Shown as it is on the next refresh.
    }
    await refresh();
  }

  const fieldProps = (field: DraftField) => ({
    value: drafts[field],
    onFocus: () => editing.current.add(field),
    onChange: (event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => edit(field, event.target.value),
    onBlur: () => void save(field),
  });

  return (
    <section aria-label={label} className="nx-section">
      <div className="nx-account-head">
        <h2 className="nx-account-name">{label}</h2>
        <Toggle checked={account.auto_relaunch} onChange={() => void toggleAutoRelaunch()} label="Auto Relaunch" />
      </div>
      <div className="nx-fields">
        <label className="flex min-w-0 flex-col">
          <span className="nx-field-label">
            {t("Place ID")}
            {game ? <GameBadge name={game.name} iconUrl={game.iconUrl} placeId={game.placeId} iconSize={12} /> : null}
          </span>
          <input type="text" inputMode="numeric" className="ui-field ui-field-sm" {...fieldProps("place")} />
        </label>
        <label className="flex min-w-0 flex-col">
          <span className="nx-field-label">{t("Job ID")}</span>
          <input type="text" className="ui-field ui-field-sm nx-mono" {...fieldProps("job")} />
        </label>
      </div>
      <Collapsible title={t("Auto Execute")} className="mt-3">
        <div className="nx-auto-scripts" role="group" aria-label={t("Scripts that run when this account connects")}>
          {scripts.length === 0 ? (
            <p className="nx-help-text">{t("No scripts yet. Create one in Scripts below, then tick it here.")}</p>
          ) : (
            scripts.map((script) => (
              <label key={script.id} className="nx-script-account">
                <input
                  type="checkbox"
                  className="nx-check"
                  checked={(account.auto_scripts ?? []).includes(script.id)}
                  onChange={(event) => void toggleAutoScript(script.id, event.target.checked)}
                />
                <span>{script.name}</span>
              </label>
            ))
          )}
        </div>
        {/* Texto livre do formato antigo que ainda não virou script (a biblioteca não abriu): continua rodando e
            editável aqui, para nada se perder. */}
        {account.auto_execute.trim() ? (
          <div className="mt-2">
            <p className="nx-help-text">{t("Old Auto Execute text (still runs when the account connects):")}</p>
            <textarea
              aria-label={t("Auto Execute")}
              className="ui-field nx-script nx-mono"
              {...fieldProps("auto")}
            />
          </div>
        ) : null}
      </Collapsible>
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* Controls the clients created                                         */
/* ------------------------------------------------------------------ */

function setElementValue(name: string, value: string) {
  void invoke("set_nexus_element_value", { name, value }).catch(() => {});
}

/** A client's text box; follows the backend while the user is not in it. */
function ElementTextBox({ element }: { element: NexusElement }) {
  const [text, setText] = useState(element.value);
  const focused = useRef(false);

  useEffect(() => {
    if (!focused.current) setText(element.value);
  }, [element.value]);

  return (
    <input
      type="text"
      aria-label={element.name}
      value={text}
      style={{ width: element.size?.[0] || 75 }}
      onFocus={() => (focused.current = true)}
      onBlur={() => (focused.current = false)}
      onChange={(event) => {
        setText(event.target.value);
        setElementValue(element.name, event.target.value);
      }}
      className="ui-field ui-field-sm"
    />
  );
}

function ClientControls({ elements }: { elements: NexusElement[] }) {
  return (
    <div className="nx-elements">
      {elements.map((element) => {
        if (element.is_newline) return <div key={element.name} aria-hidden="true" className="nx-elements-break" />;
        switch (element.element_type) {
          case "Button":
            return (
              <Button
                key={element.name}
                size="sm"
                onClick={() =>
                  void invoke("nexus_send_command", { message: `ButtonClicked:${element.name}` }).catch(() => {})
                }
              >
                {element.content}
              </Button>
            );
          case "TextBox":
            return <ElementTextBox key={element.name} element={element} />;
          case "Numeric": {
            const increment = Number.parseFloat(element.increment ?? "");
            const step = increment > 0 ? increment : 1;
            return (
              <NumericInput
                key={element.name}
                value={Number.parseFloat(element.value) || 0}
                onChange={(n) => setElementValue(element.name, String(n))}
                step={step}
                integer={(element.decimal_places ?? 0) <= 0}
                ariaLabel={element.name}
                containerClassName="relative w-24"
                className="ui-field ui-field-sm ui-field-number"
              />
            );
          }
          case "Label":
            return (
              <span key={element.name} className="nx-element-label">
                {element.content}
              </span>
            );
          default:
            return null;
        }
      })}
    </div>
  );
}

function OutputLog({ lines }: { lines: string[] }) {
  const t = useText();
  const ref = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const box = ref.current;
    if (box) box.scrollTop = box.scrollHeight;
  }, [lines]);

  return (
    <div
      ref={ref}
      role="log"
      aria-label={t("Output")}
      className="nx-log"
    >
      {lines.length === 0 ? (
        <p className="nx-log-empty">{t("No output")}</p>
      ) : (
        lines.map((line, index) => (
          <div key={index} className="nx-log-line whitespace-pre-wrap">
            {line}
          </div>
        ))
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Settings tab ([AccountControl])                                      */
/* ------------------------------------------------------------------ */

/** The page's own fallbacks (they differ from the INI defaults; decision D6). */
const NUMBER_FALLBACKS: Record<string, number> = {
  RelaunchDelay: 30,
  LauncherDelay: 9,
  NexusPort: 5242,
  AutoMinimizeInterval: 30,
  AutoCloseInterval: 30,
  AutoCloseType: 0,
  MaxInstances: 10,
};

function SettingsTab({
  config,
  setConfig,
}: {
  config: Record<string, string>;
  setConfig: (update: (current: Record<string, string>) => Record<string, string>) => void;
}) {
  const t = useText();

  function save(key: string, value: string) {
    setConfig((current) => ({ ...current, [key]: value }));
    void invoke("update_setting", { section: "AccountControl", key, value }).catch(() => {});
  }

  const on = (key: string) => config[key] === "true";
  const num = (key: string) => Number.parseInt(config[key] ?? "", 10) || NUMBER_FALLBACKS[key] || 0;
  const toggle = (key: string, label: string) => (
    <Toggle checked={on(key)} onChange={(v) => save(key, v ? "true" : "false")} label={label} />
  );
  const number = (key: string, label: string, min: number, max: number, suffix?: string) => (
    <NumberField
      value={num(key)}
      onChange={(v) => save(key, String(v))}
      label={label}
      min={min}
      max={max}
      suffix={suffix}
    />
  );

  return (
    <div className={NARROW_COLUMN}>
      <SettingsPane>
        <SectionLabel>Server</SectionLabel>
        {toggle("StartOnLaunch", "Start with the app")}
        {toggle("AllowExternalConnections", "Let other devices connect")}
        {/* Auditoria A-02: senha do handshake. Vazia = como sempre foi. */}
        <TextField
          value={config.NexusPassword ?? ""}
          onChange={(value) => save("NexusPassword", value)}
          label="Connection password"
          masked
          description="Every Nexus.lua must send it to connect. Press Save Nexus.lua again after changing it."
        />
        {on("AllowExternalConnections") && !(config.NexusPassword ?? "") && (
          <SettingsCallout tone="amber">
            {t("Any device on your network can connect to Nexus and control your accounts. Set a connection password.")}
          </SettingsCallout>
        )}
        {number("NexusPort", "Port", 1, 65535)}

        <Divider />
        <SectionLabel>Launch</SectionLabel>
        {toggle("InternetCheck", "Check the connection before launching")}
        {toggle("UsePresence", "Use the presence API")}
        {number("RelaunchDelay", "Relaunch Delay", 1, 3600, "sec")}
        {number("LauncherDelay", "Launcher Delay", 1, 3600, "sec")}

        <Divider />
        <SectionLabel>Roblox windows</SectionLabel>
        {toggle("AutoMinimizeEnabled", "Minimize Roblox on its own")}
        {on("AutoMinimizeEnabled") && number("AutoMinimizeInterval", "Interval", 5, 3600, "sec")}
        {toggle("AutoCloseEnabled", "Close Roblox on its own")}
        {on("AutoCloseEnabled") && (
          <>
            {number("AutoCloseInterval", "Interval", 1, 3600, "min")}
            <SettingRow
              label={t("Type")}
              control={
                <Select
                  value={String(num("AutoCloseType"))}
                  options={[
                    { value: "0", label: "Per Instance" },
                    { value: "1", label: "Global" },
                  ]}
                  onChange={(value) => save("AutoCloseType", value)}
                  ariaLabel="Type"
                />
              }
            />
            {number("MaxInstances", "Max Instances", 1, 100)}
          </>
        )}
      </SettingsPane>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Help tab                                                             */
/* ------------------------------------------------------------------ */

const CLIENT_COMMANDS: Array<[ReactNode, string]> = [
  [<code key="execute" className="nx-code">execute &lt;script&gt;</code>, "Run a Lua automation on the clients"],
  [<code key="teleport" className="nx-code">teleport &lt;placeId&gt; [jobId]</code>, "Teleport to a place"],
  [<code key="rejoin" className="nx-code">rejoin</code>, "Rejoin the same server"],
  [
    <span key="mute">
      <code className="nx-code">mute</code> / <code className="nx-code">unmute</code>
    </span>,
    "Toggle audio",
  ],
  [<code key="performance" className="nx-code">performance [fps]</code>, "Low-performance mode"],
];
