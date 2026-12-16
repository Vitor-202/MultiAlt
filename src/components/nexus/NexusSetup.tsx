import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowRight, Copy, FileCode2, FolderSearch, Power, UsersRound } from "lucide-react";
import { useStore } from "../../store.tsx";
import { useTr } from "../../i18n/text.ts";
import { useAccountLabel } from "../../hooks/useAccountLabel";
import { Button } from "../ui/Button";
import { Toggle } from "../ui/Toggle.tsx";
import { SetupGuide, type SetupStep } from "../ui/SetupGuide";
import { addNexusAccounts, parseUsernames } from "./nexusAccounts";
import { generatePassword } from "../pages/WebServerPage";

/**
 * Quem está começando o Nexus por este Setup ganha uma senha de conexão sozinho (ideia 78, 02/12/2026): o Nexus.lua
 * exportado já a leva, então não há atrito. Quem já usa (lista com conta, script salvo ou exportado, pasta autoexec)
 * nunca ganha senha nova: o Nexus.lua que já está no executor seria recusado.
 */
export function shouldCreateNexusPassword(state: {
  hasPassword: boolean;
  listed: number;
  scriptSaved: boolean;
  scriptExported: boolean;
  autoexecPath: string;
}): boolean {
  // Só fatos da pasta de dados (o INI e a lista do Nexus), nunca as marcas da tela: com o localStorage, que é o mesmo
  // para todas as pastas de dados do PC, uma pasta nova num PC que já usou o Nexus não ganhava a senha (teste no exe,
  // 02/12/2026). `scriptSaved` fica no tipo por compatibilidade e não pesa.
  return !state.hasPassword && state.listed === 0 && !state.scriptExported && !state.autoexecPath;
}

/**
 * O que a tela guarda entre aberturas: o passo do script e a primeira conexão não se veem no backend depois. Os nomes
 * são as chaves antigas do localStorage (lidas só para migrar); desde 02/12/2026 as marcas moram nas settings da pasta
 * de dados (`[AccountControl] Setup*`), porque o localStorage do WebView é o mesmo para todas as pastas de dados e
 * cópias do app no PC.
 */
export const NEXUS_SETUP_KEYS = {
  scriptSaved: "multialt.nexus.scriptSaved",
  connectedOnce: "multialt.nexus.connectedOnce",
  /** A pessoa viu a página com a lista vazia: começou pelo setup desta tela. */
  setupStarted: "multialt.nexus.setupStarted",
} as const;

type SetupMark = (typeof NEXUS_SETUP_KEYS)[keyof typeof NEXUS_SETUP_KEYS];

/** A chave do INI de cada marca. */
const MARK_SETTING: Record<SetupMark, string> = {
  [NEXUS_SETUP_KEYS.scriptSaved]: "SetupScriptSaved",
  [NEXUS_SETUP_KEYS.connectedOnce]: "SetupConnectedOnce",
  [NEXUS_SETUP_KEYS.setupStarted]: "SetupStarted",
};

/** As marcas desta pasta de dados, lidas das settings quando a página abre (`loadNexusSetupMarks`). */
let marks: Record<string, string> = {};
/** As que esta tela gravou desde que o app abriu: as settings da store não se releem a cada gravação. */
let written: Record<string, string> = {};

/**
 * Carrega as marcas da seção `[AccountControl]` desta pasta de dados (a página chama ao abrir), somadas às que a tela
 * já gravou nesta abertura do app. `fresh` (testes) começa do zero.
 */
export function loadNexusSetupMarks(section: Record<string, string> | undefined | null, fresh = false) {
  if (fresh) written = {};
  marks = { ...(section ?? {}), ...written };
}

/** Lê uma marca desta pasta de dados. */
export function readNexusSetupMark(key: SetupMark): boolean {
  return marks[MARK_SETTING[key]] === "true";
}

/**
 * Na primeira leitura da página: lista vazia marca que o setup começou aqui; lista com conta sem essa marca é de quem já
 * usava o Nexus antes desta tela (01/12/2026), que já tem o script no executor e já conectou — os dois passos contam
 * como feitos, para nada aparecer pendente a quem já usa. Devolve se a página abre no Control.
 */
