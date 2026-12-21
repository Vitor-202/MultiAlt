import { useState, useRef, useEffect, useMemo } from "react";
import { useStore } from "../../store";
import { useConfirm, usePrompt } from "../../hooks/usePrompt";
import { useCopyCredentialWarning } from "../../hooks/useCopyCredentialWarning";
import { copyAccountSecret } from "../../utils/copySecret";
import { collectGroupNames, groupLabel } from "../../types";
import { accountInitial, accountLabel, hideAccountAvatar } from "../../utils/accountName";
import { tr, useTr } from "../../i18n/text";
import {
  Bot,
  ChevronDown,
  ChevronRight,
  ClipboardCopy,
  FileCheck,
  FolderInput,
  Gamepad2,
  KeyRound,
  RefreshCw,
  RotateCcw,
  Trash2,
  User,
  UserCheck,
  UserPlus,
  XCircle,
  Zap,
} from "lucide-react";
import type { Account } from "../../types";
import { Button } from "../ui/Button";
import { useAccountGuards } from "../accounts/useAccountGuards";
import { lockedGroupIn } from "../../utils/accountListPrefs";
import { useFitToViewport, useSidePopoverFit } from "../ui/fitToViewport";
import { ProLockedMenuItem } from "../../upgrade/ProLockedMenuItem";
// "Check Accounts" e "Make Friends" em lote: grátis desde 03/12/2026.
import { CheckAccountsMenuItem, MakeFriendsMenu } from "./BatchFreeActions";

/** Avatar da barra de baixo: a foto da conta, ou a inicial quando a foto não veio (ou os nomes estão ocultos). */
function BarAvatar({ account, size, ring = false }: { account: Account; size: number; ring?: boolean }) {
  const store = useStore();
  const url = store.avatarUrls?.get(account.UserID);
  const hidden = hideAccountAvatar(store);
  return (
    <span
      aria-hidden="true"
      className={`theme-avatar grid shrink-0 place-items-center overflow-hidden rounded-full bg-[var(--surface-raised)] text-[13px] font-bold text-[var(--ink-muted)] ${
        ring ? "shadow-[0_0_0_2px_var(--bar-bg)]" : ""
      }`}
      style={{ width: size, height: size }}
    >
      {!hidden && url ? (
        <img src={url} alt="" draggable={false} className="size-full object-cover" />
      ) : (
        accountInitial(account, store)
      )}
    </span>
  );
}

