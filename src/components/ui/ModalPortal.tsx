import { createPortal } from "react-dom";
import type { ReactNode } from "react";

/**
 * Onde todo modal do app é montado: direto no `<body>`, fora da página, do
 * painel e de qualquer container.
 *
 * Por quê (dono, 15/12/2026, 3.2.0): o "Apply optimizations" do Easy setup abria
 * o modal amassado, com o topo cortado e preso na área rolável da página, não
 * centrado na janela. A página (`.page-enter`) e o resultado (`.es-result`) terminam
 * a animação com `transform`, e um ancestral com `transform`, `filter`,
 * `backdrop-filter`, `contain` ou `will-change` vira o bloco contenedor do
 * `position: fixed` do filho: o `inset-0` da camada passava a medir a seção, não a
 * janela. Num portal nenhum ancestral da página alcança o modal.
 *
 * `Dialog` já usa isto; um modal montado à mão (camada `modal-layer` própria)
 * também tem que usar. A trava é `src/components/ui/modalPortal.rule.test.ts`.
 */
export function ModalPortal({ children }: { children: ReactNode }) {
  if (typeof document === "undefined") return <>{children}</>;
  return createPortal(children, document.body);
}
