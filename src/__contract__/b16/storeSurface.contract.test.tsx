/**
 * Contrato B16 (reescrita GPL, docs/gpl-rewrite/specs/B16-store-types.md §1):
 * a superfície pública de `src/store.tsx` não muda. Cada um dos ~150 arquivos
 * que fazem `useStore()` continua compilando e recebendo as mesmas chaves.
 *
 * Duas travas para cada coisa: a de tipo (o `tsc` do `bun run typecheck` falha
 * se uma chave sumir ou sobrar, ou se uma assinatura mudar) e a de execução (o
 * objeto que o provider entrega tem exatamente estas chaves).
 */
import { cleanup, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, expectTypeOf, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args?: unknown) => mocks.invoke(cmd, args),
  isTauri: () => false,
  convertFileSrc: (p: string) => p,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => {}),
}));

import * as storeModule from "../../store";
import {
  StoreProvider,
  useStore,
  newerBottingStatus,
  normalizeServerPreference,
  normalizeServerScanPages,
  type ActionReportOptions,
  type AdoptBottingOptions,
  type AfkAccountStatus,
  type AfkCapturedPoint,
  type AfkEmergencyStop,
  type AfkModeDialogState,
  type AfkModeTab,
  type AfkStartConfig,
  type AfkStatus,
  type AccountGameLocation,
  type AppPage,
  type BottingAccountStatus,
  type BottingStartConfig,
  type BottingStatus,
  type BrowserDownloadState,
  type EditionSwitchOutcome,
  type LaunchAttempt,
  type LaunchLogEntry,
  type LaunchLogLevel,
  type LaunchPreparing,
  type LaunchTarget,
  type StoreValue,
  type Toast,
  type ToastAction,
  type ToastOptions,
} from "../../store";
import type { Account, LaunchPreset, LaunchPresetView, ServerPreference, ThemeData } from "../../types";
import type { ToastTone } from "../../utils/toastTone";
import type { UpdaterFeatureChannel } from "../../updaterChannels";

/** Todo nome de tipo que o store exporta hoje (os consumidores importam vários). */
export type B16StoreTypeSurface = [
  ActionReportOptions,
  AdoptBottingOptions,
  AfkAccountStatus,
  AfkCapturedPoint,
  AfkEmergencyStop,
  AfkModeDialogState,
  AfkModeTab,
  AfkStartConfig,
  AfkStatus,
  AccountGameLocation,
  AppPage,
  BottingAccountStatus,
  BottingStartConfig,
  BottingStatus,
  BrowserDownloadState,
  EditionSwitchOutcome,
  LaunchAttempt,
  LaunchLogEntry,
  LaunchLogLevel,
  LaunchPreparing,
  LaunchTarget,
  StoreValue,
  Toast,
  ToastAction,
  ToastOptions,
];

/**
 * As chaves do contexto, em ordem alfabética. O literal abaixo é conferido pelo
 * `tsc` nos dois sentidos: chave a mais no store = propriedade faltando aqui;
 * chave a menos = propriedade em excesso aqui.
 */
