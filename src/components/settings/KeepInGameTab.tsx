import { useTr } from "../../i18n/text";
import { NumberField } from "../ui/NumberField";
import { WarningBadge } from "../ui/WarningBadge";
import { Toggle } from "../ui/Toggle";
import { TextField } from "../ui/TextField";
import { useStore } from "../../store";
import { type UseSettingsReturn } from "../../hooks/useSettings";
import { ElsewhereLink, isWindowsUserAgent } from "./settingsParts";
import { SettingsPane } from "./settingsLayout";
import { SettingsGroup } from "./SettingsGroup";

/** O padrão de `General.ReconnectDelays` (default_keys.json, `RECONNECT_BACKOFF_SECS`). */
const RECONNECT_DELAYS_DEFAULT = "10, 30, 60, 120, 300, 600, 900";

/**
 * Settings › Keep in game: o que mantém as contas no jogo sem o usuário olhar.
 *
 * Duas opções têm casa em outra página e aqui só há o caminho até lá:
 * - o padrão da reconexão (`General.AutoReconnect`) muda na página Session, ao
 *   lado das contas em jogo, onde cada conta também tem o seu;
 * - quem entra no Auto Rejoin, onde e de quanto em quanto tempo é a aba Auto
 *   Rejoin da página AFK Mode. O interruptor `BottingEnabled` fica aqui: ele
 *   só põe o Auto Rejoin na barra de ações da lista e separa os perfis de
 *   otimização, nada que a página AFK Mode mostre.
 *
 * A reconexão automática e o reinício do cliente que vaza memória são grátis
 * nas duas builds desde 05/12/2026 (foram PRO de 14/11 a 05/12/2026).
 */
