import { lazy, Suspense, useEffect, useRef, type ComponentType } from "react";
import { AlertTriangle, X } from "lucide-react";

import { StoreProvider, useStore } from "./store";
import { useTr } from "./i18n/text";
import { PromptProvider } from "./hooks/usePrompt";
import { useEscapeStack } from "./hooks/useEscapeStack";
import { useUiScale } from "./hooks/useUiScale";
import { useCliCommand } from "./hooks/useCliCommand";
import { useVisualEffects } from "./hooks/useVisualEffects";
import { useDiscordPresence } from "./hooks/useDiscordPresence";
import { useJoinLinkPaste } from "./hooks/useJoinFromLink";
import { useInactivityLock } from "./hooks/useInactivityLock";
import { useMouseNavigation } from "./hooks/useMouseNavigation";
import { useTrayPresetLaunch } from "./hooks/useTrayPresetLaunch";
import { useUpdateHandoffToast } from "./hooks/useUpdateHandoffToast";
import { ENABLE_NEXUS, ENABLE_WEBSERVER } from "./featureFlags";
import { PRO_COMPILED } from "./upgrade/compiledEdition";
import { ProPage } from "./upgrade/ProPage";
import { usePlansNavigation } from "./upgrade/usePlansNavigation";
import { inactivityLockActive, normalizeLockMinutes } from "./utils/inactivityLock";
import { isMultiRobloxCloseProcessError } from "./utils/robloxErrors";
import { TONE_STYLES } from "./utils/toastTone";

import { AppErrorBoundary } from "./components/layout/AppErrorBoundary.tsx";
import { TitleTooltipHost } from "./components/ui/TitleTooltip";
import { Dialog } from "./components/ui/Dialog";
import { TitleBar } from "./components/layout/TitleBar";
import { LoadingScreen } from "./components/layout/LoadingScreen";
import { ModalWindowControls } from "./components/layout/ModalWindowControls";
import { StatusBar } from "./components/layout/StatusBar";
import { Toolbar } from "./components/layout/Toolbar";
import { NavSidebar } from "./components/layout/NavSidebar";
import { BottomActionBar } from "./components/layout/BottomActionBar";
import { FirstRunWalkthrough } from "./components/layout/FirstRunWalkthrough";
import { PasswordScreen } from "./components/layout/PasswordScreen";
import { EncryptionSetupScreen } from "./components/layout/EncryptionSetupScreen";
import { LockOverlay } from "./components/layout/LockOverlay";
import { VaultKeyBanner } from "./components/layout/VaultKeyBanner";
import { UnsavedAccountsNotice } from "./components/layout/UnsavedAccountsNotice";
import { RescueFileReminder } from "./components/layout/RescueFileReminder";
import { SafeModeBanner } from "./components/layout/SafeModeBanner";
import { AccountSaveBanner } from "./components/layout/AccountSaveBanner";
import { UpdateBanner } from "./components/layout/UpdateBanner";
import { LoyaltyStreakBanner } from "./components/layout/LoyaltyStreakBanner";
import { AnnouncementBanner } from "./components/layout/AnnouncementBanner";
import { LicenseEndedNotice } from "./components/layout/LicenseEndedNotice";
import { AccountList } from "./components/accounts/AccountList";
import { DetailSidebar } from "./components/accounts/DetailSidebar";
import { ChooseGameScreen } from "./components/ChooseGameScreen";
import { ContextMenu } from "./components/menus/ContextMenu";
import { ScreenTourHost } from "./components/tour/ScreenTour";
import { startGameListsSync } from "./components/server-list/gameListsSync";

import { SessionPage } from "./components/pages/SessionPage";
import { EasySetupPage } from "./components/pages/EasySetupPage";
import { ConsolePage } from "./components/pages/ConsolePage";
import { WindowManagementPage } from "./components/pages/WindowManagementPage";
import { AfkPage } from "./components/pages/AfkPage";
import { AvatarsPage } from "./components/pages/AvatarsPage";
import { ScriptsPage } from "./components/pages/ScriptsPage";
import { NotesPage } from "./components/pages/NotesPage";
import { ModsPage } from "./components/pages/ModsPage";
import { ThemePage } from "./components/pages/ThemePage";
import { NexusPage } from "./components/pages/NexusPage";
import { WebServerPage } from "./components/pages/WebServerPage";
import { FullEditionPage } from "./components/edition/FullEditionPage";
import { SettingsPage } from "./components/pages/SettingsPage";
import { ChangelogPage } from "./components/pages/ChangelogPage";
import { PlansPage } from "./components/pages/PlansPage";

