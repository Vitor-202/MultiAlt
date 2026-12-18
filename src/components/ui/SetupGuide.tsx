import { useId, useState, type ReactNode } from "react";
import { Check } from "lucide-react";
import { useTr } from "../../i18n/text";
import { Button } from "./Button";

/** `done`: já está certo (a tela confere sozinha). `todo`: ainda falta. */
export type SetupStepState = "done" | "todo";

export interface SetupStep {
  id: string;
  title: string;
  /** Uma frase do porquê do passo, enquanto ele falta. */
  description?: ReactNode;
  state: SetupStepState;
  /** O que ficou feito (uma linha), no lugar da descrição. */
  summary?: ReactNode;
  /** As ações do passo: aparecem no passo da vez e quando a pessoa abre um passo pronto. */
  children?: ReactNode;
  /**
   * O passo fica certo no meio da edição (senha que chega a 6 letras, a primeira permissão ligada): em vez de fechar
   * sob o dedo da pessoa, ele fica aberto com um "Continue" até ela terminar.
   */
  confirm?: boolean;
}

/**
 * O "preparando o setup" das telas que primeiro se configuram e depois se usam (Web server; dono,
 * 01/12/2026). Os passos ficam numa lista vertical; cada um se marca sozinho quando a tela vê que deu certo, o
 * primeiro que falta fica aberto com as ações dele, e os prontos viram uma linha que se pode reabrir ("Change").
 * Nenhum passo trava outro: a ordem é sugestão, e qualquer um abre no clique.
 */
export function SetupGuide({
  title,
  intro,
  steps,
  ready,
  headActions,
  testId,
}: {
  title: string;
  intro?: ReactNode;
  steps: SetupStep[];
  /** O que aparece quando tudo está pronto (frase e o botão para a tela de uso). */
  ready?: ReactNode;
  headActions?: ReactNode;
  testId?: string;
}) {
  const t = useTr();
  const headingId = useId();
  const done = steps.filter((s) => s.state === "done").length;
  const firstTodo = steps.find((s) => s.state === "todo")?.id ?? null;
  // Passos que a pessoa abriu ou fechou à mão. Sem escolha dela, só o da vez fica aberto: o que acaba de ficar
  // pronto fecha sozinho e o seguinte abre.
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  // O passo com `confirm` que acabou de ficar pronto e continua aberto até o "Continue". Decidido no próprio render
  // (não num efeito) para o campo em edição não sair da tela nem por um quadro.
  const [held, setHeld] = useState<string | null>(null);
  const [tracked, setTracked] = useState(firstTodo);
  if (tracked !== firstTodo) {
    setTracked(firstTodo);
    const left = steps.find((s) => s.id === tracked);
    if (left?.confirm && left.state === "done" && (opened[left.id] ?? true)) setHeld(left.id);
  }
  const heldStep = held ? steps.find((s) => s.id === held && s.state === "done") : undefined;
  const current = heldStep ? heldStep.id : firstTodo;

  const isOpen = (step: SetupStep) => opened[step.id] ?? step.id === current;
  const toggle = (step: SetupStep) => setOpened((state) => ({ ...state, [step.id]: !isOpen(step) }));
  const release = (step: SetupStep) => {
    setHeld(null);
    setOpened((state) => {
      const { [step.id]: _closed, ...rest } = state;
      return rest;
    });
  };

  return (
    <section className="ui-setup" aria-labelledby={headingId} data-testid={testId} data-complete={done === steps.length ? "true" : "false"}>
      <header className="ui-setup-head">
        <div className="ui-setup-heading">
          <h2 id={headingId} className="ui-setup-title">
            {title}
          </h2>
          <p className="ui-setup-progress" aria-live="polite">
            {t("{{done}} of {{total}} done", { done, total: steps.length })}
          </p>
        </div>
        {headActions ? <div className="ui-setup-head-actions">{headActions}</div> : null}
      </header>
      {intro ? <p className="ui-setup-intro">{intro}</p> : null}
      <ol className="ui-setup-steps">
        {steps.map((step, index) => {
          const open = isOpen(step);
          const isCurrent = step.id === current;
          const bodyId = `${headingId}-${step.id}`;
          return (
            <li
              key={step.id}
              className="ui-setup-step"
              data-state={step.state}
              data-current={isCurrent ? "true" : undefined}
              data-open={open ? "true" : undefined}
              data-testid={`setup-step-${step.id}`}
            >
              <span className="ui-setup-mark" aria-hidden="true">
                {step.state === "done" ? <Check size={13} strokeWidth={3} /> : index + 1}
              </span>
              <div className="ui-setup-main">
                <h3 className="ui-setup-step-title">
                  <button
                    type="button"
                    className="ui-setup-toggle"
                    aria-expanded={step.children ? open : undefined}
                    aria-controls={step.children ? bodyId : undefined}
                    onClick={() => step.children && toggle(step)}
                  >
                    <span>{step.title}</span>
                    <span className="sr-only">{step.state === "done" ? t("Done") : t("To do")}</span>
                  </button>
                </h3>
                {step.state === "done" && step.summary ? (
                  <p className="ui-setup-summary">{step.summary}</p>
                ) : step.description ? (
                  <p className="ui-setup-desc">{step.description}</p>
                ) : null}
                {step.children && open ? (
                  <div id={bodyId} className="ui-setup-body">
                    {step.children}
                    {heldStep?.id === step.id ? (
                      <Button size="sm" variant="tinted" onClick={() => release(step)}>
                        {t("Continue")}
                      </Button>
                    ) : null}
                  </div>
                ) : null}
              </div>
              {step.children && step.state === "done" && !open ? (
                <Button size="sm" variant="ghost" className="ui-setup-change" onClick={() => toggle(step)}>
                  {t("Change")}
                </Button>
              ) : null}
            </li>
          );
        })}
      </ol>
      {done === steps.length && ready ? <div className="ui-setup-ready">{ready}</div> : null}
    </section>
  );
}