const STORE_KEYS: Record<keyof StoreValue, true> = {
  acceptTerms: true,
  accountCheckProgress: true,
  accountCheckReport: true,
  accountFieldsOpen: true,
  accountUtilsOpen: true,
  accounts: true,
  accountsEncrypted: true,
  actionReport: true,
  actionStatus: true,
  activePage: true,
  addAccountByCookie: true,
  addBottingAccounts: true,
  addToast: true,
  adoptRunningIntoBotting: true,
  adoptedClients: true,
  afkEmergencyStop: true,
  afkKeys: true,
  afkModeDialog: true,
  afkStatus: true,
  afkTriggerNow: true,
  appLocked: true,
  applyEncryptionMethod: true,
  applyLocalSetting: true,
  applyThemePreview: true,
  applyingEncryption: true,
  autoReconnect: true,
  avatarUrls: true,
  awayEvents: true,
  awayUnread: true,
  bottingAccountAction: true,
  bottingStatus: true,
  browserCheckOpen: true,
  browserDownload: true,
  bulkCredentialsOpen: true,
  cancelAccountLaunch: true,
  captureAfkPoint: true,
  checkAccountStanding: true,
  checkAccounts: true,
  checkForUpdates: true,
  checkModeration: true,
  checkTerms: true,
  checkTermsBatch: true,
  chooseGameOpen: true,
  clearAwayEvents: true,
  clearLaunchLogs: true,
  clientCpu: true,
  clientUsage: true,
  setMainAccount: true,
  pinnedAccounts: true,
  setAccountPinned: true,
  lockedGroups: true,
  setGroupLocked: true,
  streamerMode: true,
  setStreamerMode: true,
  clientHealth: true,
  clientMemory: true,
  closeAfkMode: true,
  closeContextMenu: true,
  closeEncryptionSetup: true,
  closeFirstRunWalkthrough: true,
  closeModal: true,
  closePresetsDialog: true,
  closeRobloxClients: true,
  closedClients: true,
  collapsedGroups: true,
  completeFirstRunWalkthrough: true,
  contextMenu: true,
  deselectAll: true,
  detectRunningGamePlace: true,
  devMode: true,
  diagnosticsOpen: true,
  dismissAfkEmergencyStop: true,
  dismissClosedClient: true,
  dismissToast: true,
  dismissUnsavedAccounts: true,
  encryptionSetupError: true,
  encryptionSetupMode: true,
  encryptionSetupOpen: true,
  ensureBrowserDownload: true,
  error: true,
  finishActionReport: true,
  firstRunWalkthroughMode: true,
  firstRunWalkthroughOpen: true,
  focusClientWindow: true,
  focusRobloxClient: true,
  followUserState: true,
  friendLinkState: true,
  generatorDialogOpen: true,
  groupDragState: true,
  groups: true,
  handleSelect: true,
  hiddenNameLetters: true,
  hideUsernames: true,
  identifyExternalClient: true,
  importDialogOpen: true,
  importDialogTab: true,
  initialized: true,
  jobId: true,
  joinServer: true,
  joiningAccounts: true,
  killAllRobloxProcesses: true,
  launchData: true,
  launchLogs: true,
  launchMultiple: true,
  launchPreparing: true,
  launchPreset: true,
  launchProgress: true,
  launchQueue: true,
  launchedByProgram: true,
  loadAccounts: true,
  lockApp: true,
  markAwaySeen: true,
  missingAssets: true,
  modal: true,
  moderationByUserId: true,
  moveToGroup: true,
  navigateSelection: true,
  needsPassword: true,
  openAccountAppeals: true,
  openAccountBrowser: true,
  openAccountRestriction: true,
  openAfkMode: true,
  openBottingDialog: true,
  openContextMenu: true,
  openEncryptionSetupFromSettings: true,
  openFirstRunWalkthroughFromSettings: true,
  openGeneratorDialog: true,
  openLoginBrowser: true,
  openPresetsDialog: true,
  openSettingsSection: true,
  openUpdatePreviewDialog: true,
  orderedUserIds: true,
  patchActionRow: true,
  placeAccounts: true,
  placeId: true,
  platformCapabilities: true,
  presenceByUserId: true,
  presetsDialog: true,
  presetsRevision: true,
  quickLoginOpen: true,
  recheckInvalidAccounts: true,
  refreshAfkStatus: true,
  refreshAvatarHeadshots: true,
  refreshBottingStatus: true,
  refreshCookie: true,
  refreshCookies: true,
  refreshLaunchQueue: true,
  reloadSettings: true,
  reloginAccounts: true,
  reloginRunning: true,
  cancelRelogin: true,
  removeAccounts: true,
  renameGroup: true,
  reorderAccounts: true,
  reorderGroups: true,
  restartRobloxClients: true,
  retryAutoReconnect: true,
  runningEdition: true,
  runningFeatureChannel: true,
  saveAccounts: true,
  saveTheme: true,
  searchQuery: true,
  selectAll: true,
  selectSingle: true,
  selectedAccount: true,
  selectedAccounts: true,
  selectedIds: true,
  serverListOpen: true,
  serverPreference: true,
  serverRegionFilter: true,
  serverScanPages: true,
  setAccountCheckReport: true,
  setAccountFieldsOpen: true,
  setAccountUtilsOpen: true,
  setActionReport: true,
  setActivePage: true,
  setAfkAccounts: true,
  setAfkDialogOpen: true,
  setAvatarsDialogOpen: true,
  setBottingPlayerAccounts: true,
  setBrowserCheckOpen: true,
  setBulkCredentialsOpen: true,
  setChooseGameOpen: true,
  setDefaultVersion: true,
  setDiagnosticsOpen: true,
  setError: true,
  setGeneratorDialogOpen: true,
  setGroupDragState: true,
  setHideUsernames: true,
  setImportDialogOpen: true,
  setImportDialogTab: true,
  setJobId: true,
  setLaunchData: true,
  setLaunchPreparing: true,
  setLaunchQueuePaused: true,
  setMissingAssets: true,
  setNexusOpen: true,
  setPlaceId: true,
  setQuickLoginOpen: true,
  setScriptsOpen: true,
  setSearchQuery: true,
  setSelectedIds: true,
  setServerListOpen: true,
  setServerPreference: true,
  setServerRegionFilter: true,
  setServerScanPages: true,
  setSessionDialogOpen: true,
  setSettingsOpen: true,
  setShowGroups: true,
  setShuffleJobId: true,
  setSidebarOpen: true,
  setTermsDialogIds: true,
  setThemeEditorOpen: true,
  setUpdateDialogOpen: true,
  setVersionsDialogOpen: true,
  settings: true,
  settingsSectionRequest: true,
  showAvatarsWhenHidden: true,
  showGroups: true,
  showModal: true,
  showRobux: true,
  shuffleJobId: true,
  sidebarOpen: true,
  skipFirstRunWalkthrough: true,
  sortGroupAlphabetically: true,
  standingByUserId: true,
  startActionReport: true,
  startAfkMode: true,
  startBottingMode: true,
  stopAfkMode: true,
  stopAutoReconnect: true,
  stopBottingMode: true,
  stopLaunchQueue: true,
  switchEdition: true,
  switchToCompleteEdition: true,
  termsByUserId: true,
  termsChecking: true,
  termsDialogIds: true,
  theme: true,
  toasts: true,
  toggleGroup: true,
  toggleSelectAll: true,
  undoRemoveAccounts: true,
  unidentifiedClients: true,
  unlock: true,
  startOverForgottenPassword: true,
  unlockApp: true,
  unlocking: true,
  unsavedAccounts: true,
  updateAccount: true,
  updateDialogOpen: true,
  updateInfo: true,
  updateSetting: true,
  vaultKeyWarning: true,
  versionsDialogOpen: true,
};

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case "needs_password":
      case "is_accounts_encrypted":
        return false;
      case "get_accounts":
      case "batched_get_avatar_headshots":
      case "get_running_instances":
        return [];
      case "get_all_settings":
        return {};
      default:
        return null;
    }
  });
});

