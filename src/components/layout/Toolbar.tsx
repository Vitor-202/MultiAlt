import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  CheckSquare,
  ChevronDown,
  File as FileIcon,
  FileText,
  Globe,
  KeyRound,
  LayoutGrid,
  List,
  Layers,
  Package,
  PanelRight,
  Plus,
  RefreshCw,
  Search,
  Smartphone,
  UserPlus,
  X,
} from "lucide-react";
import { usePrompt } from "../../hooks/usePrompt";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { useAttentionCount } from "../../hooks/useAccountLiveState";
import { useStore } from "../../store";
import { ProBadge } from "../../upgrade/ProBadge";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { quickAddAccount } from "../../utils/quickAdd";
import { useAccountListView, type AccountListView } from "../accounts/accountListView";
import { useTr } from "../../i18n/text";
import { TourButton } from "../tour/TourButton";
import { StreamerModeButton } from "./StreamerModeButton";
import { Button } from "../ui/Button";
import { Tooltip } from "../ui/Tooltip";

function isTypingTarget(target: Element | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  return target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT";
}

interface AddEntry {
  key: string;
  label: string;
  icon: ReactNode;
  run: () => void;
  hint?: string;
  badge?: ReactNode;
  tour?: string;
}

/** A barra de cima da página de contas: filtro, seleção, visão e o menu Add. */
export function Toolbar() {
  const store = useStore();
  const t = useTr();
  const prompt = usePrompt();
  const attention = useAttentionCount();
  const [view, setView] = useAccountListView();
  const [addOpen, setAddOpen] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const addWrapRef = useRef<HTMLDivElement>(null);

  const { searchQuery, setSearchQuery, selectedIds, sidebarOpen, chooseGameOpen } = store;
  const selectedCount = selectedIds.size;
  const invalidCount = store.accounts.filter((account) => account.Valid === false).length;

  // Ctrl/Cmd+F e Ctrl/Cmd+K: focam o filtro, menos com outra caixa de texto em
  // uso ou com a Choose Game aberta (ela tem a própria busca).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey)) return;
      const key = event.key.toLowerCase();
      if (key !== "f" && key !== "k") return;
      if (chooseGameOpen) return;
      if (isTypingTarget(document.activeElement) && document.activeElement !== searchRef.current) return;
      event.preventDefault();
      searchRef.current?.focus();
      searchRef.current?.select();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [chooseGameOpen]);

  // O menu Add fecha com um clique fora dele e com Escape.
  useEffect(() => {
    if (!addOpen) return;
    const onDown = (event: MouseEvent) => {
      if (addWrapRef.current && !addWrapRef.current.contains(event.target as Node)) setAddOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [addOpen]);
  useEscapeStack(addOpen, () => setAddOpen(false));

  const openImport = (tab: "cookie" | "userpass" | "legacy" | "passwords") => {
    store.setImportDialogTab(tab);
    store.setImportDialogOpen(true);
  };

  const runQuickAdd = async () => {
    const text = await prompt(
      "Paste a .ROBLOSECURITY cookie — it signs in as that account, and you find it in your browser's DevTools › Application › Cookies on roblox.com — or type a username to add it without a session."
    );
    if (!text || !text.trim()) return;
    await quickAddAccount(text, store);
  };

  const openCreator = () => {
    openUpgradeDialog("account_creator");
  };

  const importEntries: AddEntry[] = [
    { key: "cookie", label: t("Import Cookie"), icon: <FileIcon size={14} />, run: () => openImport("cookie") },
    { key: "legacy", label: t("Bring in an old account file"), icon: <FileText size={14} />, run: () => openImport("legacy") },
    {
      key: "passwords",
      label: t("Import Passwords (CSV)"),
      icon: <KeyRound size={14} />,
      run: () => openImport("passwords"),
    },
  ];
  const signInEntries: AddEntry[] = [
    { key: "quick", label: t("Quick Add"), icon: <Plus size={14} />, run: () => void runQuickAdd() },
    {
      key: "browser",
      label: t("Browser Login"),
      icon: <Globe size={14} />,
      run: () => void store.openLoginBrowser(),
      tour: "add-browser-login",
    },
    { key: "userpass", label: t("User:Pass Login"), icon: <KeyRound size={14} />, run: () => openImport("userpass") },
    { key: "quicklogin", label: t("Quick Login"), icon: <Smartphone size={14} />, run: () => store.setQuickLoginOpen(true) },
  ];
  const newAccountEntries: AddEntry[] = [
    {
      key: "create",
      label: t("Fill sign-up form"),
      icon: <UserPlus size={14} />,
      run: openCreator,
      badge: <ProBadge feature="account_creator" />,
      hint: t("The app fills in Roblox's sign-up form for you. You solve the CAPTCHA, verify the account and press Create Account."),
    },
  ];
  const versionsEntry: AddEntry = {
    key: "versions",
    label: t("Roblox Versions"),
    icon: <Package size={14} />,
    run: () => store.setVersionsDialogOpen(true),
  };
  // Roblox Versions fecha o grupo de criar contas (sem linha própria), como antes.
  const sections = [signInEntries, importEntries, [...newAccountEntries, versionsEntry]];

  const pick = (entry: AddEntry) => {
    setAddOpen(false);
    entry.run();
  };

  const panelBlockedReason =
    selectedCount === 0
      ? t("Select an account to show its panel")
      : selectedCount > 1
        ? t("The panel shows one account at a time")
        : null;
  const panelLabel = panelBlockedReason ?? (sidebarOpen ? t("Hide panel") : t("Show panel"));
  const selectLabel = selectedCount > 0 ? t("Clear selection ({{count}})", { count: selectedCount }) : t("Select all");

  const viewOptions: { value: AccountListView; label: string; hint: string; icon: ReactNode }[] = [
    { value: "cards", label: t("Grid"), hint: t("Show the accounts as cards"), icon: <LayoutGrid size={14} /> },
    { value: "list", label: t("List"), hint: t("Show the accounts as a list"), icon: <List size={14} /> },
  ];

  return (
    <div
      data-testid="accounts-toolbar"
      className="@container flex shrink-0 items-center gap-2 border-b theme-border px-6 py-2.5"
    >
      <h1 className="me-3 shrink-0 text-[20px] font-extrabold leading-tight tracking-tight text-[color:var(--panel-fg)] @max-[40rem]:sr-only">
        {t("Accounts")}
      </h1>

      <div className="relative min-w-[8rem] max-w-[19rem] flex-1">
        <Search size={14} aria-hidden="true" className="pointer-events-none absolute start-3 top-1/2 -translate-y-1/2 theme-muted" />
        <input
          ref={searchRef}
          type="text"
          value={searchQuery}
          placeholder={t("Filter accounts...")}
          aria-label={t("Filter accounts...")}
          onChange={(e) => setSearchQuery(e.target.value)}
          onClick={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            if (e.key === "Escape" && searchQuery) {
              e.preventDefault();
              setSearchQuery("");
            }
          }}
          className="ui-field h-9 w-full ps-9 pe-14 text-[13px]"
        />
        <span className="absolute end-1.5 top-1/2 -translate-y-1/2">
          {searchQuery ? (
            <button
              type="button"
              aria-label={t("Clear search")}
              title={t("Clear search")}
              onClick={() => {
                setSearchQuery("");
                searchRef.current?.focus();
              }}
              className="grid h-6 w-6 place-items-center rounded theme-muted hover:text-[color:var(--panel-fg)]"
            >
              <X size={13} aria-hidden="true" />
            </button>
          ) : (
            <kbd aria-hidden="true" className="ui-kbd">
              Ctrl F
            </kbd>
          )}
        </span>
      </div>

      {attention > 0 ? (
        <Tooltip content={t("Needs attention")} side="bottom">
          <button
            type="button"
            data-testid="toolbar-attention"
            data-tour="toolbar-attention"
            onClick={() => store.setActivePage("session")}
            className="ui-chip inline-flex h-7 items-center gap-1.5 rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 text-[12px] text-amber-400"
          >
            <AlertTriangle size={13} aria-hidden="true" />
            <span>{attention === 1 ? t("1 needs attention") : t("{{count}} need attention", { count: attention })}</span>
          </button>
        </Tooltip>
      ) : null}

      {invalidCount > 0 ? (
        <Tooltip
          content={t(
            "Accounts whose saved session stopped working. Click to check them all again: read-only, it signs nothing out."
          )}
          side="bottom"
        >
          <button
            type="button"
            data-testid="toolbar-recheck-invalid"
            aria-label={t("Re-check {{label}}", {
              label: invalidCount === 1 ? t("1 signed out") : t("{{count}} signed out", { count: invalidCount }),
            })}
            onClick={() => void store.recheckInvalidAccounts()}
            className="inline-flex h-7 items-center gap-1.5 rounded-full border border-red-500/40 bg-red-500/10 px-2.5 text-[12px] text-red-400"
          >
            <RefreshCw size={13} aria-hidden="true" />
            <span aria-hidden="true">
              {invalidCount === 1 ? t("1 signed out") : t("{{count}} signed out", { count: invalidCount })}
            </span>
          </button>
        </Tooltip>
      ) : null}

      <div className="ms-auto flex shrink-0 items-center gap-1.5">
        <Tooltip content={selectLabel} side="bottom">
          <Button
            size="sm"
            variant="ghost"
            iconOnly={selectedCount === 0}
            aria-label={selectLabel}
            aria-pressed={selectedCount > 0}
            onClick={store.toggleSelectAll}
          >
            <CheckSquare size={15} aria-hidden="true" />
            {selectedCount > 0 ? <span aria-hidden="true">{selectedCount}</span> : null}
          </Button>
        </Tooltip>

        <StreamerModeButton />

        <div
          role="group"
          aria-label={t("Account view")}
          data-testid="toolbar-list-view"
          className="ui-seg"
        >
          {viewOptions.map((option) => (
            <Tooltip key={option.value} content={option.hint} side="bottom">
              <button
                type="button"
                aria-pressed={view === option.value}
                onClick={() => {
                  if (view !== option.value) setView(option.value);
                }}
                className="ui-seg-item"
              >
                <span aria-hidden="true">{option.icon}</span>
                <span className="@max-[64rem]:sr-only">{option.label}</span>
              </button>
            </Tooltip>
          ))}
        </div>

        <Tooltip content={panelLabel} side="bottom">
          <Button
            size="sm"
            variant="ghost"
            data-tour="toolbar-panel"
            aria-label={panelLabel}
            aria-pressed={panelBlockedReason ? undefined : sidebarOpen}
            disabled={panelBlockedReason !== null}
            onClick={() => store.setSidebarOpen(!sidebarOpen)}
          >
            <PanelRight size={15} aria-hidden="true" />
          </Button>
        </Tooltip>

        <span aria-hidden="true" className="mx-1 h-5 w-px shrink-0 bg-[var(--hairline-strong)]" />

        <TourButton tour="accounts" labelClassName="@max-[72rem]:sr-only" />

        <Tooltip content={t("Presets")} side="bottom">
          <Button
            size="sm"
            iconOnly
            data-tour="toolbar-presets"
            aria-label={t("Presets")}
            onClick={() => store.openPresetsDialog()}
          >
            <Layers size={15} aria-hidden="true" />
          </Button>
        </Tooltip>

        <div ref={addWrapRef} className="relative">
          <Button
            size="sm"
            variant="tinted"
            data-tour="toolbar-add"
            aria-haspopup="menu"
            aria-expanded={addOpen}
            onClick={() => setAddOpen((open) => !open)}
          >
            <Plus size={15} aria-hidden="true" />
            <span>{t("Add")}</span>
            <ChevronDown
              size={13}
              aria-hidden="true"
              data-testid="add-chevron"
              className={`transition-transform duration-150 ${addOpen ? "rotate-180" : ""}`}
            />
          </Button>

          {addOpen ? (
            <div className="absolute end-0 top-full z-50 mt-1.5 w-72 max-h-[calc(100vh-96px)] overflow-y-auto rounded-xl border theme-border bg-[var(--surface-popover)] p-1.5 shadow-xl animate-scale-in">
              {sections.map((entries, index) => (
                <div key={entries[0]?.key ?? index}>
                  {index > 0 ? <div role="separator" className="mx-2 my-1 h-px bg-white/10" /> : null}
                  {entries.map((entry) => (
                    <button
                      key={entry.key}
                      type="button"
                      data-tour={entry.tour}
                      onClick={() => pick(entry)}
                      className="flex w-full items-start gap-2.5 rounded-lg ps-3 pe-2 py-1.5 text-start text-[13px] text-[color:var(--panel-fg)] hover:bg-white/5"
                    >
                      <span aria-hidden="true" className="mt-0.5 shrink-0 theme-muted">
                        {entry.icon}
                      </span>
                      <span className="flex min-w-0 flex-col">
                        <span className="inline-flex items-center gap-1.5">
                          {entry.label}
                          {entry.badge}
                        </span>
                        {entry.hint ? <span className="text-[11px] leading-snug theme-muted">{entry.hint}</span> : null}
                      </span>
                    </button>
                  ))}
                </div>
              ))}
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
