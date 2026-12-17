// Aba "Session settings" da página Session (06/12/2026, lote de referência,
// frente A): o essencial da sessão num lugar só — reconectar, teto de memória,
// controle de CPU, gravações e desempenho — e o preview das minimizadas. Tudo
// continua também em Settings; os cartões aqui reusam os mesmos componentes.
import { useEffect } from "react";
import { ChevronRight, Clapperboard, Gauge, Keyboard, MemoryStick, Palette, ShieldCheck, SlidersHorizontal, Volume2 } from "lucide-react";
import { useTr } from "../../i18n/text";
import { useStore } from "../../store";
import { useSettings, type UseSettingsReturn } from "../../hooks/useSettings";
import { GROUP_DEFAULTS_KEY, reconnectDefaultFor } from "../../utils/groupDefaults";
import { reconnectChoice } from "../../utils/autoReconnect";
import { MEMORY_LIMIT_SETTING, memoryLimitChoice } from "../../utils/memoryLimit";
import { ProLabel } from "../../upgrade/ProLabel";
import { ClientGraphicsFields, ClientVolumeFields, FastFlagsFields } from "../settings/optimization/OptimizationProfiles";
import { Toggle } from "../ui/Toggle";
import { Button } from "../ui/Button";
import { MemoryDefaultSelect } from "./MemoryLimitControl";
import { CpuControlCard } from "./CpuControl";
import { QuickFps } from "../settings/optimization/QuickFps";
import { SessionCardHead } from "./SessionCardHead";
import { InfoTip } from "../afk-mode/AfkShell";

export function SessionSettingsTab({ isWindows }: { isWindows: boolean }) {
  const t = useTr();
  const store = useStore();
  const memoryTrim = isWindows && store.platformCapabilities?.supportsMemoryTrim === true;
  // Uma instância só para os cartões de volume, gráficos, FastFlags e FPS: as
  // mesmas chaves de Settings › Performance, lidas e gravadas pelo mesmo
  // caminho (o INI), sem cópia de estado aqui.
  const s = useSettings();
  useEffect(() => {
    void s.load();
  }, [s.load]);
  return (
    <aside aria-label={t("Session settings")} data-tour="session-summary" className="session-rail session-settings-tab">
      {/* Três pilhas fixas em vez de uma fileira de cartões esticados (dono,
          06/12/2026): manter no jogo, recursos e CPU. Cada cartão tem a altura
          do conteúdo; o CSS põe as pilhas em 1, 2 ou 3 colunas pela largura. */}
      <div className="session-settings-grid" data-testid="session-settings-grid">
        <div className="session-settings-stack" data-stack="keep">
          <KeepInGameCard isWindows={isWindows} />
          {/* Gravações: PRO. A grátis vê a linha travada com o selo, nunca escondida. */}
          {isWindows && (<RecordingsLockedCard />)}
        </div>
        <div className="session-settings-stack" data-stack="resources">
          {/* Teto de memória: grátis nas duas builds desde 05/12/2026. */}
          {isWindows && <AudioCard s={s} />}
          {memoryTrim && <MemoryLimitCard />}
          {isWindows && <PerformanceCard s={s} />}
        </div>
        {/* Gráficos e FastFlags (09/12/2026): o mesmo editor de Settings › Performance, perfil Normal. */}
        {isWindows && (
          <div className="session-settings-stack" data-stack="graphics">
            <GraphicsCard s={s} />
          </div>
        )}
        {/* Controle de CPU: o mesmo cartão que Settings mostra (frente B). */}
        {isWindows && (
          <div className="session-settings-stack" data-stack="cpu">
            <CpuControlCard />
          </div>
        )}
        {isWindows && (
          <div className="session-settings-stack" data-stack="flags">
            <FastFlagsCard s={s} />
          </div>
        )}
      </div>
    </aside>
  );
}

/**
 * Quem mantém as contas no jogo agora (Auto Rejoin, Modo AFK, reconexão) e o
 * padrão de reconexão de todas as contas (`General.AutoReconnect` — o único
 * interruptor dele; Settings › Keep in game só leva até aqui). Cada conta muda
 * o seu na lista "Em jogo" (SessionPanel).
 */
