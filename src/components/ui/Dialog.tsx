import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { X } from "lucide-react";
import { useTr } from "../../i18n/text";
import { useBackdropClose } from "../../hooks/useBackdropClose";
import { ProLabel } from "../../upgrade/ProLabel";
import type { ProFeatureCode } from "../../upgrade/catalog";
import { Button } from "./Button";
import { ModalPortal } from "./ModalPortal";

/**
 * Moldura comum de todo diálogo do app: fundo escurecido na camada compartilhada
 * (`modal-layer`), painel com cabeçalho, faixa opcional, corpo e rodapé. O
 * desenho mora nas classes `dlg-*` do index.css.
 *
 * O Escape não é tratado aqui: cada diálogo fecha pelo próprio `useModalClose`.
 *
 * Monta no `<body>` (`ModalPortal`): dentro da página, um ancestral com
 * `transform`/`filter` vira o contenedor do `position: fixed` e o diálogo abria
 * cortado (Easy setup, 3.2.0). O painel limita a altura (`--modal-max-h`) e o
 * corpo (`dlg-body`) rola por dentro.
 */
export type DialogSize = "sm" | "md" | "lg" | "xl" | "2xl";

type DialogLayer = "dialog" | "raised" | "prompt";

export interface DialogProps {
  /** Já traduzido por quem chama. Sem título, não há cabeçalho (nem o X). */
  title?: ReactNode;
  icon?: ReactNode;
  subtitle?: ReactNode;
  /** Botões do cabeçalho, antes do X. */
  headerActions?: ReactNode;
  /** Faixa entre o cabeçalho e o corpo (abas, filtros). */
  toolbar?: ReactNode;
  /** Ações à direita do rodapé (a principal por último). */
  footer?: ReactNode;
  /** Lado esquerdo do rodapé. */
  footerStart?: ReactNode;
  children?: ReactNode;
  /** Sem ele o diálogo não pode ser dispensado (nem pelo fundo, nem pelo X). */
  onClose?: () => void;
  /** Toca a animação de saída. */
  closing?: boolean;
  size?: DialogSize;
  maxHeight?: 440 | 600 | 640;
  layer?: DialogLayer;
  role?: "dialog" | "alertdialog";
  /** Nome do diálogo quando não há título. */
  ariaLabel?: string;
  describedBy?: string;
  titleTone?: "ok";
  bodyClassName?: string;
  className?: string;
  testId?: string;
  /** Mantém o Tab dentro do painel e devolve o foco a quem abriu. */
  trapFocus?: boolean;
}

// Escritas por inteiro para o Tailwind gerar as classes.
const LAYER_CLASS: Record<DialogLayer, string> = {
  dialog: "z-50",
  raised: "z-[80]",
  prompt: "z-[100]",
};

const HEIGHT_CAP_CLASS: Record<440 | 600 | 640, string> = {
  440: "max-h-[min(440px,var(--modal-max-h))]",
  600: "max-h-[min(600px,var(--modal-max-h))]",
  640: "max-h-[min(640px,var(--modal-max-h))]",
};

const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

function focusablesIn(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE));
}

function joinClasses(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(" ");
}

export function Dialog({
  title,
  icon,
  subtitle,
  headerActions,
  toolbar,
  footer,
  footerStart,
  children,
  onClose,
  closing = false,
  size = "md",
  maxHeight,
  layer = "dialog",
  role = "dialog",
  ariaLabel,
  describedBy,
  titleTone,
  bodyClassName = "",
  className = "",
  testId,
  trapFocus = false,
}: DialogProps) {
  const t = useTr();
  const titleId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  const backdrop = useBackdropClose(onClose);

  // Quem tinha o foco quando o diálogo apareceu, lido no primeiro render — antes
  // que um campo com `autoFocus` lá dentro o roube.
  const [opener] = useState<Element | null>(() =>
    typeof document === "undefined" ? null : document.activeElement
  );

  useEffect(() => {
    if (!trapFocus) return;
    const panel = panelRef.current;
    if (panel && !panel.contains(document.activeElement)) {
      const [first] = focusablesIn(panel);
      (first ?? panel).focus();
    }
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [trapFocus, opener]);

  const onPanelKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!trapFocus || event.key !== "Tab") return;
    const panel = panelRef.current;
    if (!panel) return;
    const items = focusablesIn(panel);
    if (items.length === 0) {
      event.preventDefault();
      return;
    }
    const at = items.indexOf(document.activeElement as HTMLElement);
    const lastIndex = items.length - 1;
    if (event.shiftKey) {
      if (at <= 0) {
        event.preventDefault();
        items[lastIndex].focus();
      }
    } else if (at === -1 || at === lastIndex) {
      event.preventDefault();
      items[0].focus();
    }
  };

  const hasHeader = title !== null && title !== undefined;
  const showActions = Boolean(headerActions) || Boolean(onClose);

  return (
    <ModalPortal>
    <div
      {...backdrop}
      className={`modal-layer ${LAYER_CLASS[layer]} bg-black/60 backdrop-blur-sm ${closing ? "animate-fade-out" : "animate-fade-in"}`}
    >
      <div
        ref={panelRef}
        role={role}
        aria-modal="true"
        aria-labelledby={hasHeader ? titleId : undefined}
        aria-label={hasHeader ? undefined : ariaLabel}
        aria-describedby={describedBy}
        tabIndex={trapFocus ? -1 : undefined}
        data-testid={testId}
        onKeyDown={trapFocus ? onPanelKeyDown : undefined}
        className={joinClasses(
          "dlg-panel",
          "w-full",
          `dlg-${size}`,
          "theme-modal-scope",
          maxHeight !== undefined && HEIGHT_CAP_CLASS[maxHeight],
          className,
          closing ? "animate-scale-out" : "animate-scale-in"
        )}
      >
        {hasHeader && (
          <header className="dlg-header">
            {icon && (
              <span className="dlg-icon" aria-hidden="true">
                {icon}
              </span>
            )}
            <div className="dlg-heading">
              <h2 id={titleId} className="dlg-title" data-tone={titleTone}>
                {title}
              </h2>
              {subtitle && <div className="dlg-subtitle">{subtitle}</div>}
            </div>
            {showActions && (
              <div className="dlg-header-actions">
                {headerActions}
                {onClose && (
                  <Button
                    variant="ghost"
                    size="sm"
                    iconOnly
                    aria-label={t("Close")}
                    title={t("Close")}
                    onClick={onClose}
                  >
                    <X size={16} />
                  </Button>
                )}
              </div>
            )}
          </header>
        )}
        {toolbar && <div className="dlg-toolbar">{toolbar}</div>}
        <div className={joinClasses("dlg-body", bodyClassName)}>{children}</div>
        {(footer || footerStart) && (
          <footer className="dlg-footer">
            {footerStart && <div className="dlg-footer-start">{footerStart}</div>}
            {footer && <div className="dlg-footer-actions">{footer}</div>}
          </footer>
        )}
      </div>
    </div>
    </ModalPortal>
  );
}

export function DialogSection({
  title,
  danger = false,
  proFeature,
  children,
}: {
  title: string;
  danger?: boolean;
  proFeature?: ProFeatureCode;
  children?: ReactNode;
}) {
  const t = useTr();
  const text = t(title);
  return (
    <section className={danger ? "dlg-section dlg-section-danger" : "dlg-section"}>
      <h3 className="dlg-section-title">{proFeature ? <ProLabel code={proFeature}>{text}</ProLabel> : text}</h3>
      {children}
    </section>
  );
}
