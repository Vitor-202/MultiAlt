import { type UseSettingsReturn } from "../../hooks/useSettings";
import { useTr } from "../../i18n/text";
import { Divider } from "../ui/Divider";
import { NumberField } from "../ui/NumberField";
import { SectionLabel } from "../ui/SectionLabel";
import { Select } from "../ui/Select";
import { Toggle } from "../ui/Toggle";
import { WarningBadge } from "../ui/WarningBadge";
import { BootstrapperBuildSetting } from "./launch/BootstrapperBuildSetting";
import { MultiRobloxPromptToggle } from "./launch/MultiRobloxPromptToggle";
import { isWindowsUserAgent } from "./settingsParts";
import { ProLockedSetting } from "../../upgrade/ProLockedSetting";
import { SettingRow, SettingsCallout, SettingsPane } from "./settingsLayout";

/** Espelha `MIN_JOIN_GAP_SECS` em `commands/launch.rs` (piso técnico, item 14). */
const MIN_JOIN_DELAY_SECONDS = 1;
/** Abaixo disto a tela avisa (mais captchas), sem nunca recusar o valor. */
const JOIN_DELAY_WARN_BELOW = 6;
/** O teto do campo "Account Join Delay" (o "top" do aleatório vai até 120). */
const MAX_JOIN_DELAY_SECONDS = 60;

/** Valores de `General.WrongAccountQueue` (`WrongAccountQueue::from_setting`). */
const WRONG_ACCOUNT_QUEUE_OPTIONS = [
  { value: "ask", label: "Ask me" },
  { value: "continue", label: "Keep launching" },
  { value: "stop", label: "Stop the queue" },
];

/** Interruptor simples de `General.<key>`: rótulo, dica e o padrão quando a chave falta. */
interface GeneralSwitch {
  key: string;
  label: string;
  description: string;
  /** Ausente = ligado (só o texto "true" liga quando `onWhenMissing` é falso). */
  onWhenMissing: boolean;
}

/** O fim de "Before each launch", na ordem da tela. */
const BEFORE_LAUNCH_SWITCHES: GeneralSwitch[] = [
  {
    key: "WarnOnOnlineJoin",
    label: "Warn before joining with online accounts",
    description: "Asks first when a selected account is already online or in a game",
    onWhenMissing: true,
  },
  {
    key: "AutoCloseLastProcess",
    label: "Close the previous client on its own",
    description: "Launching an account again closes the client it already had open",
    onWhenMissing: false,
  },
  {
    key: "ShuffleJobId",
    label: "Random Job ID",
    description:
      "Picks a random server when you have not chosen one. A typed Job ID or following a player wins over it.",
    onWhenMissing: false,
  },
];

/**
 * Settings › Launch: como as contas abrem. Saiu de General (Multi Roblox,
 * espaçamento, checagens) e de Misc (Shuffle Job ID e os dois "Auto Close")
 * em 11/10/2026 — ver docs/features/settings.md.
 */