function KeepInGameCard({ isWindows }: { isWindows: boolean }) {
  const t = useTr();
  const store = useStore();
  const reconnectDefault = store.settings?.General?.AutoReconnect === "true";
  const bottingOn = store.bottingStatus?.active === true;
  const afkOn = store.afkStatus?.active === true;
  // Reconexão automática em andamento (commands/reconnect.rs).
  const reconnecting = (store.autoReconnect ?? []).filter(
    (entry) => entry.phase !== "gaveUp" && entry.phase !== "stopped"
  ).length;
  // Contas em jogo que a reconexão vigia (o padrão ou a escolha da própria
  // conta, a regra do chip da linha): elas também ficam no jogo.
  const watching = store.accounts.filter(
    (a) =>
      store.launchedByProgram.has(a.UserID) &&
      reconnectChoice(
        a.Fields,
        reconnectDefaultFor(store.settings?.General?.[GROUP_DEFAULTS_KEY], a.Group, reconnectDefault).value
      ).effective
  ).length;
  const rejoinCount = store.bottingStatus?.userIds.length ?? 0;
  const afkCount = store.afkStatus?.accounts.length ?? 0;
  const keepAliveText = bottingOn
    ? rejoinCount === 1
      ? t("Auto Rejoin is running for 1 account.")
      : t("Auto Rejoin is running for {{count}} accounts.", { count: rejoinCount })
    : afkOn
      ? afkCount === 1
        ? t("AFK Mode is on for 1 account.")
        : t("AFK Mode is on for {{count}} accounts.", { count: afkCount })
      : reconnecting === 1
        ? t("Auto-reconnect is bringing back 1 account.")
        : reconnecting > 1
          ? t("Auto-reconnect is bringing back {{count}} accounts.", { count: reconnecting })
          : watching === 1
            ? t("Auto-reconnect is watching 1 account.")
            : watching > 1
              ? t("Auto-reconnect is watching {{count}} accounts.", { count: watching })
              : t("Nothing is keeping accounts in game right now.");
  const keeping = bottingOn || afkOn || reconnecting > 0 || watching > 0;

  return (
    <section className="session-card">
      <SessionCardHead icon={ShieldCheck} title={t("Keep accounts in game")} active={keeping} />
      <p className="session-card-text">{keepAliveText}</p>
      {isWindows && (
        <div className="session-card-body -mx-2">
          {/* Grátis nas duas builds desde 05/12/2026 (foi PRO de 14/11 a 05/12). */}
          <InfoToggle
            checked={reconnectDefault}
            onChange={(v) => void store.updateSetting("General", "AutoReconnect", v ? "true" : "false")}
            label="Reconnect accounts that drop"
            info={t(
              "Reopens an account in the same game after a lost connection, a kick or a crash. Only windows MultiAlt opened, never ones opened from the website. Each account can change this in its row of the In game list."
            )}
          />
        </div>
      )}
      <div className="session-card-foot">
        <Button size="sm" onClick={() => store.setActivePage("afk")}>
          <Keyboard size={14} strokeWidth={1.8} aria-hidden="true" />
          {t("Open AFK Mode")}
        </Button>
      </div>
    </section>
  );
}

/**
 * O mesmo `Optimization.MemoryLimit` de Settings › Optimization, para todos os
 * clientes; cada conta muda o seu na lista "Em jogo" (SessionPanel).
 */
function MemoryLimitCard() {
  const t = useTr();
  const store = useStore();
  const memoryDefaultMb = memoryLimitChoice(
    undefined,
    store.settings?.[MEMORY_LIMIT_SETTING.section]?.[MEMORY_LIMIT_SETTING.key]
  ).defaultMb;

  return (
    <section className="session-card">
      <SessionCardHead
        icon={MemoryStick}
        title={t("Memory limit")}
        action={
          <InfoTip
            text={t(
              "A client over this limit: MultiAlt asks Windows to free its memory first. Only windows MultiAlt opened; each account can change it in the In game list."
            )}
          />
        }
      />
      <div className="session-card-body">
        <MemoryDefaultSelect
          valueMb={memoryDefaultMb}
          onChange={(mb) =>
            void store.updateSetting(MEMORY_LIMIT_SETTING.section, MEMORY_LIMIT_SETTING.key, String(mb))
          }
        />
      </div>
      <div className="session-card-body -mx-2">
        <InfoToggle
          checked={store.settings?.Optimization?.CloseOverMemoryLimit === "true"}
          onChange={(v) => void store.updateSetting("Optimization", "CloseOverMemoryLimit", v ? "true" : "false")}
          label="Close a client that stays over its limit"
          info={t(
            "If a client is still over its limit a minute after MultiAlt freed its memory, it is closed. Only that client, only windows MultiAlt opened. Off: MultiAlt only frees memory and never closes."
          )}
        />
      </div>
    </section>
  );
}

/** Gravações na grátis: a função aparece, travada com o selo (`recordings`). */
function RecordingsLockedCard() {
  const t = useTr();
  return (
    <section className="session-card" data-testid="session-recordings-locked">
      <SessionCardHead
        icon={Clapperboard}
        title={<ProLabel code="recordings">{t("Recordings")}</ProLabel>}
        action={
          <InfoTip
            text={t("Plays a recorded sequence of clicks and keys to keep accounts busy, after AFK Mode or a reconnect.")}
          />
        }
      />
    </section>
  );
}

