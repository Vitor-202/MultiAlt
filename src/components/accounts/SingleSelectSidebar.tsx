import { AccountGroupDefaultsSection } from "./AccountGroupDefaultsSection";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Globe, LayoutList, Server, Users, Wrench } from "lucide-react";
import { useStore } from "../../store";
import { useTr } from "../../i18n/text";
import { MAX_ALIAS_LENGTH, type Account } from "../../types";
import { accountLabel } from "../../utils/accountName";
import { moderationBadge, moderationLabel } from "../../utils/moderation";
import { usePrompt } from "../../hooks/usePrompt";
import { launchSettingsNotices } from "../../utils/launchSettingsNotice";
import { ClientHealthNote, WrongAccountNote } from "../session/ClientHealthNote";
import { Select } from "../ui/Select";
import type { VersionEntry } from "../settings/versions/versionsShared";
import { AccountAvatar } from "./AccountAvatar";
import { AccountHistory } from "./AccountHistory";
import { AccountPanelResizeHandle, useAccountPanelWidth } from "./AccountPanelResizeHandle";
import { SidebarSection } from "./SidebarSection";
import { AccountLaunchOverrides } from "./AccountLaunchOverrides";
import { StatusBadge, STATUS_COLORS } from "./StatusBadge";
import { AccountReportCard } from "./AccountReportCard";
import { AccountQuickToggles } from "./AccountQuickToggles";
import { AccountWindowSection } from "../window-management/AccountWindowSection";
import { UsageLine } from "./AccountUsage";
import { useAccountReport } from "./accountReportStore";
import type { AccountReport } from "../../utils/accountReport";

// As exceções de launch por conta são grátis nas duas builds desde 05/12/2026
// (foram PRO de 13/11 a 05/12). O relatório da conta ("Check account") é
// grátis desde 03/12/2026.

function versionOptionLabel(entry: VersionEntry): string {
  if (entry.userLabel) return entry.userLabel;
  if (entry.displayVersion) return `${entry.channel} · ${entry.displayVersion}`;
  return `${entry.channel} · ${entry.versionHash.slice(8, 16)}`;
}

