import { useState } from "react";
import { AfkModeView } from "./AfkModeView";
import { useModalClose, type ModalCloseState } from "../../hooks/useModalClose";
import { useStore, type AfkModeDialogState } from "../../store";
import { useBackdropClose } from "../../hooks/useBackdropClose";
import { useTr } from "../../i18n/text";
import { ModalPortal } from "../ui/ModalPortal";

/**
 * O Modo AFK aberto por cima da tela (`store.afkModeDialog`). O conteúdo é o
 * mesmo `AfkModeView` da página; aqui só a moldura do modal.
 */
export function AfkModeDialog() {
  const t = useTr();
  const store = useStore();
  const request = store.afkModeDialog;

  // A última abertura fica guardada para o conteúdo seguir na tela enquanto a
  // animação de saída toca (a store já voltou a `null`).
  const [shown, setShown] = useState<AfkModeDialogState>({ tab: "clicks" });
  if (request && request !== shown) setShown(request);

  const modal: ModalCloseState = useModalClose(!!request, store.closeAfkMode);
  const { visible, closing, handleClose } = modal;
  const backdrop = useBackdropClose(handleClose);
  if (!visible) return null;

  const placeId = shown.placeId ?? null;
  // Cada abertura monta a tela de novo: a aba, as contas e o jogo pedidos valem.
  const openingKey = [shown.tab, (shown.targetUserIds ?? []).join(","), shown.adoptRunning ? "adopt" : "", placeId ?? ""].join("|");

  return (
    <ModalPortal>
      <div
        className={`modal-layer z-[70] bg-black/60 backdrop-blur-sm ${closing ? "animate-fade-out" : "animate-fade-in"}`}
        {...backdrop}
      >
        <section
          role="dialog"
          aria-modal="true"
          aria-label={t("AFK Mode")}
          className={`theme-modal-scope theme-panel flex flex-col overflow-hidden rounded-2xl border theme-border shadow-2xl w-[1120px] max-w-[calc(100vw-24px)] h-[740px] max-h-[var(--modal-max-h)] ${
            closing ? "animate-scale-out" : "animate-scale-in"
          }`}
        >
          <AfkModeView
            key={openingKey}
            variant="modal"
            initialTab={shown.tab}
            targetUserIds={shown.targetUserIds}
            adoptRunning={shown.adoptRunning}
            initialPlaceId={placeId}
            onClose={handleClose}
          />
        </section>
      </div>
    </ModalPortal>
  );
}
