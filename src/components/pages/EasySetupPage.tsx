import { useTr } from "../../i18n/text";
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { useStore } from "../../store";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { Cpu, MemoryStick, Minus, Monitor, Plus, RotateCcw, WandSparkles } from "lucide-react";
import { Select } from "../ui/Select";
import { PageShell } from "./PageShell";
import { Button } from "../ui/Button";
import { TaskChecklist, type TaskStep } from "../ui/TaskChecklist";
import { ProBadge } from "../../upgrade/ProBadge";
import { formatMemoryMb } from "../../utils/memoryLimit";
import { readMeasuredClientMb } from "../../utils/measuredClientMemory";
import {
  EASY_SETUP_LOW_FPS,
  EASY_SETUP_MAX_ACCOUNTS,
  prettyHardwareName,
  recommendSetup,
  type PcSpecs,
  type SetupPlan,
  type SetupPreference,
} from "../../utils/easySetup";
import { ChangeList } from "../easy-setup/ChangeList";
import { PlanUsage } from "../easy-setup/PlanUsage";
import { LimitBadge, WhyDisclosure } from "../easy-setup/VerdictParts";
import { driveLabel, freeUpSentence, windowsChanges } from "../easy-setup/setupChanges";
import { EasySetupProApply } from "../easy-setup/EasySetupProApply";
import { useEasySetupApply, type EasySetupApply } from "../easy-setup/useEasySetupApply";
import type { Account } from "../../types";
import { UsageReportLocked } from "../easy-setup/UsageReportLocked";
import { LiveMeasureCard } from "../easy-setup/LiveMeasureCard";
import { formatWindowHours } from "../../utils/usageData";
import type { MeasuredCostLookup } from "../../utils/easySetup";

/**
 * PRO: o consumo medido neste PC (Usage report) para o plano usar no lugar do
 * modelo quando há dados suficientes. `null` sem dados ou sem licença: o plano
 * de sempre.
 */
const loadUsageLookup: (() => Promise<MeasuredCostLookup | null>) | null = null;

/**
 * "Find my maximum" e "Extreme efficiency": o cálculo e as partes de tela,
 * carregados quando pedidos. Grátis nas duas builds desde 07/12/2026 (decisão
 * do dono; foram PRO de 14/11 a 07/12).
 */
type ProPlannerParts = typeof import("../easy-setup/EasySetupMaxParts");
type ProPlanner = ProPlannerParts & import("../easy-setup/EasySetupMaxParts").ProPlanner;
type MaxResult = import("../easy-setup/EasySetupMaxParts").MaxResult;
/** Os números moram no app (utils/easySetupMaxData.ts; até 07/12/2026 vinham do servidor de licenças). */
async function loadProPlanner(): Promise<ProPlanner | null> {
  const parts = await import("../easy-setup/EasySetupMaxParts");
  const planner = await parts.loadProPlanner();
  return planner ? { ...parts, ...planner } : null;
}

/**
 * A "análise": uma lista de tarefas marcadas uma a uma (pedido do dono,
 * 14/11/2026). O cálculo é instantâneo; o ritmo é só apresentação. Cada
 * tarefa leva 0,6–1 s; com "reduzir movimento" no Windows, 0,15 s.
 */
const STEP_MS = [700, 650, 900, 600, 800, 750, 650, 850, 950, 700];
const REDUCED_STEP_MS = 150;
const MAX_ACCOUNTS = EASY_SETUP_MAX_ACCOUNTS;

type CountMode = "count" | "max";
/** As abas da página: o plano e o relatório de uso (PRO). */
type EasySetupTab = "plan" | "usage";
type AnalyzeStep = TaskStep;

type Translate = ReturnType<typeof useTr>;

function accountName(account: Account): string {
  return account.Alias?.trim() || account.Username;
}

/** "16 GB" para a RAM do PC (o número que a pessoa conhece), não "15,9 GB". */
function totalGb(mb: number): string {
  return `${Math.max(1, Math.round(mb / 1024))} GB`;
}

type SpecsState = { status: "loading" } | { status: "ready"; specs: PcSpecs } | { status: "failed" };

/**
 * O que a página guarda enquanto o app está aberto (pedido do dono,
 * 14/11/2026): sair para outra página e voltar mostra as mesmas escolhas e o
 * mesmo plano, sem refazer a análise. Fica na memória do módulo (como a aba
 * da Choose Game), não em disco: o app fechou, recomeça.
 */
interface EasySetupPageState {
  count: number | null;
  mode: CountMode;
  preference: SetupPreference;
  mainUserId: number | null | undefined;
  extremeMainId: number | null;
  fastFlags: boolean;
  /** "Ignore the reserve limit". */
  ignoreReserve: boolean;
  /** O último resultado (com o do "Find my maximum"), como estava na tela. */
  result: { plan: SetupPlan; maxResult: MaxResult | null; planMainId: number | null; planFastFlags: boolean } | null;
  /** O pedaço PRO já carregado, para o resultado do "Find my maximum" voltar sem esperar. */
  proPlanner: ProPlanner | null;
  /** A aba aberta. */
  tab: EasySetupTab;
}

function emptyPageState(): EasySetupPageState {
  return { count: null, mode: "count", preference: "balanced", mainUserId: undefined, extremeMainId: null, fastFlags: false, ignoreReserve: false, result: null, proPlanner: null, tab: "plan" };
}

let pageState: EasySetupPageState = emptyPageState();

/** Os testes começam com a página limpa. */
export function resetEasySetupPageStateForTests() {
  pageState = emptyPageState();
}

