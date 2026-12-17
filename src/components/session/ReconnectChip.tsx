import { RefreshCwOff, RotateCw } from "lucide-react";
import { useTr } from "../../i18n/text";
import type { ReconnectChoice } from "../../utils/autoReconnect";
import { ChipMenu, type ChipMenuOption } from "./ChipMenu";

/**
 * Reconexão automática de uma conta, num chip da linha da lista "Em jogo"
 * (Painel de Sessão): ↻ Ligada/Desligada, e o menu com Ligada, Desligada e
 * "Usar o padrão". Texto apagado = a conta segue o padrão
 * (`General.AutoReconnect`). O tooltip diz de onde vem o valor.
 *
 * Grátis nas duas builds desde 05/12/2026 (foi PRO de 14/11 a 05/12/2026).
 */

/** `null` volta ao padrão de todas as contas. */
type ReconnectValue = boolean | null;

function reconnectOptions(t: ReturnType<typeof useTr>, globalDefault: boolean, own: ReconnectValue | undefined): ChipMenuOption[] {
  return [
    { value: "on", label: t("On"), checked: own === true },
    { value: "off", label: t("Off"), checked: own === false },
    {
      value: "default",
      label: globalDefault ? t("Use the default (on)") : t("Use the default (off)"),
      checked: own === null,
      separated: true,
    },
  ];
}

function toValue(raw: string): ReconnectValue {
  return raw === "on" ? true : raw === "off" ? false : null;
}

export function ReconnectChip({
  name,
  choice,
  disabled = false,
  onChange,
  defaultGroup,
  compact = false,
}: {
  name: string;
  choice: ReconnectChoice;
  disabled?: boolean;
  onChange: (value: ReconnectValue) => void;
  /** O padrão desta conta vem dos padrões deste grupo (group defaults), não do global. */
  defaultGroup?: string;
  /**
   * Linha da Session › Simplificada (07/12/2026): só o ícone, e só quando a
   * conta foge do padrão. No padrão some.
   */
  compact?: boolean;
}) {
  const t = useTr();
  const { own, globalDefault, effective } = choice;
  if (compact && effective === globalDefault) return null;
  const reason =
    own === null && defaultGroup
      ? t("Following the defaults of group {{group}}.", { group: defaultGroup })
      : own === null
      ? globalDefault
        ? t("Following the default for all accounts (on).")
        : t("Following the default for all accounts (off).")
      : effective
        ? t("Reconnects if it drops (set for this account)")
        : t("Does not reconnect if it drops (set for this account)");
  // A dica diz o estado, também quando a linha estreita aperta o chip (index.css, `.sx-c-chips`).
  const title = `${effective ? t("Reconnect: on") : t("Reconnect: off")}. ${reason}`;
  const state =
    own === null
      ? effective
        ? t("on (default)")
        : t("off (default)")
      : effective
        ? t("on")
        : t("off");
  const Icon = effective || !compact ? RotateCw : RefreshCwOff;
  return (
    <ChipMenu
      ariaLabel={`${t("Auto-reconnect for {{name}}", { name })}: ${state}`}
      title={title}
      menuLabel={t("Auto-reconnect for {{name}}", { name })}
      options={reconnectOptions(t, globalDefault, own)}
      onSelect={(raw) => onChange(toValue(raw))}
      disabled={disabled}
      testId="reconnect-chip"
    >
      <Icon
        size={11}
        strokeWidth={1.75}
        aria-hidden="true"
        className={effective ? "text-emerald-400" : "theme-muted"}
      />
      {/* "On" sozinho não dizia de quê (revisão de design, 11/10/2026). Na
          linha compacta o texto vai no tooltip e no nome acessível. */}
      {compact ? null : (
        <span className={own === null ? "theme-muted" : undefined}>
          {effective ? t("Reconnect: on") : t("Reconnect: off")}
        </span>
      )}
    </ChipMenu>
  );
}

/** O mesmo menu para as contas marcadas (barra de lote). */
export function ReconnectBulkChip({
  count,
  globalDefault,
  disabled = false,
  onChange,
}: {
  count: number;
  globalDefault: boolean;
  disabled?: boolean;
  onChange: (value: ReconnectValue) => void;
}) {
  const t = useTr();
  const label =
    count === 1 ? t("Auto-reconnect for 1 selected") : t("Auto-reconnect for {{count}} selected", { count });
  return (
    <ChipMenu
      ariaLabel={label}
      title={label}
      menuLabel={label}
      options={reconnectOptions(t, globalDefault, undefined)}
      onSelect={(raw) => onChange(toValue(raw))}
      disabled={disabled}
    >
      <RotateCw size={11} strokeWidth={1.75} aria-hidden="true" />
      {t("Reconnect")}
    </ChipMenu>
  );
}