export function BottomActionBar() {
  const prompt = usePrompt();
  const confirm = useConfirm();
  const guards = useAccountGuards();
  const t = useTr();
  const store = useStore();
  const confirmCopyCredential = useCopyCredentialWarning();

  const [actionsOpen, setActionsOpen] = useState(false);
  const [groupMenuOpen, setGroupMenuOpen] = useState(false);
  const [friendMenuOpen, setFriendMenuOpen] = useState(false);
  const [friendBusy, setFriendBusy] = useState(false);
  const [followMenuOpen, setFollowMenuOpen] = useState(false);
  const [followBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const actionsRef = useRef<HTMLDivElement>(null);
  const actionsPopRef = useRef<HTMLDivElement>(null);
  const actionsListRef = useRef<HTMLDivElement>(null);

  const count = store.selectedIds.size;
  const isSingle = count === 1;
  const accounts = store.selectedAccounts;
  const checkProgress = store.accountCheckProgress;

  const bottingEnabled = store.settings?.General?.BottingEnabled === "true";
  const bottingActive = !!store.bottingStatus?.active;
  /**
   * A entrada do Auto Rejoin aparece mesmo com o toggle desligado: antes o recurso
   * só existia para quem já tinha ligado a opção, ou seja, ninguém descobria
   * que ele existe. Desligado, a linha explica o que o modo faz e manda para
   * Settings em vez de abrir um diálogo que não vai funcionar.
   */
  const showBottingButton = bottingEnabled || bottingActive;
  const bottingSummary = t(
    "Keeps a group of accounts in one server by closing and relaunching each client every few minutes. Needs Multi Roblox."
  );
  const bottingOffHint = t(
    "Keeps a group of accounts in one server by closing and relaunching each client every few minutes. Needs Multi Roblox. Auto Rejoin is off: turn it on in Settings › Keep in game."
  );
  const activeBottingIds = useMemo(
    () => new Set(store.bottingStatus?.userIds || []),
    [store.bottingStatus?.userIds]
  );
  const addableBottingIds = useMemo(
    () => accounts.map((a) => a.UserID).filter((id) => !activeBottingIds.has(id)),
    [accounts, activeBottingIds]
  );
  // "Restart Launched" vale só para as contas que este app abriu.
  const launchedSelectedIds = useMemo(
    () => accounts.map((a) => a.UserID).filter((id) => store.launchedByProgram.has(id)),
    [accounts, store.launchedByProgram]
  );

  // Mesma fonte que o resto do app (`collectGroupNames`): a cópia manual daqui
  // era a última sobrevivente depois que a sidebar de multi-seleção saiu.
  const allGroups = useMemo(() => collectGroupNames(store.accounts), [store.accounts]);

  // Janela baixa / zoom do Windows / muitos grupos: o menu e o submenu de
  // grupos cabem na janela e rolam por dentro (regra em fitToViewport.ts).
  useFitToViewport(
    actionsPopRef,
    actionsOpen,
    () => ({ anchor: actionsRef.current, placement: "above", offset: 8, scroller: actionsListRef.current }),
    [count, launchedSelectedIds.length, showBottingButton]
  );
  const groupMenu = useSidePopoverFit(groupMenuOpen, [allGroups.length]);

  // Close dropdown when clicking outside
  useEffect(() => {
    if (!actionsOpen && !groupMenuOpen && !friendMenuOpen && !followMenuOpen) return;
    function handler(e: MouseEvent) {
      if (actionsRef.current && !actionsRef.current.contains(e.target as Node)) {
        setActionsOpen(false);
        setGroupMenuOpen(false);
        setFriendMenuOpen(false);
        setFollowMenuOpen(false);
      }
    }
    document.addEventListener("mousedown", handler);
    return () => document.removeEventListener("mousedown", handler);
  }, [actionsOpen, groupMenuOpen, friendMenuOpen, followMenuOpen]);

  // Relato do dono (25/10/2026): com sessões inválidas, "nada acontecia" — o
  // erro de cada conta era engolido e só um toast de contagem passava.
  async function handleRefreshAll() {
    setActionsOpen(false);
    // Renovar o cookie desconecta a conta dos outros aparelhos (3.3.1): pergunta antes.
    const confirmed = await confirm(
      t("Renew the cookies of {{count}} account(s)? This signs each account out on every other device and browser.", {
        count: accounts.length,
      }),
      true
    );
    if (!confirmed) return;
    setRefreshing(true);
    try {
      await store.refreshCookies(accounts.map((a) => a.UserID));
    } finally {
      setRefreshing(false);
    }
  }

  /** Fecha o menu Actions e qualquer submenu aberto. */
  function closeMenus() {
    setActionsOpen(false);
    setGroupMenuOpen(false);
    setFriendMenuOpen(false);
    setFollowMenuOpen(false);
  }

  async function handleCheckTerms() {
    setActionsOpen(false);
    await store.checkTermsBatch(accounts.map((a) => a.UserID));
  }

  async function handleCopyCookies() {
    setActionsOpen(false);
    const withCookie = accounts.filter((a) => a.HasCookie).length;
    // Um clique punha o cookie de toda a seleção na área de transferência sem
    // dizer o que um cookie entrega nem quantas contas iam junto.
    if (!(await confirmCopyCredential("cookie", withCookie))) return;
    // Pelo backend: a tela não tem os cookies, só os ids. Fora do histórico do
    // Win+V e apagado sozinho em 30 s.
    try {
      const result = await copyAccountSecret(
        accounts.map((a) => a.UserID),
        "cookie"
      );
      store.setActionReport({
        kind: "copy-cookies",
        title: t("Copy cookies"),
        running: false,
        at: Date.now(),
        rows: accounts.map((a) =>
          a.HasCookie
            ? { userId: a.UserID, outcome: "ok" as const }
            : { userId: a.UserID, outcome: "skipped" as const, detail: t("No cookie saved for this account") }
        ),
        summary: result.clearsInSecs
          ? tr("Copied {{count}} cookies. Cleared from the clipboard in {{seconds}} s.", {
              count: result.count,
              seconds: result.clearsInSecs,
            })
          : tr("{{count}} cookies copied", { count: result.count }),
      });
    } catch {
      store.addToast(tr("Copying failed"));
    }
  }

  /** Grupo trancado (de origem ou destino): a lista não move, e diz por quê. */
  function lockedFor(group: string): boolean {
    const locked = lockedGroupIn(store.accounts, accounts.map((a) => a.UserID), store.lockedGroups ?? new Set(), group);
    if (!locked) return false;
    store.addToast(t("{{group}} is locked. Unlock it in its header to move accounts.", { group: groupLabel(locked, t) }));
    return true;
  }

  async function handleMoveToGroup(group: string) {
    setGroupMenuOpen(false);
    setActionsOpen(false);
    if (lockedFor(group)) return;
    await store.moveToGroup(accounts.map((a) => a.UserID), group, { report: true });
  }

  async function handleNewGroup() {
    setGroupMenuOpen(false);
    setActionsOpen(false);
    const name = await prompt("Name of the new group:");
    if (!name || !name.trim()) return;
    if (lockedFor(name.trim())) return;
    await store.moveToGroup(accounts.map((a) => a.UserID), name.trim(), { report: true });
  }

  async function handleAddToBotting() {
    setActionsOpen(false);
    if (!bottingActive) {
      store.addToast(t("Turn on Auto Rejoin first"));
      store.openBottingDialog();
      return;
    }
    if (addableBottingIds.length === 0) {
      store.addToast(t("Auto Rejoin already has every selected account"));
      return;
    }
    try {
      await store.addBottingAccounts(addableBottingIds, { report: true });
      for (const a of accounts) {
        if (activeBottingIds.has(a.UserID)) {
          store.patchActionRow({ userId: a.UserID, outcome: "already", detail: t("Auto Rejoin already has this account") });
        }
      }
    } catch (e) {
      store.addToast(t("The Auto Rejoin action on this account failed: {{error}}", { error: String(e) }));
    }
  }

  // Com o modo desligado o diálogo não adianta: leva direto para o toggle.
  function handleOpenBottingSettings() {
    setActionsOpen(false);
    store.addToast(t("Auto Rejoin is off — enable it in Settings › Keep in game."));
    store.openSettingsSection("keep-in-game");
  }

  async function handleRestartClients() {
    setActionsOpen(false);
    if (launchedSelectedIds.length === 0) {
      store.addToast(t("No launched clients to restart"));
      return;
    }
    if (!(await guards.confirmMainAccount(launchedSelectedIds, "restart"))) return;
    await store.restartRobloxClients(accounts.map((a) => a.UserID), { report: true });
  }

  async function handleRemoveAccounts() {
    setActionsOpen(false);
    const ids = accounts.map((a) => a.UserID);
    if (!guards.allowRemoveFromLockedGroups(ids)) return;
    // A conta principal entre as removidas: dito na mesma pergunta.
    const note = guards.mainAccountRemoveNote(ids);
    const question = tr("Type REMOVE to delete {{count}} account(s):", { count });
    const confirmed = await prompt(note ? `${note} ${question}` : question, "");
    if (confirmed?.trim().toUpperCase() !== "REMOVE") return;
    store.removeAccounts(accounts.map((a) => a.UserID), { report: true });
  }

  /**
   * Fecha todo cliente do Roblox, de qualquer conta: com o cliente da conta
   * principal aberto, pergunta antes (a seleção não importa aqui).
   */
  async function handleCloseEveryClient() {
    setActionsOpen(false);
    const open = store.accounts.filter((a) => store.launchedByProgram.has(a.UserID)).map((a) => a.UserID);
    if (!(await guards.confirmMainAccount(open, "close"))) return;
    store.killAllRobloxProcesses({ report: true });
  }

  function handleOpenChooseGame() {
    store.setChooseGameOpen(true);
  }

  function handleOpenAccountSettings() {
    store.setSidebarOpen(!store.sidebarOpen);
  }

  const singleAccount = isSingle ? accounts[0] : null;
  /**
   * Com o modo "Hidden" ligado a barra tem que esconder o nome igual à lista —
   * ela era o único lugar onde o nome real continuava aparecendo na tela.
   */
  const displayName = singleAccount ? accountLabel(singleAccount, store) : null;

  const friendLink = store.friendLinkState;
  const friendPhaseLabel =
    friendLink && friendLink.active && friendLink.total > 0
      ? t("Friends {{done}}/{{total}}", {
          done: friendLink.processed,
          total: friendLink.total,
        })
      : t("Linking friends...");

  const followRun = store.followUserState;
  const followPhaseLabel =
    followRun && followRun.active && followRun.total > 0
      ? t("Following {{done}}/{{total}}", { done: followRun.processed, total: followRun.total })
      : t("Following...");

  return (
    <div className="action-bar @container/bar relative shrink-0 flex items-center gap-2 px-6 h-[66px]">
      {/* Quem está selecionado */}
      <div className="flex min-w-0 flex-1 items-center gap-3">
        {isSingle && singleAccount ? (
          <BarAvatar account={singleAccount} size={40} />
        ) : (
          <span className="flex shrink-0 items-center ps-1">
            {accounts.slice(0, 3).map((a, i) => (
              <span key={a.UserID} className={i > 0 ? "-ms-3" : undefined}>
                <BarAvatar account={a} size={32} ring />
              </span>
            ))}
          </span>
        )}
        {isSingle && displayName ? (
          <div className="min-w-0">
            <div className="text-[14px] font-bold text-[var(--panel-fg)] truncate">{displayName}</div>
            <div className="text-[12px] theme-muted truncate">{t("1 account selected")}</div>
          </div>
        ) : (
          <div className="min-w-0">
            <div className="text-[14px] font-bold text-[var(--panel-fg)] truncate">
              {t("{{count}} accounts selected", { count })}
            </div>
            <div className="text-[12px] theme-muted truncate">
              {t("Ctrl+click to toggle · Shift+click for range · Ctrl+A for all")}
            </div>
          </div>
        )}
      </div>

      {/* Deselect */}
      <Button variant="ghost" onClick={store.deselectAll}>
        {t("Clear")}
      </Button>

      {/* Account Settings (single only) */}
      {isSingle && (
        <Button
          onClick={handleOpenAccountSettings}
          aria-pressed={store.sidebarOpen}
          title={t("Account settings: alias, description, tools")}
        >
          <User size={16} strokeWidth={1.8} className="text-[var(--ink-muted)]" />
          {/* Na largura mínima o rótulo cede (fica para o leitor de tela e o
              `title`): era ele ou o "1 account selected" quebrando em duas linhas. */}
          <span className="@max-[760px]/bar:sr-only">{t("Account")}</span>
        </Button>
      )}

      {/* Actions dropdown (multi — or single with batch ops) */}
      <div className="relative" ref={actionsRef}>
        <Button
          onClick={() => {
            setActionsOpen((v) => !v);
            setGroupMenuOpen(false);
          }}
          aria-expanded={actionsOpen}
        >
          <Zap size={16} strokeWidth={1.8} className="text-[var(--ink-muted)]" />
          {friendBusy
            ? friendPhaseLabel
            : followBusy
              ? followPhaseLabel
              : refreshing
              ? t("Refreshing...")
              : checkProgress
                ? t("Checking {{done}}/{{total}}...", checkProgress)
                : t("Actions")}
          <ChevronDown
            size={14}
            strokeWidth={2}
            className={`-ms-0.5 -me-1 text-[var(--ink-muted)] transition-transform duration-150 ${actionsOpen ? "rotate-180" : ""}`}
          />
        </Button>

        {actionsOpen && (
          <div ref={actionsPopRef} className="ui-popover rounded-xl absolute bottom-full mb-2 end-0 z-30 p-1.5 w-64 animate-scale-in">
            {/* Lista que rola; os submenus (grupos, amigos, seguir) se posicionam
                pelo popover e saem dela — por isso os invólucros não são `relative`. */}
            <div ref={actionsListRef} className="ui-menu-scroll">
            <div className="ui-menu-heading">{t("Batch Actions")}</div>

            <button
              onClick={handleRefreshAll}
              disabled={refreshing}
              className="ui-menu-item"
            >
              <RefreshCw size={15} strokeWidth={1.8} />
              {refreshing ? t("Refreshing...") : t("Renew cookies ({{count}})", { count })}
            </button>

            {/* Ideia 9: sessão e banimento, só leitura. Grátis desde 03/12/2026. */}
            <CheckAccountsMenuItem accounts={accounts} count={count} onClose={closeMenus} />

            {/* Acordos atualizados (Termos / Privacidade): só lê; o aceite é na janela. */}
            <button
              onClick={handleCheckTerms}
              disabled={store.termsChecking}
              className="ui-menu-item items-start"
            >
              <FileCheck size={15} strokeWidth={1.8} className="mt-0.5" />
              <span className="min-w-0">
                {t("Check Terms ({{count}})", { count })}
                <span className="ui-hint block">
                  {t("Which accounts have updated terms to accept. Read-only.")}
                </span>
              </span>
            </button>

            <button
              onClick={handleCopyCookies}
              className="ui-menu-item"
            >
              <ClipboardCopy size={15} strokeWidth={1.8} />
              {t("Copy every cookie")}
            </button>

            {/* Make Friends: grátis desde 03/12/2026. Follow a user: PRO (`batch_actions`). */}
            {count >= 2 && (
              <MakeFriendsMenu
                accounts={accounts}
                count={count}
                open={friendMenuOpen}
                onToggle={() => setFriendMenuOpen((v) => !v)}
                busy={friendBusy}
                busyLabel={friendPhaseLabel}
                setBusy={setFriendBusy}
                onClose={closeMenus}
              />
            )}

            {(
              <ProLockedMenuItem
                feature="batch_actions"
                testId="pro-locked-follow"
                icon={<UserCheck size={15} strokeWidth={1.8} />}
                label={t("Follow a user ({{count}})", { count })}
                onOpen={closeMenus}
              />
            )}

            {/* Move to Group submenu */}
            <div>
              <button
                ref={groupMenu.anchorRef}
                onClick={() => setGroupMenuOpen((v) => !v)}
                aria-expanded={groupMenuOpen}
                className="ui-menu-item"
              >
                <FolderInput size={15} strokeWidth={1.8} />
                <span className="flex-1 min-w-0 truncate">{t("Move to a group")}</span>
                <ChevronRight size={14} strokeWidth={2} className={`transition-transform ${groupMenuOpen ? "rotate-180" : ""}`} />
              </button>
              {groupMenuOpen && (
                <div ref={groupMenu.boxRef} className="ui-popover rounded-xl absolute bottom-0 end-full z-40 p-1.5 w-52 animate-scale-in">
                  {allGroups.map((g) => (
                    <button
                      key={g}
                      onClick={() => void handleMoveToGroup(g)}
                      className="ui-menu-item"
                    >
                      <span className="truncate">{groupLabel(g, t)}</span>
                    </button>
                  ))}
                  <div className="ui-menu-sep" />
                  <button
                    onClick={() => void handleNewGroup()}
                    className="ui-menu-item theme-accent"
                  >
                    {t("+ Create group...")}
                  </button>
                </div>
              )}
            </div>

            {launchedSelectedIds.length > 0 && (
              <button
                onClick={handleRestartClients}
                className="ui-menu-item"
              >
                <RotateCcw size={15} strokeWidth={1.8} />
                {t("Restart Launched ({{count}})", { count: launchedSelectedIds.length })}
              </button>
            )}

            {showBottingButton ? (
              <>
                <button
                  onClick={() => { setActionsOpen(false); store.openBottingDialog(); }}
                  title={bottingSummary}
                  className="ui-menu-item"
                >
                  <Bot size={15} strokeWidth={1.8} />
                  {t("Go to Auto Rejoin")}
                </button>
                {bottingActive && addableBottingIds.length > 0 && (
                  <button
                    onClick={handleAddToBotting}
                    className="ui-menu-item"
                  >
                    <UserPlus size={15} strokeWidth={1.8} />
                    {t("Add to Auto Rejoin ({{count}})", { count: addableBottingIds.length })}
                  </button>
                )}
              </>
            ) : (
              <>
                <button
                  onClick={handleOpenBottingSettings}
                  title={bottingSummary}
                  className="ui-menu-item theme-muted"
                >
                  <Bot size={15} strokeWidth={1.8} />
                  <span className="flex-1">{t("Auto Rejoin")}</span>
                  <span className="text-[11px] font-bold uppercase tracking-[0.06em]">{t("Off")}</span>
                </button>
                <div className="px-2.5 pb-1.5 text-[12px] leading-snug text-[var(--ink-muted)]">
                  {bottingOffHint}
                </div>
              </>
            )}

            {/* Troca de senha/e-mail de várias contas: PRO (`batch_actions`). A de
                uma conta só, no painel da conta, continua grátis. */}
            {(
              <ProLockedMenuItem
                feature="batch_actions"
                testId="pro-locked-bulk-credentials"
                icon={<KeyRound size={15} strokeWidth={1.8} />}
                label={t("Change password / email...")}
                onOpen={closeMenus}
              />
            )}

            <button
              onClick={() => void handleCloseEveryClient()}
              className="ui-menu-item ui-menu-warn"
            >
              <XCircle size={15} strokeWidth={1.8} />
              {t("Close every Roblox client")}
            </button>

            <div className="ui-menu-sep" />

            <button
              onClick={handleRemoveAccounts}
              className="ui-menu-item ui-menu-danger"
            >
              <Trash2 size={15} strokeWidth={1.8} />
              {t("Remove ({{count}})", { count })}
            </button>
            </div>
          </div>
        )}
      </div>

      {/* O caminho de jogar: o único botão com o degradê da marca, e o maior da tela. */}
      <Button
        variant="brand"
        size="hero"
        onClick={handleOpenChooseGame}
        data-tour="choose-game-button"
        className="ms-2"
      >
        <Gamepad2 size={22} strokeWidth={2} aria-hidden="true" />
        {isSingle ? t("Choose Game") : t("Choose Game ({{count}})", { count })}
      </Button>
    </div>
  );
}
