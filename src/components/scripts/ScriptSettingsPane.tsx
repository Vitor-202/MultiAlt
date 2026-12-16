import { useTr } from "../../i18n/text";
import { Toggle } from "../ui/Toggle.tsx";
import { SectionLabel } from "../ui/SectionLabel";
import { SettingsCallout, SettingsDisclosure, SettingsPane } from "../settings/settingsLayout";
import type { ManagedScript, ScriptPermissions } from "../../scripting/types";
import { ProLockedSetting } from "../../upgrade/ProLockedSetting";

// The audit text (risk 8 of the phone actions): what leaves the phone, and what the script can still do.
const PHONE_RUN = { label: "Can run from the phone", description: "A paired phone can start this script by its id. The phone never sends code or a path. The script runs here, in the usual sandbox, with the permissions and trust you gave it, and it can act on any account those permissions reach, not only the ones the phone profile can act on. Off by default. Because of that, only a phone profile that acts on every account can run scripts." };

type PermissionKey = keyof ScriptPermissions;

/**
 * Cada permissão com o risco concreto embaixo: o que um script consegue fazer
 * com ela ligada (ScriptsPage.test confere uma por uma).
 */
const PERMISSIONS: Array<{ key: PermissionKey; label: string; description: string }> = [
  {
    // Allow-list em SCRIPT_INVOKE_COMMANDS; `get_accounts` só passa pela rota
    // filtrada (SCRIPT_INVOKE_SANITIZERS).
    key: "allowInvoke",
    label: "Invoke Rust Commands",
    description:
      "Runs app commands: add, edit or remove accounts, launch or kill clients, start Auto Rejoin and the local servers. Cookies and passwords are stripped from the results.",
  },
  {
    key: "allowHttp",
    label: "HTTP Requests",
    description:
      "Sends requests to any public http/https address, so data the script can read may leave this machine.",
  },
  {
    // Teto real: SCRIPT_SECURITY_LIMITS.maxWebSocketConnections = 8.
    key: "allowWebSocket",
    label: "WebSocket Connections",
    description: "Keeps up to 8 live ws/wss connections open to an outside server.",
  },
  {
    // Conteúdo do snapshot: ScriptWindowSnapshot; settings passam por
    // redactSecretSettings antes de sair da página.
    key: "allowWindow",
    label: "Window Snapshot",
    description:
      "Reads app state on demand: account list, aliases, groups, selection, presence and the current Place/Job ID. No cookies or passwords.",
  },
  {
    key: "allowModal",
    label: "Modal Access",
    description: "Opens alert, confirm and input dialogs on top of the app window.",
  },
  {
    // buildScriptSettingsSection prende a leitura/escrita à seção
    // `Script.<id>` do próprio script.
    key: "allowSettings",
    label: "Script Settings",
    description: "Reads and writes only this script's own section of RAMSettings.ini.",
  },
  {
    key: "allowUi",
    label: "Custom UI",
    description: "Draws the script's own controls in the UI tab of this dialog.",
  },
  {
    // isPrivateOrLoopbackHost bloqueia esses alvos por padrão em
    // normalizeScriptHttpUrl/normalizeWebSocketUrl.
    key: "allowPrivateNetwork",
    label: "Private Network (localhost/LAN)",
    description:
      "Lets HTTP and WebSocket calls reach localhost and your local network instead of only the public internet.",
  },
];

/**
 * Aba Settings do script aberto, no desenho da página Settings: o início
 * automático, as permissões (cada uma com o risco) e, sob demanda, o acesso
 * efetivo (confiança + permissão). Tudo aqui mexe no rascunho: vale depois do
 * Save Script.
 */
export function ScriptSettingsPane({
  draft,
  onDraftChange,
  showUnsafe,
  onShowUnsafeChange,
}: {
  draft: ManagedScript;
  onDraftChange: (updater: (prev: ManagedScript) => ManagedScript) => void;
  showUnsafe: boolean;
  onShowUnsafeChange: (next: boolean) => void;
}) {
  const t = useTr();

  function setPermission(key: PermissionKey, value: boolean) {
    onDraftChange((prev) => ({ ...prev, permissions: { ...prev.permissions, [key]: value } }));
  }

  /** Efeito real de uma permissão que só vale com o script confiável. */
  function effective(enabled: boolean) {
    if (!enabled) return { tone: "warn", label: t("Disabled") } as const;
    return draft.trusted
      ? ({ tone: "ok", label: t("Allowed") } as const)
      : ({ tone: "warn", label: t("Blocked (untrusted)") } as const);
  }

  const access: Array<[string, { tone: "ok" | "warn"; label: string }]> = [
    [t("Invoke commands"), effective(draft.permissions.allowInvoke)],
    [t("HTTP requests"), effective(draft.permissions.allowHttp)],
    [t("WebSocket"), effective(draft.permissions.allowWebSocket)],
    [t("Settings write"), effective(draft.permissions.allowSettings)],
    [
      t("Private network (localhost/LAN)"),
      draft.permissions.allowPrivateNetwork
        ? { tone: "ok", label: t("Allowed") }
        : { tone: "warn", label: t("Blocked") },
    ],
    [t("Account credentials"), { tone: "ok", label: t("Never (get_accounts is filtered)") }],
  ];

  // Formulário: o teto de largura da Settings, para o interruptor não ir parar
  // longe do rótulo numa janela grande.
  return (
    <div className="max-w-[760px]">
      <SettingsPane>
        <Toggle
          label="Auto start when app launches"
          checked={draft.autoStart}
          onChange={(value) => onDraftChange((prev) => ({ ...prev, autoStart: value }))}
        />
        {(
          <ProLockedSetting feature="phone_remote" label={PHONE_RUN.label} description={PHONE_RUN.description} />
        )}

        <SectionLabel description="Effective access is trust mode + permission toggle.">Permissions</SectionLabel>
        {!draft.trusted ? (
          <SettingsCallout tone="amber">
            {t(
              "Untrusted scripts keep read-only behavior. Trusted scripts can invoke commands, use HTTP/WebSocket, and write script-scoped settings."
            )}
          </SettingsCallout>
        ) : null}

        {PERMISSIONS.map((permission) => (
          <Toggle
            key={permission.key}
            label={permission.label}
            description={permission.description}
            checked={draft.permissions[permission.key] === true}
            onChange={(value) => setPermission(permission.key, value)}
          />
        ))}

        <SettingsDisclosure
          open={showUnsafe}
          onToggle={() => onShowUnsafeChange(!showUnsafe)}
          label={showUnsafe ? t("Hide Unsafe Details") : t("Show Unsafe Details")}
        >
          <div className="scr-access">
            <div className="scr-access-title">{t("Unsafe capability details")}</div>
            <p className="scr-access-note">
              {t("Sandbox mode blocks direct global fetch/WebSocket/importScripts and constructor-chain escapes for untrusted scripts.")}
            </p>
            <dl className="scr-access-grid">
              {access.map(([label, state]) => (
                <div key={label} className="contents">
                  <dt>{label}</dt>
                  <dd data-tone={state.tone}>{state.label}</dd>
                </div>
              ))}
            </dl>
          </div>
        </SettingsDisclosure>
      </SettingsPane>
    </div>
  );
}
