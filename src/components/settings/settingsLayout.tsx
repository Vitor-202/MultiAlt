import type { ReactNode } from "react";
import { ChevronRight, Info, OctagonAlert, TriangleAlert } from "lucide-react";
import { FieldLayoutContext } from "../ui/fieldLayout";
import type { ProFeatureCode } from "../../upgrade/catalog";
import { ProLabel } from "../../upgrade/ProLabel";

/**
 * O desenho da página Settings (redesign 12/11/2026), igual em todas as seções.
 *
 * Uma seção é uma lista plana, sem caixa em volta (nada de painel dentro de
 * painel): título da seção (`SectionLabel`, h3 em caixa alta), linhas com o
 * texto à esquerda e o controle numa coluna à direita, um fio entre as linhas
 * e um fio mais forte entre seções (`Divider`). Toggle, NumberField, TextField
 * e TextAreaField se desenham assim sozinhos dentro de um `SettingsPane`; o que
 * não é um desses usa `SettingRow`.
 *
 * Tudo aqui é desenho: nada grava setting. Os textos chegam já traduzidos
 * (`t` no chamador, para o extrator achar a chave).
 */

/** Raiz de cada seção: liga o desenho de linha nos controles de dentro. */
export function SettingsPane({ children }: { children: ReactNode }) {
  return (
    <FieldLayoutContext.Provider value="settings">
      <div className="set-pane">{children}</div>
    </FieldLayoutContext.Provider>
  );
}

/**
 * Uma linha de configuração que não é interruptor nem número: lista de escolha,
 * botão de ação, estado. `below` ocupa a largura toda embaixo (resultado de uma
 * checagem, lista de itens).
 */
export function SettingRow({
  label,
  description,
  control,
  below,
  disabled = false,
  testId,
  proFeature,
}: {
  label: ReactNode;
  description?: ReactNode;
  control?: ReactNode;
  below?: ReactNode;
  disabled?: boolean;
  testId?: string;
  /** Opção exclusiva do PRO: o selo vai ao lado do rótulo. */
  proFeature?: ProFeatureCode;
}) {
  return (
    <div className="set-row" data-disabled={disabled || undefined} data-testid={testId}>
      <div className="set-row-text">
        <div className="set-row-label">{proFeature ? <ProLabel code={proFeature}>{label}</ProLabel> : label}</div>
        {description ? <div className="set-row-hint">{description}</div> : null}
      </div>
      {control ? <div className="set-row-control">{control}</div> : null}
      {below ? <div className="set-row-below">{below}</div> : null}
    </div>
  );
}

const CALLOUT_ICON = { amber: TriangleAlert, info: Info, danger: OctagonAlert } as const;

/**
 * Aviso dentro de uma seção. `amber` para risco (ban, cookie exposto, serviço
 * pago), `info` para explicar como algo funciona, `danger` para o que apaga.
 * Fundo e borda no tom; o texto fica na cor de leitura, nunca no cinza.
 */
export function SettingsCallout({
  tone = "amber",
  children,
}: {
  tone?: keyof typeof CALLOUT_ICON;
  children: ReactNode;
}) {
  const Icon = CALLOUT_ICON[tone];
  return (
    <div role="note" className={`set-callout set-callout-${tone}`}>
      <Icon size={15} strokeWidth={2} aria-hidden="true" className="set-callout-icon" />
      <div className="set-callout-body">{children}</div>
    </div>
  );
}

/** Saída de uma checagem (caminhos, chaves do registro, diagnóstico): o poço de dados. */
export function SettingsOutput({ children, mono = false }: { children: ReactNode; mono?: boolean }) {
  return <div className={mono ? "set-output set-output-mono" : "set-output"}>{children}</div>;
}

/** Grupo de opções exclusivas (o modo de isolamento): uma opção por linha, com a frase dela. */
export function SettingsChoices({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div role="radiogroup" aria-label={label} className="set-choices">
      {children}
    </div>
  );
}