afterEach(() => cleanup());

async function renderStore() {
  const wrapper = ({ children }: { children: ReactNode }) => createElement(StoreProvider, null, children);
  const view = renderHook(() => useStore(), { wrapper });
  await waitFor(() => expect(view.result.current.initialized).toBe(true));
  return view;
}

describe("B16 — o que o módulo store exporta", () => {
  it("exporta exatamente estes valores (os tipos são conferidos pelo tsc)", () => {
    expect(Object.keys(storeModule).sort()).toEqual(
      [
        "DEFAULT_SERVER_SCAN_PAGES",
        "MAX_SERVER_SCAN_PAGES",
        "RECHECK_GAP_MS",
        "StoreProvider",
        "UNDO_REMOVE_TOAST_MS",
        "newerBottingStatus",
        "normalizeServerPreference",
        "normalizeServerScanPages",
        "parsePrivateServerCode",
        // Pausa do "Sign in again" em lote (06/12/2026), objeto para os testes encurtarem.
        "reloginPacing",
        "useStore",
      ].sort()
    );
  });

  it("mantém os valores das constantes", () => {
    expect(storeModule.DEFAULT_SERVER_SCAN_PAGES).toBe(30);
    expect(storeModule.MAX_SERVER_SCAN_PAGES).toBe(500);
    expect(storeModule.RECHECK_GAP_MS).toBe(600);
    expect(storeModule.UNDO_REMOVE_TOAST_MS).toBe(10_000);
  });

  it("parsePrivateServerCode é o mesmo de utils/privateServerCode", async () => {
    const utils = await import("../../utils/privateServerCode");
    expect(storeModule.parsePrivateServerCode).toBe(utils.parsePrivateServerCode);
  });

  it("normalizeServerScanPages: vazio, zero, negativo e lixo voltam para 30; fração desce; teto 500", () => {
    expect(normalizeServerScanPages(undefined)).toBe(30);
    expect(normalizeServerScanPages(0)).toBe(30);
    expect(normalizeServerScanPages(-4)).toBe(30);
    expect(normalizeServerScanPages(Number.NaN)).toBe(30);
    expect(normalizeServerScanPages(Number.POSITIVE_INFINITY)).toBe(30);
    expect(normalizeServerScanPages(12.9)).toBe(12);
    expect(normalizeServerScanPages(1)).toBe(1);
    expect(normalizeServerScanPages(500)).toBe(500);
    expect(normalizeServerScanPages(9999)).toBe(500);
  });

  it("normalizeServerPreference: aceita caixa e espaços; none/off → none; o resto (e o antigo default) → bestfit", () => {
    const cases: Array<[string | undefined, ServerPreference]> = [
      ["none", "none"],
      [" OFF ", "none"],
      ["Random", "random"],
      ["emptiest", "emptiest"],
      ["FULLEST", "fullest"],
      // Lote RAM+, onda 3: as escolhas de ping sobrevivem a reabrir o app.
      ["lowestping", "lowestping"],
      [" PingEmptiest ", "pingemptiest"],
      ["bestfit", "bestfit"],
      ["default", "bestfit"],
      ["", "bestfit"],
      [undefined, "bestfit"],
      ["qualquer coisa", "bestfit"],
    ];
    for (const [raw, expected] of cases) expect(normalizeServerPreference(raw)).toBe(expected);
  });

  it("newerBottingStatus: o de revisão menor nunca apaga o maior; sem revisão, o novo vence", () => {
    const base: BottingStatus = {
      startedAtMs: 1,
      active: true,
      placeId: 1,
      ...{ jobId: "", launchData: "" },
      ...{ intervalMinutes: 19, launchDelaySeconds: 20, playerGraceMinutes: 15 },
      playerUserIds: [],
      userIds: [],
      accounts: [],
    };
    const r5 = { ...base, revision: 5 };
    const r4 = { ...base, revision: 4, active: false };
    const r6 = { ...base, revision: 6, active: false };
    const none = { ...base, active: false };
    expect(newerBottingStatus(null, r4)).toBe(r4);
    expect(newerBottingStatus(r5, r4)).toBe(r5);
    expect(newerBottingStatus(r5, r6)).toBe(r6);
    expect(newerBottingStatus(r5, { ...base, revision: 5, jobId: "x" }).jobId).toBe("x");
    expect(newerBottingStatus(r5, none)).toBe(none);
    expect(newerBottingStatus(none, r4)).toBe(r4);
  });
});

