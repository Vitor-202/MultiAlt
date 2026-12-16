import { useEffect, useState } from "react";
import { ArrowRight, Check, Copy, Eye, EyeOff, Power, RefreshCw } from "lucide-react";
import { useSettings, type UseSettingsReturn } from "../../hooks/useSettings";
import { useTr } from "../../i18n/text";
import { PageShell } from "./PageShell";
import { ModeStatusBar, BAR_DANGER_ACTION, TURN_ON_ACTION } from "../afk-mode/ModeStatusBar";
import { Button } from "../ui/Button";
import { Toggle } from "../ui/Toggle.tsx";
import { SetupGuide, type SetupStep } from "../ui/SetupGuide";
import { SettingsCallout, SettingsPane } from "../settings/settingsLayout";
import {
  MIN_PASSWORD_LENGTH,
  NOT_ALPHANUMERIC,
  WebServerTab,
  useWebServerStatus,
} from "../settings/WebServerTab";

/** O passo "conecte seu script" não se vê no backend: a tela lembra que a pessoa já levou o endereço. */
export const WEBSERVER_SETUP_KEYS = { addressCopied: "multialt.webserver.addressCopied" } as const;

/** As permissões em linguagem simples (as chaves do INI continuam as de sempre). */
const PERMISSIONS = ["AllowGetAccounts", "AllowLaunchAccount", "AllowAccountEditing", "AllowGetCookie"] as const;

const DEFAULT_PORT = 7963;

/**
 * As rotas, na própria tela: a documentação em docs/ não vai para o repositório aberto, e o link dava 404
 * (auditoria B1, 01/12/2026). Agrupadas pelo interruptor que as libera; `Account` é o username ou o user ID.
 */
const ROUTES: Array<{ group: "always" | "none" | (typeof PERMISSIONS)[number]; routes: string[] }> = [
  { group: "always", routes: ["GET Running"] },
  {
    group: "AllowGetAccounts",
    routes: [
      "GET GetAccounts?Group=",
      "GET GetAccountsJson?Group=",
      "GET GetAlias?Account=",
      "GET GetDescription?Account=",
      "GET GetField?Account=&Field=",
    ],
  },
  {
    group: "AllowLaunchAccount",
    routes: ["GET LaunchAccount?Account=&PlaceId=&JobId=&FollowUser=&JoinVIP=", "GET FollowUser?Account=&Username="],
  },
  {
    group: "AllowAccountEditing",
    routes: [
      "POST SetAlias?Account=",
      "POST SetDescription?Account=",
      "POST AppendDescription?Account=",
      "POST SetField?Account=&Field=&Value=",
      "POST RemoveField?Account=&Field=",
      "POST SetAvatar?Account=",
      "POST BlockUser?Account=&UserId=",
      "POST UnblockUser?Account=&UserId=",
      "POST UnblockEveryone?Account=",
    ],
  },
  { group: "AllowGetCookie", routes: ["GET GetCookie?Account=", "GET GetAccountsJson?IncludeCookies=true"] },
  {
    group: "none",
    routes: [
      "GET ImportCookie?Cookie=",
      "GET GetCSRFToken?Account=",
      "GET SetServer?Account=&PlaceId=&JobId=",
      "GET SetRecommendedServer?Account=&PlaceId=",
      "GET GetBlockedList?Account=",
    ],
  },
];

type Tab = "setup" | "settings";
type Language = "lua" | "python" | "curl";