export function SettingsChoice({
  checked,
  onSelect,
  title,
  description,
}: {
  checked: boolean;
  onSelect: () => void;
  title: string;
  description?: string;
}) {
  return (
    <button type="button" role="radio" aria-checked={checked} onClick={onSelect} className="set-choice">
      <span aria-hidden="true" className="set-radio" />
      <span className="min-w-0">
        <span className="set-choice-title">{title}</span>
        {description ? <span className="set-choice-hint">{description}</span> : null}
      </span>
    </button>
  );
}

/**
 * Zona de perigo: o que pode quebrar o Roblox ou parar de funcionar com uma
 * atualização. Título em vermelho e as linhas dentro de uma borda vermelha —
 * a única caixa da página, para se destacar do resto.
 */
export function SettingsDangerZone({
  title,
  aside,
  children,
}: {
  title: string;
  aside?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="set-danger" aria-label={title}>
      <h3 className="set-heading set-heading-danger">
        <span className="set-heading-text">{title}</span>
        {aside ? <span className="set-heading-aside">{aside}</span> : null}
      </h3>
      <div className="set-danger-box">{children}</div>
    </section>
  );
}

/** Abre e fecha um grupo de opções raras ("Advanced", o JSON à mão). */
export function SettingsDisclosure({
  open,
  onToggle,
  label,
  children,
}: {
  open: boolean;
  onToggle: () => void;
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="set-disclosure">
      <button type="button" aria-expanded={open} onClick={onToggle} className="set-disclosure-button">
        <ChevronRight size={15} strokeWidth={2} aria-hidden="true" className="set-disclosure-chevron" />
        {label}
      </button>
      {open ? <div className="set-disclosure-body">{children}</div> : null}
    </div>
  );
}

/**
 * Selo pequeno ao lado de um título ou rótulo ("Applies on next launch",
 * "Lower = lighter"). `inline`: dentro do texto de um rótulo, com respiro.
 */
export function SettingsChip({
  tone = "neutral",
  inline = false,
  children,
}: {
  tone?: "neutral" | "ok" | "accent" | "danger";
  inline?: boolean;
  children: ReactNode;
}) {
  return <span className={`ui-chip set-chip-${tone}${inline ? " ms-2 align-middle" : ""}`}>{children}</span>;
}

/** Link para fora (créditos, documentação): abre no navegador. */
export function SettingsLink({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" className="set-link">
      {children}
    </a>
  );
}

/** Botão com cara de link, para uma ação pequena dentro de uma dica. */
export function SettingsLinkButton({
  onClick,
  disabled = false,
  children,
}: {
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <button type="button" onClick={onClick} disabled={disabled} className="set-link">
      {children}
    </button>
  );
}

/** Rótulo de estado de um serviço: o ponto e a frase ("Running on port 7963"). */
export function StatusLabel({ on, children }: { on: boolean; children: ReactNode }) {
  return (
    <span className="set-status">
      <StatusDot on={on} />
      {children}
    </span>
  );
}

/** Resultado de uma ação na cor do desfecho (chave válida, erro). */
export function ResultText({ ok, children }: { ok: boolean; children: ReactNode }) {
  return (
    <span role="status" className={ok ? "text-[var(--status-ingame-ink)]" : "text-[var(--status-invalid-ink)]"}>
      {children}
    </span>
  );
}

/** Ponto de estado de um serviço (servidor rodando, gerador parado). */
export function StatusDot({ on }: { on: boolean }) {
  return (
    <span
      aria-hidden="true"
      className="ui-dot"
      style={{ ["--dot" as string]: on ? "var(--status-ingame)" : "var(--status-idle)" }}
    />
  );
}

/** Parágrafo de apoio dentro de uma seção (créditos, notas que não são aviso). */
export function SettingsNote({ children }: { children: ReactNode }) {
  return <div className="set-note">{children}</div>;
}

export { SettingsGroup } from "./SettingsGroup";