import { ServerListDialog } from "./components/server-list/ServerListDialog";
import { ImportDialog } from "./components/dialogs/ImportDialog";
import { AccountFieldsDialog } from "./components/dialogs/AccountFieldsDialog";
import { AccountUtilsDialog } from "./components/dialogs/AccountUtilsDialog";
import { TermsCheckDialog } from "./components/dialogs/TermsCheckDialog";
import { ActionResultsDialog } from "./components/dialogs/ActionResultsDialog";
import { MissingAssetsDialog } from "./components/dialogs/MissingAssetsDialog";
import { GeneratorDialog } from "./components/dialogs/GeneratorDialog";
import { VersionsDialog } from "./components/dialogs/VersionsDialog";
import { DiagnosticsDialog } from "./components/dialogs/DiagnosticsDialog";
import { QuickLoginDialog } from "./components/dialogs/QuickLoginDialog";
import { UpdateDialog } from "./components/dialogs/UpdateDialog";
import { PresetsDialog } from "./components/presets/PresetsDialog";
import { AfkModeDialog } from "./components/afk-mode/AfkModeDialog";
import { EmergencyStopAlert } from "./components/afk-mode/EmergencyStopAlert";
import { IsolationProgressOverlay } from "./components/IsolationProgressOverlay";
import { MultiRobloxConfirm } from "./components/MultiRobloxConfirm";
import { RobloxUpdateConfirm } from "./components/RobloxUpdateConfirm";
import { VersionConflictConfirm } from "./components/VersionConflictConfirm";
import { MultiRobloxOffConfirm } from "./components/MultiRobloxOffConfirm";
import { LowMemoryLaunchDialog } from "./components/LowMemoryLaunchDialog";
import { RobloxInstallerConfirm } from "./components/RobloxInstallerConfirm";
import { OutdatedVersionConfirm } from "./components/OutdatedVersionConfirm";
import { WrongAccountQueueConfirm } from "./components/WrongAccountQueueConfirm";
import { AccountCheckResultsDialog } from "./components/dialogs/AccountCheckResultsDialog";

function proOnly<P extends object>(_load: () => Promise<ComponentType<P>>): ComponentType<P> | null {
  return null;
}

const DiscordPagePro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.DiscordPage));
const LivePagePro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.LivePage));
const RemoteAccessPagePro = proOnly(() =>
  Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.RemoteAccessPage)
);
// Aviso de cada login e tentativa que falhou no acesso remoto (em qualquer página).
const RemoteLoginNoticePro = proOnly(() =>
  Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.RemoteLoginNotice)
);
const GroupsPagePro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.GroupsPage));
const BulkCredentialsDialogPro = proOnly(() =>
  Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.BulkCredentialsDialog)
);
const RenewalNoticePro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.RenewalNotice));
// "Permitir este aparelho?" do controle pelo celular (docs/features/phone-remote.md).
const PhoneRemoteApprovalPro = proOnly(() =>
  Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.PhoneRemoteApproval)
);
// Aviso do desligamento do PC pedido pelo celular, com Cancelar (item A, fatia 3).
const PcPowerWarningPro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.PcPowerWarning));
// A faixa "o celular está jogando" com o botão Parar (item C).
const PhonePlayBannerPro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.PhonePlayBanner));
// As cores do tema vão para a página do celular (MultiAlt de bolso).
const PhoneThemeSyncPro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.PhoneThemeSync));
const LicenseFreeModeBannerPro = PRO_COMPILED
  ? lazy(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => ({ default: m.LicenseFreeModeBanner })))
  : null;
const LicenseExpiryHostPro = proOnly(() =>
  Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.LicenseExpiryHost)
);
const GradientHostPro = proOnly(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => m.GradientHost));

/** A raiz: o boundary por fora de tudo, para um erro em qualquer provider não virar tela branca. */
export default function App() {
  useEffect(() => startGameListsSync(), []);
  return (
    <AppErrorBoundary>
      <StoreProvider>
        <PromptProvider>
          <AppShell />
        </PromptProvider>
      </StoreProvider>
      <TitleTooltipHost />
    </AppErrorBoundary>
  );
}

