import { useState, useEffect, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowRight, ServerOff } from "lucide-react";
import { useStore } from "../../store";
import { setActivity } from "../layout/activeNow";
import type { UseSettingsReturn } from "../../hooks/useSettings.ts";
import { useTr } from "../../i18n/text";
import { Toggle } from "../ui/Toggle.tsx";
import { NumberField } from "../ui/NumberField.tsx";
import { TextField } from "../ui/TextField.tsx";
import { Button } from "../ui/Button";
import { Divider } from "../ui/Divider.tsx";
import { SectionLabel } from "../ui/SectionLabel.tsx";
import { SettingsGroup } from "./SettingsGroup";
import { RestartBadge } from "../ui/RestartBadge";
import { SettingRow, SettingsCallout, SettingsPane } from "./settingsLayout";

export interface WebServerStatus {
  running: boolean;
  port: number;
}

/** Below this the server answers 401 to every route that asks for it. */
export const MIN_PASSWORD_LENGTH = 6;
const STATUS_POLL_MS = 3000;
/** What the password field drops while typing. */
export const NOT_ALPHANUMERIC = /[^0-9a-zA-Z ]/g;

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * O estado do servidor, relido a cada 3 s, e o liga/desliga. Usado pela seção de Settings e pela página Web server
 * (dono, 01/12/2026), que mostra o mesmo estado no cabeçalho e no primeiro passo do setup.
 */
export function useWebServerStatus() {
  const t = useTr();
  const { addToast } = useStore();
  const [status, setStatus] = useState<WebServerStatus>({
    running: false,
    port: 0,
  });
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const next = await invoke<WebServerStatus>("get_web_server_status");
      setStatus(next);
      // O ponto verde da barra lateral acompanha a hora em que liga ou desliga, sem esperar a leitura do menu.
      setActivity("webserver", next?.running === true);
    } catch {
      // The next poll tries again.
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), STATUS_POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);

  async function toggleServer() {
    const starting = !status.running;
    setBusy(true);
    try {
      await invoke(starting ? "start_web_server" : "stop_web_server");
      setFailure(null);
    } catch (error) {
      console.error("web server", error);
      const message = starting
        ? t("Could not start the web server: {{error}}", {
            error: errorText(error),
          })
        : t("Could not stop the web server: {{error}}", {
            error: errorText(error),
          });
      setFailure(message);
      addToast(message, "error");
    }
    await new Promise((resolve) => window.setTimeout(resolve, 200));
    await refresh();
    setBusy(false);
  }

  return { status, busy, failure, toggleServer };
}

/**
 * As opções do Web server. Em Settings fica trancada até o Developer Mode (ou o EnableWebServer) ligar; a página
 * Web server passa `standalone`, que pula a trava e tira a linha do servidor (o liga/desliga mora no cabeçalho dela).
 */
export function WebServerTab({ s, standalone = false }: { s: UseSettingsReturn; standalone?: boolean }) {
  const unlocked = standalone || s.getBool("Developer", "DevMode") || s.getBool("Developer", "EnableWebServer");
  if (!unlocked) return <LockedWebServer />;
  return standalone ? <WebServerOptions s={s} plain /> : <WebServerWithStatus s={s} />;
}

function LockedWebServer() {
  const t = useTr();
  return (
    <SettingsPane>
      <div className="flex flex-col items-center gap-2 px-6 py-10 text-center">
        <ServerOff size={28} strokeWidth={1.6} aria-hidden="true" className="text-[var(--ink-muted)]" />
        <h3 className="text-[14px] font-semibold text-[var(--panel-fg)]">{t("Web Server is off")}</h3>
        <p className="max-w-[52ch] text-[12.5px] text-[var(--panel-muted)]">
          {t(
            "It serves a local HTTP API so external tools and scripts can list your accounts, read their cookies and launch them.",
          )}
        </p>
        <p className="max-w-[52ch] text-[12.5px] text-[var(--panel-muted)]">
          {t("These settings unlock once the Web Server is turned on in the Developer tab.")}
        </p>
      </div>
    </SettingsPane>
  );
}