export function KeepInGameTab({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const store = useStore();
  const isWindows = isWindowsUserAgent();
  const reconnectDefault = s.getBool("General", "AutoReconnect");

  return (
    <SettingsPane>
      <SettingsGroup id="keep-auto-rejoin" title={t("Rejoining")}>
      {/* Põe o Auto Rejoin na barra de ações da lista; o resto mora no Modo AFK. */}
      <Toggle
        label={
          <>
            {t("Auto Rejoin")}
            <WarningBadge>advanced</WarningBadge>
          </>
        }
        description="Turns on the tools that keep the chosen alts rejoining by themselves"
        checked={s.getBool("General", "BottingEnabled")}
        onChange={(on) => s.setBool("General", "BottingEnabled", on)}
      />
      <ElsewhereLink
        title={t("Auto Rejoin options")}
        description={t("Who rejoins, in which place and how often is set on the AFK Mode page.")}
        action={t("Open AFK Mode")}
        onNavigate={() => store.setActivePage("afk")}
      />
      </SettingsGroup>

      {/* commands/reconnect.rs: padrão de todas as contas; o campo
          `AutoReconnect` da conta (lista "Em jogo" da página Session) vence. */}
      {isWindows && (
        <SettingsGroup id="keep-reconnect" title={t("Reconnect")}>
          <ElsewhereLink
            title={t("Reconnect accounts that drop")}
            description={
              reconnectDefault
                ? t("On for every account that doesn't set its own. It's changed next to the accounts in game.")
                : t("Off for every account that doesn't set its own. It's changed next to the accounts in game.")
            }
            action={t("Change it on the Session page")}
            onNavigate={() => store.setActivePage("session")}
          />
          {/* commands/reconnect.rs `reconnect_target`: ligado (padrão) volta ao servidor
              onde a conta estava; desligado entra sempre pelo jogo (sem Job ID). */}
          <Toggle
            checked={s.get("General", "ReconnectSameServer", "true") !== "false"}
            onChange={(v) => s.setBool("General", "ReconnectSameServer", v)}
            label="Reconnect to the same server"
            description="On: a dropped account goes back to the exact server it was in. Some games move you to another server or place right after you join, and Roblox refuses to let you back into that exact server (a 'you don't have permission' error). MultiAlt already rejoins the game instead when it sees that happen. Turn this off to always rejoin the game and let Roblox pick the server."
          />
          {/* commands/reconnect.rs `parse_reconnect_delays` (dono, 28/11/2026): a
              lista de esperas entre tentativas; a última se repete, mínimo 5 s. */}
          <TextField
            value={s.get("General", "ReconnectDelays", RECONNECT_DELAYS_DEFAULT)}
            onChange={(v) => s.set("General", "ReconnectDelays", v)}
            label="Wait before each reconnect try"
            description="Seconds before each try, in order. The last one repeats until the account is back. You can also write 30s, 2m or 1h. Minimum 5 seconds. When Roblox refuses entry or the server is full, MultiAlt still waits longer."
            placeholder={RECONNECT_DELAYS_DEFAULT}
            pattern={/[^0-9smhinSMHIN,; ]/g}
          />
          {/* commands/reconnect.rs `PresenceWatch` (dono, 28/11/2026): a presença do
              Roblox como rede de segurança do que o log não contar. */}
          <Toggle
            checked={s.get("General", "ReconnectPresenceCheck", "true") !== "false"}
            onChange={(v) => s.setBool("General", "ReconnectPresenceCheck", v)}
            label="Double-check with Roblox that accounts are still in the game"
            description="A safety net for clients whose Roblox log cannot be read. Every few minutes MultiAlt asks Roblox about that account alone, with its own sign-in. After three answers in a row saying it is not in a game, the account is reconnected."
          />
          {/* commands/memory_growth.rs (ideia 56): desligado por padrão. Só
              contas com a reconexão ligada (é ela que traz de volta), uma de
              cada vez, nunca a janela em uso nem o cliente do site. */}
          <Toggle
            checked={s.getBool("General", "MemoryGrowthRestart")}
            onChange={(v) => s.setBool("General", "MemoryGrowthRestart", v)}
            label="Restart a client whose memory keeps growing"
            description="When a client's memory grows several times over since it joined the game (a memory leak), MultiAlt closes it and auto-reconnect brings it back to the same server. One client at a time, never the window you're using, only accounts with auto-reconnect on and windows MultiAlt opened."
          />
          {s.getBool("General", "MemoryGrowthRestart") && (
            <NumberField
              value={s.getNumber("General", "MemoryGrowthTimes", 3)}
              onChange={(v) => s.setNumber("General", "MemoryGrowthTimes", Math.round(v))}
              label="Restart when memory reaches"
              description="Times the memory it used after 2 minutes in the game, for a whole minute."
              min={2}
              max={10}
              suffix="times"
            />
          )}
        </SettingsGroup>
      )}

      {/* commands/drop_toast.rs (ideia 43): balão do ícone da bandeja, que o
          Windows mostra como notificação. Nada sai do PC. Desligado por padrão. */}
      {isWindows && (
        <SettingsGroup id="keep-notifications" title={t("Notifications")}>
          <Toggle
            checked={s.getBool("General", "DropNotification")}
            onChange={(v) => s.setBool("General", "DropNotification", v)}
            label="Show a Windows notification when an account drops"
            description="A Windows notification with the account and the reason, as soon as MultiAlt sees the drop. Nothing leaves your PC. Windows' Do not disturb hides it."
          />
        </SettingsGroup>
      )}

      {/* commands/keep_awake.rs: SetThreadExecutionState só com o sistema
          exigido — a tela continua apagando. */}
      {isWindows && (
        <SettingsGroup id="keep-pc" title={t("This PC")}>
          <Toggle
            checked={s.get("General", "KeepPcAwake", "true") !== "false"}
            onChange={(v) => s.setBool("General", "KeepPcAwake", v)}
            label="Keep the PC awake while accounts are kept in game"
            description="Windows won't go to sleep while AFK Mode, Auto Rejoin or auto-reconnect is running. The screen can still turn off."
          />
      {/* commands/shake_stop.rs: com o ciclo do AFK ou uma gravação levando o
          cursor, o Parar fica fora de alcance. Lê só a posição do cursor, e só
          enquanto algo está rodando. Desligado por padrão (escolha do dono). */}
          <Toggle
            checked={s.getBool("Afk", "ShakeToStop")}
            onChange={(v) => s.setBool("Afk", "ShakeToStop", v)}
            label="Stop AFK and recordings when I shake the mouse"
            description="Shake the mouse hard left and right to stop when the app is moving it. Only the mouse position is read."
          />
        </SettingsGroup>
      )}
    </SettingsPane>
  );
}