/** O FPS do perfil normal num clique; o resto fica em Settings › Optimization. */
function PerformanceCard({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const store = useStore();
  return (
    <section className="session-card" data-testid="session-performance">
      <SessionCardHead icon={Gauge} title={t("Performance")} />
      <div className="session-card-body">
        {/* Empilhado: os botões embaixo do texto, nunca na mesma linha (lado a
            lado, a descrição virava uma palavra por linha — dono, 06/12/2026). */}
        <QuickFps s={s} profile="Normal" stacked infoTip />
      </div>
      <div className="session-card-body -mx-2">
        {/* PRO (`background_windows`): na grátis, a linha aparece travada com o selo. */}
        {(
          <LockedRow
            testId="session-free-memory-locked"
            label="Free memory from the windows you're not using"
            info="When you leave a Roblox window, it gives back to Windows the memory it isn't using. Every window keeps running normally. Only windows opened by MultiAlt; a new one gets 35 s to load first."
          />
        )}
      </div>
      <div className="session-card-foot">
        <button
          type="button"
          className="session-card-action session-card-action-accent session-card-link"
          onClick={() => store.openSettingsSection("performance")}
        >
          {t("More in Settings")}
          <ChevronRight size={14} strokeWidth={1.8} aria-hidden="true" />
        </button>
      </div>
    </section>
  );
}

/**
 * Volume ao abrir (grátis) e o mudo das janelas de fundo (PRO, só com a feature
 * `live-audio` no binário). Mesmas chaves de Settings › Performance.
 */
function AudioCard({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  return (
    <section className="session-card" data-testid="session-audio">
      <SessionCardHead icon={Volume2} title={t("Audio")} />
      <div className="session-card-body">
        <ClientVolumeFields s={s} profile="Normal" compact />
      </div>
      {/* A build grátis não tem `live-audio` (só o PRO): a linha trava e aparece mesmo assim;
          a PRO só mostra o mudo quando o binário o tem. */}
      {(
        <div className="session-card-body -mx-2">
          {(
            <LockedRow
              testId="session-mute-locked"
              label="Mute the Roblox windows you're not using"
              info="Only the window you're playing makes sound. Only windows opened by MultiAlt; turning this off unmutes them."
            />
          )}
        </div>
      )}
    </section>
  );
}

/**
 * Nível gráfico e FastFlags do perfil Normal: o mesmo editor de Settings ›
 * Performance. Valem no próximo launch feito pelo MultiAlt (o Roblox aberto
 * pelo site, ou fechado depois, regrava o arquivo de gráficos).
 */
function GraphicsCard({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  return (
    <section className="session-card" data-testid="session-graphics">
      <SessionCardHead icon={Palette} title={t("Graphics")} />
      <p className="session-card-text">{t("Applies on the next launch through MultiAlt")}</p>
      <p className="session-card-text">{t("Accounts with their own settings keep them")}</p>
      <div className="session-card-body">
        <ClientGraphicsFields s={s} profile="Normal" compact />
      </div>
    </section>
  );
}

/** O editor de FastFlags de Settings (o mesmo componente), num cartão largo que fecha a aba. */
function FastFlagsCard({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const hasCustomFile = s.get("General", "CustomClientSettings").trim() !== "";
  return (
    <section className="session-card" data-testid="session-fastflags">
      <SessionCardHead icon={SlidersHorizontal} title={t("Graphics (FastFlags)")} />
      <div className="session-card-body">
        <FastFlagsFields s={s} profile="Normal" hasCustomFile={hasCustomFile} compact />
      </div>
    </section>
  );
}

/** Opção só do PRO na grátis: a linha aparece travada, com o selo (nunca escondida). */
function LockedRow({ testId, label, info }: { testId: string; label: string; info: string }) {
  const t = useTr();
  return (
    <div className="session-toggle-row px-2 py-1.5" data-testid={testId}>
      <div className="min-w-0 flex-1 text-[13px]">
        <ProLabel code="background_windows">{t(label)}</ProLabel>
      </div>
      <span className="session-toggle-info">
        <InfoTip text={t(info)} />
      </span>
    </div>
  );
}

/**
 * Interruptor com a explicação atrás do (i) (dono, 07/12/2026: a aba tinha
 * texto demais). O (i) fica fora da linha do interruptor: botão dentro de um
 * `role="switch"` seria controle dentro de controle, e o clique nele virava o
 * valor.
 */
function InfoToggle({
  checked,
  onChange,
  label,
  info,
}: {
  checked: boolean;
  onChange: (value: boolean) => void;
  label: string;
  info: string;
}) {
  return (
    <div className="session-toggle-row">
      <div className="min-w-0 flex-1">
        <Toggle checked={checked} onChange={onChange} label={label} />
      </div>
      <span className="session-toggle-info">
        <InfoTip text={info} />
      </span>
    </div>
  );
}