/**
 * Página Easy setup (docs/features/easy-setup.md): o que este PC tem, quantas
 * contas a pessoa quer rodar e o que importa mais, uma "análise" curta, e o
 * resultado — quantas cabem de verdade e o que mudar, cada item com o porquê.
 *
 * Grátis: aplica as configurações grátis do MultiAlt (janela, grade, Multi
 * Roblox) e ensina o resto (menu do Roblox, Windows); o "Apply optimizations"
 * fica travado com o selo PRO. PRO: aplica tudo com um clique. As duas guardam
 * o "antes" e desfazem com um clique. Nada de sistema é mudado: arquivo de
 * paginação e plano de energia são só recomendação.
 */
export function EasySetupPage({
  active,
  onLeave,
  analyzeMs,
}: {
  active: boolean;
  onLeave: () => void;
  /** Duração total da análise; 0 = na hora (os testes). Sem ela, o ritmo de cada tarefa. */
  analyzeMs?: number;
}) {
  if (!active) return null;
  return <EasySetupBody onLeave={onLeave} analyzeMs={analyzeMs} />;
}

function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function EasySetupBody({ onLeave, analyzeMs }: { onLeave: () => void; analyzeMs: number | undefined }) {
  const t = useTr();
  const lang = useTranslation().i18n.language;
  const store = useStore();
  const applier = useEasySetupApply();

  const [specs, setSpecs] = useState<SpecsState>({ status: "loading" });
  useEffect(() => {
    let cancelled = false;
    invoke<PcSpecs>("get_pc_specs")
      .then((value) => {
        if (!cancelled) setSpecs(value ? { status: "ready", specs: value } : { status: "failed" });
      })
      .catch(() => {
        if (!cancelled) setSpecs({ status: "failed" });
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const accounts = store.accounts;
  // As escolhas e o último plano voltam como a pessoa os deixou (`pageState`).
  const saved = pageState;
  const [count, setCount] = useState(() => saved.count ?? Math.min(MAX_ACCOUNTS, Math.max(1, accounts.length)));
  const [preference, setPreference] = useState<SetupPreference>(saved.preference);
  const [mainUserId, setMainUserId] = useState<number | null>(() =>
    saved.mainUserId !== undefined ? saved.mainUserId : (accounts[0]?.UserID ?? null)
  );
  // PRO: "Find my maximum", a principal opcional da eficiência extrema e as FastFlags.
  const [mode, setMode] = useState<CountMode>(saved.mode);
  const [extremeMainId, setExtremeMainId] = useState<number | null>(saved.extremeMainId);
  const [fastFlags, setFastFlags] = useState(saved.fastFlags);
  const [ignoreReserve, setIgnoreReserve] = useState(saved.ignoreReserve);
  const [proPlanner, setProPlanner] = useState<ProPlanner | null>(saved.proPlanner);
  const [tab, setTab] = useState<EasySetupTab>(saved.tab);

  const [measuredClientMb] = useState(() => readMeasuredClientMb());
  const runningClientsMb = useMemo(() => {
    let total = 0;
    for (const entry of store.clientMemory.values()) total += entry.memoryMb ?? 0;
    return total;
  }, [store.clientMemory]);

  // Voltando à página com um plano guardado: o resultado direto, sem a análise.
  const [phase, setPhase] = useState<"idle" | "analyzing" | "done">(() => (saved.result ? "done" : "idle"));
  const [steps, setSteps] = useState<AnalyzeStep[]>([]);
  const [stepIndex, setStepIndex] = useState(0);
  const [plan, setPlan] = useState<SetupPlan | null>(saved.result?.plan ?? null);
  const [maxResult, setMaxResult] = useState<MaxResult | null>(saved.result?.maxResult ?? null);
  const [planMainId, setPlanMainId] = useState<number | null>(saved.result?.planMainId ?? null);
  const [planFastFlags, setPlanFastFlags] = useState(saved.result?.planFastFlags ?? false);
  const timer = useRef<number | null>(null);
  const run = useRef(0);
  const resultRef = useRef<HTMLHeadingElement>(null);
  const checklistRef = useRef<HTMLElement>(null);

  useEffect(
    () => () => {
      run.current += 1;
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    []
  );

  // As escolhas ficam guardadas a cada mudança; o plano, quando a análise termina.
  useEffect(() => {
    pageState = { ...pageState, count, mode, preference, mainUserId, extremeMainId, fastFlags, ignoreReserve, proPlanner, tab };
  }, [count, mode, preference, mainUserId, extremeMainId, fastFlags, ignoreReserve, proPlanner, tab]);

  const pcSpecs: PcSpecs =
    specs.status === "ready"
      ? specs.specs
      : { cpuName: null, logicalThreads: 0, ramTotalMb: null, ramFreeMb: null, commitLimitMb: null, gpuName: null, vramMb: null };

  /** As tarefas da lista, na ordem: só as que valem para este plano. */
  function analysisSteps(findMax: boolean): AnalyzeStep[] {
    const list: AnalyzeStep[] = [
      { id: "memory", label: t("Checking free memory") },
      { id: "video", label: t("Checking video memory") },
      { id: "cpu", label: t("Checking the processor") },
      { id: "pageFile", label: t("Reading the page file") },
    ];
    if (runningClientsMb > 0) list.push({ id: "measure", label: t("Measuring Roblox windows already open") });
    else if (measuredClientMb !== null) list.push({ id: "measure", label: t("Reading what Roblox windows used on this PC") });
    if (findMax) list.push({ id: "max", label: t("Finding how many accounts fit") });
    list.push({ id: "window", label: t("Picking window size and frame rate") });
    list.push({ id: "memoryLimit", label: t("Fitting memory limits") });
    if (fastFlags) list.push({ id: "fastFlags", label: t("Checking FastFlags") });
    list.push({ id: "plan", label: t("Building your plan") });
    return list;
  }

  async function analyze(accountsOverride?: number) {
    if (timer.current !== null) window.clearTimeout(timer.current);
    const token = ++run.current;
    // "Find my maximum" e a eficiência extrema: grátis nas duas builds desde 07/12/2026.
    const findMax = mode === "max";
    const wantsPro = findMax || preference === "extreme";
    const list = analysisSteps(findMax);
    setSteps(list);
    setStepIndex(0);
    setPhase("analyzing");
    // A lista fica embaixo dos cartões: na janela de 700 px ela começa fora da vista.
    window.requestAnimationFrame(() => checklistRef.current?.scrollIntoView?.({ block: "nearest", behavior: "smooth" }));

    let planner = proPlanner;
    if (wantsPro && planner === null) {
      try {
        planner = await loadProPlanner();
        if (token !== run.current) return;
        if (planner) setProPlanner(planner);
      } catch {
        planner = null;
      }
    }
    // O pedaço não carregou (não devia acontecer): a tela volta ao que mostrava.
    if (wantsPro && planner === null) {
      if (token !== run.current) return;
      setPhase(plan ? "done" : "idle");
      return;
    }

    // PRO: o consumo medido neste PC, quando há dados suficientes (Usage report).
    const measuredCosts = loadUsageLookup ? await loadUsageLookup() : null;
    if (token !== run.current) return;

    const withMain = preference === "extreme" && extremeMainId !== null;
    // O teto de memória é grátis desde 05/12/2026: as duas builds contam com o corte.
    // "Ignore the reserve limit": grátis nas duas builds desde 07/12/2026.
    const input = {
      pc: pcSpecs,
      preference,
      withMain,
      measuredClientMb,
      runningClientsMb,
      memoryLimitRuns: true,
      ignoreCommitLimit: ignoreReserve,
      measuredCosts,
    };
    let next: SetupPlan;
    let nextMax: MaxResult | null = null;
    if (planner && findMax) {
      nextMax = planner.findMaxSetup(input);
      next = nextMax.plan;
    } else if (planner && preference === "extreme") {
      next = planner.recommendProSetup({ ...input, accounts: accountsOverride ?? count });
    } else {
      next = recommendSetup({ ...input, accounts: accountsOverride ?? count, preference: preference === "extreme" ? "most" : preference });
    }
    const chosenMain = preference === "main" ? mainUserId : withMain ? extremeMainId : null;
    const finish = () => {
      timer.current = null;
      pageState = {
        ...pageState,
        result: { plan: next, maxResult: nextMax, planMainId: chosenMain, planFastFlags: fastFlags },
        proPlanner: planner ?? pageState.proPlanner,
      };
      setPlan(next);
      setMaxResult(nextMax);
      setPlanMainId(chosenMain);
      setPlanFastFlags(fastFlags);
      setStepIndex(list.length);
      setPhase("done");
      window.requestAnimationFrame(() => {
        resultRef.current?.focus({ preventScroll: true });
        resultRef.current?.scrollIntoView?.({ block: "start", behavior: "smooth" });
      });
    };
    if (analyzeMs !== undefined && analyzeMs <= 0) {
      finish();
      return;
    }
    const reduced = prefersReducedMotion();
    const durations = list.map((_, i) =>
      analyzeMs !== undefined ? analyzeMs / list.length : reduced ? REDUCED_STEP_MS : STEP_MS[i % STEP_MS.length]
    );
    const tick = (index: number) => {
      if (token !== run.current) return;
      if (index >= list.length) {
        finish();
        return;
      }
      setStepIndex(index);
      timer.current = window.setTimeout(() => tick(index + 1), durations[index]);
    };
    tick(0);
  }

  const canAnalyze = specs.status !== "loading" && phase !== "analyzing";
  const planMain = planMainId === null ? null : (accounts.find((a) => a.UserID === planMainId) ?? null);
  const showMainPicker = preference === "main" || preference === "extreme";

  return (
    <PageShell
      title={t("Easy setup")}
      description={t("Tell MultiAlt how many accounts you want to run. It checks this PC and works out the settings that fit, with the reason for each one.")}
      onLeave={onLeave}
      dataTour="easy-setup-page"
    >
      <div className="es-page">
        <EasySetupTabs tab={tab} onChange={setTab} t={t} />
        {tab === "plan" ? (
          <div role="tabpanel" id="es-tab-plan-panel" aria-labelledby="es-tab-plan" className="es-tab-panel">
            {/* Desfazer nas duas builds: a otimização de um clique é grátis desde 05/12/2026. */}
            <UndoStrip applier={applier} lang={lang} placement="top" resultShown={phase === "done"} />

            <div className="es-setup">
              <PcCard state={specs} measuredClientMb={measuredClientMb} lang={lang} />

              <section className="es-card es-plan" aria-labelledby="es-plan-title" data-tour="easy-setup-plan">
                <h2 id="es-plan-title" className="es-card-title">
                  {t("Your plan")}
                </h2>

                <div className="es-field">
                  <label className="es-field-label" htmlFor={mode === "count" ? "es-count" : undefined}>
                    {t("How many accounts at the same time?")}
                  </label>
                  <div className="es-count-row">
                    <CountModeSwitch value={mode} onChange={setMode} t={t} />
                    {mode === "count" ? <CountStepper value={count} onChange={setCount} t={t} /> : null}
                  </div>
                  {mode === "max" ? (
                    <p className="es-field-hint">{t("MultiAlt works out how many accounts this PC can run without running short of memory, with room to spare.")}</p>
                  ) : accounts.length > 0 ? (
                    <p className="es-field-hint">
                      {accounts.length === 1
                        ? t("You have 1 account in MultiAlt.")
                        : t("You have {{count}} accounts in MultiAlt.", { count: accounts.length })}
                    </p>
                  ) : null}
                </div>

                <div className="es-field">
                  <span className="es-field-label" id="es-pref-label">
                    {t("What matters most?")}
                  </span>
                  <PreferencePicker value={preference} onChange={setPreference} t={t} />
                </div>

                {showMainPicker ? (
                  <div className="es-field">
                    <span className="es-field-label" id="es-main-label">
                      {preference === "extreme" ? t("Main account (optional)") : t("Main account")}
                    </span>
                    {preference === "extreme" ? (
                      <Select
                        ariaLabel="Main account"
                        value={extremeMainId === null ? "" : String(extremeMainId)}
                        onChange={(value) => setExtremeMainId(value === "" ? null : Number(value))}
                        options={[
                          { value: "", label: t("None: every account is an alt") },
                          ...accounts.map((a) => ({ value: String(a.UserID), label: accountName(a) })),
                        ]}
                        className="es-main-select"
                      />
                    ) : accounts.length > 0 ? (
                      <Select
                        ariaLabel="Main account"
                        value={mainUserId === null ? "" : String(mainUserId)}
                        onChange={(value) => setMainUserId(Number(value))}
                        options={accounts.map((a) => ({ value: String(a.UserID), label: accountName(a) }))}
                        className="es-main-select"
                      />
                    ) : (
                      <p className="es-field-hint">{t("Add an account first; the plan still saves room for it.")}</p>
                    )}
                  </div>
                ) : null}

                <FastFlagsOption checked={fastFlags} onChange={setFastFlags} t={t} />
                <IgnoreReserveOption checked={ignoreReserve} onChange={setIgnoreReserve} t={t} />

                <div className="es-plan-foot">
                  <Button variant="tinted" size="lg" onClick={() => void analyze()} disabled={!canAnalyze} data-testid="easy-setup-analyze">
                    <WandSparkles size={16} strokeWidth={1.9} aria-hidden="true" />
                    {phase === "done" ? t("Analyze again") : t("Analyze")}
                  </Button>
                </div>
              </section>
            </div>

            {phase === "analyzing" ? <TaskChecklist ref={checklistRef} steps={steps} current={stepIndex} columns={2} ariaLabel={t("Analyzing")} testId="easy-setup-thinking" /> : null}

            {phase === "done" && plan ? (
              <Result
                plan={plan}
                maxResult={maxResult}
                proPlanner={proPlanner}
                fastFlags={planFastFlags}
                mainAccount={planMain}
                applier={applier}
                resultRef={resultRef}
                onPlanFor={(n) => {
                  setCount(n);
                  analyze(n);
                }}
                lang={lang}
                t={t}
              />
            ) : null}

            {/* Medir ao vivo: grátis nas duas builds, sem selo (docs/features/performance.md). */}
            <LiveMeasureCard />
          </div>
        ) : (
          <div role="tabpanel" id="es-tab-usage-panel" aria-labelledby="es-tab-usage" className="es-tab-panel">
            {(
              <UsageReportLocked />
            )}
          </div>
        )}
      </div>
    </PageShell>
  );
}

const EASY_SETUP_TABS: readonly EasySetupTab[] = ["plan", "usage"];

/** "Plan" e "Usage report" (PRO: o selo nas duas builds). Setas, Home e End trocam de aba. */
function EasySetupTabs({ tab, onChange, t }: { tab: EasySetupTab; onChange: (tab: EasySetupTab) => void; t: Translate }) {
  const refs = useRef(new Map<EasySetupTab, HTMLButtonElement>());
  const labels: Record<EasySetupTab, string> = { plan: t("Plan"), usage: t("Usage report") };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = EASY_SETUP_TABS.indexOf(tab);
    const last = EASY_SETUP_TABS.length - 1;
    const nextIndex =
      event.key === "ArrowRight" ? (index + 1) % EASY_SETUP_TABS.length : event.key === "ArrowLeft" ? (index + last) % EASY_SETUP_TABS.length : event.key === "Home" ? 0 : event.key === "End" ? last : null;
    if (nextIndex === null) return;
    event.preventDefault();
    const next = EASY_SETUP_TABS[nextIndex];
    onChange(next);
    refs.current.get(next)?.focus();
  };
  return (
    <div role="tablist" aria-label={t("Easy setup views")} className="session-tabs es-tabs" onKeyDown={onKeyDown}>
      {EASY_SETUP_TABS.map((id) => {
        const selected = tab === id;
        return (
          <button
            key={id}
            ref={(el) => {
              if (el) refs.current.set(id, el);
              else refs.current.delete(id);
            }}
            type="button"
            role="tab"
            id={`es-tab-${id}`}
            aria-selected={selected}
            aria-controls={`es-tab-${id}-panel`}
            tabIndex={selected ? 0 : -1}
            onClick={() => onChange(id)}
            className="session-tab"
            data-testid={`easy-setup-tab-${id}`}
          >
            {labels[id]}
            {id === "usage" ? <ProBadge feature="usage_report" /> : null}
          </button>
        );
      })}
    </div>
  );
}

/** O cartão do PC: CPU, memória, placa, e se a memória por janela foi medida aqui. */
function PcCard({ state, measuredClientMb, lang }: { state: SpecsState; measuredClientMb: number | null; lang: string }) {
  const t = useTr();
  const specs = state.status === "ready" ? state.specs : null;
  const cpu = prettyHardwareName(specs?.cpuName);
  const gpu = prettyHardwareName(specs?.gpuName);
  return (
    <section className="es-card es-pc" aria-labelledby="es-pc-title" aria-busy={state.status === "loading"}>
      <h2 id="es-pc-title" className="es-card-title">
        {t("This PC")}
      </h2>
      {state.status === "loading" ? (
        <p className="es-pc-loading">{t("Reading this PC…")}</p>
      ) : (
        <dl className="es-specs">
          <Spec icon={<Cpu size={16} strokeWidth={1.75} />} label={t("Processor")}>
            <span className="es-spec-main">{cpu ?? t("Unknown")}</span>
            {specs && specs.logicalThreads > 0 ? (
              <span className="es-spec-sub">{t("{{count}} threads", { count: specs.logicalThreads })}</span>
            ) : null}
          </Spec>
          <Spec icon={<MemoryStick size={16} strokeWidth={1.75} />} label={t("Memory")}>
            <span className="es-spec-main">{specs?.ramTotalMb ? totalGb(specs.ramTotalMb) : t("Unknown")}</span>
            {specs?.ramFreeMb != null && specs.ramTotalMb ? (
              <span className="es-spec-sub">{t("{{size}} free now", { size: formatMemoryMb(specs.ramFreeMb, lang) })}</span>
            ) : null}
          </Spec>
          <Spec icon={<Monitor size={16} strokeWidth={1.75} />} label={t("Graphics")}>
            <span className="es-spec-main">{gpu ?? t("Unknown")}</span>
            {specs ? (
              <span className="es-spec-sub">
                {specs.vramMb ? t("{{size}} video memory", { size: totalGb(specs.vramMb) }) : t("Uses the system memory")}
              </span>
            ) : null}
          </Spec>
        </dl>
      )}
      {state.status === "failed" ? (
        <p className="es-pc-note">{t("MultiAlt couldn't read this PC, so the plan assumes 8 GB of memory.")}</p>
      ) : null}
      <p className="es-pc-note" data-testid="easy-setup-estimate">
        <span
          aria-hidden="true"
          className="ui-dot"
          style={{ ["--dot" as string]: measuredClientMb !== null ? "var(--status-ingame)" : "var(--status-idle)" }}
        />
        {measuredClientMb !== null
          ? t("Measured on this PC: a Roblox window uses about {{size}}.", { size: formatMemoryMb(measuredClientMb, lang) })
          : t("Not measured here yet, so a typical Roblox window is assumed.")}
      </p>
    </section>
  );
}

function Spec({ icon, label, children }: { icon: ReactNode; label: string; children: ReactNode }) {
  return (
    <div className="es-spec">
      <span className="es-spec-icon" aria-hidden="true">
        {icon}
      </span>
      <dt className="es-spec-label">{label}</dt>
      <dd className="es-spec-value">{children}</dd>
    </div>
  );
}

function CountStepper({ value, onChange, t }: { value: number; onChange: (n: number) => void; t: Translate }) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  const set = (n: number) => onChange(Math.min(MAX_ACCOUNTS, Math.max(1, Math.round(n))));
  return (
    <div className="es-stepper">
      <button type="button" className="es-stepper-btn" aria-label={t("One account less")} onClick={() => set(value - 1)} disabled={value <= 1}>
        <Minus size={14} strokeWidth={2} aria-hidden="true" />
      </button>
      <input
        id="es-count"
        className="ui-field es-stepper-input"
        inputMode="numeric"
        value={draft}
        onChange={(e) => {
          const raw = e.target.value.replace(/[^\d]/g, "");
          setDraft(raw);
          if (raw !== "") set(Number(raw));
        }}
        onBlur={() => setDraft(String(value))}
      />
      <button type="button" className="es-stepper-btn" aria-label={t("One account more")} onClick={() => set(value + 1)} disabled={value >= MAX_ACCOUNTS}>
        <Plus size={14} strokeWidth={2} aria-hidden="true" />
      </button>
    </div>
  );
}

function PreferencePicker({ value, onChange, t }: { value: SetupPreference; onChange: (p: SetupPreference) => void; t: Translate }) {
  const options: { id: SetupPreference; title: string; hint: string }[] = [
    { id: "most", title: t("Most accounts"), hint: t("The lightest settings: far less processor and video memory per account. Memory per account barely changes.") },
    { id: "balanced", title: t("Balanced"), hint: t("The best look that still fits every account.") },
    { id: "main", title: t("Quality on my main account"), hint: t("The account you play keeps its quality; the alts take the cuts.") },
    {
      id: "extreme",
      title: t("Extreme efficiency"),
      hint: t("1 FPS and the smallest windows, for alts standing AFK: almost no processor. Memory per account stays about the same."),
    },
  ];
  const selectable = options;
  return (
    <div role="radiogroup" aria-labelledby="es-pref-label" className="es-prefs">
      {options.map((option) => {
        const checked = option.id === value;
        return (
          <button
            key={option.id}
            type="button"
            role="radio"
            aria-checked={checked}
            tabIndex={checked ? 0 : -1}
            className="es-pref"
            data-testid={`easy-setup-pref-${option.id}`}
            onClick={() => onChange(option.id)}
            onKeyDown={(e) => {
              const index = selectable.findIndex((o) => o.id === value);
              if (e.key === "ArrowDown" || e.key === "ArrowRight") {
                e.preventDefault();
                onChange(selectable[(index + 1) % selectable.length].id);
              } else if (e.key === "ArrowUp" || e.key === "ArrowLeft") {
                e.preventDefault();
                onChange(selectable[(index + selectable.length - 1) % selectable.length].id);
              }
            }}
          >
            <span className="es-pref-mark" aria-hidden="true" />
            <span className="es-pref-text">
              <span className="es-pref-title">{option.title}</span>
              <span className="es-pref-hint">{option.hint}</span>
            </span>
          </button>
        );
      })}
    </div>
  );
}

/** "A number" | "Find my maximum" (grátis desde 07/12/2026). */
function CountModeSwitch({ value, onChange, t }: { value: CountMode; onChange: (m: CountMode) => void; t: Translate }) {
  return (
    <div role="group" aria-label={t("Pick a number or find the maximum")} className="ui-seg es-count-mode" data-testid="easy-setup-count-mode">
      <button type="button" aria-pressed={value === "count"} className="ui-seg-item" onClick={() => onChange("count")}>
        {t("A number")}
      </button>
      <button
        type="button"
        aria-pressed={value === "max"}
        className="ui-seg-item"
        onClick={() => onChange("max")}
        data-testid="easy-setup-find-max"
      >
        {t("Find my maximum")}
      </button>
    </div>
  );
}

/** "Also apply performance FastFlags" (grátis desde 07/12/2026). */
function FastFlagsOption({ checked, onChange, t }: { checked: boolean; onChange: (v: boolean) => void; t: Translate }) {
  const hint = t("A small extra: lighter graphics settings Roblox reads at launch save a little processor and video memory, almost no memory. Each one is listed before you apply.");
  return (
    <label className="es-option">
      <input
        type="checkbox"
        className="ui-checkbox es-option-box"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        data-testid="easy-setup-fastflags"
      />
      <span className="es-option-text">
        <span className="es-option-title">{t("Also apply performance FastFlags")}</span>
        <span className="es-option-hint">{hint}</span>
      </span>
    </label>
  );
}

/**
 * "Ignore the reserve limit" (grátis desde 07/12/2026). Ligada, o plano não
 * conta com a reserva do Windows (RAM + arquivo de paginação): cabem mais
 * contas, e janelas podem fechar quando ela acabar (o resultado avisa).
 */
function IgnoreReserveOption({ checked, onChange, t }: { checked: boolean; onChange: (v: boolean) => void; t: Translate }) {
  const title = t("Ignore the reserve limit (more crashes possible)");
  const hint = t("Plans with memory, processor and video memory only, not what Windows sets aside for each window (memory plus page file). More accounts fit, but some windows may close when that runs out.");
  return (
    <label className="es-option">
      <input
        type="checkbox"
        className="ui-checkbox es-option-box"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        data-testid="easy-setup-ignore-reserve"
      />
      <span className="es-option-text">
        <span className="es-option-title">{title}</span>
        <span className="es-option-hint">{hint}</span>
      </span>
    </label>
  );
}

/**
 * Por que a reserva do Windows acaba onde acaba (16/11/2026): o espaço livre
 * da unidade segura o arquivo gerenciado, ou o tamanho fixo é o limite. O dono
 * liberou espaço e foi de 21 para 54 contas sem a tela ter dito o motivo.
 */
function ReserveCauseNote({ plan, lang, t }: { plan: SetupPlan; lang: string; t: Translate }) {
  const cause = plan.reserveCause;
  if (!cause) return null;
  let text: string;
  if (cause.kind === "disk") {
    const drive = driveLabel(cause.drive, t);
    text = `${t("The limit comes from free space on {{drive}} ({{free}} free), so Windows can't grow the page file any further.", {
      drive,
      free: formatMemoryMb(cause.freeMb, lang),
    })} ${freeUpSentence(drive, cause.freeUpMb, cause.moreAccounts, t, lang)}`;
  } else {
    text = t("The limit is the page file's fixed size of {{size}}, set in Windows. A bigger size fits more: see In Windows below.", {
      size: formatMemoryMb(cause.sizeMb, lang),
    });
  }
  return (
    <p className="es-fit-note" data-testid="easy-setup-reserve-cause">
      {text}
    </p>
  );
}

/**
 * Quem para as contas é a memória ou a reserva do Windows, e descer a
 * qualidade não abriria nenhuma a mais: o plano a deixou o mais alta possível
 * (16/11/2026; `qualityKept`, docs/features/easy-setup.md).
 */
function QualityKeptNote({ plan, t }: { plan: SetupPlan; t: Translate }) {
  if (!plan.qualityKept) return null;
  return (
    <p className="es-verdict-text" data-testid="easy-setup-quality-kept">
      {plan.limitedBy === "memory"
        ? t("The quality stays as high as it can: lower settings would not fit more accounts, because each window uses about the same memory either way.")
        : t("The quality stays as high as it can: lower settings would not fit more accounts, because Windows sets aside about the same for each window either way.")}
    </p>
  );
}

/** A reserva ignorada e as janelas passam dela: podem fechar quando ela acabar. */
function ReserveIgnoredWarning({ t }: { t: Translate }) {
  return (
    <div className="es-warning" role="note" data-testid="easy-setup-reserve-ignored">
      <span aria-hidden="true" className="ui-dot" style={{ ["--dot" as string]: "var(--status-launching)" }} />
      <div className="es-warning-text">
        <p>
          {t("You chose to ignore the reserve limit: these windows need more than Windows can set aside (memory plus page file). When it runs out, Windows may close some Roblox windows. If auto-reconnect is on, it brings them back.")}
        </p>
      </div>
    </div>
  );
}

/** Abaixo de 20 FPS: a alt parada vai bem, andando fica travada. */
function LowFpsWarning({ plan, t }: { plan: SetupPlan; t: Translate }) {
  return (
    <div className="es-warning" role="note" data-testid="easy-setup-low-fps">
      <span aria-hidden="true" className="ui-dot" style={{ ["--dot" as string]: "var(--status-launching)" }} />
      <div className="es-warning-text">
        <p>
          {t("At {{fps}} FPS an account is fine standing still (AFK), but moving looks laggy and playing is hard. Fewer accounts get a smoother picture.", {
            fps: plan.tier.fps,
          })}
        </p>
      </div>
    </div>
  );
}

function Result({
  plan,
  maxResult,
  proPlanner,
  fastFlags,
  mainAccount,
  applier,
  resultRef,
  onPlanFor,
  lang,
  t,
}: {
  /** "Plan for 9 accounts": refaz o plano com o que cabe. */
  onPlanFor: (accounts: number) => void;
  plan: SetupPlan;
  /** "Find my maximum": o número seguro e o porquê. */
  maxResult: MaxResult | null;
  proPlanner: ProPlanner | null;
  fastFlags: boolean;
  mainAccount: Account | null;
  applier: EasySetupApply;
  resultRef: RefObject<HTMLHeadingElement | null>;
  lang: string;
  t: Translate;
}) {
  const headingId = useId();
  const mainName = mainAccount ? accountName(mainAccount) : null;
  // Reserva ignorada e as janelas passam dela: mais fechamentos são
  // esperados, então nada de "comfortably" nem "with room to spare"
  // (16/11/2026, pedido do dono).
  const pastSafe = plan.pastReserve;
  const verdict = plan.fits
    ? plan.accounts === 1
      ? t("This PC runs 1 account like this")
      : t("This PC runs {{count}} accounts like this", { count: plan.accounts })
    : pastSafe
      ? t("For {{count}} accounts, this PC holds about {{capacity}}", { count: plan.accounts, capacity: plan.comfortableCapacity })
      : t("For {{count}} accounts, this PC holds about {{capacity}} comfortably", {
          count: plan.accounts,
          capacity: plan.comfortableCapacity,
        });
  // Uma frase curta à vista; o resto vai no "Why?" (16/11/2026). O que acaba
  // primeiro sai no selo logo abaixo do título.
  const short = plan.fits
    ? pastSafe
      ? t("About {{capacity}} accounts open, past the safe limit.", { capacity: plan.comfortableCapacity })
      : plan.comfortableCapacity === 1
        ? t("About 1 account fits with room to spare.")
        : t("About {{capacity}} accounts fit with room to spare.", { capacity: plan.comfortableCapacity })
    : t("The settings below fit in as many as they can.");
  // "About 1.1 GB", não "about 1094 MB": a conta é estimativa. O que a janela
  // usa (perClientMb), não a fatia da RAM que caberia a ela (budgetMb).
  const roughly = (mb: number) => formatMemoryMb(mb >= 900 ? Math.round(mb / 102.4) * 102.4 : Math.round(mb / 50) * 50, lang);
  const detail = plan.fits
    ? plan.accounts === 1
      ? t("The account uses about {{size}} of memory.", { size: roughly(plan.perClientMb) })
      : t("Each account uses about {{size}} of memory, {{total}} for all {{count}}.", {
          size: roughly(plan.perClientMb),
          total: roughly(plan.plannedRamMb),
          count: plan.accounts,
        })
    : t("Past that, windows slow down or close when memory runs out.");
  const limitedBy = maxResult?.limitedBy ?? plan.limitedBy;
  const moreWhy = (
    <>
      <QualityKeptNote plan={plan} t={t} />
      <PageFileFitNote plan={plan} t={t} />
    </>
  );

  return (
    <section className="es-result" aria-labelledby={headingId} data-testid="easy-setup-result">
      <div className="es-verdict">
        {maxResult && proPlanner ? (
          <proPlanner.MaxVerdict result={maxResult} resultRef={resultRef} headingId={headingId} lang={lang} t={t} moreWhy={moreWhy} />
        ) : (
          <>
            <h2 id={headingId} ref={resultRef} tabIndex={-1} className="es-verdict-title" data-fits={plan.fits}>
              <span
                aria-hidden="true"
                className="ui-dot es-verdict-dot"
                style={{ ["--dot" as string]: plan.fits ? "var(--status-ingame)" : "var(--status-launching)" }}
              />
              {verdict}
            </h2>
            <LimitBadge limitedBy={limitedBy} reached={!plan.fits} t={t} />
            <p className="es-verdict-text" data-testid="easy-setup-verdict-short">
              {short}
            </p>
            <WhyDisclosure t={t}>
              <p className="es-verdict-text">{detail}</p>
              {moreWhy}
            </WhyDisclosure>
          </>
        )}
        {plan.preference === "extreme" && proPlanner ? (
          <proPlanner.ExtremeWarning plan={plan} lang={lang} t={t} />
        ) : plan.tier.fps < EASY_SETUP_LOW_FPS ? (
          <LowFpsWarning plan={plan} t={t} />
        ) : null}
        {plan.pastReserve ? <ReserveIgnoredWarning t={t} /> : null}
        {plan.measuredBasis ? (
          <p className="es-field-hint es-measured-basis" data-testid="easy-setup-measured-basis">
            {t("Based on {{hours}} measured on this PC, in {{count}} windows.", {
              hours: formatWindowHours(plan.measuredBasis.windowHours, lang),
              count: plan.measuredBasis.windows,
            })}
          </p>
        ) : null}
        <FitBar plan={plan} lang={lang} t={t} />
        <ReserveCauseNote plan={plan} lang={lang} t={t} />
        <PlanUsage plan={plan} limitedBy={limitedBy} lang={lang} t={t} />
        {!maxResult && !plan.fits && plan.comfortableCapacity < plan.accounts ? (
          <div className="es-verdict-actions">
            <Button size="sm" onClick={() => onPlanFor(plan.comfortableCapacity)} data-testid="easy-setup-plan-for-capacity">
              {plan.comfortableCapacity === 1
                ? t("Plan for 1 account instead")
                : t("Plan for {{count}} accounts instead", { count: plan.comfortableCapacity })}
            </Button>
          </div>
        ) : null}
        {plan.preference === "extreme" && proPlanner ? null : (
          <p className="es-verdict-source">
            {plan.estimate.source === "measured"
              ? t("Based on what Roblox windows used on this PC: about {{size}} each.", { size: formatMemoryMb(plan.estimate.clientMb, lang) })
              : t("Based on a typical Roblox window. Heavier games use more.")}
          </p>
        )}
      </div>

      {/* Grátis nas duas builds: o clique desde 05/12/2026, a eficiência
          extrema e as FastFlags de desempenho desde 07/12/2026. */}
      <EasySetupProApply
        plan={plan}
        mainUserId={mainAccount?.UserID ?? null}
        mainName={mainName}
        applier={applier}
        fastFlags={fastFlags}
        status={<UndoStrip applier={applier} lang={lang} placement="inline" />}
      />

      <ChangeList
        tone="neutral"
        heading={t("In Windows")}
        intro={t("MultiAlt never changes these for you. They help when many accounts run at once.")}
        rows={windowsChanges(plan, t, lang)}
      />
    </section>
  );
}

/** Onde vai a RAM: Windows e programas, as janelas do plano e o que sobra. */
function FitBar({ plan, lang, t }: { plan: SetupPlan; lang: string; t: Translate }) {
  const total = Math.max(1, plan.ramTotalMb);
  const over = plan.plannedRamMb > plan.usableRamMb;
  const windows = Math.min(plan.plannedRamMb, plan.usableRamMb);
  const free = Math.max(0, plan.usableRamMb - plan.plannedRamMb);
  const pct = (mb: number) => `${Math.max(0, Math.min(100, (mb / total) * 100))}%`;
  return (
    <div className="es-fit" data-over={over}>
      <div className="es-fit-bar" aria-hidden="true">
        <span className="es-fit-seg es-fit-reserve" style={{ width: pct(plan.reserveMb) }} />
        <span className="es-fit-seg es-fit-windows" style={{ width: pct(windows) }} />
        <span className="es-fit-seg es-fit-free" style={{ width: pct(free) }} />
      </div>
      <ul className="es-fit-legend">
        <li>
          <span className="es-fit-key es-fit-reserve" aria-hidden="true" />
          {t("Windows and other programs")} <b>{formatMemoryMb(plan.reserveMb, lang)}</b>
        </li>
        <li>
          <span className="es-fit-key es-fit-windows" aria-hidden="true" />
          {plan.accounts === 1 ? t("1 Roblox window") : t("{{count}} Roblox windows", { count: plan.accounts })}{" "}
          <b>{formatMemoryMb(plan.plannedRamMb, lang)}</b>
        </li>
        <li>
          {over ? (
            <span className="es-fit-short">
              {t("Short by {{size}}", { size: formatMemoryMb(plan.plannedRamMb - plan.usableRamMb, lang) })}
            </span>
          ) : (
            <>
              <span className="es-fit-key es-fit-free" aria-hidden="true" />
              {t("Room to spare")} <b>{formatMemoryMb(free, lang)}</b>
            </>
          )}
        </li>
      </ul>
    </div>
  );
}

/**
 * Memória sobrando na barra ao lado de "a reserva acaba primeiro": por quê.
 * Mora no "Why?" do resultado (16/11/2026).
 */
function PageFileFitNote({ plan, t }: { plan: SetupPlan; t: Translate }) {
  if (plan.limitedBy !== "pageFile" || plan.plannedRamMb > plan.usableRamMb) return null;
  return (
    <p className="es-verdict-text" data-testid="easy-setup-fit-pagefile-note">
      {t("Memory still has room, but each window also makes Windows set aside memory plus page file, and that runs out first. Past it, crashes get more likely.")}
    </p>
  );
}

/**
 * "Easy setup changed N settings" e o Desfazer, enquanto houver o que desfazer.
 * `top`: no alto da página, o que ficou de uma vez anterior. `inline`: ao lado
 * do botão, o resultado do clique de agora (quem clicou lá embaixo vê ali).
 */
export function UndoStrip({
  applier,
  lang,
  placement,
  resultShown = false,
}: {
  applier: EasySetupApply;
  lang: string;
  placement: "top" | "inline";
  /** No alto: com o resultado na tela, o clique de agora aparece ao lado do botão. */
  resultShown?: boolean;
}) {
  const t = useTr();
  const { undo, outcome, busy } = applier;
  if (placement === "top" ? resultShown && outcome !== null : outcome === null) return null;
  let message: string | null = null;
  if (outcome?.kind === "applied") {
    message =
      outcome.changes === 0
        ? t("Nothing to change: these settings were already set.")
        : outcome.changes === 1
          ? t("Applied 1 change. It takes effect the next time each account opens.")
          : t("Applied {{count}} changes. They take effect the next time each account opens.", { count: outcome.changes });
  } else if (outcome?.kind === "undone") {
    message =
      outcome.kept === 0
        ? t("Everything is back as it was.")
        : t("Put back. {{count}} settings you changed later stayed as you left them.", { count: outcome.kept });
  } else if (undo) {
    const count = undo.settings.length + undo.fields.length;
    const when = new Date(undo.appliedAt).toLocaleString(lang, { dateStyle: "medium", timeStyle: "short" });
    message =
      count === 1
        ? t("Easy setup changed 1 setting on {{when}}.", { when })
        : t("Easy setup changed {{count}} settings on {{when}}.", { count, when });
  }
  if (!message) return null;
  return (
    <div className={placement === "inline" ? "es-undo es-undo-inline" : "es-undo"} role="status" data-testid={`easy-setup-undo-${placement}`}>
      <span
        aria-hidden="true"
        className="ui-dot"
        style={{ ["--dot" as string]: outcome?.kind === "undone" ? "var(--status-idle)" : "var(--status-ingame)" }}
      />
      <span className="es-undo-text">{message}</span>
      {undo ? (
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void applier.revert()}>
          <RotateCcw size={13} strokeWidth={1.9} aria-hidden="true" />
          {t("Undo")}
        </Button>
      ) : null}
    </div>
  );
}