function ErrorStrip() {
  const store = useStore();
  const t = useTr();
  const message = store.error;
  if (!message) return null;
  // Linha `debug` é detalhe para o suporte, não motivo para mandar a pessoa à página Debug.
  const hasLaunchLog = store.launchLogs.some((l) => l.level !== "debug");
  return (
    <div role="status" data-tone="danger" className="app-banner flex-wrap">
      <AlertTriangle size={15} aria-hidden="true" className="app-banner-icon" />
      <p className="min-w-0 flex-1 max-h-32 overflow-y-auto whitespace-pre-wrap break-words">{message}</p>
      {hasLaunchLog ? (
        <p className="app-banner-detail basis-full order-last">
          {t("Step-by-step details of the last launch are on the Console page.")}
        </p>
      ) : null}
      {isMultiRobloxCloseProcessError(message) ? (
        <button type="button" className="app-banner-action" onClick={() => void store.killAllRobloxProcesses()}>
          {t("Close Roblox")}
        </button>
      ) : null}
      {hasLaunchLog && store.activePage !== "console" ? (
        <button type="button" className="app-banner-action" onClick={() => store.setActivePage("console")}>
          {t("Open launch log")}
        </button>
      ) : null}
      {hasLaunchLog ? (
        <button type="button" className="app-banner-action" onClick={() => store.setDiagnosticsOpen(true)}>
          {t("Check what's wrong")}
        </button>
      ) : null}
      <button
        type="button"
        className="app-banner-dismiss"
        aria-label={t("Dismiss")}
        title={t("Dismiss")}
        onClick={() => store.setError(null)}
      >
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  );
}

