import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { enable as enableAutostart, disable as disableAutostart } from "@tauri-apps/plugin-autostart";
import { RotateCcw, Search, X } from "lucide-react";
import { useSettings } from "../../hooks/useSettings";
import { Button } from "../ui/Button";
import { ResetSettingsDialog } from "../settings/ResetSettingsDialog";
import { TabContent } from "../settings/TabContent";
import { NAV_GROUP_LABEL, SETTINGS_TABS, type TabId } from "../settings/tabs";
import { openSettingsGroup } from "../settings/SettingsGroup";
import { collectSettingsEntries, searchSettings, type SettingsSearchResult } from "../settings/settingsSearch";
import { SETTINGS_RESULTS_ID, SettingsSearchResults, settingsResultId } from "../settings/SettingsSearchResults";
import { useTr } from "../../i18n/text";
import i18n from "../../i18n";
import { useStore } from "../../store";
import { PageShell } from "./PageShell";

interface SettingsPageProps {
  active: boolean;
  onLeave: () => void;
  /** Called once each time the page is left (the store reloads its copy). */
  onSettingsChanged?: () => void;
  /** Privacy › "Set up encryption" hands over to the app's setup screen. */
  onRequestEncryptionSetup?: () => void;
}

/** Quanto o "Undo" do reset fica oferecido (o mesmo da remoção de contas). */
const UNDO_RESET_TOAST_MS = 10_000;

/** Quanto a linha achada pela busca fica destacada. */
const FOUND_HIGHLIGHT_MS = 1_800;

/** Teto da lista de resultados (o resto não ajuda a achar nada). */
const MAX_RESULTS = 60;

/** Frase da tela → chave em inglês, por idioma (o catálogo do i18n ao contrário). */
const englishByLanguage = new Map<string, Map<string, string>>();

function toEnglish(text: string): string {
  const language = i18n.language ?? "en";
  if (language.startsWith("en")) return "";
  let map = englishByLanguage.get(language);
  if (!map) {
    map = new Map();
    const bundle = (i18n.getResourceBundle?.(language, "translation") ?? {}) as Record<string, unknown>;
    for (const [key, value] of Object.entries(bundle)) {
      if (typeof value === "string") map.set(value, key);
    }
    englishByLanguage.set(language, map);
  }
  return map.get(text) ?? "";
}

/** O que recebe o foco numa linha achada: o controle dela, ou a própria linha. */
function focusTargetOf(row: HTMLElement): HTMLElement {
  if (row.getAttribute("role") === "switch") return row;
  const control = row.querySelector<HTMLElement>(
    'input:not([disabled]), select:not([disabled]), textarea:not([disabled]), button:not([disabled]), [role="switch"], [tabindex]:not([tabindex="-1"])'
  );
  if (control) return control;
  row.setAttribute("tabindex", "-1");
  return row;
}

/** Resposta de `reset_settings_to_default` / `undo_settings_reset`. */
interface SettingsResetReport {
  /** `Section.Key` de cada chave que mudou. */
  changed: string[];
  restartNeeded: boolean;
}

/**
 * Página Settings. As abas do antigo modal (que mal cabiam numa linha de
 * 780 px) viraram uma lista vertical à esquerda do conteúdo; o conteúdo tem
 * teto de largura para as linhas de ajuda não esticarem até a borda da janela.
 * Desenho (redesign 12/11/2026): classes `set-*` do index.css e as peças de
 * components/settings/settingsLayout.tsx.
 *
 * Fica montada o tempo todo, como o modal ficava: `active` só decide se
 * aparece. Ao entrar, recarrega as settings; ao sair, avisa a store
 * (`onSettingsChanged`) — o mesmo que o "Done" do modal fazia.
 */