function readFlag(key: string): boolean {
  try {
    return localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

function writeFlag(key: string) {
  try {
    localStorage.setItem(key, "1");
  } catch {
    // Sem storage: o passo vale só nesta abertura.
  }
}

/** Uma senha só de letras e números (o que o servidor aceita), sorteada pelo navegador. */
export function generatePassword(length = 16): string {
  const alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = new Uint32Array(length);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (n) => alphabet[n % alphabet.length]).join("");
}

/** O exemplo de chamada. A senha fica como YOUR_PASSWORD: a tela pode estar numa live. */
export function exampleRequest(language: Language, url: string): string {
  switch (language) {
    case "lua":
      return `local reply = request({\n  Url = "${url}",\n  Headers = { ["X-MultiAlt-Password"] = "YOUR_PASSWORD" },\n})\nprint(reply.Body)`;
    case "python":
      return `import requests\n\nreply = requests.get(\n    "${url}",\n    headers={"X-MultiAlt-Password": "YOUR_PASSWORD"},\n)\nprint(reply.json())`;
    case "curl":
      return `curl -H "X-MultiAlt-Password: YOUR_PASSWORD" ${url}`;
  }
}

/** O setup está pronto: senha válida, alguma permissão e o endereço já levado. */
export function webServerSetupComplete(s: UseSettingsReturn): boolean {
  return (
    s.get("WebServer", "Password").length >= MIN_PASSWORD_LENGTH &&
    PERMISSIONS.some((key) => s.getBool("WebServer", key)) &&
    readFlag(WEBSERVER_SETUP_KEYS.addressCopied)
  );
}

export function WebServerPage({ active, onLeave }: { active: boolean; onLeave: () => void }) {
  // Montada o tempo todo, como as outras páginas; o corpo (leitura das settings, status) só enquanto aberta.
  return active ? <WebServerPageBody onLeave={onLeave} /> : null;
}

function WebServerPageBody({ onLeave }: { onLeave: () => void }) {
  const t = useTr();
  const s = useSettings();
  const { status, busy, failure, toggleServer } = useWebServerStatus();
  const [tab, setTab] = useState<Tab | null>(null);

  useEffect(() => {
    void s.load();
    // Ao sair, o que ainda espera o debounce vai para o arquivo.
    return () => void s.flush();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (s.loaded) setTab((current) => current ?? (webServerSetupComplete(s) ? "settings" : "setup"));
  }, [s, s.loaded]);

  const port = status.running && status.port ? status.port : s.getNumber("WebServer", "WebServerPort", DEFAULT_PORT);
  const shown = tab ?? "setup";
  const tabs: Array<[Tab, string]> = [
    ["setup", t("Setup")],
    ["settings", t("Settings")],
  ];

  return (
    <PageShell
      title={t("Web Server")}
      description={t("A local HTTP API so your own scripts and tools can list, launch and edit your accounts")}
      dataTour="webserver-page"
      onLeave={onLeave}
      bodyClassName="nx-pane"
      toolbar={
        <div className="nx-tabs">
          {/* O liga/desliga é o cartão padrão (o do Discord alerts e do Modo AFK; revisão do dono, 07/12/2026). */}
          <div className="nx-bar">
            <ModeStatusBar
              testId="webserver-status"
              running={status.running}
              title={status.running ? t("Web Server is on") : t("Web Server is off")}
              facts={[status.running ? t("Listening on port {{port}}", { port }) : t("Offline")]}
              actions={
                status.running ? (
                  <button type="button" disabled={busy} onClick={() => void toggleServer()} className={BAR_DANGER_ACTION}>
                    {t("Turn off the Web Server")}
                  </button>
                ) : (
                  <button type="button" disabled={busy} onClick={() => void toggleServer()} className={TURN_ON_ACTION}>
                    {t("Turn on the Web Server")}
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
                aria-pressed={shown === id}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      }
    >
      <div className="nx-pane-inner pt-5">
        {!s.loaded ? null : shown === "setup" ? (
          <WebServerSetup
            s={s}
            running={status.running}
            busy={busy}
            failure={failure}
            port={port}
            onStart={toggleServer}
            onOpenSettings={() => setTab("settings")}
          />
        ) : (
          <div className="ws-settings">
            <SettingsPane>
              <Toggle
                checked={s.getBool("Developer", "EnableWebServer")}
                onChange={(v) => s.setBool("Developer", "EnableWebServer", v)}
                label="Start with the app"
                description="Turns the Web Server on every time MultiAlt opens"
              />
            </SettingsPane>
            <WebServerTab s={s} standalone />
          </div>
        )}
      </div>
    </PageShell>
  );
}

/**
 * O "preparando o setup" do Web server (dono, 01/12/2026): ligar, pôr a senha, dizer o que os scripts podem fazer
 * e levar o endereço para o script. Cada passo se marca sozinho quando a configuração dele vale.
 */
export function WebServerSetup({
  s,
  running,
  busy,
  failure,
  port,
  onStart,
  onOpenSettings,
}: {
  s: UseSettingsReturn;
  running: boolean;
  busy: boolean;
  failure: string | null;
  port: number;
  onStart: () => Promise<void>;
  onOpenSettings: () => void;
}) {
  const t = useTr();
  const [reveal, setReveal] = useState(false);
  const [passwordCopied, setPasswordCopied] = useState(false);
  const [language, setLanguage] = useState<Language>("lua");
  const [copied, setCopied] = useState(() => readFlag(WEBSERVER_SETUP_KEYS.addressCopied));

  const password = s.get("WebServer", "Password");
  const passwordOk = password.length >= MIN_PASSWORD_LENGTH;
  const allowed = PERMISSIONS.filter((key) => s.getBool("WebServer", key));
  const route = s.getBool("WebServer", "AllowGetAccounts") ? "GetAccounts" : "Running";
  const base = `http://localhost:${port}/v2/`;
  const example = exampleRequest(language, `${base}${route}`);

  /**
   * Senha nova (de inválida para válida) liga "senha em todo pedido": sem isso o servidor deixa ver, abrir e editar
   * contas sem senha nenhuma, e o passo diz que os scripts a mandam sempre (auditoria R1, 01/12/2026). O interruptor
   * fica no passo para quem quiser desligar.
   */
  function setPassword(next: string) {
    const clean = next.replace(NOT_ALPHANUMERIC, "");
    if (!passwordOk && clean.length >= MIN_PASSWORD_LENGTH) s.setBool("WebServer", "EveryRequestRequiresPassword", true);
    s.set("WebServer", "Password", clean);
    setPasswordCopied(false);
  }

  async function copyPassword() {
    try {
      await navigator.clipboard.writeText(password);
      setPasswordCopied(true);
    } catch {
      // Sem área de transferência: o botão de mostrar continua aí.
    }
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // Sem área de transferência: o texto continua na tela para copiar à mão.
    }
    writeFlag(WEBSERVER_SETUP_KEYS.addressCopied);
    setCopied(true);
  }

  const permissionLabels: Record<(typeof PERMISSIONS)[number], string> = {
    AllowGetAccounts: t("See your accounts"),
    AllowLaunchAccount: t("Launch accounts"),
    AllowAccountEditing: t("Edit accounts"),
    AllowGetCookie: t("Read login cookies"),
  };

  const permissionNames: Record<(typeof PERMISSIONS)[number], string> = {
    AllowGetAccounts: t("see accounts"),
    AllowLaunchAccount: t("launch"),
    AllowAccountEditing: t("edit"),
    AllowGetCookie: t("read cookies"),
  };

  const steps: SetupStep[] = [
    {
      id: "server",
      title: t("Turn on the Web Server"),
      description: t("While it's on, your scripts reach MultiAlt at localhost, port {{port}}.", { port }),
      state: running ? "done" : "todo",
      summary: t("On, port {{port}}", { port }),
      children: (
        <>
          {!running ? (
            <Button variant="success" disabled={busy} onClick={() => void onStart()}>
              <Power size={15} aria-hidden="true" />
              {t("Turn on")}
            </Button>
          ) : null}
          {failure ? (
            <p role="alert" className="ws-error">
              {failure}
            </p>
          ) : null}
          <Toggle
            checked={s.getBool("Developer", "EnableWebServer")}
            onChange={(v) => s.setBool("Developer", "EnableWebServer", v)}
            label="Start with the app"
          />
        </>
      ),
    },
    {
      id: "password",
      confirm: true,
      title: t("Set a password"),
      description: t("Your scripts send it with each request. Letters and numbers only, at least 6."),
      state: passwordOk ? "done" : "todo",
      summary: t("Password set"),
      children: (
        <>
          <div className="ui-setup-path">
            <input
              type={reveal ? "text" : "password"}
              value={password}
              aria-label={t("Password")}
              placeholder={t("At least 6 letters or numbers")}
              autoComplete="new-password"
              spellCheck={false}
              onChange={(event) => setPassword(event.target.value)}
              className="ui-field min-w-0 flex-1 ws-password"
            />
            <Button
              iconOnly
              variant="ghost"
              aria-label={reveal ? t("Hide password") : t("Show password")}
              aria-pressed={reveal}
              onClick={() => setReveal((v) => !v)}
            >
              {reveal ? <EyeOff size={15} aria-hidden="true" /> : <Eye size={15} aria-hidden="true" />}
            </Button>
            {/* A senha sorteada continua mascarada (a tela pode estar numa live): copiar leva ao script. */}
            <Button
              iconOnly
              variant="ghost"
              disabled={!password}
              aria-label={passwordCopied ? t("Password copied") : t("Copy password")}
              title={passwordCopied ? t("Password copied") : t("Copy password")}
              onClick={() => void copyPassword()}
            >
              {passwordCopied ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
            </Button>
            <Button onClick={() => setPassword(generatePassword())}>
              <RefreshCw size={14} aria-hidden="true" />
              {t("Generate")}
            </Button>
          </div>
          <Toggle
            checked={s.getBool("WebServer", "EveryRequestRequiresPassword")}
            onChange={(v) => s.setBool("WebServer", "EveryRequestRequiresPassword", v)}
            label="Ask for the password on every request"
            description="Off, a script that sends no password can still see, launch and edit accounts."
          />
          {password.length > 0 && !passwordOk ? (
            <p role="status" className="ws-warn">
              {t("Too short: the server answers 401 to everything until it has 6 characters.")}
            </p>
          ) : null}
        </>
      ),
    },
    {
      id: "permissions",
      confirm: true,
      title: t("Choose what your scripts can do"),
      description: t("Everything starts off. Turn on only what your script needs."),
      state: allowed.length > 0 ? "done" : "todo",
      summary: t("Allowed: {{list}}", { list: allowed.map((key) => permissionNames[key]).join(", ") }),
      children: (
        <div className="ws-permissions">
          <SettingsPane>
            <Toggle
              checked={s.getBool("WebServer", "AllowGetAccounts")}
              onChange={(v) => s.setBool("WebServer", "AllowGetAccounts", v)}
              label="See your accounts"
              description="Usernames, user IDs, aliases, descriptions, groups and fields. Never cookies."
            />
            <Toggle
              checked={s.getBool("WebServer", "AllowLaunchAccount")}
              onChange={(v) => s.setBool("WebServer", "AllowLaunchAccount", v)}
              label="Launch accounts"
              description="Opens Roblox on any account and sends it to a game, a server or a friend."
            />
            <Toggle
              checked={s.getBool("WebServer", "AllowAccountEditing")}
              onChange={(v) => s.setBool("WebServer", "AllowAccountEditing", v)}
              label="Edit accounts"
              description="Changes the alias, description and fields MultiAlt keeps for an account."
            />
            {s.getBool("WebServer", "AllowAccountEditing") ? (
              <SettingsCallout tone="amber">
                <p>{t("It also changes the account on Roblox: its avatar, and who it blocks or unblocks.")}</p>
              </SettingsCallout>
            ) : null}
            <Toggle
              checked={s.getBool("WebServer", "AllowGetCookie")}
              onChange={(v) => s.setBool("WebServer", "AllowGetCookie", v)}
              label="Read login cookies"
              description="Only for tools that sign in as your accounts. Always asks for the password."
            />
            {s.getBool("WebServer", "AllowGetCookie") ? (
              <SettingsCallout tone="amber">
                <p>
                  {t(
                    "Hands out the .ROBLOSECURITY cookie of any account: whoever reads it is logged into that Roblox account, with no password and no 2FA."
                  )}
                </p>
              </SettingsCallout>
            ) : null}
          </SettingsPane>
        </div>
      ),
    },
    {
      id: "connect",
      confirm: true,
      title: t("Connect your script"),
      description: t("Every route lives under this address. Copy it, or copy a ready example."),
      state: copied ? "done" : "todo",
      summary: base,
      children: (
        <>
          <div className="ui-setup-path">
            <code title={base}>{base}</code>
            <Button size="sm" aria-label={t("Copy the address")} onClick={() => void copy(base)}>
              <Copy size={14} aria-hidden="true" />
              {t("Copy")}
            </Button>
          </div>
          <div className="ws-example">
            <div className="ws-example-head">
              <div className="ui-seg ws-example-seg" role="group" aria-label={t("Example language")}>
                {(
                  [
                    ["lua", t("Lua (connector)")],
                    ["python", "Python"],
                    ["curl", "curl"],
                  ] as Array<[Language, string]>
                ).map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    className="ui-seg-item"
                    aria-pressed={language === id}
                    onClick={() => setLanguage(id)}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <Button size="sm" variant="ghost" aria-label={t("Copy the example")} onClick={() => void copy(example)}>
                <Copy size={14} aria-hidden="true" />
                {t("Copy")}
              </Button>
            </div>
            <pre className="ws-code" data-testid="webserver-example">
              {example}
            </pre>
          </div>
          <p className="ui-setup-note">{t("Replace YOUR_PASSWORD with your password.")}</p>
          <details className="nx-trouble ws-routes">
            <summary>{t("All routes")}</summary>
            <p className="ui-setup-note">
              {t("Each one also works without /v2/ (plain text answers). Account is the username or the user ID.")}
            </p>
            <dl className="ws-routes-list">
              {ROUTES.map(({ group, routes }) => (
                <div key={group} className="contents">
                  <dt>
                    {group === "always"
                      ? t("Always on, no password")
                      : group === "none"
                        ? t("No switch needed")
                        : permissionLabels[group]}
                  </dt>
                  <dd>
                    {routes.map((route) => (
                      <code key={route}>{route}</code>
                    ))}
                  </dd>
                </div>
              ))}
            </dl>
          </details>
        </>
      ),
    },
  ];

  return (
    <SetupGuide
      testId="webserver-setup"
      title={t("Set up the Web Server")}
      intro={t(
        "Your own scripts and tools call MultiAlt over HTTP on this PC: list accounts, launch them into a game, edit their notes. Nothing outside this PC can reach it unless you allow it in Settings."
      )}
      steps={steps}
      ready={
        <>
          <p>{t("The Web Server is ready. Fine-tune it in the Settings tab.")}</p>
          <Button variant="tinted" onClick={onOpenSettings}>
            {t("Open Settings")}
            <ArrowRight size={15} aria-hidden="true" />
          </Button>
        </>
      }
    />
  );
}