function WebServerWithStatus({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const { status, busy, failure, toggleServer } = useWebServerStatus();
  const actionLabel = status.running ? t("Stop") : t("Start");

  return (
    <SettingsPane>
      <SectionLabel>Server</SectionLabel>
      <SettingRow
        label={status.running ? t("Listening on port {{port}}", { port: status.port }) : t("Not running")}
        description={failure ? <span role="alert">{failure}</span> : undefined}
        control={
          <Button
            size="sm"
            variant={status.running ? "danger" : "success"}
            aria-label={actionLabel}
            disabled={busy}
            onClick={() => void toggleServer()}
          >
            {busy ? "..." : actionLabel}
          </Button>
        }
      />
      <Divider />
      <WebServerOptions s={s} bare />
    </SettingsPane>
  );
}

/**
 * `plain`: a página Web Server usa os nomes simples do setup ("Read login cookies"), com as rotas na descrição; a
 * versão de Settings guarda os nomes técnicos de sempre.
 */
function WebServerOptions({ s, bare = false, plain = false }: { s: UseSettingsReturn; bare?: boolean; plain?: boolean }) {
  const t = useTr();
  const password = s.get("WebServer", "Password");
  const body = (
    <>
      <SectionLabel description="Each switch below opens part of the local HTTP API to anything that can reach the port.">
        Permissions
      </SectionLabel>
      <Toggle
        checked={s.getBool("WebServer", "EveryRequestRequiresPassword")}
        onChange={(v) => s.setBool("WebServer", "EveryRequestRequiresPassword", v)}
        label="Ask for the password on every request"
        description="Every endpoint except /Running refuses to answer without the password in the URL."
      />
      {plain ? (
        <Toggle
          checked={s.getBool("WebServer", "AllowGetCookie")}
          onChange={(v) => s.setBool("WebServer", "AllowGetCookie", v)}
          label="Read login cookies"
          description="Routes: GetCookie, and GetAccountsJson with IncludeCookies=true."
        />
      ) : (
        <Toggle
          checked={s.getBool("WebServer", "AllowGetCookie")}
          onChange={(v) => s.setBool("WebServer", "AllowGetCookie", v)}
          label="Allow GetCookie"
        />
      )}
      <SettingsCallout tone="amber">
        <p>
          {t(
            "Hands out the .ROBLOSECURITY cookie of any account: whoever reads it is logged into that Roblox account, with no password and no 2FA.",
          )}
        </p>
        <p className="set-callout-sub">
          {t(
            "Covers /GetCookie and GetAccountsJson with IncludeCookies=true; both always demand the web server password.",
          )}
        </p>
      </SettingsCallout>
      {plain ? (
        <>
          <Toggle
            checked={s.getBool("WebServer", "AllowGetAccounts")}
            onChange={(v) => s.setBool("WebServer", "AllowGetAccounts", v)}
            label="See your accounts"
            description="Routes: GetAccounts, GetAccountsJson, GetAlias, GetDescription, GetField. Never cookies."
          />
          <Toggle
            checked={s.getBool("WebServer", "AllowLaunchAccount")}
            onChange={(v) => s.setBool("WebServer", "AllowLaunchAccount", v)}
            label="Launch accounts"
            description="Routes: LaunchAccount, FollowUser."
          />
          <Toggle
            checked={s.getBool("WebServer", "AllowAccountEditing")}
            onChange={(v) => s.setBool("WebServer", "AllowAccountEditing", v)}
            label="Edit accounts"
            description="Routes: SetAlias, SetDescription, AppendDescription, SetField, RemoveField, SetAvatar, BlockUser, UnblockUser, UnblockEveryone."
          />
        </>
      ) : (
        <>
          <Toggle
            checked={s.getBool("WebServer", "AllowGetAccounts")}
            onChange={(v) => s.setBool("WebServer", "AllowGetAccounts", v)}
            label="Allow GetAccounts"
            description="Lists every account with username, user ID, alias, description, group and custom fields. Cookies are not included."
          />
          <Toggle
            checked={s.getBool("WebServer", "AllowLaunchAccount")}
            onChange={(v) => s.setBool("WebServer", "AllowLaunchAccount", v)}
            label="Allow LaunchAccount"
            description="Starts Roblox on any account and sends it into any place, server or after another player."
          />
          <Toggle
            checked={s.getBool("WebServer", "AllowAccountEditing")}
            onChange={(v) => s.setBool("WebServer", "AllowAccountEditing", v)}
            label="Let it edit accounts"
            description="Lets callers rewrite the alias, description and custom fields this app stores for an account."
          />
        </>
      )}
      {/* The same switch opens SetAvatar, BlockUser, UnblockUser and
          UnblockEveryone, which change the account on Roblox itself. */}
      <SettingsCallout tone="amber">
        <p>{t("It also changes the account on Roblox: its avatar, and who it blocks or unblocks.")}</p>
      </SettingsCallout>
      <Toggle
        checked={s.getBool("WebServer", "AllowExternalConnections")}
        onChange={(v) => s.setBool("WebServer", "AllowExternalConnections", v)}
        label={
          <>
            Let other devices connect
            <RestartBadge />
          </>
        }
        description="Binds the port to every network interface instead of localhost, so other machines can reach the API."
      />

      <Divider />
      <SectionLabel>Connection</SectionLabel>
      <TextField
        value={password}
        onChange={(v) => s.set("WebServer", "Password", v)}
        label="Password"
        placeholder="alphanumeric only"
        pattern={NOT_ALPHANUMERIC}
        masked
      />
      {password.length < MIN_PASSWORD_LENGTH && (
        <p role="status" className="set-heading-hint text-amber-400">
          {t("Too short: the server answers 401 to everything until it has 6 characters.")}
        </p>
      )}
      <NumberField
        value={s.getNumber("WebServer", "WebServerPort", 7963)}
        onChange={(v) => s.setNumber("WebServer", "WebServerPort", v)}
        label="Port"
        min={1}
        max={65535}
      />
    </>
  );
  return bare ? body : <SettingsPane>{body}</SettingsPane>;
}

/**
 * Settings › Advanced › Web Server desde 01/12/2026: o servidor ganhou página própria, com o setup
 * guiado. Aqui fica só o caminho até lá, para quem procura no lugar antigo.
 */
export function WebServerMoved() {
  const t = useTr();
  const { setActivePage } = useStore();
  return (
    <SettingsPane>
      <SettingsGroup id="webserver-moved" title={t("Where it moved")}>
      <SettingRow
        label={t("The Web Server has its own page")}
        description={t("Turn it on, set the password and choose what scripts can do on the Web Server page.")}
        control={
          <Button size="sm" variant="tinted" onClick={() => setActivePage("webserver")}>
            {t("Open Web Server")}
            <ArrowRight size={14} aria-hidden="true" />
          </Button>
        }
      />
      </SettingsGroup>
    </SettingsPane>
  );
}