describe("B16 — o contexto", () => {
  it("useStore fora do provider lança 'useStore requires StoreProvider'", () => {
    expect(() => renderHook(() => useStore())).toThrow("useStore requires StoreProvider");
  });

  it("o valor entregue tem exatamente as chaves do StoreValue", async () => {
    const view = await renderStore();
    expect(Object.keys(view.result.current).sort()).toEqual(Object.keys(STORE_KEYS).sort());
  });

  it("os valores iniciais depois do boot sem contas", async () => {
    const { result } = await renderStore();
    const s = result.current;
    expect(s.accounts).toEqual([]);
    // Sem conta nenhuma não há grupo (nem o sintético da lista sem cabeçalho).
    expect(s.groups).toEqual([]);
    expect(s.selectedIds.size).toBe(0);
    expect(s.selectedAccount).toBeNull();
    expect(s.activePage).toBe("accounts");
    expect(s.showGroups).toBe(true);
    expect(s.placeId).toBe("");
    expect(s.jobId).toBe("");
    expect(s.launchData).toBe("");
    expect(s.serverPreference).toBe("bestfit");
    expect(s.serverScanPages).toBe(30);
    expect(s.serverRegionFilter).toBe("");
    expect(s.hideUsernames).toBe(false);
    expect(s.hiddenNameLetters).toBe(0);
    expect(s.needsPassword).toBe(false);
    expect(s.appLocked).toBe(false);
    expect(s.importDialogTab).toBe("cookie");
    expect(s.afkModeDialog).toBeNull();
    expect(s.presetsDialog).toBeNull();
    expect(s.presetsRevision).toBe(0);
    expect(s.launchQueue).toBeNull();
    expect(s.autoReconnect).toEqual([]);
    expect(s.closedClients.size).toBe(0);
    expect(s.awayEvents).toEqual([]);
    expect(s.awayUnread).toBe(0);
    expect(s.toasts).toEqual([]);
    expect(s.runningFeatureChannel).toBe("standard");
    expect(s.updateInfo).toBeNull();
    expect(s.browserDownload).toBeNull();
  });
});