export function noteNexusSetupState(listed: number): boolean {
  if (listed === 0) {
    // Pasta de dados sem ninguém na lista: o setup é desta pasta, do zero (nada vem do localStorage de outra).
    writeFlag(NEXUS_SETUP_KEYS.setupStarted);
    return false;
  }
  if (!readFlag(NEXUS_SETUP_KEYS.setupStarted)) {
    if (readOldFlag(NEXUS_SETUP_KEYS.setupStarted)) {
      // Migração: começou o setup por esta tela quando as marcas moravam no localStorage. Só vale para uma pasta que
      // já tem contas na lista (uma pasta nova cai no caso de cima); leva o que estava marcado.
      if (readOldFlag(NEXUS_SETUP_KEYS.scriptSaved)) writeFlag(NEXUS_SETUP_KEYS.scriptSaved);
      if (readOldFlag(NEXUS_SETUP_KEYS.connectedOnce)) writeFlag(NEXUS_SETUP_KEYS.connectedOnce);
    } else {
      writeFlag(NEXUS_SETUP_KEYS.scriptSaved);
      writeFlag(NEXUS_SETUP_KEYS.connectedOnce);
    }
    writeFlag(NEXUS_SETUP_KEYS.setupStarted);
  }
  return true;
}

function readFlag(key: SetupMark): boolean {
  return readNexusSetupMark(key);
}

/** Grava a marca nas settings desta pasta de dados (e na cópia em memória, para a tela ver na hora). */
function writeFlag(key: SetupMark) {
  const setting = MARK_SETTING[key];
  if (marks[setting] === "true") return;
  marks = { ...marks, [setting]: "true" };
  written = { ...written, [setting]: "true" };
  void invoke("update_setting", { section: "AccountControl", key: setting, value: "true" }).catch(() => {});
}