export function SettingsPage({
  active,
  onLeave,
  onRequestEncryptionSetup,
  onSettingsChanged,
}: SettingsPageProps) {
  const t = useTr();
  const s = useSettings();
  const store = useStore();
  const [activeTab, setActiveTab] = useState<TabId>("home");
  const sectionRequest = store.settingsSectionRequest;
  const scrollRef = useRef<HTMLDivElement>(null);
  const wasActiveRef = useRef(false);
  const onSettingsChangedRef = useRef(onSettingsChanged);
  onSettingsChangedRef.current = onSettingsChanged;
  const [resetOpen, setResetOpen] = useState(false);
  const [resetBusy, setResetBusy] = useState(false);
  const [query, setQuery] = useState("");
  const [activeResult, setActiveResult] = useState(0);
  const [foundRow, setFoundRow] = useState<HTMLElement | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const searching = query.trim().length > 0;

  /**
   * Depois do reset (ou do Undo): relê a página e as settings do app inteiro —
   * tamanho da interface e o resto valem na hora, como numa troca comum — e
   * acerta o "Run on Windows Startup", que além da chave mexe no autostart.
   */
  const applyReport = async (report: SettingsResetReport) => {
    await s.load();
    await store.reloadSettings();
    if (report.changed.includes("General.StartOnPCStartup")) {
      const all = await invoke<Record<string, Record<string, string>>>("get_all_settings").catch(() => null);
      const on = all?.General?.StartOnPCStartup === "true";
      await (on ? enableAutostart() : disableAutostart()).catch(() => {});
    }
  };

  const undoReset = async () => {
    try {
      await s.flush();
      const report = await invoke<SettingsResetReport>("undo_settings_reset");
      await applyReport(report);
      store.addToast(t("Settings restored"), "success");
    } catch (e) {
      store.addToast(t("Could not undo the reset: {{error}}", { error: String(e) }), "error");
    }
  };

  const confirmReset = async () => {
    setResetBusy(true);
    try {
      // Gravação que ainda esperava o debounce não pode cair por cima do padrão.
      await s.flush();
      const report = await invoke<SettingsResetReport>("reset_settings_to_default");
      setResetOpen(false);
      await applyReport(report);
      if (report.changed.length === 0) {
        store.addToast(t("Settings were already at default"), "info");
        return;
      }
      store.addToast(
        report.restartNeeded
          ? t("Settings reset to default. Web server changes apply after restarting the app.")
          : t("Settings reset to default"),
        "success",
        {
          action: { label: t("Undo"), run: () => void undoReset() },
          durationMs: UNDO_RESET_TOAST_MS,
        }
      );
    } catch (e) {
      setResetOpen(false);
      store.addToast(t("Could not reset the settings: {{error}}", { error: String(e) }), "error");
    } finally {
      setResetBusy(false);
    }
  };

  useEffect(() => {
    if (active) {
      wasActiveRef.current = true;
      void s.load();
      return;
    }
    if (wasActiveRef.current) {
      wasActiveRef.current = false;
      onSettingsChangedRef.current?.();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  // Outra tela pediu uma seção (`store.openSettingsSection`): o Auto Rejoin
  // desligado leva a Keep in game, o CAPTCHA do login a Accounts.
  useEffect(() => {
    if (sectionRequest && SETTINGS_TABS.some((tab) => tab.id === sectionRequest.section)) {
      setActiveTab(sectionRequest.section);
    }
  }, [sectionRequest]);

  useEffect(() => {
    scrollRef.current?.scrollTo?.({ top: 0 });
  }, [activeTab]);

  // Ctrl+F (Cmd+F) na página leva à busca.
  useEffect(() => {
    if (!active) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "f") {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active]);

  // Opção escolhida na busca: a seção já trocou; rola até a linha, destaca e foca o controle.
  useEffect(() => {
    if (!foundRow) return;
    const row = foundRow;
    let timer: number | undefined;
    const frame = requestAnimationFrame(() => {
      const reduceMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
      row.scrollIntoView?.({ block: "center", behavior: reduceMotion ? "auto" : "smooth" });
      focusTargetOf(row).focus({ preventScroll: true });
      row.classList.add("set-row-found");
      timer = window.setTimeout(() => row.classList.remove("set-row-found"), FOUND_HIGHLIGHT_MS);
      setFoundRow(null);
    });
    return () => {
      cancelAnimationFrame(frame);
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [foundRow]);

  // As opções são lidas da tela uma vez quando a busca começa (e de novo se o
  // idioma mudar), não a cada tecla.
  const entries = useMemo(() => {
    if (!active || !searching || !scrollRef.current) return [];
    return collectSettingsEntries(
      scrollRef.current,
      (id) => t(SETTINGS_TABS.find((tab) => tab.id === id)?.label ?? id),
      toEnglish
    );
    // `t` muda junto com o idioma; as seções já estão montadas.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, searching, i18n.language, s.loaded]);

  const results = useMemo<SettingsSearchResult[]>(
    () => (searching ? searchSettings(entries, query).slice(0, MAX_RESULTS) : []),
    [entries, searching, query]
  );

  const pickResult = (result: SettingsSearchResult) => {
    setQuery("");
    setActiveResult(0);
    setActiveTab(result.entry.tabId as TabId);
    // Linha num subgrupo fechado: abre o grupo antes de rolar até ela.
    if (scrollRef.current) openSettingsGroup(scrollRef.current, result.entry.element);
    setFoundRow(result.entry.element);
  };

  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      if (query) {
        event.preventDefault();
        event.stopPropagation();
        setQuery("");
      }
      return;
    }
    if (!searching || results.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActiveResult((index) => (index + 1) % results.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActiveResult((index) => (index - 1 + results.length) % results.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      pickResult(results[Math.min(activeResult, results.length - 1)]);
    }
  };

  useEffect(() => {
    document.getElementById(settingsResultId(activeResult))?.scrollIntoView?.({ block: "nearest" });
  }, [activeResult]);

  if (!active) return null;

  const current = SETTINGS_TABS.find((tab) => tab.id === activeTab) ?? SETTINGS_TABS[0];

  return (
    <PageShell
      title={t("Settings")}
      description={t("Every change is saved right away")}
      onLeave={onLeave}
      dataTour="settings-page"
      tour="settings"
      actions={
        <>
          <div className="set-search" role="search">
            <Search size={14} strokeWidth={2.2} aria-hidden="true" className="set-search-icon" />
            <input
              ref={searchRef}
              type="text"
              role="combobox"
              aria-expanded={searching && results.length > 0}
              aria-controls={SETTINGS_RESULTS_ID}
              aria-autocomplete="list"
              aria-activedescendant={searching && results.length > 0 ? settingsResultId(activeResult) : undefined}
              aria-label={t("Search settings")}
              placeholder={t("Search settings")}
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setActiveResult(0);
              }}
              onKeyDown={onSearchKey}
              spellCheck={false}
              autoComplete="off"
              disabled={!s.loaded}
              data-tour="settings-search"
              className="set-search-input"
            />
            {query ? (
              <button
                type="button"
                className="set-search-clear"
                aria-label={t("Clear search")}
                title={t("Clear search")}
                onClick={() => {
                  setQuery("");
                  searchRef.current?.focus();
                }}
              >
                <X size={13} strokeWidth={2.2} aria-hidden="true" />
              </button>
            ) : null}
          </div>
          {s.saving ? (
            <span className="text-[12px] font-medium text-[var(--ink-muted)] animate-pulse" role="status">
              {t("saving...")}
            </span>
          ) : null}
          <Button
            size="sm"
            variant="secondary"
            onClick={() => setResetOpen(true)}
            disabled={!s.loaded || resetBusy}
            title={t("Put the options on this page back to their defaults")}
            data-tour="settings-reset"
          >
            <RotateCcw size={13} strokeWidth={2.2} aria-hidden="true" />
            {t("Reset to default")}
          </Button>
        </>
      }
      bodyClassName="flex set-shell"
    >
      {/* Navegação das seções: o dia a dia em cima, as técnicas no grupo
          "Advanced". Na área estreita vira só ícones (index.css, `@container
          settings`) — o nome continua no `aria-label` e na dica. */}
      <nav aria-label={t("Settings sections")} data-tour="settings-sections" className="set-nav">
        <ul className="set-nav-list">
          {SETTINGS_TABS.map((tab, index) => {
            const selected = tab.id === current.id;
            const label = t(tab.label);
            // Primeira seção técnica: abre o grupo "Advanced", separado do dia a dia.
            const opensAdvanced = tab.advanced === true && SETTINGS_TABS[index - 1]?.advanced !== true;
            // Primeira seção de cada grupo do dia a dia (Play, You, App): o título dele.
            const opensGroup = tab.group !== undefined && SETTINGS_TABS[index - 1]?.group !== tab.group;
            return (
              <li key={tab.id}>
                {opensGroup && tab.group && <div className="set-nav-heading">{t(NAV_GROUP_LABEL[tab.group])}</div>}
                {opensAdvanced && <div className="set-nav-heading">{t("Advanced")}</div>}
                <button
                  type="button"
                  onClick={() => {
                    setActiveTab(tab.id);
                    setQuery("");
                  }}
                  aria-current={selected && !searching ? "true" : undefined}
                  aria-label={label}
                  title={label}
                  data-tour={`settings-section-${tab.id}`}
                  className="set-nav-item"
                >
                  <span aria-hidden="true" className="set-nav-icon">
                    {tab.icon}
                  </span>
                  <span aria-hidden="true" className="set-nav-label">
                    {label}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      </nav>

      <div ref={scrollRef} data-tour="settings-content" className="set-content">
        {/* Formulário: texto à esquerda, controle à direita. Esticado na
            janela de um monitor 4K, o controle ia parar longe do rótulo —
            fica numa medida confortável, um pouco mais larga em tela grande. */}
        <div className="set-content-inner mx-auto max-w-[760px] 2xl:max-w-[920px]">
          {searching ? (
            <SettingsSearchResults
              query={query}
              results={results}
              activeIndex={activeResult}
              onPick={pickResult}
              onHover={setActiveResult}
            />
          ) : null}
          {/* A busca lê as opções daqui: as seções continuam montadas por baixo dos resultados. */}
          <div hidden={searching}>
            <h2 className="set-title">{t(current.label)}</h2>
            <TabContent
              activeTab={current.id}
              loaded={s.loaded}
              onRequestEncryptionSetup={onRequestEncryptionSetup}
              onRequestReset={() => setResetOpen(true)}
              s={s}
            />
          </div>
        </div>
      </div>
      <ResetSettingsDialog
        open={resetOpen}
        busy={resetBusy}
        onCancel={() => setResetOpen(false)}
        onConfirm={() => void confirmReset()}
      />
    </PageShell>
  );
}
