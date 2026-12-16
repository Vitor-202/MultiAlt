import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { Dialog } from "./Dialog";
import { ModalPortal } from "./ModalPortal";

/**
 * Todo modal do app monta no `<body>` (dono, 15/12/2026, 3.2.0): o "Apply
 * optimizations" do Easy setup abria amassado, preso na área rolável da página.
 * A página termina a animação de entrada com `transform`, e um ancestral com
 * `transform`/`filter`/`backdrop-filter` vira o bloco contenedor do `position:
 * fixed` do filho: o `inset-0` da camada media a seção, não a janela.
 *
 * Duas travas:
 * 1. comportamento: o `Dialog` e o `ModalPortal` saem do container onde foram
 *    montados, mesmo com um ancestral transformado;
 * 2. regra de código: nenhum arquivo do app abre uma camada `modal-layer` (ou um
 *    `role="dialog" aria-modal="true"` próprio) sem passar por `ModalPortal`.
 *    Diálogo novo usa `<Dialog>`; quem precisar montar à mão envolve em `<ModalPortal>`.
 */
const ROOT = join(__dirname, "..", "..", "..");
const SRC = join(ROOT, "src");

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) return sourceFiles(full);
    return /\.tsx$/.test(name) && !/\.test\.tsx$/.test(name) ? [full] : [];
  });
}

// Telas cheias montadas na raiz do App, fora de toda página e painel (nada com `transform` acima delas):
// o cadeado do app. Não é diálogo de página; qualquer outra entra pelo `ModalPortal`.
const AT_APP_ROOT = new Set(["src/components/layout/LockOverlay.tsx"]);

describe("modais montam no body", () => {
  afterEach(() => cleanup());

  it("o Dialog sai de um container com transform", () => {
    const { baseElement, getByTestId } = render(
      <div data-testid="page" style={{ transform: "translateY(0)" }}>
        <Dialog title="Review" testId="dlg" onClose={() => undefined}>
          corpo
        </Dialog>
      </div>,
    );
    const layer = getByTestId("dlg").closest(".modal-layer");
    expect(layer).not.toBeNull();
    expect(layer!.parentElement).toBe(baseElement);
    expect(getByTestId("page").contains(layer)).toBe(false);
  });

  it("o ModalPortal sai de um container com filter e overflow", () => {
    const { baseElement, getByTestId } = render(
      <div data-testid="page" style={{ filter: "blur(0px)", overflow: "auto" }}>
        <ModalPortal>
          <div data-testid="m" className="modal-layer" />
        </ModalPortal>
      </div>,
    );
    expect(getByTestId("m").parentElement).toBe(baseElement);
    expect(getByTestId("page").contains(getByTestId("m"))).toBe(false);
  });

  const files = sourceFiles(SRC).filter((f) => !/[\\/]ui[\\/](Dialog|ModalPortal)\.tsx$/.test(f));
  const handMade = files.filter((f) => {
    if (AT_APP_ROOT.has(relative(ROOT, f).replace(/\\/g, "/"))) return false;
    const src = readFileSync(f, "utf8");
    return src.includes("modal-layer") || (/role="(alert)?dialog"/.test(src) && src.includes('aria-modal="true"'));
  });

  it("acha os modais montados à mão", () => {
    expect(handMade.length).toBeGreaterThan(5);
  });

  for (const file of handMade) {
    it(`${relative(ROOT, file).replace(/\\/g, "/")}: monta pelo ModalPortal`, () => {
      expect(readFileSync(file, "utf8")).toContain("<ModalPortal>");
    });
  }

  it("o Dialog monta pelo ModalPortal", () => {
    const src = readFileSync(join(SRC, "components", "ui", "Dialog.tsx"), "utf8");
    expect(src).toMatch(/<ModalPortal>\s*<div\s+\{\.\.\.backdrop\}/);
  });
});