export function LaunchTab({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const serialLaunch = s.getBool("General", "AsyncJoin");
  const isWindows = isWindowsUserAgent();
  const multiRoblox = s.getBool("General", "EnableMultiRbx");
  const joinDelay = s.getNumber("General", "AccountJoinDelay", 8);
  const joinDelayRandom = s.getBool("General", "AccountJoinDelayRandom");
  const joinDelayMax = s.getNumber("General", "AccountJoinDelayMax", 0);
  const isOn = (item: GeneralSwitch) =>
    item.onWhenMissing ? s.get("General", item.key, "true") === "true" : s.getBool("General", item.key);

  return (
    <SettingsPane>
      <SectionLabel>Several accounts at once</SectionLabel>
      <Toggle
        checked={multiRoblox}
        onChange={(on) => s.setBool("General", "EnableMultiRbx", on)}
        label={<>Multi Roblox<WarningBadge>your own risk</WarningBadge></>}
        description="Keeps several accounts open at once, wherever you open them: the app, an account's browser or the Roblox website. Works while MultiAlt is open."
      />
      {/* Ideia 3 (platform/windows/core.rs, `apply_singleton_reservation`):
          experimental e desligado; o método atual continua o padrão. */}
      {isWindows && (
        <Toggle
          checked={s.getBool("General", "ReserveSingletonEvent")}
          onChange={(v) => s.setBool("General", "ReserveSingletonEvent", v)}
          disabled={!s.getBool("General", "EnableMultiRbx")}
          label={<>Experimental: keep clients open across teleports<WarningBadge>your own risk</WarningBadge></>}
          description="Reserves the name Roblox uses to allow only one window, so a teleport can't close another account. Needs Multi Roblox. Not tested with every game yet: turn it off if a window stops opening."
        />
      )}
      {isWindows && <MultiRobloxPromptToggle s={s} />}
      {/* Opt-in e desligado por padrão (CLAUDE.md): é o único caminho que fecha
          clientes de outras contas. */}
      <Toggle
        checked={s.getBool("General", "AutoCloseRobloxForMultiRbx")}
        onChange={(on) => s.setBool("General", "AutoCloseRobloxForMultiRbx", on)}
        label="Close Roblox when Multi Roblox needs it"
        description="When Multi Roblox cannot turn on, the open Roblox windows are closed and the launch goes on"
      />

      <Divider />
      <SectionLabel>Time between accounts</SectionLabel>
      {/* A chave continua `AsyncJoin`, mas ela SERIALIZA a fila (launch.rs
          espera o sinal `next_account`, com teto de 120 s). O rotulo antigo,
          "Async Launching", prometia o contrario do que o codigo faz. Nada na
          tela manda o sinal: na pratica sao 2 minutos entre contas — e e isso
          que a descricao diz, para nao parecer o "Start the next account..." */}
      <Toggle
        checked={serialLaunch}
        onChange={(on) => s.setBool("General", "AsyncJoin", on)}
        label="Launch one account at a time"
        description="Leaves 2 minutes between accounts, so each one has time to load. The slowest option. Off: accounts start spaced by the delay below."
      />
      <NumberField
        value={joinDelay}
        onChange={(seconds) => s.setNumber("General", "AccountJoinDelay", seconds)}
        label="Delay between accounts"
        description={
          serialLaunch
            ? "Not used while “Launch one account at a time” is on. It applies again when you turn that off."
            : "Time between two accounts. Below 6 seconds, Roblox may show more captchas or refuse logins."
        }
        disabled={serialLaunch}
        min={MIN_JOIN_DELAY_SECONDS}
        max={MAX_JOIN_DELAY_SECONDS}
        step={1}
        suffix="sec"
      />
      {/* Item 14 (dono, 06/12): só avisa; o valor salvo vale do jeito que está. */}
      {!serialLaunch && joinDelay < JOIN_DELAY_WARN_BELOW && (
        <SettingsCallout>
          {t("Under 6 seconds between accounts: expect more captchas or refused logins. The launch still goes on.")}
        </SettingsCallout>
      )}
      {/* Opção Random (docs/features/random-timing.md): o campo de cima vira o
          mínimo, e cada espera entre duas contas sorteia um tempo até este teto. */}
      <Toggle
        checked={joinDelayRandom}
        onChange={(v) => {
          s.setBool("General", "AccountJoinDelayRandom", v);
          // Ligar já deixa um teto acima do mínimo, para a faixa existir.
          if (v && joinDelayMax <= joinDelay) {
            s.setNumber("General", "AccountJoinDelayMax", Math.min(60, Math.max(MIN_JOIN_DELAY_SECONDS, joinDelay) * 2));
          }
        }}
        disabled={serialLaunch}
        label="Random delay between accounts"
        description="Each wait between two accounts is a new time between Delay between accounts and the top below."
      />
      {joinDelayRandom && !serialLaunch && (
        <NumberField
          value={joinDelayMax}
          onChange={(v) => s.setNumber("General", "AccountJoinDelayMax", v)}
          label="Delay between accounts: top"
          description="The longest wait. At or below the delay above, the wait stays fixed."
          min={MIN_JOIN_DELAY_SECONDS}
          max={120}
          step={1}
          suffix="sec"
        />
      )}
      {/* launch.rs (`wait_for_game_join`): segue quando o log do Roblox diz que
          a conta entrou; sem log achado, vale o delay acima. Só no Windows,
          onde o log é lido (client_health.rs). */}
      {isWindows && (
        <Toggle
          checked={s.get("General", "WaitForGameJoin", "true") !== "false"}
          onChange={(v) => s.setBool("General", "WaitForGameJoin", v)}
          label="Start the next account once the previous one is in the game"
          description={
            serialLaunch
              ? "Not used while “Launch one account at a time” is on. It applies again when you turn that off."
              : "Doesn't wait out the whole delay above once the account is in the game: at most 20 seconds (or the delay, if longer)."
          }
          disabled={serialLaunch}
        />
      )}
      {/* Esperar o PC assentar (PRO, commands/launch_settle.rs; onda 3 do lote
          RAM+): espera mole com teto, nunca recusa o launch. Desligado por
          padrão. A grátis mostra a opção travada, com o selo. */}
      {isWindows && false}
      {isWindows && true && (
        <ProLockedSetting
          feature="launch_settle"
          testId="pro-locked-setting-launch-settle"
          label="Wait for the PC to settle before the next account"
          description="After each account opens, the queue waits until the PC's CPU and memory drop under the limits below. Past the time limit it launches anyway and says so in the launch log. Stop queue ends the wait."
        />
      )}
      {/* Conta errada na fila (client_health.rs, `WrongAccountQueue` em
          launch.rs): pedido do dono em 31/10/2026 — a fila parava sozinha. */}
      {isWindows && (
        <SettingRow
          label={t("When an account opens as a different Roblox account")}
          description={t("What happens to the accounts still waiting in the queue. The client that opened stays open.")}
          control={
            <Select
              ariaLabel="When an account opens as a different Roblox account"
              value={s.get("General", "WrongAccountQueue", "ask")}
              options={WRONG_ACCOUNT_QUEUE_OPTIONS}
              onChange={(value) => s.set("General", "WrongAccountQueue", value)}
              className="set-select"
            />
          }
        />
      )}

      <Divider />
      <SectionLabel>When a launch fails</SectionLabel>
      {/* commands/launch_retry.rs (decisão D4): só as tentativas automáticas da
          fila e do Auto Rejoin; a reconexão (PRO) continua sem limite. */}
      <NumberField
        value={s.getNumber("General", "LaunchRetryLimit", 0)}
        onChange={(v) => s.setNumber("General", "LaunchRetryLimit", v)}
        label="Automatic retries before giving up"
        description="How many times the launch queue and Auto Rejoin try an account again on their own before giving up on it. 0 = no limit. Reconnecting accounts that drop always keeps trying."
        min={0}
        max={50}
      />

      <Divider />
      <SectionLabel>Before each launch</SectionLabel>
      {/* Ideia 63 (commands/isolation.rs): o captcha com o nome de outra conta.
          Só mexe no appStorage.json do Roblox sem nenhum cliente aberto. */}
      {isWindows && (
        <Toggle
          checked={s.get("General", "ClearRobloxSignInBeforeLaunch", "true") !== "false"}
          onChange={(v) => s.setBool("General", "ClearRobloxSignInBeforeLaunch", v)}
          label="Clear the last Roblox sign-in before launching"
          description="Removes the last signed-in account from Roblox's own files, so the next sign-in doesn't show another account's name. Only when no Roblox window is open; the rest of Roblox's settings stay."
        />
      )}
      <Toggle
        checked={s.get("General", "CheckModerationBeforeLaunch", "true") === "true"}
        onChange={(v) => s.setBool("General", "CheckModerationBeforeLaunch", v)}
        label="Check Bans Before Launch"
        description="Ask Roblox if an account is banned right before opening it, and skip it if so"
      />
      {BEFORE_LAUNCH_SWITCHES.map((item) => (
        <Toggle
          key={item.key}
          checked={isOn(item)}
          onChange={(on) => s.setBool("General", item.key, on)}
          label={item.label}
          description={item.description}
        />
      ))}

      {/* `General.RobloxBuildSource`, ver BootstrapperBuildSetting (nas duas builds). */}
      {isWindows && (
        <>
          <Divider />
          <SectionLabel>Roblox build</SectionLabel>
          <BootstrapperBuildSetting s={s} />
        </>
      )}
    </SettingsPane>
  );
}