describe("B16 — assinaturas (conferidas pelo tsc)", () => {
  it("contas, seleção e grupos", () => {
    expectTypeOf<StoreValue["accounts"]>().toEqualTypeOf<Account[]>();
    expectTypeOf<StoreValue["addAccountByCookie"]>().toEqualTypeOf<(cookie: string, password?: string, typedName?: string) => Promise<void>>();
    expectTypeOf<StoreValue["updateAccount"]>().toEqualTypeOf<(account: Account) => Promise<void>>();
    expectTypeOf<StoreValue["removeAccounts"]>().toEqualTypeOf<
      (userIds: number[], options?: ActionReportOptions) => Promise<void>
    >();
    expectTypeOf<StoreValue["undoRemoveAccounts"]>().toEqualTypeOf<(batchId: number) => Promise<void>>();
    expectTypeOf<StoreValue["moveToGroup"]>().toEqualTypeOf<
      (userIds: number[], group: string, options?: ActionReportOptions) => Promise<void>
    >();
    expectTypeOf<StoreValue["placeAccounts"]>().toEqualTypeOf<
      (userIds: number[], group: string | null, beforeId: number | null) => Promise<void>
    >();
    expectTypeOf<StoreValue["renameGroup"]>().toEqualTypeOf<(from: string, to: string) => Promise<boolean>>();
    expectTypeOf<StoreValue["selectedIds"]>().toEqualTypeOf<Set<number>>();
    expectTypeOf<StoreValue["navigateSelection"]>().toEqualTypeOf<(direction: "up" | "down", shift: boolean) => void>();
    expectTypeOf<StoreValue["refreshCookie"]>().toEqualTypeOf<(userId: number, confirmed?: boolean) => Promise<boolean>>();
  });

  it("launch e clientes", () => {
    expectTypeOf<StoreValue["joinServer"]>().toEqualTypeOf<(userId: number, target?: LaunchTarget) => Promise<LaunchAttempt>>();
    expectTypeOf<StoreValue["launchMultiple"]>().toEqualTypeOf<(userIds: number[], target?: LaunchTarget) => Promise<void>>();
    expectTypeOf<StoreValue["launchPreset"]>().toEqualTypeOf<(preset: LaunchPresetView) => Promise<LaunchAttempt>>();
    expectTypeOf<StoreValue["openPresetsDialog"]>().toEqualTypeOf<(draft?: LaunchPreset | null) => void>();
    expectTypeOf<StoreValue["closeRobloxClients"]>().toEqualTypeOf<(userIds: number[]) => Promise<number>>();
    expectTypeOf<StoreValue["cancelAccountLaunch"]>().toEqualTypeOf<(userId: number) => Promise<boolean>>();
    expectTypeOf<StoreValue["stopLaunchQueue"]>().toEqualTypeOf<() => Promise<number>>();
    expectTypeOf<StoreValue["setLaunchQueuePaused"]>().toEqualTypeOf<(paused: boolean) => Promise<boolean>>();
    expectTypeOf<LaunchAttempt>().toEqualTypeOf<"started" | "refused" | "failed">();
  });

  it("Auto Rejoin, AFK e gerador", () => {
    expectTypeOf<StoreValue["startBottingMode"]>().toEqualTypeOf<(config: BottingStartConfig) => Promise<void>>();
    expectTypeOf<StoreValue["stopBottingMode"]>().toEqualTypeOf<(closeBotAccounts: boolean) => Promise<void>>();
    expectTypeOf<StoreValue["adoptRunningIntoBotting"]>().toEqualTypeOf<
      (userIds: number[], options?: AdoptBottingOptions) => Promise<void>
    >();
    expectTypeOf<StoreValue["bottingAccountAction"]>().toEqualTypeOf<
      (userId: number, action: "disconnect" | "close" | "closeDisconnect" | "restartClient" | "restartLoop") => Promise<void>
    >();
    expectTypeOf<StoreValue["bottingStatus"]>().toEqualTypeOf<BottingStatus | null>();
    expectTypeOf<StoreValue["startAfkMode"]>().toEqualTypeOf<(config: AfkStartConfig) => Promise<void>>();
    expectTypeOf<StoreValue["afkTriggerNow"]>().toEqualTypeOf<(userIds: number[]) => Promise<number>>();
    expectTypeOf<StoreValue["captureAfkPoint"]>().toEqualTypeOf<() => Promise<AfkCapturedPoint>>();
  });

  it("settings, toasts, senha e atualizador", () => {
    expectTypeOf<StoreValue["settings"]>().toEqualTypeOf<Record<string, Record<string, string>> | null>();
    expectTypeOf<StoreValue["updateSetting"]>().toEqualTypeOf<(section: string, key: string, value: string) => Promise<void>>();
    expectTypeOf<StoreValue["setDefaultVersion"]>().toEqualTypeOf<(versionId: string | null) => void>();
    expectTypeOf<StoreValue["saveTheme"]>().toEqualTypeOf<(theme: ThemeData) => Promise<void>>();
    expectTypeOf<StoreValue["addToast"]>().toEqualTypeOf<(msg: string, tone?: ToastTone, options?: ToastOptions) => void>();
    expectTypeOf<StoreValue["unlock"]>().toEqualTypeOf<(password: string, rememberHours?: number) => Promise<void>>();
    expectTypeOf<StoreValue["startOverForgottenPassword"]>().toEqualTypeOf<() => Promise<void>>();
    expectTypeOf<StoreValue["unlockApp"]>().toEqualTypeOf<(password: string) => Promise<string | null>>();
    expectTypeOf<StoreValue["applyEncryptionMethod"]>().toEqualTypeOf<
      (method: "default" | "password", password?: string) => Promise<void>
    >();
    expectTypeOf<StoreValue["checkForUpdates"]>().toEqualTypeOf<
      (
        manual?: true | false,
        channels?: { releaseChannel?: string; featureChannel?: string },
        options?: { noUpdateMessage?: string; autoInstall?: boolean }
      ) => Promise<boolean>
    >();
    expectTypeOf<StoreValue["switchEdition"]>().toEqualTypeOf<(target: UpdaterFeatureChannel) => Promise<EditionSwitchOutcome>>();
    expectTypeOf<EditionSwitchOutcome>().toEqualTypeOf<"started" | "unavailable" | "failed">();
    expectTypeOf<AppPage>().toEqualTypeOf<
      | "accounts"
      | "session"
      | "easySetup"
      | "console"
      | "windows"
      | "afk"
      | "discord"
      | "live"
      | "remote"
      | "avatars"
      | "groups"
      | "scripts"
      | "notes"
      | "theme"
      | "mods"
      | "nexus"
      | "webserver"
      | "settings"
      | "changelog"
      | "plans"
    >();
  });
});