/** As builds instaladas, relidas quando uma instalação termina. */
function useInstalledVersions(reloadKey: number): VersionEntry[] {
  const [list, setList] = useState<VersionEntry[]>([]);
  const [bump, setBump] = useState(0);

  useEffect(() => {
    let alive = true;
    invoke<VersionEntry[]>("versions_list_installed")
      .then((entries) => {
        if (alive) setList(Array.isArray(entries) ? entries : []);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [reloadKey, bump]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let alive = true;
    try {
      listen<{ stage?: string }>("version-install-progress", (event) => {
        if (event.payload?.stage === "ready") setBump((n) => n + 1);
      })
        .then((unlisten) => {
          if (alive) stop = unlisten;
          else unlisten();
        })
        .catch(() => {});
    } catch {
      // Fora do Tauri não há eventos: a lista fica a da abertura.
    }
    return () => {
      alive = false;
      stop?.();
    };
  }, []);

  return list;
}

function RobuxChip({ account }: { account: Account }) {
  const store = useStore();
  const enabled = store.showRobux;
  const [robux, setRobux] = useState<number | null>(null);

  // Leitura direta (sem renovar a sessão), a cada conta mostrada; erro só
  // deixa o saldo de fora.
  useEffect(() => {
    setRobux(null);
    if (!enabled) return;
    let alive = true;
    invoke<number>("get_robux", { userId: account.UserID })
      .then((value) => {
        if (alive && typeof value === "number") setRobux(value);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [enabled, account.UserID]);

  if (!enabled || robux === null) return null;
  return (
    <span data-testid="account-robux" className="acct-chip-robux">
      <span className="acct-chip-robux-mark">R$</span>{" "}
      {store.hideUsernames ? "****" : robux.toLocaleString("en-US")}
    </span>
  );
}

/**
 * E-mail e 2FA no cabeçalho (lote RAM+, onda 1): o que o último relatório da
 * conta leu. Sem relatório (ou com a leitura que falhou), nada.
 */
function SecurityChips({ report }: { report: AccountReport | null }) {
  const t = useTr();
  if (!report) return null;
  const email = report.email.value;
  const twoStep = report.twoStep.value;
  const chips: { key: string; text: string; ok: boolean }[] = [];
  if (email) {
    chips.push({
      key: "email",
      ok: email.present && email.verified,
      text: !email.present ? t("No email") : email.verified ? t("Email verified") : t("Email not verified"),
    });
  }
  if (twoStep) chips.push({ key: "2fa", ok: twoStep.enabled, text: twoStep.enabled ? t("2FA on") : t("2FA off") });
  if (chips.length === 0) return null;
  return (
    <>
      {chips.map((chip) => (
        <span
          key={chip.key}
          data-testid={`account-chip-${chip.key}`}
          className={`ui-chip ${chip.ok ? "acct-chip-ok" : ""}`}
          title={t("From the last account report")}
        >
          {chip.text}
        </span>
      ))}
    </>
  );
}

/** O painel de uma conta: cabeçalho, verificações, ferramentas, versão, apelido, notas e histórico. */
export function SingleSelectSidebar() {
  const store = useStore();
  const t = useTr();
  const prompt = usePrompt();
  const account = store.selectedAccount;
  const panelRef = useRef<HTMLElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const panelWidth = useAccountPanelWidth(panelRef);

  const [aliasDraft, setAliasDraft] = useState(account?.Alias ?? "");
  const [notesDraft, setNotesDraft] = useState(account?.Description ?? "");
  const shownUserId = account?.UserID ?? null;
  // Avisos do último launch (gráficos não gravados, launch pelo handler do Roblox).
  const settingsNotices = shownUserId == null ? [] : launchSettingsNotices(store.launchLogs, shownUserId);
  const [versionsKey, setVersionsKey] = useState(0);

  // Outra conta no painel: campos com os valores dela, rolagem no topo e a
  // lista de versões pedida de novo.
  const lastUserId = useRef(shownUserId);
  useEffect(() => {
    if (lastUserId.current === shownUserId) return;
    lastUserId.current = shownUserId;
    setAliasDraft(account?.Alias ?? "");
    setNotesDraft(account?.Description ?? "");
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
    setVersionsKey((n) => n + 1);
  }, [shownUserId, account]);

  const versions = useInstalledVersions(versionsKey);
  const report = useAccountReport(account?.UserID ?? 0);

  if (!account) return null;

  const hidden = store.hideUsernames;
  const name = accountLabel(account, store);
  const hasAlias = Boolean(account.Alias?.trim());
  const showPresence = store.settings?.General?.ShowPresence === "true";
  const presence = store.presenceByUserId.get(account.UserID) ?? 0;
  const moderation = store.moderationByUserId.get(account.UserID);
  const modKind = moderationBadge(moderation);
  const health = store.clientHealth.get(account.UserID);

  const saveAlias = () => {
    void store.updateAccount({ ...account, Alias: aliasDraft.slice(0, MAX_ALIAS_LENGTH) });
    store.addToast(t("Alias updated"));
  };

  const saveNotes = () => {
    void store.updateAccount({ ...account, Description: notesDraft });
    store.addToast(t("Description updated"));
  };

  const joinGroup = async () => {
    const answer = await prompt("Group ID:");
    if (!answer || !answer.trim()) return;
    const groupId = Number.parseInt(answer.trim(), 10);
    if (!Number.isFinite(groupId) || groupId <= 0) {
      store.addToast(t("That group ID is not valid"));
      return;
    }
    try {
      const outcome = await invoke<string>("join_group", { userId: account.UserID, groupId });
      if (outcome === "pending") store.addToast(t("Join request sent to group {{groupId}}", { groupId }));
      else if (outcome === "alreadyMember") store.addToast(t("Already in group {{groupId}}", { groupId }));
      else store.addToast(t("Now in group {{groupId}}", { groupId }));
    } catch (e) {
      store.addToast(t("Joining the group failed: {{error}}", { error: String(e) }));
    }
  };

  const tools = [
    { key: "servers", label: t("Server List"), icon: <Server size={15} />, run: () => store.setServerListOpen(true) },
    { key: "utils", label: t("Utilities"), icon: <Wrench size={15} />, run: () => store.setAccountUtilsOpen(true) },
    { key: "browser", label: t("Browser"), icon: <Globe size={15} />, run: () => void store.openAccountBrowser(account.UserID) },
    { key: "group", label: t("Join Group"), icon: <Users size={15} />, run: () => void joinGroup() },
  ];

  const versionValue = store.settings?.Versions?.DefaultVersion ?? "";
  const versionOptions = [
    { value: "", label: t("Latest installed") },
    ...versions.map((entry) => ({ value: `${entry.channel}:${entry.versionHash}`, label: versionOptionLabel(entry) })),
  ];

  return (
    <aside
      ref={panelRef}
      data-tour="launch-sidebar"
      className="acct-panel"
      style={{ width: panelWidth.width }}
    >
      <AccountPanelResizeHandle
        panelRef={panelRef}
        width={panelWidth.width}
        max={panelWidth.max}
        containerWidth={panelWidth.containerWidth}
        onCommit={panelWidth.commit}
        onReset={panelWidth.reset}
      />

      <header className="acct-panel-head">
        <div className="acct-panel-id">
          <AccountAvatar account={account} size="panel" />
          <div className="min-w-0">
            <div className="acct-panel-name">{name}</div>
            {hasAlias && !hidden ? <div className="acct-panel-user">@{account.Username}</div> : null}
            {/* Presença só local (21/12/2026): "In Game" quando o cliente deste PC está
                num jogo; sem cliente aqui não se sabe, e nada é mostrado. */}
            {showPresence && presence === 2 ? (
              <div className="acct-panel-presence" style={{ color: STATUS_COLORS.ingame }}>
                <span aria-hidden="true" className="acct-panel-presence-dot" style={{ background: STATUS_COLORS.ingame }} />
                <span>{t("In Game")}</span>
              </div>
            ) : null}
          </div>
        </div>
        <div className="acct-panel-meta">
          <span className={`ui-chip ${account.Valid ? "acct-chip-ok" : "acct-chip-bad"}`}>
            {account.Valid ? t("Valid") : t("Invalid")}
          </span>
          {moderation && modKind ? (
            <span className="inline-flex items-center gap-1 text-[11.5px]" title={moderationLabel(moderation, t)}>
              <StatusBadge kind={modKind} label={moderationLabel(moderation, t)} size={12} />
            </span>
          ) : null}
          {!hidden ? <span className="acct-chip-id">{`ID: ${account.UserID}`}</span> : null}
          <RobuxChip account={account} />
          <SecurityChips report={report} />
        </div>
        <UsageLine userId={account.UserID} className="mt-2" />
        <AccountQuickToggles account={account} />
        {settingsNotices.length > 0 ? (
          <div data-testid="launch-settings-notice" className="acct-panel-health flex-col gap-1">
            {settingsNotices.map((key) => (
              <p key={key} className="text-[11.5px] font-medium text-[var(--status-launching-ink)]">
                {t(key)}
              </p>
            ))}
          </div>
        ) : null}
        {health ? (
          <div className="acct-panel-health flex-col gap-1">
            <ClientHealthNote health={health} wrap />
            <WrongAccountNote health={health} />
          </div>
        ) : null}
      </header>

      <div ref={scrollRef} data-testid="account-sidebar-scroll" className="acct-panel-scroll">
        <SidebarSection title="Checks">
          <div className="acct-pchecks">
            <AccountReportCard account={account} />
          </div>
        </SidebarSection>

        <SidebarSection title="Tools">
          <div role="group" aria-label={t("Account utilities and quick actions")} className="acct-tools">
            {tools.map((tool) => (
              <button key={tool.key} type="button" className="acct-tool" onClick={tool.run}>
                <span aria-hidden="true" className="contents">
                  {tool.icon}
                </span>
                <span>{tool.label}</span>
              </button>
            ))}
          </div>
        </SidebarSection>

        {/* Lote RAM+, onda 2: vaga na grade desta conta (grátis; some fora do Windows). */}
        <AccountWindowSection account={account} />

        {/* `acct-overrides` (display: contents) não entra no gap da coluna; só
            dá à coluna dos rótulos (FPS, Volume...) e aos campos o desenho do painel. */}
        <div className="acct-overrides">
          <AccountLaunchOverrides account={account} />
        </div>

        {/* Padrões do grupo (grátis nas duas builds, 05/12/2026): de onde vem cada ajuste. */}
        <AccountGroupDefaultsSection account={account} />

        {versions.length > 0 ? (
          <SidebarSection
            title="Roblox Version (all accounts)"
            hint={t("Global setting — every account launches with this version, not just this one.")}
          >
            <Select
              value={versionValue}
              options={versionOptions}
              onChange={(value) => store.setDefaultVersion(value || null)}
            />
            <button
              type="button"
              className="acct-panel-link self-start"
              onClick={() => store.setVersionsDialogOpen(true)}
            >
              <LayoutList size={13} aria-hidden="true" />
              {t("Manage versions...")}
            </button>
          </SidebarSection>
        ) : null}

        <SidebarSection title="Alias" hint={t("Display name shown in the account list")}>
          <div className="acct-panel-inline">
            <input
              type="text"
              value={aliasDraft}
              {...{ maxLength: MAX_ALIAS_LENGTH }}
              placeholder={hidden ? t("Alias") : account.Username}
              onChange={(e) => setAliasDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  saveAlias();
                }
              }}
              className={`ui-field min-w-0 flex-1 ${hidden ? "masked-input" : ""}`}
            />
            <button type="button" className="ui-btn ui-btn-secondary acct-panel-btn" onClick={saveAlias}>
              {t("Set")}
            </button>
          </div>
        </SidebarSection>

        <SidebarSection title="Description" hint={t("Private notes about this account")}>
          <textarea
            rows={3}
            value={notesDraft}
            placeholder={t("Notes...")}
            onChange={(e) => setNotesDraft(e.target.value)}
            className="ui-field acct-panel-notes w-full"
          />
          <button type="button" className="ui-btn ui-btn-secondary acct-panel-btn self-end" onClick={saveNotes}>
            {t("Save")}
          </button>
        </SidebarSection>

        <AccountHistory account={account} />
      </div>
    </aside>
  );
}