function ToastStack() {
  const store = useStore();
  if (store.toasts.length === 0) return null;
  return (
    // `data-preview-cover`: o toast congela a célula do preview da Sessão que ele cobre.
    <div data-preview-cover className="pointer-events-none fixed bottom-10 end-4 z-[110] flex max-w-[min(480px,calc(100vw-32px))] flex-col items-end gap-2">
      {store.toasts.map((toast) => {
        const tone = TONE_STYLES[toast.tone] ?? TONE_STYLES.info;
        return (
          <div
            key={toast.id}
            className={`app-toast pointer-events-auto flex items-center gap-2 rounded-lg theme-panel px-3 py-[7px] text-[12.5px] shadow-lg animate-toast ${tone.text}`}
          >
            <span aria-hidden="true" className={`h-1.5 w-1.5 shrink-0 rounded-full ${tone.dot}`} />
            <span className="min-w-0 break-words">{toast.message}</span>
            {toast.action ? (
              <button
                type="button"
                className="ui-btn ui-btn-ghost ui-btn-sm shrink-0"
                onClick={() => {
                  store.dismissToast(toast.id);
                  toast.action?.run();
                }}
              >
                {toast.action.label}
              </button>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

/** O texto longo que a store manda mostrar (`showModal`). */
function TextModal() {
  const store = useStore();
  const modal = store.modal;
  useEscapeStack(modal !== null, store.closeModal);
  if (!modal) return null;
  return (
    <Dialog title={modal.title} size="lg" onClose={store.closeModal}>
      <pre className="max-h-[60vh] overflow-auto whitespace-pre-wrap break-words text-[12px]">{modal.content}</pre>
    </Dialog>
  );
}

function Lazy({ children }: { children: React.ReactNode }) {
  return <Suspense fallback={null}>{children}</Suspense>;
}

function AppShell() {
  const store = useStore();
  const t = useTr();
  const general = store.settings?.General;

  useUiScale(general?.InterfaceScale, store.settings !== null);
  useVisualEffects(general, store.launchedByProgram.size);
  useDiscordPresence(general, store.launchedByProgram.size);

  const usable = store.initialized && !store.needsPassword && !store.encryptionSetupOpen;
  useUpdateHandoffToast(store.initialized && !store.needsPassword, store.addToast, t);
  usePlansNavigation(usable, () => store.setActivePage("plans"));
  useMouseNavigation({ enabled: usable && !store.appLocked, page: store.activePage, setPage: store.setActivePage });
  useInactivityLock(
    usable && inactivityLockActive(general?.LockOnInactivity, store.accountsEncrypted),
    normalizeLockMinutes(general?.LockAfterMinutes),
    store.appLocked,
    store.lockApp
  );
  useCliCommand();
  useJoinLinkPaste();
  useTrayPresetLaunch();

  // Uma checagem de atualização por vida do app, na primeira vez em que ele
  // está pronto para uso e o tour não cobre a tela.
  const updateChecked = useRef(false);
  useEffect(() => {
    if (updateChecked.current) return;
    if (!store.initialized || store.needsPassword || store.firstRunWalkthroughOpen) return;
    updateChecked.current = true;
    void store.checkForUpdates();
  }, [store.initialized, store.needsPassword, store.firstRunWalkthroughOpen, store]);

  if (!store.initialized) {
    return (
      <div className="flex h-screen flex-col bg-[var(--surface-ground)]">
        <TitleBar />
        <LoadingScreen label={t("Loading...")} />
      </div>
    );
  }

  if (store.needsPassword) {
    return (
      <div className="vault-fill">
        <VaultKeyBanner />
        <PasswordScreen />
      </div>
    );
  }

  if (store.encryptionSetupOpen) {
    return (
      <div className="vault-fill">
        <VaultKeyBanner />
        <EncryptionSetupScreen />
      </div>
    );
  }

  const anyModalOpen =
    store.serverListOpen ||
    store.importDialogOpen ||
    store.accountFieldsOpen ||
    store.accountUtilsOpen ||
    store.bulkCredentialsOpen ||
    Boolean(store.accountCheckReport) ||
    Boolean(store.termsDialogIds) ||
    Boolean(store.actionReport) ||
    Boolean(store.missingAssets) ||
    Boolean(store.afkModeDialog) ||
    store.generatorDialogOpen ||
    store.updateDialogOpen ||
    store.diagnosticsOpen ||
    store.browserCheckOpen ||
    store.quickLoginOpen ||
    store.presetsDialog !== null ||
    store.firstRunWalkthroughOpen ||
    Boolean(store.modal);

  const page = store.activePage;
  const onAccounts = page === "accounts";
  const leave = () => store.setActivePage("accounts");
  const pageProps = (id: typeof page) => ({ active: page === id, onLeave: leave });
  const showPanel = store.sidebarOpen && store.selectedIds.size === 1;

  return (
    <div className="relative flex h-screen flex-col overflow-hidden bg-[var(--surface-ground)]">
      <div inert={store.appLocked ? true : undefined} className="flex min-h-0 flex-1 flex-col">
        <ModalWindowControls visible={anyModalOpen} showOverModals />
        <TitleBar controlsHidden={anyModalOpen} sessionStrip appLinks />
        <UpdateBanner />
        <SafeModeBanner />
        <VaultKeyBanner />
        <AccountSaveBanner />
        <UnsavedAccountsNotice />
        <RescueFileReminder />
        <LoyaltyStreakBanner />
        <LicenseEndedNotice />
        <AnnouncementBanner visible={onAccounts} />
        {LicenseFreeModeBannerPro ? (
          <Lazy>
            <LicenseFreeModeBannerPro />
          </Lazy>
        ) : null}
        {RenewalNoticePro ? (
          <Lazy>
            <RenewalNoticePro />
          </Lazy>
        ) : null}
        {PcPowerWarningPro ? (
          <Lazy>
            <PcPowerWarningPro />
          </Lazy>
        ) : null}
        {PhonePlayBannerPro ? (
          <Lazy>
            <PhonePlayBannerPro />
          </Lazy>
        ) : null}
        {PhoneRemoteApprovalPro ? (
          <Lazy>
            <PhoneRemoteApprovalPro />
          </Lazy>
        ) : null}
        {PhoneThemeSyncPro ? (
          <Lazy>
            <PhoneThemeSyncPro />
          </Lazy>
        ) : null}
        {RemoteLoginNoticePro ? (
          <Lazy>
            <RemoteLoginNoticePro />
          </Lazy>
        ) : null}

        <div className="flex min-h-0 flex-1">
          <NavSidebar />
          <main className="app-main flex min-h-0 min-w-0 flex-1 flex-col">
            {onAccounts && !store.chooseGameOpen ? <Toolbar /> : null}
            <ErrorStrip />

            {onAccounts ? (
              store.chooseGameOpen ? (
                <ChooseGameScreen />
              ) : (
                <div className="flex min-h-0 flex-1">
                  <AccountList />
                  {showPanel ? <DetailSidebar /> : null}
                </div>
              )
            ) : null}
            {onAccounts && !store.chooseGameOpen && store.selectedIds.size > 0 ? <BottomActionBar /> : null}

            <SessionPage {...pageProps("session")} />
            <EasySetupPage {...pageProps("easySetup")} />
            <ConsolePage {...pageProps("console")} />
            <WindowManagementPage {...pageProps("windows")} />
            <AfkPage {...pageProps("afk")} />
            <ProPage Page={DiscordPagePro} feature="discord_webhook" {...pageProps("discord")} />
            <ProPage Page={LivePagePro} feature="live" {...pageProps("live")} />
            <ProPage Page={RemoteAccessPagePro} feature="phone_remote" {...pageProps("remote")} />
            <AvatarsPage {...pageProps("avatars")} />
            <ProPage Page={GroupsPagePro} feature="groups" {...pageProps("groups")} />
            <ScriptsPage {...pageProps("scripts")} />
            <NotesPage {...pageProps("notes")} />
            <ThemePage {...pageProps("theme")} />
            <ModsPage {...pageProps("mods")} />
            {ENABLE_NEXUS ? <NexusPage {...pageProps("nexus")} /> : <FullEditionPage feature="nexus" {...pageProps("nexus")} />}
            {ENABLE_WEBSERVER ? (
              <WebServerPage {...pageProps("webserver")} />
            ) : (
              <FullEditionPage feature="webserver" {...pageProps("webserver")} />
            )}
            <SettingsPage
              {...pageProps("settings")}
              onSettingsChanged={store.reloadSettings}
              onRequestEncryptionSetup={store.openEncryptionSetupFromSettings}
            />
            <ChangelogPage {...pageProps("changelog")} />
            <PlansPage {...pageProps("plans")} />
          </main>
        </div>

        <StatusBar />
        <ContextMenu />
        <ToastStack />
        <EmergencyStopAlert />

        <ServerListDialog open={store.serverListOpen} onClose={() => store.setServerListOpen(false)} />
        <ImportDialog
          open={store.importDialogOpen}
          onClose={() => store.setImportDialogOpen(false)}
          defaultTab={store.importDialogTab}
        />
        <AccountFieldsDialog open={store.accountFieldsOpen} onClose={() => store.setAccountFieldsOpen(false)} />
        <AccountUtilsDialog open={store.accountUtilsOpen} onClose={() => store.setAccountUtilsOpen(false)} />
        {BulkCredentialsDialogPro ? (
          <Lazy>
            <BulkCredentialsDialogPro
              open={store.bulkCredentialsOpen}
              onClose={() => store.setBulkCredentialsOpen(false)}
            />
          </Lazy>
        ) : null}
        {/* "Check accounts" em lote: grátis nas duas builds desde 03/12/2026. */}
        <AccountCheckResultsDialog
          open={store.accountCheckReport !== null}
          onClose={() => store.setAccountCheckReport(null)}
        />
        <TermsCheckDialog open={store.termsDialogIds !== null} onClose={() => store.setTermsDialogIds(null)} />
        <ActionResultsDialog open={store.actionReport !== null} onClose={() => store.setActionReport(null)} />
        <MissingAssetsDialog />
        <AfkModeDialog />
        <GeneratorDialog open={store.generatorDialogOpen} onClose={() => store.setGeneratorDialogOpen(false)} />
        <VersionsDialog open={store.versionsDialogOpen} onClose={() => store.setVersionsDialogOpen(false)} />
        <DiagnosticsDialog open={store.diagnosticsOpen} onClose={() => store.setDiagnosticsOpen(false)} />
        <DiagnosticsDialog
          kind="browser"
          open={store.browserCheckOpen}
          onClose={() => store.setBrowserCheckOpen(false)}
        />
        <QuickLoginDialog open={store.quickLoginOpen} onClose={() => store.setQuickLoginOpen(false)} />
        <PresetsDialog />
        <IsolationProgressOverlay />
        <MultiRobloxConfirm />
        <RobloxUpdateConfirm />
        <VersionConflictConfirm />
        <LowMemoryLaunchDialog />
        <RobloxInstallerConfirm />
        <OutdatedVersionConfirm />
        <WrongAccountQueueConfirm />
        <MultiRobloxOffConfirm />
        <UpdateDialog />
        {LicenseExpiryHostPro ? (
          <Lazy>
            <LicenseExpiryHostPro />
          </Lazy>
        ) : null}
        {GradientHostPro ? (
          <Lazy>
            <GradientHostPro />
          </Lazy>
        ) : null}

        {store.firstRunWalkthroughOpen ? <FirstRunWalkthrough /> : null}
        <ScreenTourHost />
        <TextModal />
      </div>
      {store.appLocked ? <LockOverlay /> : null}
    </div>
  );
}