/** A marca antiga do localStorage (só para migrar). */
function readOldFlag(key: SetupMark): boolean {
  try {
    return localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

/** O setup está pronto: servidor ligado, lista com alguém, script salvo e uma conta já conectou alguma vez. */
export function nexusSetupComplete(running: boolean, listed: number): boolean {
  return running && listed > 0 && readFlag(NEXUS_SETUP_KEYS.scriptSaved) && readFlag(NEXUS_SETUP_KEYS.connectedOnce);
}

/** Grava o Nexus.lua na pasta de trabalho; devolve o caminho (vazio quando o backend não diz). */
export async function exportNexusLua(): Promise<string> {
  const reply = await invoke<unknown>("export_nexus_lua");
  return typeof reply === "string" ? reply.trim() : "";
}

/** O último Nexus.lua salvo frente à porta e à senha de agora (`get_nexus_lua_state`). */
export interface NexusLuaState {
  exported: boolean;
  path: string;
  exported_port: number | null;
  port_changed: boolean;
  password_changed: boolean;
  /** A pasta autoexec do executor onde o app mantém o Nexus.lua (ideia 77); vazia = não usada. */
  autoexec_path?: string;
}

export const NO_NEXUS_LUA_STATE: NexusLuaState = {
  exported: false,
  path: "",
  exported_port: null,
  port_changed: false,
  password_changed: false,
  autoexec_path: "",
};

/** Lê o estado; backend antigo ou sem Nexus: nada a avisar. */
export async function readNexusLuaState(): Promise<NexusLuaState> {
  try {
    const reply = await invoke<Partial<NexusLuaState> | null>("get_nexus_lua_state");
    return { ...NO_NEXUS_LUA_STATE, ...(reply ?? {}) };
  } catch {
    return NO_NEXUS_LUA_STATE;
  }
}

/**
 * O aviso de "o Nexus.lua salvo não serve mais" (ideia 69, 02/12/2026): a porta ou a senha mudaram depois que ele foi
 * salvo, e o arquivo que está no executor não vai conectar. `null` quando não há o que avisar.
 */
export function nexusLuaWarning(
  state: NexusLuaState,
  port: number,
  t: ReturnType<typeof useTr>
): string | null {
  if (!state.exported) return null;
  if (state.port_changed && state.password_changed) {
    return t("Your saved Nexus.lua connects to port {{old}} with an older password. Nexus now uses port {{port}}: save Nexus.lua again and put the new file in your tool.", { old: state.exported_port, port });
  }
  if (state.port_changed) {
    return t("Your saved Nexus.lua connects to port {{old}}, but Nexus now uses port {{port}}. Save Nexus.lua again and put the new file in your tool.", { old: state.exported_port, port });
  }
  if (state.password_changed) {
    return t("The connection password changed after this Nexus.lua was created, so Nexus will refuse it. Save Nexus.lua again and put the new file in your tool.");
  }
  return null;
}

/** O diagnóstico ao vivo do Setup (`get_nexus_diagnosis`, ideia 76). */
export interface NexusDiagnosis {
  running: boolean;
  port: number;
  accounts: Array<{
    username: string;
    connected: boolean;
    executor: string | null;
    client_open: boolean;
    refusal: "not_listed" | "wrong_password" | "no_identity" | null;
  }>;
  strangers: Array<{ name: string; reason: string; attempts: number }>;
}

export async function readNexusDiagnosis(): Promise<NexusDiagnosis | null> {
  try {
    const reply = await invoke<NexusDiagnosis | null>("get_nexus_diagnosis");
    return reply && Array.isArray(reply.accounts) ? reply : null;
  } catch {
    return null;
  }
}

/** A causa provável para uma conta da lista, na ordem em que ela pesa (ideia 76). */
export function diagnosisLine(
  account: NexusDiagnosis["accounts"][number],
  t: ReturnType<typeof useTr>
): { tone: "ok" | "wait" | "bad"; text: string } {
  if (account.connected) {
    return {
      tone: "ok",
      text: account.executor ? t("Connected via {{executor}}", { executor: account.executor }) : t("Connected"),
    };
  }
  if (account.refusal === "wrong_password") {
    return { tone: "bad", text: t("Refused: the password in its Nexus.lua is not the current one. Put the new Nexus.lua in your tool.") };
  }
  if (account.refusal === "no_identity") {
    return { tone: "bad", text: t("Refused: its Nexus.lua did not send the account name. Put the new Nexus.lua in your tool.") };
  }
  if (!account.client_open) return { tone: "wait", text: t("Roblox is not open for this account.") };
  return {
    tone: "wait",
    text: t("Roblox is open, but Nexus.lua has not connected. Check that your tool is attached to this window and runs Nexus.lua."),
  };
}

/**
 * A lista "por que não conecta", conta por conta, com os nomes já mascarados por `nameOf` (o "Add it" manda o nome
 * real). Mora no Setup e, com o setup pronto, também no Control.
 */
export function NexusDiagnosisList({
  diagnosis,
  nameOf,
  onAdd,
  busy = false,
}: {
  diagnosis: NexusDiagnosis;
  nameOf: (username: string) => string;
  onAdd: (username: string) => void;
  busy?: boolean;
}) {
  const t = useTr();
  if (diagnosis.accounts.length === 0 && diagnosis.strangers.length === 0) return null;
  return (
    <div className="nx-diagnosis" data-testid="nexus-diagnosis">
      <ul>
        {diagnosis.accounts.map((account) => {
          const line = diagnosisLine(account, t);
          return (
            <li key={account.username} data-tone={line.tone}>
              <strong>{nameOf(account.username)}</strong>
              <span>{line.text}</span>
            </li>
          );
        })}
        {diagnosis.strangers.map((stranger) => (
          <li key={`stranger-${stranger.name}`} data-tone="bad">
            <strong>{nameOf(stranger.name)}</strong>
            <span>{t("{{name}} tried to connect but is not on the list.", { name: nameOf(stranger.name) })}</span>
            <Button size="sm" variant="tinted" disabled={busy} onClick={() => onAdd(stranger.name)}>
              {t("Add it")}
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
}

interface NexusListAccount {
  username: string;
  status: string;
}

/**
 * O "preparando o setup" do Nexus (dono, 01/12/2026): quatro passos que a tela confere sozinha. Ligar o servidor;
 * dizer quais contas podem conectar (todas de uma vez, as selecionadas ou nomes colados); pôr o Nexus.lua no
 * executor; e abrir uma conta até ela conectar. Pronto, a página leva ao Control.
 */
export function NexusSetup({
  running,
  port,
  connected,
  accounts,
  startWithApp,
  hasPassword,
  onToggleServer,
  onStartWithApp,
  refresh,
  toast,
  onOpenControl,
  onScriptSaved,
  autoexecPath = "",
  diagnosis = null,
  scriptExported = false,
  onCreatePassword,
  autoexecMissing = false,
  onStopKeeping,
}: {
  running: boolean;
  port: number;
  connected: number;
  accounts: NexusListAccount[];
  startWithApp: boolean;
  hasPassword: boolean;
  onToggleServer: () => Promise<void>;
  onStartWithApp: (on: boolean) => void;
  refresh: () => Promise<void>;
  toast: (message: string) => void;
  onOpenControl: () => void;
  /** Depois de salvar: a página relê o estado do Nexus.lua (o aviso de porta/senha some). */
  onScriptSaved?: () => void;
  /** Onde o app mantém o Nexus.lua do executor (`get_nexus_lua_state`). */
  autoexecPath?: string;
  /** O que cada conta da lista está fazendo agora; `null` = backend sem o diagnóstico. */
  diagnosis?: NexusDiagnosis | null;
  /** O app já guardou um Nexus.lua salvo (`get_nexus_lua_state`). */
  scriptExported?: boolean;
  /** Grava a senha de conexão nova (`AccountControl.NexusPassword`). */
  onCreatePassword?: (password: string) => Promise<void> | void;
  /** O Nexus.lua não está mais na pasta autoexec (apagado ou pasta sumida): o app não o recria, só avisa. */
  autoexecMissing?: boolean;
  /** Para de manter o arquivo na pasta autoexec (`forget_executor_folder`). */
  onStopKeeping?: () => Promise<void> | void;
}) {
  const t = useTr();
  const store = useStore();
  // "Hide usernames" vale aqui também (portão de 8b49bed1): o diagnóstico mostra nomes de conta.
  const label = useAccountLabel();
  const nameOf = (username: string) => label({ Username: username, Alias: "" });
  const [busy, setBusy] = useState(false);
  const [typing, setTyping] = useState(false);
  const [pasted, setPasted] = useState("");
  const [scriptPath, setScriptPath] = useState<string | null>(null);
  const [scriptSaved, setScriptSaved] = useState(() => readFlag(NEXUS_SETUP_KEYS.scriptSaved));
  const [connectedOnce, setConnectedOnce] = useState(() => readFlag(NEXUS_SETUP_KEYS.connectedOnce));
  const [folders, setFolders] = useState<string[] | null>(null);
  const [folderText, setFolderText] = useState("");

  // Uma conta conectada prova os dois últimos passos: o script já roda no executor.
  useEffect(() => {
    if (connected > 0 && !connectedOnce) {
      writeFlag(NEXUS_SETUP_KEYS.connectedOnce);
      setConnectedOnce(true);
    }
    if (connected > 0 && !scriptSaved) {
      writeFlag(NEXUS_SETUP_KEYS.scriptSaved);
      setScriptSaved(true);
    }
  }, [connected, connectedOnce, scriptSaved]);

  // O Roblox não diferencia maiúsculas: "Alpha" na lista já cobre "alpha".
  const listed = useMemo(() => new Set(accounts.map((a) => a.username.toLowerCase())), [accounts]);
  const mine = store.accounts.map((a) => a.Username).filter(Boolean);
  const selected = store.selectedAccounts.map((a) => a.Username).filter(Boolean);
  const missingMine = mine.filter((name) => !listed.has(name.toLowerCase())).length;
  const parsedPaste = parseUsernames(pasted, mine);
  const online = accounts.filter((a) => a.status === "Online");

  /** `rejected`: pedaços colados que não eram username (só a contagem: podem ser senhas). */
  async function addMany(names: string[], rejected = 0) {
    if (busy) return;
    if (rejected > 0) toast(t("Left out, not a Roblox username (3 to 20 letters, numbers or _): {{count}}", { count: rejected }));
    if (names.length === 0) {
      setPasted("");
      return;
    }
    setBusy(true);
    const result = await addNexusAccounts(names, listed, (username) => invoke("add_nexus_account", { username }));
    await refresh();
    setBusy(false);
    if (result.error) toast(t("Error: {{error}}", { error: result.error }));
    else if (result.added === 0) toast(t("These accounts are already on the list"));
    else toast(t("Accounts added to Nexus: {{count}}", { count: result.added }));
    if (!result.error) {
      setPasted("");
      setTyping(false);
    }
  }

  async function saveScript() {
    try {
      const path = await exportNexusLua();
      setScriptPath(path);
      writeFlag(NEXUS_SETUP_KEYS.scriptSaved);
      setScriptSaved(true);
      onScriptSaved?.();
      if (path) {
        try {
          await navigator.clipboard.writeText(path);
          toast(t("Nexus.lua saved in {{path}} (path copied)", { path }));
        } catch {
          toast(t("Nexus.lua saved in {{path}}", { path }));
        }
      } else {
        toast(t("Nexus.lua saved in the app folder"));
      }
    } catch (error) {
      toast(t("Could not save Nexus.lua: {{error}}", { error: error instanceof Error ? error.message : String(error) }));
    }
  }

  /** As pastas autoexec que o app achou neste PC (nenhum nome de executor no app: ele procura a pasta). */
  async function findFolders() {
    try {
      const found = await invoke<unknown>("find_executor_autoexec_folders");
      setFolders(Array.isArray(found) ? found.filter((f): f is string => typeof f === "string") : []);
    } catch {
      setFolders([]);
    }
  }

  /** Grava o Nexus.lua na pasta autoexec escolhida; o app o regrava quando a porta ou a senha mudam (ideia 77). */
  async function installInto(folder: string) {
    try {
      const path = await invoke<string>("install_nexus_lua", { folder });
      writeFlag(NEXUS_SETUP_KEYS.scriptSaved);
      setScriptSaved(true);
      setFolderText("");
      onScriptSaved?.();
      toast(t("Nexus.lua saved in {{path}}", { path }));
    } catch (error) {
      toast(t("Could not save Nexus.lua: {{error}}", { error: error instanceof Error ? error.message : String(error) }));
    }
  }

  /** Liga o Nexus; quem começa por aqui e não tem senha ganha uma antes (o servidor lê a senha a cada conexão). */
  async function turnOn() {
    if (
      onCreatePassword &&
      shouldCreateNexusPassword({ hasPassword, listed: accounts.length, scriptSaved, scriptExported, autoexecPath })
    ) {
      try {
        await onCreatePassword(generatePassword());
        toast(t("Nexus now has a connection password. The Nexus.lua you save already carries it."));
      } catch (error) {
        // Não gravou: liga sem senha, como antes (nada recusa o servidor por isso).
        toast(t("Error: {{error}}", { error: error instanceof Error ? error.message : String(error) }));
      }
    }
    await onToggleServer();
  }

  async function testConnection() {
    try {
      const port = await invoke<number>("nexus_test_connection");
      toast(t("Nexus answered on port {{port}}.", { port }));
    } catch (error) {
      toast(t("Nexus did not answer: {{error}}", { error: error instanceof Error ? error.message : String(error) }));
    }
  }

  const steps: SetupStep[] = [
    {
      id: "server",
      title: t("Turn on Nexus"),
      description: t("While it's on, Nexus waits for your accounts on port {{port}}.", { port }),
      state: running ? "done" : "todo",
      summary: t("On, port {{port}}", { port }),
      children: (
        <>
          {!running ? (
            <Button variant="success" onClick={() => void turnOn()}>
              <Power size={15} aria-hidden="true" />
              {t("Turn on")}
            </Button>
          ) : null}
          <Toggle checked={startWithApp} onChange={onStartWithApp} label="Start with the app" />
        </>
      ),
    },
    {
      id: "accounts",
      title: t("Choose the accounts"),
      description: t("Only accounts on this list can connect. The name has to be the exact Roblox username."),
      state: accounts.length > 0 ? "done" : "todo",
      summary: t("Accounts on the list: {{count}}", { count: accounts.length }),
      children: (
        <>
          <div className="ui-setup-row">
            <Button variant="tinted" disabled={busy || missingMine === 0} onClick={() => void addMany(mine)}>
              <UsersRound size={15} aria-hidden="true" />
              {missingMine === 0 && mine.length > 0
                ? t("All your accounts are on the list")
                : t("Add all my accounts ({{count}})", { count: missingMine })}
            </Button>
            {selected.length > 0 && selected.length < mine.length ? (
              <Button disabled={busy} onClick={() => void addMany(selected)}>
                {t("Add the {{count}} selected", { count: selected.length })}
              </Button>
            ) : null}
            <Button variant="ghost" aria-expanded={typing} onClick={() => setTyping((v) => !v)}>
              {t("Type usernames")}
            </Button>
          </div>
          {typing ? (
            <div className="ui-setup-path">
              <textarea
                value={pasted}
                aria-label={t("Usernames")}
                placeholder={t("One per line, or separated by commas")}
                onChange={(event) => setPasted(event.target.value)}
                className="ui-field nx-paste"
                rows={3}
              />
              <Button
                disabled={busy || parsedPaste.names.length + parsedPaste.rejected === 0}
                onClick={() => void addMany(parsedPaste.names, parsedPaste.rejected)}
              >
                {t("Add")}
              </Button>
            </div>
          ) : null}
          {selected.length === 0 && mine.length > 0 ? (
            <p className="ui-setup-note">{t("Tip: select accounts on the Accounts page to add only those.")}</p>
          ) : null}
        </>
      ),
    },
    {
      id: "script",
      title: t("Put Nexus.lua in your automation tool"),
      description: t("Your automation tool runs this script inside each Roblox window, and the script connects back here."),
      state: scriptSaved ? "done" : "todo",
      summary: scriptPath ? t("Saved in {{path}}", { path: scriptPath }) : t("Nexus.lua saved"),
      children: (
        <>
          <div className="ui-setup-row">
            <Button variant="tinted" onClick={() => void findFolders()}>
              <FolderSearch size={15} aria-hidden="true" />
              {t("Find my tool's autoexec folder")}
            </Button>
            <Button onClick={() => void saveScript()}>
              <FileCode2 size={15} aria-hidden="true" />
              {scriptSaved ? t("Save Nexus.lua again") : t("Save Nexus.lua")}
            </Button>
          </div>
          {folders !== null && folders.length === 0 ? (
            <p className="ui-setup-note" role="status">
              {t("No autoexec folder found. Paste the path of your tool's folder below.")}
            </p>
          ) : null}
          {folders && folders.length > 0 ? (
            <ul className="nx-autoexec-list" aria-label={t("Tool folder")}>
              {folders.map((folder) => (
                <li key={folder}>
                  <code title={folder}>{folder}</code>
                  <Button size="sm" variant="tinted" onClick={() => void installInto(folder)}>
                    {t("Put Nexus.lua here")}
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
          {folders !== null ? (
            <div className="ui-setup-path">
              <input
                type="text"
                value={folderText}
                aria-label={t("Tool folder")}
                placeholder={"C:\\...\\autoexec"}
                spellCheck={false}
                onChange={(event) => setFolderText(event.target.value)}
                className="ui-field ui-field-sm min-w-0 flex-1"
              />
              <Button size="sm" disabled={!folderText.trim()} onClick={() => void installInto(folderText)}>
                {t("Put Nexus.lua here")}
              </Button>
            </div>
          ) : null}
          {autoexecPath && autoexecMissing ? (
            <div className="nx-autoexec-kept" role="alert" data-testid="nexus-autoexec-missing">
              <p>
                {t("Nexus.lua is no longer in {{path}}. MultiAlt does not put it back by itself.", { path: autoexecPath })}
              </p>
              <div className="ui-setup-row">
                <Button size="sm" variant="tinted" onClick={() => void installInto(autoexecPath)}>
                  {t("Put Nexus.lua here")}
                </Button>
                {onStopKeeping ? (
                  <Button size="sm" variant="ghost" onClick={() => void onStopKeeping()}>
                    {t("Stop keeping Nexus.lua here")}
                  </Button>
                ) : null}
              </div>
            </div>
          ) : null}
          {autoexecPath && !autoexecMissing ? (
            <div className="nx-autoexec-kept" role="status" data-testid="nexus-autoexec">
              <p>
                {t("Nexus.lua is in {{path}}. MultiAlt rewrites it when the port or the password change.", {
                  path: autoexecPath,
                })}{" "}
                {t("A new password goes to that folder too, so this tool keeps connecting. To cut it off, stop keeping the file there.")}
              </p>
              {onStopKeeping ? (
                <Button size="sm" variant="ghost" onClick={() => void onStopKeeping()}>
                  {t("Stop keeping Nexus.lua here")}
                </Button>
              ) : null}
            </div>
          ) : null}
          {scriptPath ? (
            <div className="ui-setup-path">
              <code title={scriptPath}>{scriptPath}</code>
              <Button
                size="sm"
                aria-label={t("Copy the path")}
                onClick={() => void navigator.clipboard?.writeText(scriptPath).catch(() => {})}
              >
                <Copy size={14} aria-hidden="true" />
                {t("Copy")}
              </Button>
            </div>
          ) : null}
          <p className="ui-setup-note">
            {t("Copy the file into your tool's autoexec folder so it runs in every Roblox window by itself. Or open it in the tool and run it in each window.")}
            {hasPassword ? ` ${t("It already carries your connection password.")}` : ""}
          </p>
        </>
      ),
    },
    {
      id: "connect",
      title: t("Open an account and let it connect"),
      description: t("Launch an account on the list with your tool attached. It turns green here when it connects."),
      state: connectedOnce ? "done" : "todo",
      summary:
        online.length > 0
          ? t("{{count}} connected now", { count: online.length })
          : t("An account already connected"),
      children: (
        <>
          {online.length === 0 ? (
            <p className="ui-setup-wait" role="status">
              {running ? t("Waiting for an account to connect…") : t("Turn on Nexus first (step 1)")}
            </p>
          ) : null}
          {running && diagnosis ? (
            <NexusDiagnosisList diagnosis={diagnosis} nameOf={nameOf} busy={busy} onAdd={(name) => void addMany([name])} />
          ) : null}
          {running ? (
            <Button size="sm" onClick={() => void testConnection()}>
              {t("Test connection")}
            </Button>
          ) : null}
          <details className="nx-trouble">
            <summary>{t("Not connecting?")}</summary>
            <ul className="ui-setup-help">
              <li>{t("The account has to be on the list with the exact username it plays with.")}</li>
              <li>{t("Your tool has to be attached to that Roblox window and run Nexus.lua in it.")}</li>
              <li>{t("Your tool has to support WebSockets. Nexus.lua stops with a message when it does not.")}</li>
              <li>{t("Using an older Roblox version for your tool? Choose it in Settings › Versions, so MultiAlt opens that one.")}</li>
            </ul>
          </details>
        </>
      ),
    },
  ];

  return (
    <SetupGuide
      testId="nexus-setup"
      title={t("Set up Nexus")}
      intro={t(
        "Nexus opens MultiAlt to other tools and automations. Connect your own scripts to run things MultiAlt doesn't do yet, and send commands to your accounts while they play. MultiAlt only listens on your PC; it doesn't change the game."
      )}
      steps={steps}
      ready={
        <>
          <p>{t("Nexus is ready. Send commands from the Control tab.")}</p>
          <Button variant="tinted" onClick={onOpenControl}>
            {t("Open Control")}
            <ArrowRight size={15} aria-hidden="true" />
          </Button>
        </>
      }
    />
  );
}
