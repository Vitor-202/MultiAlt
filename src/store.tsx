import {
  createContext, useCallback, useContext, useEffect, useMemo, useRef, useState,
  type MouseEvent as ReactMouseEvent, type ReactNode,
  useReducer,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import type { Account, ParsedGroup, PlatformCapabilities, ThemeData, ThumbnailData, FriendLinkState, FollowUserState, LaunchOutcome, LaunchQueuePayload, ModerationStatus, AccountStanding, PendingAgreement, TermsState, TermsAcceptResult, TermsCheckEntry, ServerPreference, UnidentifiedClient, ClientDrop, ClientHealth, ClientMemory, ClientCpu, ProcessUsage, AutoReconnectEntry, AutoReconnectPayload, ClosedClient, VaultKeyWarning, LaunchPreset, LaunchPresetView, UnsavedAccount } from "./types";
import i18n, { normalizeLanguage } from "./i18n";
import { applyFirstOpenLanguage } from "./i18n/firstOpenLanguage";
import { tr } from "./i18n/text";
import { DEFAULT_THEME, applyThemeCssVariables, normalizeTheme } from "./theme";
import { playAfkBeep, playAfkWarningBeep } from "./utils/afkBeep";
import { acceptFailureText, termsStateOf } from "./utils/terms";
import { asAccountStanding } from "./utils/accountStanding";
import { openUpgradeDialog } from "./upgrade/upgradeDialogState";
import { publishShowProTagsFrom } from "./upgrade/proTags";
import type { TabId as SettingsTabId } from "./components/settings/tabs";
import type { AfkMode } from "./afkClickPoint";
import {
  groupLabel,
  orderGroupKeys,
  parseAccountDate,
  parseGroupName,
  parseGroupOrder,
  serializeGroupOrder,
  VAULT_KEY_WARNING_EVENT,
  ACCOUNT_NOT_SAVED_EVENT,
} from "./types";

/**
 * Valor guardado em `General.ServerPreference` → preferência válida.
 * Qualquer coisa desconhecida (ou um INI antigo) volta para `default`, que é o
 * comportamento de sempre: Job ID vazio e o Roblox escolhe o servidor.
 */
/** Páginas varridas por padrão na aba Servers (100 servidores cada). */
export const DEFAULT_SERVER_SCAN_PAGES = 30;
/** Teto: o backend aplica o mesmo, uma varredura sem fim martelaria a API. */
export const MAX_SERVER_SCAN_PAGES = 500;

/**
 * Valor guardado em `General.ServerScanPages` → número de páginas válido.
 * Vazio, zero ou lixo voltam para o padrão.
 */
export function normalizeServerScanPages(value: number | undefined): number {
  if (!Number.isFinite(value) || !value || value < 1) return DEFAULT_SERVER_SCAN_PAGES;
  return Math.min(Math.floor(value as number), MAX_SERVER_SCAN_PAGES);
}

/** Abas do Modo AFK: cliques AFK (tecla/clique), Gravações e Auto Rejoin (ciclo de rejoin). */
export type AfkModeTab = "rejoin" | "clicks" | "recordings" | "autoClicker";

/**
 * O que está aberto no Modo AFK — `null` com a janela fechada.
 *
 * `targetUserIds` + `adoptRunning` vêm do "Em jogo" do Painel de Sessão: as
 * contas que já estão jogando, que o Auto Rejoin **adota** sem fechar nem
 * relançar. Sem `targetUserIds` o Auto Rejoin trabalha com as contas
 * selecionadas na lista, como sempre.
 */
export interface AfkModeDialogState {
  tab: AfkModeTab;
  targetUserIds?: number[];
  adoptRunning?: boolean;
  /** Jogo escolhido na abertura (clique direito num jogo). Vence o rascunho. */
  placeId?: string | null;
}

/** O que a tela do Modo AFK escolheu antes de adotar as contas em jogo. */
export interface AdoptBottingOptions {
  /** Place mostrado na tela (detectado ou digitado); sem ele, pergunta a presença. */
  placeId?: number;
  intervalMinutes?: number;
  launchDelaySeconds?: number;
  /** Teto da opção Random de cada tempo (docs/features/random-timing.md); `0`/ausente = fixo. */
  intervalMaxMinutes?: number;
  launchDelayMaxSeconds?: number;
  playerGraceMinutes?: number;
  playerUserIds?: number[];
}
/**
 * Páginas da área principal, escolhidas pela barra lateral (NavSidebar). Cada
 * uma ocupa a janela inteira à direita da barra; `accounts` é a lista de contas
 * (com a Choose Game por cima quando aberta). Ver docs/features/ui-layout.md.
 */
export type AppPage =
  | "accounts"
  | "session"
  | "easySetup"
  | "console"
  | "windows"
  | "afk"
  | "discord"
  | "live"
  /** Acesso remoto pelo celular/navegador (PRO, docs/features/phone-remote.md). */
  | "remote"
  | "avatars"
  | "groups"
  | "scripts"
  /** Bloco de notas com abas e PIN de tela (docs/features/notes.md). */
  | "notes"
  | "theme"
  /** Mods de aparência: pacotes de texturas, sons e fontes (docs/features/mods.md). */
  | "mods"
  | "nexus"
  /** API HTTP local para scripts (docs/features/webserver.md); página própria desde 01/12/2026. */
  | "webserver"
  | "settings"
  | "changelog"
  /** Free × PRO; aberta por `openUpgradeDialog` (src/upgrade/upgradeDialogState.ts). */
  | "plans";

export function normalizeServerPreference(value: string | undefined): ServerPreference {
  switch ((value || "").trim().toLowerCase()) {
    case "none":
    case "off":
      return "none";
    case "random":
      return "random";
    case "emptiest":
      return "emptiest";
    case "fullest":
      return "fullest";
    case "lowestping":
      return "lowestping";
    case "pingemptiest":
      return "pingemptiest";
    // Desconhecido e o nome antigo ("default") caem no padrão novo.
    default:
      return "bestfit";
  }
}

import { REPO_URL } from "./repo";
import {
  isAccountModeratedError,
  isLaunchAlreadyActiveError,
  launchErrorText,
  moderatedHintText,
  moderatedNoticeText,
  movedToModeratedIsLock,
  lockedHintText,
  lockedNoticeText,
} from "./utils/robloxErrors";
import { toneFromMessage, type ToastTone } from "./utils/toastTone";
import { recordRecentGame, addRecentJob } from "./components/server-list/types";
import { isUpdateVersionSkipped } from "./updateSkip";
import { accountLabel, maskAccountName } from "./utils/accountName";
import { clientHealthLabel, wrongAccountToast } from "./utils/clientHealth";
import { autoReconnectLabel } from "./utils/autoReconnect";
import {
  EMPTY_AWAY_DIGEST,
  afkFailureEvents,
  awayDigestReducer,
  awayUnreadCount,
  clientHealthEvent,
  type AwayEvent,
} from "./utils/awayDigest";
import { type AccountCheckSummary } from "./utils/accountCheck";
import {
  failureRow,
  patchRow,
  pendingRows,
  recheckRow,
  reloginErrorText,
  reloginGaveUp,
  refreshBlockedByClient,
  reloginWindowClosed,
  type ActionKind,
  type ActionReport,
  type ActionReportRow,
  type RecheckResult,
} from "./utils/actionReport";

/** Resultado da troca entre as edições grátis (`switchEdition`). */
export type EditionSwitchOutcome = "started" | "unavailable" | "failed";

/** O que uma checagem de atualização deu, por dentro (`checkForUpdates` devolve só "abriu"). */
type UpdateCheckOutcome = "opened" | "none" | "skipped" | "failed" | "license";

/** Respiro entre duas contas no "Re-check signed-out accounts". */
export const RECHECK_GAP_MS = 600;

/**
 * Pausa entre um login e o próximo no "Sign in again" em lote (investigação
 * das contas trancadas, 06/12/2026): um login atrás do outro, sem respiro, é
 * sinal de automação. Objeto para os testes encurtarem a espera.
 */
export const reloginPacing = { gapMs: 30_000 };
import {
  type AppEdition,
  normalizeAppEdition,
  getUpdaterSkipVersionKey, normalizeUpdaterFeatureChannel, normalizeUpdaterReleaseChannel,
  isProEdition,
  resolveUpdaterFeatureChannel,
  type UpdaterFeatureChannel, type UpdaterReleaseChannel,
  UPDATER_RELEASE_CHANNEL,
} from "./updaterChannels";
import { PRO_COMPILED } from "./upgrade/compiledEdition";
import { placeAccountsOrder } from "./utils/accountPlacement";
import { rememberClientMemory } from "./utils/measuredClientMemory";
import { randomMaxFor } from "./utils/randomTiming";
import {
  parseLockedGroups,
  parsePinnedAccounts,
  parseStreamerBefore,
  pinnedFirst,
  serializeLockedGroups,
  serializePinnedAccounts,
  streamerModeStep,
} from "./utils/accountListPrefs";

function installsFreeOverPro(proCompiled: boolean, running: AppEdition, featureChannel: string | null | undefined): boolean {
  if (!proCompiled || !isProEdition(running) || !featureChannel) return false;
  return !isProEdition(normalizeAppEdition(featureChannel));
}

/**
 * Uma linha de `get_running_instances`. O backend manda em snake_case
 * (`user_id`); os retratos antigos dos testes usam `userId`. Vale o que vier.
 */
interface RunningInstanceRow {
  userId?: number | null;
  user_id?: number | null;
  /** Aberto fora do app (pelo site) e reconhecido depois. */
  adopted?: boolean;
  /** Queda lida do log (`commands/client_health.rs`). */
  health?: ClientHealth | null;
  /** Memória e limite (`commands/memory_ceiling.rs`); só cliente do app. */
  memory?: ClientMemory | null;
  /** Controle de CPU (`commands/cpu_control.rs`, PRO); só cliente do app. */
  cpu?: ClientCpu | null;
  /** CPU %, memória e tempo aberto (`commands/process_usage.rs`, só leitura, as duas builds). */
  usage?: ProcessUsage | null;
}

/**
 * O launch foi pedido mas a fila ainda não existe: a tela está conferindo se a
 * conta já está online e escolhendo o servidor (preferência de servidor). A
 * Sessão mostra isto para o clique ter resposta na hora (relato do dono,
 * 15/10/2026: clicar em Entrar não mostrava nada por alguns segundos).
 */
export interface LaunchPreparing {
  userIds: number[];
  step: "checking" | "server" | "starting";
}

/** Barra de progresso do launch: uma conta (`single`) ou um lote (`multi`). */
interface LaunchProgressState {
  mode: "single" | "multi";
  /** Quantas já saíram e de quantas; `userId` é a que está abrindo agora. */
  current: number;
  total: number;
  userId: number | null;
}

export type LaunchLogLevel = "info" | "success" | "warn" | "error" | "debug";

export interface LaunchLogEntry {
  id: number;
  userId: number | null;
  level: LaunchLogLevel;
  step: string;
  /** A frase em inglês já montada: o que vale quando a linha não traz `key`. */
  message: string;
  /**
   * A frase em inglês com `{{parametros}}` (também a chave do catálogo de
   * idiomas). O Console traduz `t(key, params)` na hora de desenhar, então
   * trocar o idioma traduz as linhas que já estão na tela. Ver
   * `utils/launchLog.ts` e docs/features/console.md.
   */
  key?: string;
  params?: Record<string, unknown>;
  ts: number;
}

type ActionStatusTone = ToastTone;

/** A frase da linha de status do rodapé e quando ela entrou. */
interface ActionStatusState {
  message: string;
  tone: ActionStatusTone;
  at: number;
}

/** Estado do botão "Download"/"Reinstall" de Settings > Accounts. */
export type BrowserDownloadState = {
  active: boolean;
  /** Em que passo o download está; `ready` = pronto para usar. */
  stage: "resolving" | "downloading" | "extracting" | "error" | "ready";
  percent: number | null;
  error: string | null;
}

/**
 * Um toast na fila. O tom é calculado uma vez, em `addToast`, e viaja junto —
 * quem desenha (`App`) não precisa reinspecionar o texto. O `id` é a chave
 * estável da lista: com `key={i}` a saída do primeiro toast renumerava os que
 * sobravam e reiniciava a animação de entrada deles.
 */
export interface Toast {
  id: number;
  message: string;
  tone: ToastTone;
  /** Botão no próprio toast (hoje só o "Undo" da remoção de contas). */
  action?: ToastAction;
}

export interface ToastAction {
  label: string;
  run: () => void;
}

export interface ToastOptions {
  action?: ToastAction;
  /** Quanto o toast fica na tela; o padrão é 2,5 s. */
  durationMs?: number;
}

/** Espera para juntar contas banidas/restritas num toast só. */
const MODERATED_TOAST_GROUP_MS = 700;
/** Uma conta já avisada como banida/restrita não repete o toast neste intervalo. */
const MODERATED_TOAST_REPEAT_MS = 15_000;

/** Quanto tempo o "Undo" da remoção fica oferecido. */
export const UNDO_REMOVE_TOAST_MS = 10_000;

/** Uma conta dentro do Auto Rejoin (`isPlayer` = conta principal, que o ciclo não reinicia). */
export interface BottingAccountStatus {
  userId: number;
  isPlayer: boolean;
  /** Fase do ciclo como o backend escreve; `disconnected` = a conta caiu do jogo. */
  phase: string;
  disconnected: boolean;
  /** Quantas vezes seguidas o rejoin falhou e o último erro. */
  retryCount: number;
  lastError: string | null;
  /** Relógios em ms desde a época; nulos quando não há nada agendado. */
  nextRestartAtMs: number | null; playerGraceUntilMs: number | null;
}

/** Retrato da sessão do Auto Rejoin (espelho do `BottingStatusPayload` do backend). */
export interface BottingStatus {
  active: boolean;
  startedAtMs: number | null;
  /** O jogo do ciclo: place, servidor (vazio = qualquer) e launch data. */
  placeId: number; jobId: string; launchData: string;
  /** Minutos entre dois reinícios da mesma conta. */
  intervalMinutes: number;
  /** Teto da faixa da opção Random (`0` ou ausente = fixo). */
  intervalMaxMinutes?: number;
  /** Segundos de espera entre uma conta e a próxima. */
  launchDelaySeconds: number;
  launchDelayMaxSeconds?: number;
  /** Carência das contas principais antes de o ciclo mexer nelas. */
  playerGraceMinutes: number;
  /** Todas as contas da sessão; as principais também ficam em `playerUserIds`. */
  userIds: number[];
  playerUserIds: number[];
  accounts: BottingAccountStatus[];
  /**
   * Ordem em que o backend montou este status (cresce a cada montagem). A
   * resposta de um comando e o evento `botting-status` chegam em qualquer
   * ordem: o de número menor é mais velho e não pode apagar o mais novo.
   */
  revision?: number;
}

/** O status que fica: `next`, a não ser que ele seja mais velho que `prev`. */
export function newerBottingStatus(prev: BottingStatus | null, next: BottingStatus): BottingStatus {
  if (prev && typeof prev.revision === "number" && typeof next.revision === "number" && next.revision < prev.revision) {
    return prev;
  }
  return next;
}

/** O que a tela manda para ligar o Auto Rejoin (`start_botting_mode`). */
export interface BottingStartConfig {
  userIds: number[];
  /** Contas principais: entram na sessão, mas o ciclo não as reinicia. */
  playerUserIds: number[];
  /** O jogo: place, servidor (vazio = qualquer) e launch data. */
  placeId: number; jobId: string; launchData: string;
  /** Minutos do ciclo e segundos entre uma conta e a próxima. */
  intervalMinutes: number; launchDelaySeconds: number;
  /** Teto da opção Random de cada tempo; `0`/ausente = tempo fixo. */
  intervalMaxMinutes?: number;
  launchDelayMaxSeconds?: number;
  playerGraceMinutes: number;
  /**
   * A sessão nasce sobre contas que **já estão em jogo**: elas não são
   * fechadas nem relançadas na primeira passagem, só entram no ciclo.
   */
  adoptRunning?: boolean;
}

/** Uma conta que está no AFK mode, com o relógio dela. */
export interface AfkAccountStatus {
  userId: number;
  /** Último envio, ou a entrada no modo enquanto não houve envio. */
  lastSendAtMs: number;
  /** Próxima visita. Depois de uma recusa, a nova tentativa (30 s). */
  nextSendAtMs: number;
  sends: number;
  lastError: string | null;
  /**
   * `noWindow`, `focusDenied`, `keyRefused`, `clickRefused`, `pointCovered`
   * (outra janela cobre o ponto do clique) ou `internal`; no modo gravação,
   * também `noRecording`, `focusLost` e `stopped`. A tela escolhe a frase traduzida por aqui, em vez de casar o texto em inglês
   * do backend.
   */
  lastErrorCode: string | null;
}

/** Retrato do Modo AFK (`get_afk_mode_status` e o evento `afk-status`). */
export type AfkStatus = {
  active: boolean;
  startedAtMs: number | null;
  /**
   * Quando o primeiro aperto de tecla deve acontecer (ms), ou `null`/ausente
   * quando não há um agendado. Só o tipo: quem preenche é o backend (D2).
   */
  initialPressAt?: number | null;
  /** Segundos entre dois envios da mesma conta, contados do fim do ciclo. */
  intervalSeconds: number;
  /**
   * Teto da opção Random (`Afk.IntervalRandom`): com ele acima do intervalo, a
   * espera de cada conta é sorteada entre os dois. `0` ou ausente = tempo fixo.
   */
  intervalMaxSeconds?: number;
  key: string;
  mode: AfkMode;
  /** Ponto padrão do modo clique, em % da janela. */
  clickX: number;
  clickY: number;
  accounts: AfkAccountStatus[];
  /**
   * O ciclo está na hora mas espera: há uma janela em tela cheia de outro
   * programa na frente (`Afk.WaitForFullscreen`). O backend sempre manda;
   * opcional só para os retratos antigos dos testes.
   */
  waitingFullscreen?: boolean;
}

/**
 * Parada de emergência por chacoalhar o mouse (`Afk.ShakeToStop`,
 * commands/shake_stop.rs): o backend já ligou as bandeiras dos botões Parar
 * quando isto chega. Fica guardada até o usuário fechar o aviso ou ligar o modo
 * de novo.
 */
export interface AfkEmergencyStop {
  /** Hoje só `shake`. */
  reason: string;
  /** Havia sessão do Modo AFK, e ela recebeu o parar. */
  afk: boolean;
  /** Havia gravação tocando avulsa, e ela recebeu o parar. */
  recordings: boolean;
  atMs: number;
}

/** O que a tela manda para ligar o Modo AFK (`start_afk_mode`). */
export type AfkStartConfig = {
  userIds: number[];
  /** Minutos e segundos da tela somados; o backend trava em 5..=7200. */
  intervalSeconds: number;
  /** Tecla ou combinação gravada no campo (`Ctrl+Shift+E`), feita das teclas-base de `afkKeys`; o backend recusa qualquer outra. No modo clique, ignorada. */
  key: string;
  mode: AfkMode;
  /** Ponto de quem não tem ponto próprio, em % da janela. */
  clickX: number;
  clickY: number;
}

/** O Marcar: de que conta é a janela sob o cursor e onde, em % dela. */
export interface AfkCapturedPoint {
  userId: number;
  xPct: number;
  yPct: number;
}

/** Onde uma conta está jogando agora, segundo a presença do Roblox. */
export interface AccountGameLocation {
  userId: number;
  inGame: boolean;
  placeId: number | null;
  /** Só vem com o cookie da própria conta. */
  jobId: string | null;
}

// Mora em utils/ para os módulos puros (presets) usarem sem carregar o store.
export { parsePrivateServerCode } from "./utils/privateServerCode";
import { parsePrivateServerCode } from "./utils/privateServerCode";
import { savedModeration, savedStanding, withSaved } from "./utils/savedCheck";

/**
 * Explicit place/job for a launch. When provided, these take precedence over
 * the placeId/jobId held in store state — avoiding a stale-state race where a
 * caller sets place/job via setState and immediately triggers a launch (the
 * launch closure would otherwise still read the PREVIOUS place/job).
 */
/**
 * O que aconteceu com um launch de uma conta: `started` = o backend aceitou (o
 * cliente está subindo, ou a conta entrou no fim da fila que já roda);
 * `refused` = a sequência em andamento não aceita conta nova (a da reconexão
 * automática); `failed` = erro de launch (já reportado na tela). Quem chama usa
 * isto para não anunciar sucesso quando nada começou.
 */
export type LaunchAttempt = "started" | "refused" | "failed";

export interface LaunchTarget {
  placeId?: string;
  jobId?: string;
  /**
   * Overrides the store's `launchData` for this launch only (used by targets
   * resolved from a join link, which can carry their own launch data).
   */
  launchData?: string;
  /**
   * Forces a VIP/private join instead of parsing it out of `jobId`.
   * `joinServer` forwards it to `launch_roblox`; `launchMultiple` encodes it as
   * a `vip:<code>` job because `launch_multiple` has no such parameter.
   */
  joinVip?: boolean;
  /** VIP/private server code (link code or access code) used with `joinVip`. */
  linkCode?: string;
  /**
   * "Join by following": the accounts follow this user (`RequestFollowUser`),
   * like the old Roblox Account Manager, instead of asking for the exact
   * server. `placeId` stays the user's game. Only `launchMultiple` sends it.
   */
  followUserId?: number;
  /**
   * The Job ID was picked by the screen (server preference), not by the user:
   * the launch queue re-checks the free seats before each account and moves the
   * remaining accounts to another server when it fills up. Never set for a Job
   * ID the user typed, pasted or chose on the Servers tab. Only `launchMultiple`
   * sends it.
   */
  autoServer?: AutoServerPick;
  /**
   * Origem do launch (item 17): `true` só no Play da Choose Game e no Play da
   * linha da conta, onde a pessoa clicou e pode responder "Atualizar o Roblox?".
   * Preset, bandeja, webview e scripts nunca mandam. Ausente = `false`.
   */
  askRobloxUpdate?: boolean;
}

/** O servidor que a tela escolheu sozinha para um lote (`LaunchTarget.autoServer`). */
export interface AutoServerPick {
  preference: string;
  playing: number;
  maxPlayers: number;
}

/** `report`: a ação abre a janela de resultados conta a conta (menus "Actions" e clique direito). */
export interface ActionReportOptions {
  report?: boolean;
}

/*
 * O contexto é declarado em partes, uma por área do store. `StoreValue` junta
 * todas; os nomes são a API que ~150 telas leem e não mudam.
 */

/** Lista de contas: dados, gravação e o que cada linha mostra. */
interface AccountListPart {
  accounts: Account[];
  /** As contas agrupadas (ou o grupo único `__all__`), já filtradas pela busca. */
  groups: ParsedGroup[];
  loadAccounts: () => Promise<void>;
  saveAccounts: () => Promise<void>;
  /** Grava a conta como veio: a tela só muda o campo editado (senha e cookie seguem). */
  updateAccount: (account: Account) => Promise<void>;
  /**
   * Pede um cookie novo para a conta. Derruba as outras sessões dela: só em
   * ação explícita ou no refresh automático. Erro volta para quem chamou.
   */
  /** `confirmed`: a pessoa já aceitou derrubar a conta que está jogando. */
  refreshCookie: (userId: number, confirmed?: boolean) => Promise<boolean>;
  /** Ordena o grupo pelo nome mostrado, sem tirar o grupo do lugar na lista. */
  sortGroupAlphabetically: (groupKey: string) => void;
  reorderAccounts: (draggedUserId: number, targetUserId: number) => Promise<void>;
  openLoginBrowser: () => Promise<void>;
  openAccountBrowser: (userId: number) => Promise<void>;
  /** Download do navegador de login; `null` antes do primeiro pedido. */
  browserDownload: null | BrowserDownloadState;
  /** Foto (headshot) por conta. */
  avatarUrls: Map<number, string>;
  /** Tipo de presença do Roblox por conta (com `General.ShowPresence`). */
  presenceByUserId: Map<number, number>;
  /**
   * Marca (ou desmarca, com `null`) a conta principal: no máximo uma
   * (`set_main_account`). Relê as contas para a coroa sair da anterior.
   */
  setMainAccount: (userId: number | null) => Promise<void>;
  /** Contas fixadas no topo do grupo (`General.PinnedAccounts`). Só visual: o launch não muda de ordem. */
  pinnedAccounts: Set<number>;
  setAccountPinned: (userId: number, pinned: boolean) => void;
  /** Grupos trancados (`General.LockedGroups`): a lista não arrasta, renomeia nem remove. Nunca trava launch. */
  lockedGroups: Set<string>;
  setGroupLocked: (groupKey: string, locked: boolean) => void;
}

/** Busca, seleção, grupos recolhidos e nomes escondidos. */
interface SelectionPart {
  searchQuery: string;
  setSearchQuery: (q: string) => void;
  selectedIds: Set<number>;
  setSelectedIds: (ids: Set<number>) => void;
  /** A conta selecionada quando há exatamente uma. */
  selectedAccount: Account | null;
  /** As selecionadas, na ordem da lista. */
  selectedAccounts: Account[];
  /** Clique numa linha: Shift faz intervalo, Ctrl/Alt/Meta alterna. */
  handleSelect: (userId: number, e: ReactMouseEvent) => void;
  selectSingle: (userId: number) => void;
  selectAll: () => void;
  deselectAll: () => void;
  toggleSelectAll: () => void;
  /** Setas do teclado: um passo para cima ou para baixo (Shift soma). */
  navigateSelection: (direction: "up" | "down", shift: boolean) => void;
  /** Ids na ordem em que aparecem, sem os grupos recolhidos. */
  orderedUserIds: number[];
  showGroups: boolean;
  setShowGroups: (show: boolean) => void;
  collapsedGroups: Set<string>;
  toggleGroup: (group: string) => void;
  /** `General.HideUsernames` e quantas letras do nome ficam à vista. */
  hideUsernames: boolean;
  setHideUsernames: (hide: boolean) => void;
  hiddenNameLetters: number;
  showAvatarsWhenHidden: boolean;
  /**
   * Modo streamer (`General.StreamerMode`): esconde os nomes e, onde a função
   * PRO vale, tira o MultiAlt das gravações. Desligar devolve o que estava antes.
   */
  streamerMode: boolean;
  setStreamerMode: (on: boolean) => Promise<void>;
}

/** Janela: menus, diálogos simples, rodapé, faixa de erro e modal. */
interface ScreenPart {
  sidebarOpen: boolean;
  setSidebarOpen: (open: boolean) => void;
  contextMenu: { x: number; y: number } | null;
  openContextMenu: (x: number, y: number) => void;
  closeContextMenu: () => void;
  /** A frase da linha de status do rodapé; some sozinha. */
  actionStatus: ActionStatusState | null;
  /** A faixa vermelha de erro (`null` = escondida). */
  error: string | null;
  setError: (e: string | null) => void;
  modal: { title: string; content: string } | null;
  showModal: (title: string, content: string) => void;
  closeModal: () => void;
  serverListOpen: boolean;
  setServerListOpen: (open: boolean) => void;
  accountUtilsOpen: boolean;
  setAccountUtilsOpen: (open: boolean) => void;
  accountFieldsOpen: boolean;
  setAccountFieldsOpen: (open: boolean) => void;
  importDialogOpen: boolean;
  setImportDialogOpen: (open: boolean) => void;
  generatorDialogOpen: boolean;
  setGeneratorDialogOpen: (open: boolean) => void;
  versionsDialogOpen: boolean;
  setVersionsDialogOpen: (open: boolean) => void;
  /** Peças do avatar que a conta não tem (aviso depois de vestir). */
  missingAssets: { userId: number; username: string; assetIds: number[] } | null;
  setMissingAssets: (v: { userId: number; username: string; assetIds: number[] } | null) => void;
}

/** Os campos de jogo da tela, que também ficam no INI (`General.Saved*`). */
interface LaunchFieldsPart {
  placeId: string;
  setPlaceId: (id: string) => void;
  jobId: string;
  setJobId: (id: string) => void;
  launchData: string;
  setLaunchData: (data: string) => void;
  /** `General.ShuffleJobId`: sortear o servidor a cada launch. */
  shuffleJobId: boolean;
  setShuffleJobId: (shuffle: boolean) => void;
}

/** Clientes abertos, Auto Rejoin, Modo AFK e gerador. */
interface RunPart {
  /** Contas cujo launch acabou de ser pedido (o botão mostra "entrando"). */
  joiningAccounts: Set<number>;
  launchProgress: LaunchProgressState | null;
  /** Contas com cliente aberto, pelo polling dos processos. */
  launchedByProgram: Set<number>;
  /** Traz a janela da conta para a frente. Erro vai à faixa e volta a quem chamou. */
  focusRobloxClient: (userId: number) => Promise<boolean>;
  bottingStatus: BottingStatus | null;
  refreshBottingStatus: () => Promise<void>;
  startBottingMode: (config: BottingStartConfig) => Promise<void>;
  /** `closeBotAccounts` fecha só as alts da sessão; sem ele nada fecha. */
  stopBottingMode: (closeBotAccounts: boolean) => Promise<void>;
  setBottingPlayerAccounts: (userIds: number[]) => Promise<void>;
  bottingAccountAction: (userId: number, action: "disconnect" | "close" | "closeDisconnect" | "restartClient" | "restartLoop") => Promise<void>;
  afkStatus: null | AfkStatus; refreshAfkStatus: () => Promise<void>;
  /** Contas criadas pelo criador que não puderam ser gravadas: o aviso mostra usuário e senha. */
  unsavedAccounts: UnsavedAccount[];
  dismissUnsavedAccounts: () => void;
}

/** Settings, tema, cofre de contas e o primeiro uso. */
interface SettingsPart {
  /** O INI inteiro por seção; `null` até a primeira leitura. */
  settings: Record<string, Record<string, string>> | null;
  reloadSettings: () => Promise<void>;
  /**
   * Versão padrão do Roblox (`null` = a oficial). Grava por
   * `versions_set_default`; o tipo é `void`, mas devolve a promessa da gravação.
   */
  setDefaultVersion: (versionId: string | null) => void;
  platformCapabilities: PlatformCapabilities | null;
  theme: ThemeData | null;
  /** Mostra um tema sem gravar (editor de tema). */
  applyThemePreview: (theme: ThemeData) => void;
  saveTheme: (theme: ThemeData) => Promise<void>;
  /** `Developer.DevMode`. */
  devMode: boolean;
  /** O cofre pede senha e ainda não foi aberto. */
  needsPassword: boolean;
  unlocking: boolean;
  /** Tela de criptografia: aberta, em que modo e o que deu errado. */
  encryptionSetupOpen: boolean;
  encryptionSetupMode: "firstRun" | "settings";
  encryptionSetupError: string | null;
  applyingEncryption: boolean;
  /** O cofre tem senha da pessoa (`null` antes de saber). */
  accountsEncrypted: boolean | null;
  openEncryptionSetupFromSettings: () => void;
  closeEncryptionSetup: () => void;
  applyEncryptionMethod: (method: "default" | "password", password?: string) => Promise<void>;
  /** Tour do primeiro uso: aberto e se veio do primeiro uso ou da Settings. */
  firstRunWalkthroughOpen: boolean;
  firstRunWalkthroughMode: "firstRun" | "manual";
  openFirstRunWalkthroughFromSettings: () => void;
  closeFirstRunWalkthrough: () => void;
  completeFirstRunWalkthrough: () => Promise<void>;
  skipFirstRunWalkthrough: () => Promise<void>;
  /** O boot terminou (contas, settings e tema lidos). */
  initialized: boolean;
}

/** Atualizador: o resto mora no corpo de `StoreValue`. */
interface UpdaterPart {
  /** Abre o diálogo de atualização com um exemplo (botão do Developer). */
  openUpdatePreviewDialog: () => void;
}

export interface StoreValue
  extends AccountListPart, SelectionPart, ScreenPart, LaunchFieldsPart, RunPart, SettingsPart, UpdaterPart {
  /**
   * `password` só quando a linha colada trazia `usuario:senha` antes do cookie
   * (o formato do import): vai separado para o `add_account`, nunca no cookie.
   */
  addAccountByCookie: (cookie: string, password?: string, typedName?: string) => Promise<void>;
  removeAccounts: (userIds: number[], options?: ActionReportOptions) => Promise<void>;
  /**
   * Devolve o lote removido de `batchId` (o "Undo" do toast). Só em memória.
   * Cada toast leva o id do seu lote: um Undo antigo não desfaz uma remoção mais
   * nova.
   */
  undoRemoveAccounts: (batchId: number) => Promise<void>;
  chooseGameOpen: boolean;
  setChooseGameOpen: (open: boolean) => void;
  /** `General.ShowRobux` (desligado): o saldo de Robux no painel da conta. */
  showRobux: boolean;
  /** Preferência de servidor do lote (item 4). Persistida em `General.ServerPreference`. */
  serverPreference: ServerPreference;
  setServerPreference: (preference: ServerPreference) => void;
  /**
   * Quantas páginas de 100 servidores a aba Servers varre antes de parar.
   * Persistido em `General.ServerScanPages`.
   */
  serverScanPages: number;
  setServerScanPages: (pages: number) => void;
  /** Código do país exigido ao escolher servidor (`BR`); vazio = sem filtro. */
  serverRegionFilter: string;
  setServerRegionFilter: (countryCode: string) => void;

  /**
   * Moderação lida nesta sessão (banida/advertida/encerrada), por conta. Vem do
   * evento `account-moderation`: consulta no painel, "conferir contas" e a
   * checagem antes do launch. Só em memória.
   */
  moderationByUserId: Map<number, ModerationStatus>;
  /** Consulta a moderação de uma conta agora (sem refresh de sessão). */
  /** `force` (padrão) ignora o cache do backend; `quiet` não mostra toast no erro (leitura automática). */
  checkModeration: (userId: number, options?: { force?: boolean; quiet?: boolean }) => Promise<ModerationStatus | null>;
  /** "Account status" lido nesta sessão, por conta (painel e "Check accounts"). Só em memória. */
  standingByUserId: Map<number, AccountStanding>;
  /** Lê o "Account status" da conta, sem refresh de sessão. Erro volta para quem chamou. */
  checkAccountStanding: (userId: number, force?: boolean) => Promise<AccountStanding>;
  /** Abre a página de situação, violações e recursos do Roblox, logada nesta conta. */
  openAccountAppeals: (userId: number) => Promise<void>;
  /**
   * "Check accounts": sessão e moderação de cada conta, só leitura e com ritmo
   * limitado (`check_accounts`). Termina abrindo a janela de resultados
   * (`accountCheckReport`), com uma conta ou com várias.
   */
  checkAccounts: (userIds: number[]) => Promise<AccountCheckSummary | null>;
  /** Progresso do "Check accounts" em andamento; `null` quando parado. */
  accountCheckProgress: { done: number; total: number } | null;
  /** Resultado do último "Check accounts" em lote; não nulo = a janela de resultados está aberta. */
  accountCheckReport: { results: AccountCheckSummary["results"]; at: number } | null;
  setAccountCheckReport: (report: { results: AccountCheckSummary["results"]; at: number } | null) => void;
  /**
   * Acordos pendentes ("Acordos atualizados") lidos nesta sessão, por conta.
   * Só em memória; `checkTerms` e o evento `account-terms` alimentam.
   */
  termsByUserId: Map<number, TermsState>;
  /** Confere os acordos de uma conta (leitura, sem refresh). */
  checkTerms: (userId: number) => Promise<TermsState | null>;
  /**
   * Confere várias contas e abre a janela de resultados (`termsDialogIds`),
   * que vai enchendo conforme as respostas chegam.
   */
  checkTermsBatch: (userIds: number[]) => Promise<void>;
  /** Uma conta de `checkTermsBatch` ainda não respondeu enquanto isto for `true`. */
  termsChecking: boolean;
  /** Contas da janela de termos; não nulo = a janela está aberta. */
  termsDialogIds: number[] | null;
  setTermsDialogIds: (ids: number[] | null) => void;
  /**
   * Aceita os acordos pendentes da conta (só depois da confirmação da tela).
   * Devolve `true` quando o aceite foi confirmado; senão mostra a resposta
   * exata do Roblox num aviso.
   */
  acceptTerms: (userId: number) => Promise<boolean>;
  /** Contas de `launchedByProgram` cujo cliente foi aberto fora do app (pelo site). */
  adoptedClients: Set<number>;
  /** Clientes abertos fora do app que o backend não reconheceu sozinho. */
  unidentifiedClients: UnidentifiedClient[];
  /** Queda (com motivo) de cada conta em jogo, lida do log do Roblox. */
  clientHealth: Map<number, ClientHealth>;
  /**
   * Memória e limite de cada cliente que o app abriu (teto de memória, só com
   * a feature `memory-trim`). Atualizado no mesmo polling de 2,5 s.
   */
  clientMemory: Map<number, ClientMemory>;
  /**
   * Controle de CPU de cada cliente que o app abriu (aplicado, na carência,
   * recusado). Só PRO; atualizado no mesmo polling de 2,5 s.
   */
  clientCpu: Map<number, ClientCpu>;
  /** CPU %, memória e tempo aberto de cada cliente aberto, no mesmo polling de 2,5 s. */
  clientUsage: Map<number, ProcessUsage>;
  /** Diz ao app de quem é um cliente não identificado (não fecha nada). */
  identifyExternalClient: (pid: number, userId: number) => Promise<boolean>;
  /** Traz para a frente a janela de um cliente pelo PID. */
  focusClientWindow: (pid: number) => Promise<boolean>;
  joinServer: (userId: number, target?: LaunchTarget) => Promise<LaunchAttempt>;
  launchMultiple: (userIds: number[], target?: LaunchTarget) => Promise<void>;
  /**
   * Presets de launch (ideia 13). `presetsDialog` nulo = fechado; com `draft`
   * nulo abre na lista, com rascunho abre no editor. `presetsRevision` sobe a
   * cada resultado de preset (inclusive pelo horário) para a tela reler.
   */
  presetsDialog: { draft: LaunchPreset | null } | null;
  openPresetsDialog: (draft?: LaunchPreset | null) => void;
  closePresetsDialog: () => void;
  presetsRevision: number;
  /** Abre um preset pela fila normal. Devolve se começou. */
  launchPreset: (preset: LaunchPresetView) => Promise<LaunchAttempt>;
  restartRobloxClients: (userIds: number[], options?: ActionReportOptions) => Promise<void>;
  /** Fecha os clientes das contas informadas; devolve quantos foram fechados. */
  closeRobloxClients: (userIds: number[]) => Promise<number>;
  killAllRobloxProcesses: (options?: ActionReportOptions) => Promise<void>;

  /** Fila de launch do lote atual (Painel de Sessão). */
  launchQueue: LaunchQueuePayload | null;
  launchPreparing: LaunchPreparing | null;
  setLaunchPreparing: (value: LaunchPreparing | null) => void;
  /**
   * Make Friends em andamento: uma entrada por conta, com o estado de cada uma.
   * Vem inteiro do backend (`friend-link-state`) — a tela que remonta no meio
   * não perde o progresso, e os dois lugares que disparam a operação mostram a
   * mesma coisa em vez de cada um manter o seu `useState`.
   */
  friendLinkState: FriendLinkState | null;
  /** Lote "Follow a user" em andamento (evento `follow-user-state`). */
  followUserState: FollowUserState | null;
  refreshLaunchQueue: () => Promise<void>;
  /** Tira UMA conta da fila. Nunca fecha um cliente já aberto. */
  cancelAccountLaunch: (userId: number) => Promise<boolean>;
  /** Esvazia a fila; devolve quantas contas saíram. Não fecha clientes. */
  stopLaunchQueue: () => Promise<number>;
  /** Pausa ou retoma a fila (ideia 52). Não fecha cliente nem muda a ordem. */
  setLaunchQueuePaused: (paused: boolean) => Promise<boolean>;
  /**
   * Reconexão automática das contas que caíram (`commands/reconnect.rs`):
   * vem inteira do backend (evento `auto-reconnect`).
   */
  autoReconnect: AutoReconnectEntry[];
  /** "Parar" / "Dispensar": a conta sai da reconexão. Não fecha cliente. */
  stopAutoReconnect: (userId: number) => Promise<boolean>;
  /** "Tentar agora" / "Tentar de novo". */
  retryAutoReconnect: (userId: number) => Promise<boolean>;
  /**
   * Contas cujo cliente fechou no meio do jogo e não está sendo reaberto
   * (`commands/closed_clients.rs`, evento `closed-clients`). "Entrar
   * novamente" é o `joinServer` com `rejoinLaunchTarget` (utils/closedClients.ts).
   */
  closedClients: Map<number, ClosedClient>;
  /** O "×" do aviso: esquece o cliente fechado. Não abre nem fecha nada. */
  dismissClosedClient: (userId: number) => Promise<boolean>;
  /**
   * Liga o Auto Rejoin nas contas que **já estão em jogo**, sem fechar nem
   * relançar o cliente delas.
   *
   * Com sessão ativa é só entrar nela; sem sessão, o place vem da **presença**
   * da conta — usar o place da tela mandaria a conta para outro jogo no
   * primeiro reinício do ciclo.
   */
  adoptRunningIntoBotting: (userIds: number[], options?: AdoptBottingOptions) => Promise<void>;
  /**
   * O place em que as contas estão jogando agora, pela presença de cada uma (a
   * primeira que responder em jogo). `null` quando nenhuma diz.
   */
  detectRunningGamePlace: (userIds: number[]) => Promise<number | null>;
  addBottingAccounts: (userIds: number[], options?: ActionReportOptions) => Promise<void>;
  /**
   * Liga o AFK mode nas contas escolhidas. A cada intervalo o app traz a janela
   * de cada uma para frente, uma depois da outra, manda a tecla e só devolve o
   * foco depois da última — é a única forma de o cliente do Roblox receber a
   * tecla. Sem tecla escolhida o backend recusa ligar.
   */
  startAfkMode: (afkConfig: AfkStartConfig) => Promise<void>;
  /** Para na hora, inclusive um ciclo em andamento. Não fecha cliente nenhum. */
  stopAfkMode: () => Promise<void>; // nenhum cliente fecha
  /** Troca quem está no modo numa sessão em andamento. Lista vazia desliga. */
  setAfkAccounts: (userIds: number[]) => Promise<void>;
  /**
   * Um ciclo agora, nas contas passadas: é assim que o usuário confere que o
   * envio funciona sem esperar o intervalo. Tecla ou clique é o da sessão
   * ligada. Devolve quantas contas receberam.
   */
  afkTriggerNow: (userIds: number[]) => Promise<number>;
  /**
   * Lê a posição do cursor uma vez (a contagem é da tela) e devolve de que conta
   * é a janela embaixo e onde. Rejeita com um **código** (`noCursor`,
   * `noWindow`, `notAnAccountWindow`, `outsideGameArea`) que a tela traduz.
   */
  captureAfkPoint: () => Promise<AfkCapturedPoint>;
  /** A última parada de emergência por chacoalhar o mouse, até o aviso ser fechado. */
  afkEmergencyStop: AfkEmergencyStop | null;
  dismissAfkEmergencyStop: () => void;
  /**
   * "While you were away" (utils/awayDigest.ts): quedas, reconexões, falhas do
   * Modo AFK e paradas de emergência desta sessão do app, do mais novo para o
   * mais antigo. Os toasts somem; isto fica.
   */
  awayEvents: AwayEvent[];
  /** Quantos chegaram depois da última olhada (abrir a página Session zera). */
  awayUnread: number;
  markAwaySeen: () => void;
  clearAwayEvents: () => void;
  /** O vocabulário de teclas-base que o backend sabe mandar no Modo AFK (`get_afk_keys`). */
  afkKeys: string[];
  moveToGroup: (userIds: number[], group: string, options?: ActionReportOptions) => Promise<void>;
  /**
   * "Refresh cookies" das contas escolhidas, com a janela de resultados conta a
   * conta. Sessão morta vira "precisa de login" (não tem como atualizar um
   * cookie que o Roblox invalidou), e a janela oferece "Fazer login de novo".
   */
  refreshCookies: (userIds: number[]) => Promise<void>;
  /**
   * "Fazer login de novo": uma conta por vez, o navegador de login abre com
   * usuário e senha preenchidos (quando salvos), a pessoa resolve o CAPTCHA e
   * o cookie novo entra na mesma conta (`relogin_account`). Atualiza as linhas
   * da janela de resultados aberta, ou abre uma.
   */
  reloginAccounts: (userIds: number[]) => Promise<void>;
  /** Uma fila de "Fazer login de novo" está rodando (mostra o Cancelar). */
  reloginRunning: boolean;
  /**
   * Para a fila de "Fazer login de novo": fecha o navegador de login, e as
   * contas que faltavam ficam marcadas como não logadas (pedido de 03/12/2026).
   */
  cancelRelogin: () => void;
  /**
   * "Re-check signed-out accounts": confere de novo, uma por vez, todas as
   * contas marcadas inválidas (`recheck_account_session`, só leitura, sem
   * refresh) e mostra o resultado na janela de resultados.
   */
  recheckInvalidAccounts: () => Promise<void>;
  /** Resultado conta a conta da última ação do menu; não nulo = janela aberta. */
  actionReport: ActionReport | null;
  setActionReport: (report: ActionReport | null) => void;
  /** Abre a janela de resultados de uma ação com as contas "na fila". */
  startActionReport: (kind: ActionKind, title: string, userIds: number[], extra?: Partial<ActionReport>) => void;
  /** Troca a linha de uma conta na janela aberta. */
  patchActionRow: (row: ActionReportRow) => void;
  /** Marca a ação como terminada (com resumo e linhas finais, quando vierem). */
  finishActionReport: (extra?: Partial<ActionReport>) => void;
  /**
   * Renomeia o grupo `from` (ou junta-o a `to`, se já existir): contas e
   * `General.GroupOrder` no backend, estado colapsado aqui. `Default` não se
   * renomeia. Devolve `true` quando renomeou.
   */
  renameGroup: (from: string, to: string) => Promise<boolean>;
  /**
   * O soltar do arraste da lista: põe `userIds` juntas, na ordem dada, antes de
   * `beforeId` (null = fim do grupo) e, com `group`, nesse grupo (null mantém o
   * grupo de cada uma — a lista sem cabeçalhos). Grava como o resto: o grupo
   * novo pelo `update_account`, a ordem pelo `reorder_accounts`. Regras puras em
   * utils/accountPlacement.ts.
   */
  placeAccounts: (userIds: number[], group: string | null, beforeId: number | null) => Promise<void>;
  launchLogs: LaunchLogEntry[];
  clearLaunchLogs: () => void;
  /**
   * Grupo sendo arrastado pelo punho do cabeçalho (arraste nativo do HTML). O
   * arraste de contas é outro (pointer events, useAccountDrag) e não passa por
   * aqui: um não age sobre o outro.
   */
  groupDragState: { groupKey: string } | null;
  setGroupDragState: (s: { groupKey: string } | null) => void;
  /** Move um grupo para a posição de outro e guarda a ordem em `General.GroupOrder`. */
  reorderGroups: (draggedKey: string, targetKey: string) => Promise<void>;

  toasts: Toast[];
  addToast: (msg: string, tone?: ToastTone, options?: ToastOptions) => void;
  dismissToast: (id: number) => void;
  /**
   * Destranca as contas. Com `rememberHours`, guarda a senha protegida pelo SO
   * por esse tempo; sem ele, apaga qualquer lembrete anterior.
   */
  unlock: (password: string, rememberHours?: number) => Promise<void>;
  /**
   * "Forgot password? Start over" (tela de senha): o backend renomeia o cofre
   * trancado (nunca apaga) e o app volta à tela de proteção do primeiro uso,
   * sem contas. Erro sobe para a tela, que continua trancada.
   */
  startOverForgottenPassword: () => Promise<void>;
  /**
   * Tela trancada por inatividade (ideia 27). Só a tela: o app segue montado
   * por baixo e nada que esteja rodando para.
   */
  appLocked: boolean;
  lockApp: () => void;
  /** Confere a senha (`verify_app_password`) e destranca; devolve o erro, se houver. */
  unlockApp: (password: string) => Promise<string | null>;
  /** Problema com o AccountData.key; a faixa fixa desenha isto. */
  vaultKeyWarning: VaultKeyWarning | null;
  /** Página aberta na área principal. Ver `AppPage`. */
  activePage: AppPage;
  setActivePage: (page: AppPage) => void;

  /**
   * Os `set<Algo>Open` das telas que viraram página são adaptadores: `true`
   * navega para a página, `false` volta para a lista de contas **só se** aquela
   * página for a aberta (fechar o que não está aberto não tira ninguém do lugar).
   */
  setSettingsOpen: (open: boolean) => void;
  setThemeEditorOpen: (open: boolean) => void;
  setNexusOpen: (open: boolean) => void;
  setScriptsOpen: (open: boolean) => void;
  /**
   * Abre a página Settings numa seção (link de outra tela: "Auto Rejoin is
   * off" leva a Keep in game, o CAPTCHA do login a Accounts). `seq` muda a
   * cada pedido, para pedir de novo a mesma seção depois de o usuário trocar.
   */
  settingsSectionRequest: { section: SettingsTabId; seq: number } | null;
  openSettingsSection: (section: SettingsTabId) => void;
  /**
   * Grava uma setting fora da página Settings (ex.: o padrão de reconexão na
   * página Session). A tela muda na hora; se o INI recusar, volta o valor
   * antigo e avisa. A página Settings relê tudo ao abrir, então as duas telas
   * mostram o mesmo valor.
   */
  updateSetting: (section: string, key: string, value: string) => Promise<void>;
  /**
   * Muda um valor só na store, sem gravar (`undefined` tira a chave). Serve à
   * página Settings, que grava pelo próprio `useSettings`, para o que o app
   * lê das settings ao vivo valer na hora (ex.: o bloqueio por inatividade)
   * em vez de só quando a pessoa sai da página.
   */
  applyLocalSetting: (section: string, key: string, value: string | undefined) => void;
  bulkCredentialsOpen: boolean;
  setBulkCredentialsOpen: (open: boolean) => void;
  importDialogTab: "cookie" | "userpass" | "legacy" | "passwords";
  setImportDialogTab: (tab: "cookie" | "userpass" | "legacy" | "passwords") => void;
  /**
   * Janela do Modo AFK (Auto Rejoin + cliques AFK). Uma só: antes eram dois
   * diálogos, e quem ligava o Auto Rejoin pelo "Em jogo" não achava onde
   * configurá-lo nem pará-lo.
   */
  afkModeDialog: AfkModeDialogState | null;
  openAfkMode: (opts?: Partial<AfkModeDialogState>) => void;
  closeAfkMode: () => void;
  /**
   * Abre o Modo AFK na aba Auto Rejoin, opcionalmente já com um jogo escolhido
   * (clique direito numa lista de jogos). O jogo **vence o rascunho salvo**.
   */
  openBottingDialog: (placeId?: string) => void;
  openGeneratorDialog: () => void;
  /** Checagem "o launch não faz nada" (ideia 16) — Settings e a faixa de erro. */
  diagnosticsOpen: boolean;
  setDiagnosticsOpen: (open: boolean) => void;
  /** Checagem do navegador de login (`run_browser_diagnostics`). */
  browserCheckOpen: boolean;
  setBrowserCheckOpen: (open: boolean) => void;
  /** Adicionar conta por Quick Login (ideia 12) — menu Add e AddAccountDialog. */
  quickLoginOpen: boolean;
  setQuickLoginOpen: (open: boolean) => void;
  /** Abre (ou fecha) o Modo AFK na aba de cliques AFK — o atalho da barra. */
  setAfkDialogOpen: (visible: boolean) => void;
  setAvatarsDialogOpen: (open: boolean) => void;
  /** Invalida e busca de novo o headshot das contas cujo avatar mudou. */
  refreshAvatarHeadshots: (userIds: number[]) => Promise<void>;
  setSessionDialogOpen: (open: boolean) => void;
  /** A edição instalada (do backend): sem escolha em Settings › Updates, o updater segue esta. */
  runningFeatureChannel: UpdaterFeatureChannel;
  /** A edição instalada com as PRO (`pro-standard`/`pro`); na grátis, igual a `runningFeatureChannel`. */
  runningEdition: AppEdition;
  /**
   * A atualização achada pela última checagem (a faixa e o diálogo leem
   * daqui); `null` sem nada novo.
   */
  updateInfo: {
    /** A versão nova e a instalada. */
    version: string; currentVersion: string;
    /** Data e notas da release, como o GitHub devolve (vazias quando faltam). */
    date: string; body: string;
    /** Os canais em que ela foi achada (é a chave do "Skip This Version"). */
    releaseChannel: UpdaterReleaseChannel; featureChannel: UpdaterFeatureChannel;
    /** O diálogo baixa e instala sozinho (troca de edição pedida pela pessoa). */
    autoInstall?: boolean;
    toFreeEdition?: boolean;
  } | null;
  updateDialogOpen: boolean;
  setUpdateDialogOpen: (open: boolean) => void;
  /** `true` quando achou uma atualização e abriu o diálogo. */
  checkForUpdates: (
    manual?: boolean,
    channels?: { releaseChannel?: string; featureChannel?: string },
    options?: { autoInstall?: boolean; noUpdateMessage?: string }
  ) => Promise<boolean>;
  /**
   * Passa o updater para a edição completa (`General.UpdaterFeatureChannel =
   * nexus-ws`) e baixa e instala o instalador dela pelo próprio updater do app —
   * mesmo na mesma versão. Ver docs/features/avatars.md.
   */
  switchToCompleteEdition: () => Promise<boolean>;
  /**
   * Settings › Updates › Edition, entre as grátis: grava a escolha e abre o
   * diálogo de atualização que baixa e instala sozinho. Sem aviso solto: quem
   * chama mostra o resultado na própria linha (`started` = o diálogo abriu;
   * `unavailable` = não há build dessa edição; `failed` = a checagem falhou).
   */
  switchEdition: (target: UpdaterFeatureChannel) => Promise<EditionSwitchOutcome>;
  /** Abre a conta no navegador em roblox.com/not-approved (motivo e recurso). */
  openAccountRestriction: (userId: number) => Promise<void>;
  /** `force=true` apaga a instalação existente e baixa de novo (botão Reinstall). */
  ensureBrowserDownload: (reinstall?: boolean) => Promise<boolean>;
}

const StoreContext = createContext<StoreValue | null>(null);

/** O estado global do app. Só funciona dentro do `StoreProvider`. */
export function useStore(): StoreValue {
  const store = useContext(StoreContext);
  if (store === null) throw new Error("useStore requires StoreProvider");
  return store;
}


/** Uma linha de `get_presence` (o backend antigo mandava em snake_case). */
type PresenceRow = {
  userId?: number;
  user_id?: number;
  userPresenceType?: number;
  user_presence_type?: number;
};

/**
 * O status de quando o backend avisa que parou o Auto Rejoin sem a tela ter
 * recebido status nenhum antes: desligado, com os tempos padrão (19 min de
 * ciclo, 20 s entre contas, 15 min de carência).
 */
const STOPPED_BOTTING_STATUS: BottingStatus = {
  active: false, startedAtMs: null, placeId: 0, jobId: "", launchData: "",
  intervalMinutes: 19, launchDelaySeconds: 20, playerGraceMinutes: 15,
  userIds: [], playerUserIds: [], accounts: [],
};

/** Estado do download do navegador; ativo enquanto não terminou nem falhou. */
function downloadAt(
  stage: BrowserDownloadState["stage"],
  percent: number | null = null,
  error: string | null = null
): BrowserDownloadState {
  return { active: stage !== "ready" && stage !== "error", stage, percent, error };
}

/** Tentativas de buscar o headshot novo depois de mudar o avatar, e a pausa entre elas. */
const HEADSHOT_REFRESH_ATTEMPTS = 3;
const HEADSHOT_REFRESH_RETRY_MS = 3000;

/**
 * Texto que é chave do catálogo vira a frase do idioma ativo; o resto (erro do
 * backend, frase já traduzida) passa como veio.
 */
function translateIfKey(text: string): string {
  return i18n.exists(text) ? tr(text) : text;
}

export function StoreProvider({ children }: { children: ReactNode }) {
  // ── Contas, busca e seleção ──────────────────────────────────────────────
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedIds, setSelectedIds] = useState<Set<number>>(() => new Set());
  /** Última conta clicada: ponto de partida do Shift-clique e das setas. */
  const [selectionAnchor, setSelectionAnchor] = useState<number | null>(null);
  const [showGroups, setShowGroups] = useState(true);
  const [avatarUrls, setAvatarUrls] = useState<Map<number, string>>(() => new Map());
  /** Contas com headshot sendo buscado agora (não pede de novo no meio). */
  const avatarLoadingRef = useRef<Set<number>>(new Set());
  const [presenceByUserId, setPresenceByUserId] = useState<Map<number, number>>(() => new Map());

  // ── INI e campos de jogo da tela ──────────────────────────────────────────
  const [settings, setSettings] = useState<Record<string, Record<string, string>> | null>(null);
  const [placeId, setPlaceIdValue] = useState("");
  const [jobId, setJobIdValue] = useState("");
  const [launchData, setLaunchDataValue] = useState("");
  const [hideUsernames, setHideUsernamesValue] = useState(false);
  const [serverPreference, _setServerPreference] = useState<ServerPreference>("bestfit");
  const [serverRegionFilter, _setServerRegionFilter] = useState("");

  const setServerPreference = useCallback((preference: ServerPreference) => {
    _setServerPreference(preference);
    void invoke("update_setting", { section: "General",
      key: "ServerPreference",
      value: preference,
    }).catch(() => {});
  }, []);

  const [serverScanPages, _setServerScanPages] = useState(DEFAULT_SERVER_SCAN_PAGES);

  const setServerScanPages = useCallback((pages: number) => {
    const normalized = normalizeServerScanPages(pages);
    _setServerScanPages(normalized);
    void invoke("update_setting", { section: "General",
      key: "ServerScanPages",
      value: String(normalized),
    }).catch(() => {});
  }, []);

  const setServerRegionFilter = useCallback((countryCode: string) => {
    const normalized = countryCode.trim().toUpperCase();
    _setServerRegionFilter(normalized);
    void invoke("update_setting", { section: "General",
      key: "ServerRegionFilter",
      value: normalized,
    }).catch(() => {});
  }, []);

  /** Grava um valor de `[General]` sem esperar: a tela já mudou e o erro não volta. */
  const persistGeneral = useCallback((key: string, value: string) => {
    void invoke("update_setting", { section: "General", key, value }).catch(() => {});
  }, []);
  const setPlaceId = useCallback(
    (id: string) => {
      setPlaceIdValue(id);
      persistGeneral("SavedPlaceId", id);
    },
    [persistGeneral]
  );
  const setJobId = useCallback(
    (id: string) => {
      setJobIdValue(id);
      persistGeneral("SavedJobId", id);
    },
    [persistGeneral]
  );
  const setLaunchData = useCallback(
    (data: string) => {
      setLaunchDataValue(data);
      persistGeneral("SavedLaunchData", data);
    },
    [persistGeneral]
  );
  const setHideUsernames = useCallback(
    (hide: boolean) => {
      setHideUsernamesValue(hide);
      persistGeneral("HideUsernames", hide ? "true" : "false");
    },
    [persistGeneral]
  );

  // ── Janela ────────────────────────────────────────────────────────────────
  const [sidebarOpen, setSidebarOpen] = useState(true); // aberto por padrão (item 20); não persiste
  const [chooseGameOpen, setChooseGameOpen] = useState(false);
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number } | null>(null);
  const [modal, setModal] = useState<{ title: string; content: string } | null>(null);
  /** A faixa vermelha de erro. */
  const [error, setError] = useState<string | null>(() => null);
  /** Põe o motivo de uma falha na faixa vermelha. */
  const showError = (reason: unknown) => setError(String(reason));
  // Sai direto das settings: a opção ligada nas Settings vale já no launch
  // seguinte (antes só era lida ao abrir o app).
  const shuffleJobId = settings?.General?.ShuffleJobId === "true";
  const setShuffleJobId = (shuffle: boolean) => {
    void updateSetting("General", "ShuffleJobId", shuffle ? "true" : "false");
  };
  const [platformCapabilities, setPlatformCapabilities] = useState<PlatformCapabilities | null>(null);
  const [theme, setTheme] = useState<ThemeData | null>(null);
  const [moderationByUserId, setModerationByUserId] = useState<Map<number, ModerationStatus>>(new Map());
  const [accountCheckProgress, setAccountCheckProgress] = useState<{ done: number; total: number } | null>(null);
  const [accountCheckReport, setAccountCheckReport] = useState<StoreValue["accountCheckReport"]>(null);
  const [actionReport, setActionReport] = useState<ActionReport | null>(null);
  const [reloginRunning, setReloginRunning] = useState(false);
  const reloginCancelRef = useRef(false);
  const startActionReport = useCallback(
    (kind: ActionKind, title: string, userIds: number[], extra?: Partial<ActionReport>) => {
      setActionReport({ kind, title, rows: pendingRows(userIds), running: true, at: Date.now(), ...extra });
    },
    []
  );
  const patchActionRow = useCallback((row: ActionReportRow) => {
    setActionReport((prev) => (prev ? { ...prev, rows: patchRow(prev.rows, row) } : prev));
  }, []);
  const finishActionReport = useCallback((extra?: Partial<ActionReport>) => {
    setActionReport((prev) => (prev ? { ...prev, ...extra, running: false } : prev));
  }, []);
  const rememberModeration = useCallback((userId: number, status: ModerationStatus) => {
    setModerationByUserId((prev) => {
      const next = new Map(prev);
      next.set(userId, status);
      return next;
    });
  }, []);
  const [standingByUserId, setStandingByUserId] = useState<Map<number, AccountStanding>>(new Map());
  // O que a tela vê: o lido nesta sessão por cima do último resultado gravado na conta (`LastCheck`, 03/12/2026),
  // para "Account locked"/ban não voltarem como "Offline" depois de reabrir o app.
  const shownModeration = useMemo(() => withSaved(accounts, moderationByUserId, savedModeration), [accounts, moderationByUserId]);
  const shownStanding = useMemo(() => withSaved(accounts, standingByUserId, savedStanding), [accounts, standingByUserId]);
  const rememberStanding = useCallback((userId: number, standing: AccountStanding) => {
    setStandingByUserId((prev) => {
      const next = new Map(prev);
      next.set(userId, standing);
      return next;
    });
  }, []);
  const [termsByUserId, setTermsByUserId] = useState<Map<number, TermsState>>(new Map());
  const [termsChecking, setTermsChecking] = useState(false);
  const [termsDialogIds, setTermsDialogIds] = useState<number[] | null>(null);
  const rememberTerms = useCallback((userId: number, state: TermsState) => {
    setTermsByUserId((prev) => {
      const next = new Map(prev);
      next.set(userId, state);
      return next;
    });
  }, []);
  // ── Clientes abertos e launch ────────────────────────────────────────────
  const [launchedByProgram, setLaunchedByProgram] = useState<Set<number>>(() => new Set());
  const [joiningAccounts, setJoiningAccounts] = useState<Set<number>>(() => new Set());
  const [launchProgress, setLaunchProgress] = useState<LaunchProgressState | null>(null);
  const [adoptedClients, setAdoptedClients] = useState<Set<number>>(new Set());
  const [unidentifiedClients, setUnidentifiedClients] = useState<UnidentifiedClient[]>([]);
  const [clientHealth, setClientHealth] = useState<Map<number, ClientHealth>>(new Map());
  const [clientMemory, setClientMemory] = useState<Map<number, ClientMemory>>(new Map());
  const [clientCpu, setClientCpu] = useState<Map<number, ClientCpu>>(new Map());
  const [clientUsage, setClientUsage] = useState<Map<number, ProcessUsage>>(new Map());
  // O efeito do polling registra aqui o seu refresh, para identificar um
  // cliente refletir na hora em vez de esperar o próximo tique.
  const refreshRunningRef = useRef<() => Promise<void>>(async () => {});
  // ── Cofre de contas e tela trancada ──────────────────────────────────────
  const [needsPassword, setNeedsPassword] = useState(false);
  const [unlocking, setUnlocking] = useState(false);
  /** O boot terminou; os ouvintes do app só ligam depois disto. */
  const [initialized, setInitialized] = useState(false);
  const [appLocked, setAppLocked] = useState(false);
  // O backend também precisa saber que a tela trancou: o launch pela bandeja
  // roda nele e não passa pela sobreposição de bloqueio (que é só do frontend),
  // então sem este aviso qualquer um no PC abriria um preset com o app trancado.
  const setBackendAppLocked = useCallback((locked: boolean) => {
    void invoke("set_app_locked", { locked }).catch(() => {});
  }, []);
  const lockApp = useCallback(() => {
    setAppLocked(true);
    setBackendAppLocked(true);
  }, [setBackendAppLocked]);
  const unlockApp = useCallback(
    async (password: string): Promise<string | null> => {
      try {
        await invoke("verify_app_password", { password });
        setAppLocked(false);
        setBackendAppLocked(false);
        return null;
      } catch (e) {
        // Sem senha não há o que conferir (não deveria acontecer: a opção só
        // vale com senha). Destrancar é melhor que prender a pessoa para sempre.
        if (String(e).includes("No app password is set")) {
          setAppLocked(false);
          setBackendAppLocked(false);
          return null;
        }
        return String(e);
      }
    },
    [setBackendAppLocked]
  );
  const [accountsEncrypted, setAccountsEncrypted] = useState<boolean | null>(null);
  const [encryptionSetupOpen, setEncryptionSetupOpen] = useState(false);
  const [encryptionSetupMode, setEncryptionSetupMode] = useState<"firstRun" | "settings">("firstRun");
  const [vaultKeyWarning, setVaultKeyWarning] = useState<VaultKeyWarning | null>(null);
  const [encryptionSetupError, setEncryptionSetupError] = useState<string | null>(null);
  const [applyingEncryption, setApplyingEncryption] = useState(false);
  const [firstRunWalkthroughOpen, setFirstRunWalkthroughOpen] = useState(false);
  const [firstRunWalkthroughMode, setFirstRunWalkthroughMode] = useState<"firstRun" | "manual">("firstRun");
  /** Reabertura do tour pela Settings (fecha e abre de novo um instante depois). */
  const walkthroughTimerRef = useRef<number | null>(null);

  // ── Toasts, rodapé e páginas ─────────────────────────────────────────────
  const [groupDragState, setGroupDragState] = useState<{ groupKey: string } | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const toastIdRef = useRef(0);
  const [actionStatus, setActionStatus] = useState<ActionStatusState | null>(null);
  const actionStatusTimerRef = useRef<number | null>(null);
  const [activePage, setActivePageState] = useState<AppPage>("accounts");
  const setActivePage = useCallback((page: AppPage) => setActivePageState(page), []);
  /** Adaptador de `set<Algo>Open` para página — ver o comentário em `StoreValue`. */
  const togglePage = useCallback((page: AppPage, open: boolean) => {
    setActivePageState((current) => (open ? page : current === page ? "accounts" : current));
  }, []);
  const setSettingsOpen = useCallback((open: boolean) => togglePage("settings", open), [togglePage]);
  const [settingsSectionRequest, setSettingsSectionRequest] = useState<{ section: SettingsTabId; seq: number } | null>(
    null
  );
  const openSettingsSection = useCallback((section: SettingsTabId) => {
    setSettingsSectionRequest((prev) => ({ section, seq: (prev?.seq ?? 0) + 1 }));
    setActivePageState("settings");
  }, []);
  const setThemeEditorOpen = useCallback((open: boolean) => togglePage("theme", open), [togglePage]);
  const setAvatarsDialogOpen = useCallback((open: boolean) => togglePage("avatars", open), [togglePage]);
  const setSessionDialogOpen = useCallback((open: boolean) => togglePage("session", open), [togglePage]);
  const setNexusOpen = useCallback((open: boolean) => togglePage("nexus", open), [togglePage]);
  const setScriptsOpen = useCallback((open: boolean) => togglePage("scripts", open), [togglePage]);
  const [serverListOpen, setServerListOpen] = useState(false);
  const [accountUtilsOpen, setAccountUtilsOpen] = useState(false);
  const [bulkCredentialsOpen, setBulkCredentialsOpen] = useState(false);
  const [accountFieldsOpen, setAccountFieldsOpen] = useState(false);
  const [importDialogOpen, setImportDialogOpen] = useState(false);
  const [importDialogTab, setImportDialogTab] = useState<"cookie" | "userpass" | "legacy" | "passwords">("cookie");
  const [afkModeDialog, setAfkModeDialog] = useState<AfkModeDialogState | null>(null);
  const openAfkMode = useCallback((opts?: Partial<AfkModeDialogState>) => {
    // Sem aba pedida, os cliques AFK (a aba padrão do Modo AFK).
    setAfkModeDialog({ ...opts, tab: opts?.tab ?? "clicks" });
  }, []);
  const closeAfkMode = useCallback(() => setAfkModeDialog(null), []);
  /**
   * Abrir sem jogo **limpa** o jogo da abertura anterior: senão o place escolhido
   * num clique direito continuaria carimbando a tela aberta pela barra.
   */
  const openBottingDialog = useCallback((placeId?: string) => {
    setAfkModeDialog({ tab: "rejoin", placeId: placeId?.trim() ? placeId.trim() : null });
  }, []);
  const setAfkDialogOpen = useCallback((open: boolean) => {
    setAfkModeDialog(open ? { tab: "clicks" } : null);
  }, []);

  // ── Auto Rejoin, Modo AFK e gerador ─────────────────────────────────────
  const [bottingStatus, setBottingStatus] = useState<BottingStatus | null>(null);
  const [afkStatus, setAfkStatus] = useState<null | AfkStatus>(null);
  const [afkEmergencyStop, setAfkEmergencyStop] = useState<AfkEmergencyStop | null>(null);
  const dismissAfkEmergencyStop = useCallback(() => setAfkEmergencyStop(null), []);
  const [awayDigest, dispatchAway] = useReducer(awayDigestReducer, EMPTY_AWAY_DIGEST);
  const markAwaySeen = useCallback(() => dispatchAway({ type: "seen" }), []);
  const clearAwayEvents = useCallback(() => dispatchAway({ type: "clear" }), []);
  // O "não lido" zera quando a lista aparece: a aba History da página Session
  // (06/12/2026; antes, abrir a página já bastava, mas a lista saiu da aba Now).
  // Quem chama é a SessionPage (`markAwaySeen`).
  // Falhas de envio do Modo AFK: anotadas quando começam ou mudam de motivo,
  // não a cada ciclo (a janela fechada falharia de 10 em 10 minutos).
  const afkFailuresRef = useRef<Map<number, string | null>>(new Map());
  useEffect(() => {
    const { events, next } = afkFailureEvents(afkFailuresRef.current, afkStatus);
    afkFailuresRef.current = next;
    for (const event of events) dispatchAway({ type: "add", event });
  }, [afkStatus]);
  const [afkKeys, setAfkKeys] = useState<string[]>([]);
  const [unsavedAccounts, setUnsavedAccounts] = useState<UnsavedAccount[]>([]);
  const dismissUnsavedAccounts = useCallback(() => setUnsavedAccounts([]), []);
  const [generatorDialogOpen, setGeneratorDialogOpen] = useState(false);

  const openGeneratorDialog = useCallback(() => setGeneratorDialogOpen(true), []);
  const [versionsDialogOpen, setVersionsDialogOpen] = useState(false);
  const [missingAssets, setMissingAssets] = useState<StoreValue["missingAssets"]>(null);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  const [browserCheckOpen, setBrowserCheckOpen] = useState(false);
  const [quickLoginOpen, setQuickLoginOpen] = useState(false);
  const [presetsDialog, setPresetsDialog] = useState<{ draft: LaunchPreset | null } | null>(null);
  const [presetsRevision] = useState(0);
  const openPresetsDialog = useCallback((draft?: LaunchPreset | null) => {
    setPresetsDialog({ draft: draft ?? null });
  }, []);
  const closePresetsDialog = useCallback(() => setPresetsDialog(null), []);
  const [launchQueue, setLaunchQueue] = useState<LaunchQueuePayload | null>(null);
  const [friendLinkState, setFriendLinkState] = useState<FriendLinkState | null>(null);
  const [followUserState] = useState<FollowUserState | null>(null);
  const [autoReconnect, setAutoReconnect] = useState<AutoReconnectEntry[]>([]);
  // Retrato anterior, para avisar só na mudança (desistiu, parou, reconectou).
  const autoReconnectRef = useRef<AutoReconnectEntry[]>([]);
  const [closedClients, setClosedClients] = useState<Map<number, ClosedClient>>(() => new Map());

  // ── Atualizador ──────────────────────────────────────────────────────────
  const [updateInfo, setUpdateInfo] = useState<{
    version: string; currentVersion: string; date: string; body: string;
    releaseChannel: UpdaterReleaseChannel; featureChannel: UpdaterFeatureChannel;
    autoInstall?: boolean;
    toFreeEdition?: boolean;
  } | null>(null);
  const [updateDialogOpen, setUpdateDialogOpenState] = useState(false);
  const [runningFeatureChannel, setRunningFeatureChannel] = useState<UpdaterFeatureChannel>("standard");
  const [runningEdition, setRunningEdition] = useState<AppEdition>("standard");
  useEffect(() => {
    void invoke<string>("get_running_feature_channel")
      .then((channel) => {
        setRunningFeatureChannel(normalizeUpdaterFeatureChannel(channel));
        setRunningEdition(normalizeAppEdition(channel));
      })
      .catch(() => {});
  }, []);
  const [launchPreparing, setLaunchPreparing] = useState<LaunchPreparing | null>(null);
  const [launchLogs, setLaunchLogs] = useState<LaunchLogEntry[]>([]);
  const moderatedPendingRef = useRef<Set<number>>(new Set());
  const moderatedToastedRef = useRef<Map<number, number>>(new Map());
  const moderatedFlushRef = useRef<number | null>(null);
  const launchLogIdRef = useRef(0);
  // Latest accounts for long-lived event listeners (their effects don't
  // re-subscribe on every accounts change, so a captured value goes stale).
  const accountsRef = useRef<Account[]>([]);
  accountsRef.current = accounts;
  const clearLaunchLogs = useCallback(() => setLaunchLogs([]), []);

  // Lidos do INI a cada render: mudar na Settings vale na hora.
  const devMode = settings?.Developer?.DevMode === "true";
  const hiddenNameLetters = parseInt(settings?.General?.HiddenNameLetters ?? "", 10) || 0;
  const showAvatarsWhenHidden = settings?.General?.ShowAvatarsWhenHidden === "true";
  const showRobux = settings?.General?.ShowRobux === "true";
  /**
   * O "Names hidden" de agora, para os toasts que nomeiam uma conta — inclusive
   * os dos listeners montados uma vez só, que veriam o valor do primeiro render.
   */
  const nameMaskingRef = useRef({ hideUsernames, hiddenNameLetters });
  nameMaskingRef.current = { hideUsernames, hiddenNameLetters };

  // ── Busca e grupos ───────────────────────────────────────────────────────
  const filteredAccounts = useMemo(() => {
    if (!searchQuery) return accounts;
    const needle = searchQuery.toLowerCase();
    return accounts.filter((a) =>
      [a.Username, a.Alias, a.Description, a.Group].some((text) => (text ?? "").toLowerCase().includes(needle))
    );
  }, [accounts, searchQuery]);

  const groupsUnpinned = useMemo<ParsedGroup[]>(() => {
    if (!showGroups) {
      return [{ key: "__all__", displayName: tr("Accounts"), sortKey: 0, accounts: filteredAccounts }];
    }
    // Um balde por grupo, na ordem em que as contas aparecem.
    const buckets = new Map<string, Account[]>();
    for (const account of filteredAccounts) {
      const key = account.Group || "Default";
      const bucket = buckets.get(key);
      if (bucket) bucket.push(account);
      else buckets.set(key, [account]);
    }
    const parsed: ParsedGroup[] = Array.from(buckets, ([key, members]) => ({
      key,
      ...parseGroupName(key),
      accounts: members,
    }));

    // Ordem manual (arrastada pelo usuário) primeiro; o resto na ordem
    // automática de sempre. Sem `GroupOrder`, nada muda.
    const manual = orderGroupKeys(
      parsed.map((g) => g.key),
      parseGroupOrder(settings?.General?.GroupOrder)
    );
    const posicao = new Map(manual.map((key, index) => [key, index]));
    parsed.sort((a, b) => (posicao.get(a.key) ?? 0) - (posicao.get(b.key) ?? 0));

    // If only one group and it's "Default", treat as flat list (no header).
    // Headers only appear when the user has created named groups.
    if (parsed.length === 1 && parsed[0].key === "Default") {
      return [{ key: "__all__", displayName: tr("Accounts"), sortKey: 0, accounts: parsed[0].accounts }];
    }

    return parsed;
  }, [filteredAccounts, settings?.General?.GroupOrder, showGroups]);

  /** Fixadas no topo (só visual): entram primeiro em cada grupo; `accounts` não muda. */
  const pinnedAccounts = useMemo(() => parsePinnedAccounts(settings?.General?.PinnedAccounts), [settings?.General?.PinnedAccounts]);
  const lockedGroups = useMemo(() => parseLockedGroups(settings?.General?.LockedGroups), [settings?.General?.LockedGroups]);
  const groups = useMemo<ParsedGroup[]>(
    () =>
      groupsUnpinned.map((group) => {
        const ordered = pinnedFirst(group.accounts, pinnedAccounts);
        return ordered === group.accounts ? group : { ...group, accounts: ordered };
      }),
    [groupsUnpinned, pinnedAccounts]
  );

  /**
   * Grupos recolhidos: vêm de `General.CollapsedGroups` (JSON, mesmo formato de
   * `GroupOrder`), então sobrevivem a fechar o app. Valor estragado = nenhum.
   */
  const collapsedRaw = settings?.General?.CollapsedGroups;
  const collapsedGroups = useMemo(() => new Set(parseGroupOrder(collapsedRaw)), [collapsedRaw]);
  // Conjunto mais recente, já com os cliques que ainda não renderizaram: dois
  // cliques seguidos antes do re-render não se desfazem.
  const collapsedRef = useRef(collapsedGroups);
  collapsedRef.current = collapsedGroups;

  /** Ids na ordem da tela; conta de grupo recolhido não entra (setas e Shift a pulam). */
  const orderedUserIds = useMemo(() => {
    const visible = groups.filter((g) => !showGroups || !collapsedGroups.has(g.key));
    return visible.flatMap((g) => g.accounts.map((a) => a.UserID));
  }, [groups, collapsedGroups, showGroups]);
  const selectedAccounts = useMemo(
    () => accounts.filter((a) => selectedIds.has(a.UserID)),
    [accounts, selectedIds]
  );
  const selectedAccount = selectedIds.size === 1 ? (selectedAccounts[0] ?? null) : null;
  // Seleção e filtro andavam separados: com "No matches" na tela, a barra
  // inferior ainda dizia "2 accounts selected" e Remove/Choose Game agiam sobre
  // contas que o usuário não estava vendo.
  //
  // Decisão: enquanto houver filtro, a seleção é podada para o que está
  // visível. Das três saídas possíveis (podar, restringir só as ações, ou
  // avisar), esta é a única que conserta *todos* os consumidores de uma vez —
  // barra inferior, StatusBar, menu de contexto e diálogos leem `selectedIds` /
  // `selectedAccounts` direto, então restringir ação por ação deixaria contagem
  // e efeito divergindo de novo. O usuário não perde nada silenciosamente: a
  // contagem cai junto com as linhas que somem, na mesma tela.
  //
  // Sem filtro nada é podado — limpar a busca mantém o que sobreviveu, em vez
  // de ressuscitar uma seleção que o usuário já não vê há vários caracteres.
  useEffect(() => {
    if (!searchQuery) return;
    setSelectedIds((prev) => {
      if (prev.size === 0) return prev;
      const visible = new Set(filteredAccounts.map((a) => a.UserID));
      const next = new Set([...prev].filter((id) => visible.has(id)));
      return next.size === prev.size ? prev : next;
    });
  }, [filteredAccounts, searchQuery]);

  // ── Seleção ──────────────────────────────────────────────────────────────
  function handleSelect(userId: number, e: ReactMouseEvent) {
    const adds = e.ctrlKey || e.altKey || e.metaKey;
    if (e.shiftKey && selectionAnchor !== null) {
      const a = orderedUserIds.indexOf(selectionAnchor);
      const b = orderedUserIds.indexOf(userId);
      const range = a < 0 || b < 0 ? [userId] : orderedUserIds.slice(Math.min(a, b), Math.max(a, b) + 1);
      setSelectedIds((prev) => new Set(adds ? [...prev, ...range] : range));
    } else if (adds) {
      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (next.has(userId)) next.delete(userId);
        else next.add(userId);
        return next;
      });
    } else {
      setSelectedIds(new Set([userId]));
    }
    setSelectionAnchor(userId);
  }

  function selectSingle(userId: number) {
    setSelectedIds(new Set([userId]));
    setSelectionAnchor(userId);
  }

  const selectAll = () => setSelectedIds(new Set(filteredAccounts.map((a) => a.UserID)));
  const deselectAll = () => setSelectedIds(new Set());
  function toggleSelectAll() {
    if (selectedIds.size > 0) deselectAll();
    else selectAll();
  }

  /** Setas: anda uma linha a partir da última clicada (ou da primeira), sem passar das pontas. */
  function navigateSelection(direction: "up" | "down", shift: boolean) {
    if (orderedUserIds.length === 0) return;
    const from = Math.max(0, orderedUserIds.indexOf(selectionAnchor ?? orderedUserIds[0]));
    const step = direction === "down" ? 1 : -1;
    const target = orderedUserIds[Math.min(orderedUserIds.length - 1, Math.max(0, from + step))];
    setSelectedIds((prev) => (shift ? new Set([...prev, target]) : new Set([target])));
    setSelectionAnchor(target);
  }

  /**
   * Grava o conjunto de grupos recolhidos (otimista, depois no INI). Só ficam
   * os grupos que ainda existem (`keepOnly`): entrada de grupo apagado some
   * na próxima escrita, e antes disso é inofensiva.
   */
  function persistCollapsedGroups(next: Set<string>, keepOnly?: Set<string>) {
    const keys = [...next].filter((k) => !keepOnly || keepOnly.has(k));
    const value = serializeGroupOrder(keys);
    collapsedRef.current = new Set(keys);
    setSettings((prev) => ({
      ...(prev || {}),
      General: { ...(prev?.General || {}), CollapsedGroups: value },
    }));
    void invoke("update_setting", { section: "General", key: "CollapsedGroups", value }).catch((e) =>
      setError(String(e))
    );
  }

  function toggleGroup(group: string) {
    const next = new Set(collapsedRef.current);
    if (!next.delete(group)) next.add(group);
    persistCollapsedGroups(next, new Set(accounts.map((a) => a.Group || "Default")));
  }

  const openContextMenu = useCallback((x: number, y: number) => setContextMenu({ x, y }), []);
  const closeContextMenu = useCallback(() => setContextMenu(null), []);
  const showModal = useCallback((title: string, content: string) => setModal({ title, content }), []);
  const closeModal = useCallback(() => setModal(null), []);

  /**
   * A linha de estado do rodapé (`StatusBar`): "isto **está acontecendo
   * agora**" — progresso de download, conta N de M, o que o `useSettings`
   * anuncia por `ram-action-status`. É substituível: a mensagem seguinte troca
   * a anterior, e o timeout apaga.
   *
   * Não confundir com `addToast`, que é "isto **acabou de acontecer**". Os dois
   * escreviam a mesma frase (com durações diferentes), então depois que o
   * rodapé passou a desenhar `actionStatus` cada toast apareceria duas vezes na
   * tela — por isso `addToast` não escreve mais aqui.
   */
  const setActionStatusMessage = useCallback(
    (message: string, tone: ActionStatusTone = "info", timeoutMs = 3500) => {
      const text = translateIfKey(message);
      setActionStatus({ message: text, tone, at: Date.now() });
      if (actionStatusTimerRef.current !== null) window.clearTimeout(actionStatusTimerRef.current);
      actionStatusTimerRef.current = null;
      if (timeoutMs > 0) {
        actionStatusTimerRef.current = window.setTimeout(() => {
          actionStatusTimerRef.current = null;
          // Outra frase entrou nesse meio-tempo: a dela fica.
          setActionStatus((current) => (current?.message === text ? null : current));
        }, timeoutMs);
      }
    },
    []
  );

  /**
   * Tira do rodapé a linha `message` — **só se ela ainda for a que está lá**.
   * Quem anunciou "Launching X…" e foi recusado não pode deixar a frase no ar
   * até o timeout dela (5 s dizendo que lança o que acabou de ser recusado);
   * mas se outra ação já escreveu por cima nesse meio-tempo, a linha dela fica.
   */
  const withdrawActionStatus = useCallback((message: string) => {
    const text = translateIfKey(message);
    setActionStatus((current) =>
      current && (current.message === message || current.message === text) ? null : current
    );
  }, []);

  /**
   * A fila de toasts: "isto **acabou de acontecer**". O tom sai do texto uma
   * única vez, aqui, e vai junto no item — os ~200 call sites continuam
   * chamando `addToast(frase)` e nada mais.
   *
   * O tom é deduzido de `msg` (não do texto localizado) porque o catálogo
   * garante que a tradução preserva o marcador — ver `src/i18n/locales.test.ts`.
   */
  const addToast = useCallback((msg: string, tone?: ToastTone, options?: ToastOptions) => {
    const localized = translateIfKey(msg);
    const id = ++toastIdRef.current;
    // O heuristico serve aos ~200 call sites que nao se importam com o tom; quem
    // sabe o tom da sua mensagem passa explicito e vence o texto. Sem isso,
    // "Aviso de copia de credencial desligado" — que e confirmacao de ajuste —
    // saia pintado de ambar so por conter a palavra "aviso".
    const toast: Toast = { id, message: localized, tone: tone ?? toneFromMessage(msg) };
    if (options?.action) toast.action = options.action;
    setToasts((prev) => [...prev, toast]);
    // Remover por `id`, não por posição: dois toasts com vidas sobrepostas
    // fariam o `slice(1)` derrubar o vizinho errado.
    setTimeout(
      () => setToasts((prev) => prev.filter((item) => item.id !== id)),
      options?.durationMs ?? 2500
    );
  }, []);

  /** Tira um toast da fila antes da hora (o clique no botão dele). */
  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((toast) => toast.id !== id));
  }, []);

  // ── Contas ───────────────────────────────────────────────────────────────
  /** Põe a lista lida do backend na tela e busca as fotos que faltam. */
  async function showAccounts(accts: Account[]) {
    setAccounts(accts);
    setError(null);
    await loadAvatarIds(accts.map((a) => a.UserID));
  }

  /**
   * Busca o headshot das contas que ainda não têm foto. Com `force`, busca de
   * novo mesmo quem já tem — é o caso do avatar que acabou de mudar.
   *
   * Devolve quem ficou **sem** foto nova: o Roblox respondeu sem `imageUrl`
   * ("Pending"), a chamada falhou ou (com `force`) a conta já estava sendo
   * buscada por outra chamada, que pode ter saído antes da mudança.
   */
  async function loadAvatarIds(userIds: number[], force = false): Promise<number[]> {
    const busy = userIds.filter((id) => avatarLoadingRef.current.has(id));
    const ids = userIds.filter(
      (id) => (force || !avatarUrls.has(id)) && !avatarLoadingRef.current.has(id)
    );
    if (ids.length === 0) return force ? busy : [];
    for (const id of ids) avatarLoadingRef.current.add(id);
    try {
      const results = await invoke<ThumbnailData[]>("batched_get_avatar_headshots", {
        userIds: ids,
        // O card da grade mostra o rosto com 56 px (mais em tela de DPI alto):
        // 48x48 ficava borrado, como nos amigos (FriendsTab).
        size: "150x150",
      });
      const fresh = (Array.isArray(results) ? results : []).filter((r) => r.imageUrl);
      setAvatarUrls((prev) => {
        if (fresh.length === 0) return prev;
        const next = new Map(prev);
        for (const r of fresh) next.set(r.targetId, r.imageUrl as string);
        return next;
      });
      const got = new Set(fresh.map((r) => r.targetId));
      return [...ids.filter((id) => !got.has(id)), ...(force ? busy : [])];
    } catch {
      return [...ids, ...(force ? busy : [])];
    } finally {
      for (const id of ids) avatarLoadingRef.current.delete(id);
    }
  }

  /**
   * O avatar dessas contas mudou (lote de avatares): o headshot em cache no
   * backend está velho. Invalida o cache e busca de novo.
   *
   * A foto antiga **nunca** é apagada antes: logo depois de vestir, o Roblox
   * costuma responder "Pending" (sem `imageUrl`), e apagar deixava a conta sem
   * foto até recarregar o app. A busca forçada só sobrescreve quando chega a
   * imagem nova; quem volta sem ela é tentado de novo algumas vezes.
   */
  async function refreshAvatarHeadshots(userIds: number[]) {
    let pending = [...new Set(userIds)].filter((id) => id > 0);
    for (let attempt = 0; attempt < HEADSHOT_REFRESH_ATTEMPTS && pending.length > 0; attempt++) {
      if (attempt > 0) await new Promise((resolve) => setTimeout(resolve, HEADSHOT_REFRESH_RETRY_MS));
      // A cada tentativa: um "Pending" que tenha ido para o cache não pode responder a próxima.
      try {
        await invoke("invalidate_avatar_headshots", { userIds: pending });
      } catch {}
      pending = await loadAvatarIds(pending, true);
    }
  }

  /**
   * Um problema com o `AccountData.key` não pode morrer num `eprintln!` do
   * backend: numa build GUI aquilo não vai a lugar nenhum, e é justamente o
   * defeito que passa o dia inteiro invisível (a chave está em memória, tudo
   * funciona) para virar "não abre mais" no boot seguinte.
   *
   * Duas correções em relação à primeira tentativa, que usava a linha de status:
   * ela é **substituível** (qualquer "Launching…" apagava o aviso) e nunca era
   * limpa quando o problema sumia. Agora é estado, desenhado por `VaultKeyBanner`,
   * e **`null` limpa**.
   *
   * Chamado no boot (o efeito de inicialização não passa por `loadAccounts`, e o
   * boot é justamente quando o backend descobre o problema) e depois de cada
   * recarga de contas.
   *
   * Uma resposta que chega depois de um evento do aviso (ver abaixo) é **mais
   * velha** que ele — a pergunta saiu antes — e é descartada. Sem isso, a
   * leitura de um `loadAccounts` que cruzasse com a gravação de fundo apagava a
   * faixa que o evento acabara de pôr, e ela só voltaria na mudança seguinte.
   */
  const vaultKeyWarningEvents = useRef(0);
  const refreshVaultKeyWarning = useCallback(async () => {
    const eventsBefore = vaultKeyWarningEvents.current;
    try {
      const warning = await invoke<VaultKeyWarning | null>("vault_key_warning");
      if (vaultKeyWarningEvents.current !== eventsBefore) return;
      setVaultKeyWarning(warning ?? null);
    } catch {}
  }, []);

  /**
   * O aviso também nasce em gravação **de fundo** — Auto Rejoin a cada ciclo,
   * Watcher, servidor HTTP —, e nenhuma delas passa pelas leituras acima. Com o
   * Auto Rejoin a noite inteira, o `.key` que ficava ruim de madrugada virava
   * aviso só no backend, o dono fechava o app sem ver faixa nenhuma e o boot
   * seguinte caía em lockout. O backend publica cada mudança (inclusive a que
   * resolve) neste evento; `null` limpa.
   *
   * Fica ligado sempre, inclusive nas telas de senha e de criptografia: são as
   * telas do momento de pânico, e a faixa é desenhada nelas também.
   */
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    listen<VaultKeyWarning | null>(VAULT_KEY_WARNING_EVENT, (e) => {
      vaultKeyWarningEvents.current += 1;
      setVaultKeyWarning(e.payload ?? null);
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  async function loadAccounts() {
    try {
      await showAccounts(await invoke<Account[]>("get_accounts"));
      void refreshVaultKeyWarning();
    } catch (reason) {
      showError(reason);
    }
  }

  async function saveAccounts() {
    try {
      await invoke("save_accounts");
      addToast(tr("Accounts saved"));
    } catch (reason) {
      showError(reason);
    }
  }

  async function addAccountByCookie(cookie: string, password?: string, typedName?: string) {
    try {
      const info = await invoke<{ user_id: number; name: string }>("validate_cookie", { cookie });
      const alreadyExists = accountsRef.current.some((a) => a.UserID === info.user_id);
      // Regra 3 das senhas: na linha `NomeA:senhaA:cookieDeB` a senha é de A.
      // Quando o nome digitado não é o da conta do cookie, a conta entra sem a
      // senha — gravá-la trocaria a senha de B (nova ou já salva) pela de A.
      // O mesmo critério do import (`importCookie` no ImportDialog).
      const typed = (typedName ?? "").trim().toLowerCase();
      const otherAccount = Boolean(password) && typed !== "" && typed !== info.name.toLowerCase();
      // Sem senha a chamada fica exatamente como sempre foi (o `add_account`
      // recebe `Option<String>` e só troca a senha guardada quando vem uma).
      await invoke("add_account", {
        securityToken: cookie, username: info.name, userId: info.user_id,
        ...(password && !otherAccount ? { password } : {}),
      });
      await loadAccounts();
      const { hideUsernames: hidden, hiddenNameLetters: letters } = nameMaskingRef.current;
      if (otherAccount) {
        addToast(
          tr(
            alreadyExists
              ? "Updated {{name}} without the password: the cookie in this line belongs to {{name}}, not {{typed}}"
              : "Added {{name}} without the password: the cookie in this line belongs to {{name}}, not {{typed}}",
            {
              name: maskAccountName(info.name, hidden, letters),
              typed: maskAccountName((typedName ?? "").trim(), hidden, letters),
            }
          ),
          "warn"
        );
        return;
      }
      addToast(
        tr(alreadyExists ? "Updated {{name}}" : "Added {{name}}", {
          name: maskAccountName(info.name, hidden, letters),
        })
      );
    } catch (reason) {
      showError(reason);
    }
  }

  /**
   * Remove o lote numa chamada só (`remove_accounts`): o backend guarda o lote
   * em memória e o toast oferece "Undo" por `UNDO_REMOVE_TOAST_MS`. Antes era um
   * `remove_account` por conta e a remoção só voltava restaurando um backup
   * inteiro.
   */
  async function removeAccounts(userIds: number[], options?: ActionReportOptions) {
    if (options?.report) startActionReport("remove-accounts", tr("Remove accounts"), userIds);
    try {
      const result = await invoke<{ batchId: number; count: number }>("remove_accounts", {
        userIds,
      });
      if (options?.report) {
        finishActionReport({
          rows: Array.from(new Set(userIds)).map((userId) => ({ userId, outcome: "ok" as const })),
          undoBatchId: result?.batchId,
        });
      }
      const removed = new Set(userIds);
      setSelectedIds((prev) => new Set([...prev].filter((id) => !removed.has(id))));
      await loadAccounts();
      const count = result?.count ?? userIds.length;
      // O backend só guarda **um** lote. Um Undo pendente de uma remoção
      // anterior já não desfaz aquele lote (foi substituído por este), então o
      // botão dele viraria "expirou": tira esse toast da tela para não enganar.
      // Hoje só o toast de remoção carrega `action`.
      setToasts((prev) => prev.filter((t) => !t.action));
      addToast(tr("{{count}} account(s) deleted", { count }), undefined, {
        durationMs: UNDO_REMOVE_TOAST_MS,
        action: { label: tr("Undo"), run: () => void undoRemoveAccounts(result.batchId) },
      });
    } catch (reason) {
      showError(reason);
      if (options?.report) {
        finishActionReport({
          rows: Array.from(new Set(userIds)).map((userId) => ({
            userId,
            outcome: "failed" as const,
            detail: String(reason),
          })),
        });
      }
    }
  }

  async function undoRemoveAccounts(batchId: number) {
    try {
      const restored = await invoke<number>("undo_remove_accounts", { batchId });
      await loadAccounts();
      if (typeof restored === "number" && restored > 0) {
        addToast(tr("Restored {{count}} account(s)", { count: restored }), "success");
      } else {
        // Lote já desfeito, contas re-adicionadas, ou o app reiniciou (o lote
        // vive só em memória).
        addToast(tr("Nothing to undo"), "info");
      }
    } catch {
      // Lote substituído por uma remoção mais nova (clicou num Undo antigo): o
      // backend recusa em vez de desfazer o lote errado. Vira aviso, não erro
      // de tela — nada deu errado de verdade.
      await loadAccounts();
      addToast(tr("This undo expired because of a newer removal"), "info");
    }
  }

  /**
   * Moderação de uma conta, agora (ignora o cache do backend). Leitura: nunca
   * renova a sessão. Erro (limite do Roblox, rede, cookie vencido) vira toast
   * e **não** muda o que a tela mostra — 429 nunca vira "banida".
   */
  async function checkModeration(
    userId: number,
    { force = true, quiet = false }: { force?: boolean; quiet?: boolean } = {}
  ): Promise<ModerationStatus | null> {
    try {
      const status = await invoke<ModerationStatus>("check_account_moderation", {
        userId,
        force,
      });
      rememberModeration(userId, status);
      return status;
    } catch (e) {
      if (!quiet) addToast(String(e), "warn");
      return null;
    }
  }

  /**
   * Acordos pendentes de uma conta (leitura, sem refresh). Falha vira o estado
   * "error" da linha — nunca "sem pendência".
   */
  async function checkTerms(userId: number): Promise<TermsState | null> {
    try {
      const status = await invoke<{ pending: PendingAgreement[] }>("check_account_terms", { userId });
      const state = termsStateOf({ status, error: null });
      rememberTerms(userId, state);
      return state;
    } catch (e) {
      const state = termsStateOf({ status: null, error: String(e) });
      rememberTerms(userId, state);
      return state;
    }
  }

  async function checkTermsBatch(userIds: number[]): Promise<void> {
    const ids = Array.from(new Set(userIds));
    if (ids.length === 0) return;
    setTermsDialogIds(ids);
    setTermsChecking(true);
    try {
      const entries = await invoke<TermsCheckEntry[]>("check_accounts_terms", { userIds: ids });
      for (const entry of entries) rememberTerms(entry.userId, termsStateOf(entry));
    } catch (e) {
      addToast(tr("Check failed: {{error}}", { error: String(e) }), "error");
    } finally {
      setTermsChecking(false);
    }
  }

  async function acceptTerms(userId: number): Promise<boolean> {
    try {
      const result = await invoke<TermsAcceptResult>("accept_account_terms", { userId });
      if (result.accepted) {
        rememberTerms(userId, { kind: "none" });
        addToast(tr("Terms accepted"), "success");
        return true;
      }
      if (result.remaining) {
        rememberTerms(
          userId,
          result.remaining.length > 0 ? { kind: "pending", pending: result.remaining } : { kind: "none" }
        );
      }
      addToast(acceptFailureText(result, tr), "warn");
      return false;
    } catch (e) {
      // Falha antes de enviar (cookie, CSRF, rede, acordo sem id).
      addToast(tr("Couldn't accept the terms: {{error}}. Use Open in browser.", { error: String(e) }), "warn");
      return false;
    }
  }

  async function checkAccounts(userIds: number[]): Promise<AccountCheckSummary | null> {
    // "Check accounts" em lote: grátis nas duas builds desde 03/12/2026
    // (decisão do dono; nasceu PRO, `batch_actions`).
    if (userIds.length === 0) return null;
    setAccountCheckProgress({ done: 0, total: userIds.length });
    try {
      const summary = await invoke<AccountCheckSummary>("check_accounts", { userIds });
      // `Valid` pode ter mudado no backend (401 = inválida, 200 = válida de novo).
      await loadAccounts();
      // Sempre a janela de resultados, mesmo com uma conta só (pedido do dono,
      // 26/10/2026): é o padrão das ações, e é nela que estão "Fazer login de
      // novo" e o motivo de cada conta.
      setAccountCheckReport({ results: summary.results, at: Date.now() });
      return summary;
    } catch (e) {
      addToast(tr("Check failed: {{error}}", { error: String(e) }), "error");
      return null;
    } finally {
      setAccountCheckProgress(null);
    }
  }

  async function refreshCookie(userId: number, confirmed = false): Promise<boolean> {
    // Sem `confirmed`, o backend recusa a conta com cliente aberto: quem chama
    // pergunta antes (Sign out) ou pula a conta (lote e passada automática).
    const refreshed = await invoke<boolean>("refresh_cookie", confirmed ? { userId, confirmed: true } : { userId });
    await loadAccounts();
    return refreshed;
  }

  async function refreshCookies(userIds: number[]) {
    const ids = Array.from(new Set(userIds));
    if (ids.length === 0) return;
    startActionReport("refresh-cookies", tr("Refresh cookies"), ids);
    const loginDetail = tr("Roblox ended this session. Sign in again to use the account.");
    for (const [index, userId] of ids.entries()) {
      patchActionRow({ userId, outcome: "running" });
      try {
        await invoke<boolean>("refresh_cookie", { userId });
        patchActionRow({ userId, outcome: "ok" });
      } catch (e) {
        // Conta jogando: o lote nunca a derruba, só a deixa de fora.
        patchActionRow(
          refreshBlockedByClient(e)
            ? { userId, outcome: "skipped", detail: tr("In game right now: left alone so it stays connected") }
            : failureRow(userId, e, loginDetail)
        );
      }
      // O mesmo ritmo de antes: cada refresh é uma escrita no Roblox.
      if (index + 1 < ids.length) await new Promise((r) => setTimeout(r, 2000));
    }
    await loadAccounts();
    finishActionReport();
  }

  async function recheckInvalidAccounts() {
    const ids = accounts.filter((a) => a.Valid === false).map((a) => a.UserID);
    if (ids.length === 0) return;
    startActionReport("recheck-invalid", tr("Re-check signed-out accounts"), ids);
    for (const [index, userId] of ids.entries()) {
      patchActionRow({ userId, outcome: "running" });
      try {
        const result = await invoke<RecheckResult>("recheck_account_session", { userId });
        patchActionRow(recheckRow({ ...result, userId }, tr));
      } catch (e) {
        patchActionRow({ userId, outcome: "failed", detail: String(e) });
      }
      // Leitura só, mas é uma por conta: um respiro para o Roblox não limitar.
      if (index + 1 < ids.length) await new Promise((r) => setTimeout(r, RECHECK_GAP_MS));
    }
    await loadAccounts();
    finishActionReport();
  }

  async function reloginAccounts(userIds: number[]) {
    const ids = Array.from(new Set(userIds));
    if (ids.length === 0) return;
    // A janela aberta (do refresh, por exemplo) troca as linhas no lugar; sem
    // janela, abre uma só do novo login.
    setActionReport((prev) =>
      prev
        ? { ...prev, running: true }
        : { kind: "relogin", title: tr("Sign in again"), rows: pendingRows(ids), running: true, at: Date.now() }
    );
    reloginCancelRef.current = false;
    setReloginRunning(true);
    // Parou (Cancelar ou janela fechada): as que faltavam ficam marcadas.
    let stopped = false;
    for (const [index, userId] of ids.entries()) {
      if (index > 0 && !stopped && !reloginCancelRef.current) {
        patchActionRow({ userId, outcome: "running", detail: tr("Waiting a moment before the next sign-in.") });
        const until = Date.now() + reloginPacing.gapMs;
        while (Date.now() < until && !reloginCancelRef.current) {
          await new Promise((r) => setTimeout(r, Math.min(250, Math.max(0, until - Date.now()))));
        }
      }
      if (stopped || reloginCancelRef.current) {
        patchActionRow({ userId, outcome: "login", detail: tr("Not signed in again: the sign-ins were stopped.") });
        continue;
      }
      const name = accountLabel(accounts.find((a) => a.UserID === userId), {
        hideUsernames,
        hiddenNameLetters,
      });
      patchActionRow({
        userId,
        outcome: "running",
        detail: tr("Press Sign in for {{name}} in the browser window. You solve the CAPTCHA.", { name }),
      });
      try {
        const result = await invoke<{ moderated?: boolean } | null>("relogin_account", { userId });
        patchActionRow({
          userId,
          outcome: "ok",
          // Conta moderada: a sessão foi gravada, mas o Roblox a restringe.
          detail: result?.moderated
            ? tr("Signed in, but Roblox is restricting this account (banned, warned or under review). Check it at roblox.com/not-approved.")
            : tr("Signed in again"),
        });
      } catch (e) {
        // Não deu (janela fechada, tempo, outra conta): ela continua precisando
        // de login, e o botão fica para tentar de novo. Fechar a janela (ou o
        // Cancelar, que a fecha) para a fila: era o que o dono queria ao fechar.
        const cancelled = reloginCancelRef.current;
        stopped = cancelled || reloginWindowClosed(e);
        patchActionRow({
          userId,
          outcome: reloginGaveUp(e) ? "failed" : "login",
          detail: cancelled ? tr("Cancelled.") : reloginErrorText(e, tr),
        });
      }
    }
    setReloginRunning(false);
    await loadAccounts();
    finishActionReport();
  }

  function cancelRelogin() {
    reloginCancelRef.current = true;
    // Todo clique fecha de novo: a janela da próxima conta pode estar abrindo
    // ainda (o backend também conta o pedido para ela; auditoria N1, 03/12/2026).
    void invoke("close_login_browser").catch(() => {});
  }

  async function moveToGroup(userIds: number[], group: string, options?: ActionReportOptions) {
    const groupName = groupLabel(group, tr);
    if (options?.report) startActionReport("move-group", tr("Move to {{group}}", { group: groupName }), userIds);
    const moving = new Set(userIds);
    setAccounts((prev) => prev.map((a) => (moving.has(a.UserID) ? { ...a, Group: group } : a)));
    for (const current of accounts) {
      if (moving.has(current.UserID)) {
        // Só o grupo muda: senha, cookie e o resto seguem como estão no estado.
        const a: Account = { ...current, Group: group };
        // A falha de gravação era engolida: a conta aparecia no grupo novo e
        // voltava ao reabrir o app.
        try {
          await invoke("update_account", { account: { ...a } });
          if (options?.report) patchActionRow({ userId: a.UserID, outcome: "ok" });
        } catch (e) {
          if (options?.report) patchActionRow({ userId: a.UserID, outcome: "failed", detail: String(e) });
        }
      }
    }
    if (options?.report) finishActionReport();
    else addToast(tr("Now in {{group}}", { group: groupName }));
  }

  async function renameGroup(from: string, to: string): Promise<boolean> {
    const name = to.trim();
    if (!name || name === from || from === "Default" || from === "__all__") return false;
    try {
      const result = await invoke<{
        renamed: number;
        groupOrder: string | null;
        groupColors?: string | null;
        groupDefaults?: string | null;
      }>("rename_group", { from, to: name });
      // Os padrões do grupo vão com ele (group_defaults.rs). Sem pô-los aqui, a
      // próxima edição dos padrões gravaria o mapa com o nome antigo de volta.
      const groupDefaults = result?.groupDefaults;
      if (typeof groupDefaults === "string") {
        setSettings((prev) => ({
          ...(prev || {}),
          General: { ...(prev?.General || {}), GroupDefaults: groupDefaults },
        }));
      }
      const groupColors = result?.groupColors;
      if (typeof groupColors === "string") {
        setSettings((prev) => ({
          ...(prev || {}),
          General: { ...(prev?.General || {}), GroupColors: groupColors },
        }));
      }
      const groupOrder = result?.groupOrder;
      if (typeof groupOrder === "string") {
        setSettings((prev) => ({
          ...(prev || {}),
          General: { ...(prev?.General || {}), GroupOrder: groupOrder },
        }));
      }
      // O grupo renomeado continua fechado se estava.
      if (collapsedRef.current.has(from)) {
        const next = new Set(collapsedRef.current);
        next.delete(from);
        next.add(name);
        persistCollapsedGroups(next);
      }
      await loadAccounts();
      addToast(tr("Renamed group to {{group}}", { group: groupLabel(name, tr) }), "success");
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  }

  /** Ordena o grupo pelo nome mostrado; as contas dele ficam nas mesmas posições da lista. */
  function sortGroupAlphabetically(groupKey: string) {
    const belongs = (a: Account) => groupKey === "__all__" || (a.Group || "Default") === groupKey;
    const slots = accounts.flatMap((a, index) => (belongs(a) ? [index] : []));
    if (slots.length < 2) return;
    const shown = (a: Account) => a.Alias || a.Username;
    const sorted = slots.map((index) => accounts[index]).sort((x, y) => shown(x).localeCompare(shown(y)));
    const next = [...accounts];
    slots.forEach((slot, i) => {
      next[slot] = sorted[i];
    });
    setAccounts(next);
    void invoke("reorder_accounts", { userIds: next.map((a) => a.UserID) }).catch(() => {});
    addToast(tr("Sorted {{group}}", { group: groupLabel(groupKey, tr) }));
  }

  async function reorderAccounts(draggedUserId: number, targetUserId: number) {
    if (draggedUserId === targetUserId) return;
    const from = accounts.findIndex((a) => a.UserID === draggedUserId);
    const to = accounts.findIndex((a) => a.UserID === targetUserId);
    if (from < 0 || to < 0) return;
    const next = [...accounts];
    next.splice(to, 0, ...next.splice(from, 1));
    setAccounts(next);
    try {
      await invoke("reorder_accounts", { userIds: next.map((row) => row.UserID) });
    } catch (reason) {
      showError(reason);
    }
  }

  /**
   * Reordena grupos. Grava a lista **inteira** de grupos existentes, não só a
   * visível: com busca ativa a tela mostra um subconjunto, e gravar "o que está
   * na tela" apagaria da ordem os grupos escondidos pelo filtro.
   */
  async function reorderGroups(draggedKey: string, targetKey: string) {
    if (!draggedKey || !targetKey || draggedKey === targetKey) return;
    // `__all__` é o grupo sintético da lista sem cabeçalho: não tem o que ordenar.
    if (draggedKey === "__all__" || targetKey === "__all__") return;

    const existentes = accounts.map((a) => a.Group || "Default");
    const atual = orderGroupKeys(existentes, parseGroupOrder(settings?.General?.GroupOrder));
    const from = atual.indexOf(draggedKey);
    const to = atual.indexOf(targetKey);
    if (from < 0 || to < 0 || from === to) return;

    const proxima = [...atual];
    const [movido] = proxima.splice(from, 1);
    proxima.splice(to, 0, movido);

    // Otimista: a lista reordena na hora, sem esperar o disco.
    setSettings((prev) => ({
      ...(prev || {}),
      General: { ...(prev?.General || {}), GroupOrder: serializeGroupOrder(proxima) },
    }));
    try {
      await invoke("update_setting", { section: "General",
        key: "GroupOrder",
        value: serializeGroupOrder(proxima),
      });
    } catch (e) {
      setError(String(e));
    }
  }

  // ── Conta principal, fixar no topo e trancar grupo (lote RAM+, onda 1) ──
  async function setMainAccount(userId: number | null) {
    try {
      const found = await invoke<boolean>("set_main_account", { userId });
      await loadAccounts();
      if (found === false) {
        addToast(tr("That account is no longer in the list"), "error");
        return;
      }
      const account = userId === null ? null : accountsRef.current.find((a) => a.UserID === userId);
      addToast(
        account
          ? tr("Main account: {{name}}", { name: accountLabel(account, nameMaskingRef.current) })
          : tr("No main account")
      );
    } catch (reason) {
      showError(reason);
    }
  }

  function setAccountPinned(userId: number, pinned: boolean) {
    const next = new Set(pinnedAccounts);
    if (pinned) next.add(userId);
    else next.delete(userId);
    void updateSetting("General", "PinnedAccounts", serializePinnedAccounts(next));
  }

  function setGroupLocked(groupKey: string, locked: boolean) {
    if (!groupKey || groupKey === "__all__") return;
    const next = new Set(lockedGroups);
    if (locked) next.add(groupKey);
    else next.delete(groupKey);
    void updateSetting("General", "LockedGroups", serializeLockedGroups(next));
  }

  // ── Modo streamer ────────────────────────────────────────────────────────
  const streamerMode = settings?.General?.StreamerMode === "true";
  async function setStreamerMode(on: boolean) {
    const general = settingsRef.current?.General ?? {};
    if ((general.StreamerMode === "true") === on) return;
    const now = { names: nameMaskingRef.current.hideUsernames, capture: false };
    const step = streamerModeStep(on, now, parseStreamerBefore(general.StreamerModeBefore), false);
    setHideUsernames(step.names);
    await updateSetting("General", "StreamerModeBefore", step.before ? JSON.stringify(step.before) : "");
    await updateSetting("General", "StreamerMode", on ? "true" : "false");
  }

  async function placeAccounts(userIds: number[], group: string | null, beforeId: number | null) {
    const { next, regrouped, changed } = placeAccountsOrder(accounts, userIds, group, beforeId);
    if (!changed) return;
    // Otimista, como o reorder: a lista já mostra o resultado (era o que o
    // vão do arraste mostrava), o disco vem depois.
    setAccounts(next);
    for (const id of regrouped) {
      const account = next.find((a) => a.UserID === id);
      if (!account) continue;
      try {
        await invoke("update_account", { account });
      } catch (e) {
        setError(String(e));
      }
    }
    try {
      await invoke("reorder_accounts", { userIds: next.map((row) => row.UserID) });
    } catch (reason) {
      showError(reason);
    }
    if (group !== null && regrouped.length > 0) addToast(tr("Now in {{group}}", { group: groupLabel(group, tr) }));
  }

  async function checkAccountStanding(userId: number, force = false): Promise<AccountStanding> {
    // Resposta sem a forma do backend não entra no mapa: o painel mostra "não
    // consegui ler" (o `catch` dele) em vez de a janela cair na tela de erro.
    const standing = asAccountStanding(await invoke<unknown>("check_account_standing", { userId, force }));
    if (!standing) throw new Error("The account status answer had no status");
    rememberStanding(userId, standing);
    return standing;
  }

  async function openAccountAppeals(userId: number) {
    try {
      await invoke("open_account_browser", { userId, appeals: true });
    } catch (reason) {
      showError(reason);
    }
  }

  async function openLoginBrowser() {
    try {
      await invoke("open_login_browser");
    } catch (reason) {
      showError(reason);
    }
  }

  async function openAccountBrowser(userId: number) {
    try {
      await invoke("open_account_browser", { userId });
    } catch (reason) {
      showError(reason);
    }
  }

  async function openAccountRestriction(userId: number) {
    try {
      await invoke("open_account_browser", { userId, restriction: true });
    } catch (e) {
      setError(String(e));
    }
  }

  // ── Navegador de login ───────────────────────────────────────────────────
  const [browserDownload, setBrowserDownload] = useState<null | BrowserDownloadState>(null);
  async function ensureBrowserDownload(reinstall?: boolean): Promise<boolean> {
    setBrowserDownload(downloadAt("resolving"));
    try {
      await invoke("ensure_browser", { force: reinstall === true });
      setBrowserDownload(downloadAt("ready", 100));
      return true;
    } catch (e) {
      setBrowserDownload(downloadAt("error", null, String(e)));

      return false;
    }
  }

  /** Grava a conta do jeito que a tela mandou e troca só aquela linha na lista. */
  async function updateAccount(account: Account) {
    try {
      await invoke("update_account", { account });
      setAccounts((prev) => prev.map((a) => (a.UserID === account.UserID ? account : a)));
    } catch (reason) {
      showError(reason);
    }
  }

  /** O timer que tira o "entrando" e a barra de progresso depois do launch. */
  const launchClearTimeoutRef = useRef<number | null>(null);
  const clearLaunchTimeout = () => {
    const pending = launchClearTimeoutRef.current;
    launchClearTimeoutRef.current = null; // não sobra timer para a próxima conta
    if (pending !== null) window.clearTimeout(pending);
  };

  /**
   * O backend recusa um launch quando a sequência em andamento não aceita conta
   * no fim (hoje, só a da reconexão automática — as outras recebem o lote no fim
   * da fila, ver `reportAddedToQueue`). Duas filas ao mesmo tempo brigariam pelo
   * mutex do Multi Roblox, pelo registro e pelo `ClientAppSettings.json`, que é
   * global. A mensagem é a
   * mesma no launch de uma conta e no de várias — e é aqui que o código do
   * backend vira frase traduzida.
   *
   * **Só o toast.** A linha de status do rodapé mostrava a mesma frase ao mesmo
   * tempo, e a tela de Choose Game ainda devolve uma linha inline no lugar do
   * clique: eram três cópias simultâneas de uma frase de uma linha. Toast e
   * rodapé são os dois globais, então saiu o rodapé — ficam o toast (vale para
   * qualquer origem do launch, inclusive as que não têm linha inline) e a linha
   * inline (fica onde o usuário clicou).
   */
  /**
   * Conta banida ou restrita pelo Roblox (403 "User is moderated" no ticket, ou
   * a checagem de moderação). Um toast só, com a frase simples: contas que
   * chegam juntas (um lote, o evento do backend e o erro do launch da mesma
   * conta) esperam um instante e saem agrupadas, sem repetir a que já foi
   * avisada há pouco. Com uma conta, o botão abre ela no navegador em
   * roblox.com/not-approved; com várias, a lista fica no Painel de Sessão (um
   * botão por conta). Não é erro do app, então não acende a faixa vermelha.
   */
  function reportAccountsModerated(userIds: number[]) {
    for (const id of userIds) moderatedPendingRef.current.add(id);
    if (moderatedFlushRef.current !== null) return;
    moderatedFlushRef.current = window.setTimeout(() => {
      moderatedFlushRef.current = null;
      const now = Date.now();
      const ids = [...moderatedPendingRef.current].filter(
        (id) => now - (moderatedToastedRef.current.get(id) ?? 0) > MODERATED_TOAST_REPEAT_MS
      );
      moderatedPendingRef.current.clear();
      if (ids.length === 0) return;
      for (const id of ids) moderatedToastedRef.current.set(id, now);
      const names = ids.map((id) =>
        accountLabel(accountsRef.current.find((a) => a.UserID === id), nameMaskingRef.current, id)
      );
      const only = ids.length === 1 ? ids[0] : null;
      addToast(
        `${moderatedNoticeText(names, tr)} ${moderatedHintText(names.length, tr)}`,
        "error",
        only !== null ? { action: { label: tr("Open in browser"), run: () => void openAccountRestriction(only) } } : undefined
      );
    }, MODERATED_TOAST_GROUP_MS);
  }

  function reportLaunchAlreadyActive() {
    addToast(tr("Another launch is still running"), "warn");
  }

  /**
   * Com uma fila de launch rodando, o backend põe as contas no fim dela (cada
   * uma com o jogo do seu lote) e o comando volta na hora — quem lança é o laço
   * daquela fila. Antes ele recusava, com o toast acima, e as contas não abriam.
   * O aviso aqui é curto: as contas já aparecem como "Queued" no Painel de
   * Sessão. `added` não conta quem já esperava a vez.
   */
  function reportAddedToQueue(added: number) {
    if (added > 0) {
      addToast(
        tr(added === 1 ? "Added {{count}} account to the launch queue" : "Added {{count}} accounts to the launch queue", {
          count: added,
        }),
        "success"
      );
    } else {
      addToast(tr("This account is already opening or was just opened"));
    }
  }

  /**
   * Launch de uma conta. Nenhum erro sobe daqui — quem chama não precisa de
   * `try/catch` —, mas o resultado **diz se começou**: a tela que anuncia
   * "seguindo com 1 conta..." em cima de um aviso de recusa ou de uma faixa
   * vermelha de erro está mentindo para o usuário.
   */
  async function joinServer(userId: number, target?: LaunchTarget): Promise<LaunchAttempt> {
    // Com a fila rodando, esta conta vai para o fim dela: o "entrando agora" e
    // o progresso continuam sendo os da conta que a fila está abrindo.
    const queueRunning = launchQueue?.active === true;
    if (!queueRunning) {
      clearLaunchTimeout();
      setJoiningAccounts(new Set([userId]));
      setLaunchProgress({ mode: "single", current: 1, total: 1, userId });
    }
    const launchAccount = accountsRef.current.find((a) => a.UserID === userId);
    const accountName = accountLabel(launchAccount, nameMaskingRef.current, userId);
    const launchingLine = tr("Launching {{name}}...", { name: accountName });
    setActionStatusMessage(launchingLine, "info", 5000);
    try {
      const pid = parseInt(target?.placeId ?? placeId) || 5315046213;
      const rawJobId = (target?.jobId ?? jobId).trim();
      let resolvedJobId = rawJobId;
      let joinVip = false;
      let linkCode = "";
      const parsedCode = parsePrivateServerCode(rawJobId);
      if (parsedCode) {
        // `vip:` states the intent; a pasted link only supplies the code (the
        // backend resolves the access code from it).
        joinVip = /^vip:/i.test(rawJobId);
        linkCode = parsedCode;
        resolvedJobId = "";
      }

      // An already-resolved target (e.g. a pasted join link) wins over the
      // string parsing above. Absent fields keep the parsed defaults, so
      // callers that only pass placeId/jobId behave exactly as before.
      if (target?.joinVip !== undefined) joinVip = target.joinVip;
      if (target?.linkCode !== undefined) linkCode = target.linkCode;
      if (joinVip) resolvedJobId = "";

      const outcome = await invoke<LaunchOutcome | null>("launch_roblox", {
        userId,
        placeId: pid,
        jobId: resolvedJobId,
        launchData: target?.launchData ?? launchData,
        followUser: false,
        joinVip,
        linkCode,
        shuffleJob: shuffleJobId,
        askRobloxUpdate: target?.askRobloxUpdate === true,
      });
      await loadAccounts();
      const recentGamesCap = parseInt(settings?.General?.MaxRecentGames || "8") || 8;
      void recordRecentGame(pid, userId, recentGamesCap).catch(() => {});
      // O servidor também vira "recente": num alvo VIP o Job ID vai vazio e o
      // código viaja em `linkCode`, então guarda-se o `vip:<código>` — a forma
      // que o campo de Job ID e o `resolve_launch_job` sabem reabrir.
      const recentJob = linkCode ? `vip:${linkCode}` : resolvedJobId;
      if (recentJob) {
        // O cliente já subiu: uma escrita recusada pelo `localStorage` (cota,
        // perfil sem storage) cairia no `catch` abaixo e diria "Launch failed"
        // sobre um launch que deu certo. É síncrono, então `.catch` não serve.
        try {
          addRecentJob(recentJob, pid, parseInt(settings?.General?.MaxRecentJobs || "12") || 12, [userId]);
        } catch {
          // Guardar recentes é conveniência; nunca derruba o launch.
        }
      }
      if (outcome?.appended) {
        // Entrou no fim da fila que já roda: não está abrindo agora, então o
        // "Launching X…" do rodapé e o "entrando" desta conta saem.
        withdrawActionStatus(launchingLine);
        if (!queueRunning) {
          releaseJoining(userId);
        }
        reportAddedToQueue(outcome.added);
        return "started";
      }
      addToast(tr("Launching game..."));
      if (!queueRunning) {
        // O "entrando" desta conta dura um pouco depois do comando voltar.
        launchClearTimeoutRef.current = window.setTimeout(() => releaseJoining(userId), 7000);
      }
    } catch (e) {
      if (!queueRunning) releaseJoining(userId);
      if (isLaunchAlreadyActiveError(e)) {
        // Recusa, não falha: o backend não deixa duas sequências de launch
        // rodarem juntas. A faixa vermelha de erro (com "abrir o log") diria a
        // coisa errada, então isto sai como aviso — e o "Launching X…" que
        // este launch pôs no rodapé sai junto: nada está sendo lançado.
        withdrawActionStatus(launchingLine);
        reportLaunchAlreadyActive();
        return "refused";
      }
      if (isAccountModeratedError(e)) {
        // Banida ou restrita: frase simples e o botão que abre a página onde o
        // Roblox mostra o motivo. O JSON fica no Console.
        withdrawActionStatus(launchingLine);
        reportAccountsModerated([userId]);
        return "failed";
      }
      setError(launchErrorText(e, tr));
      setActionStatusMessage(tr("Launch error: {{error}}", { error: launchErrorText(e, tr) }), "error", 5000);
      return "failed";
    }
    return "started";
  }

  /** Tira a conta do "entrando agora" e apaga a barra de progresso dela. */
  function releaseJoining(userId: number) {
    clearLaunchTimeout();
    setJoiningAccounts((prev) => {
      if (!prev.has(userId)) return prev;
      const next = new Set(prev);
      next.delete(userId);
      return next;
    });
    setLaunchProgress((prev) => (prev?.mode === "single" && prev.userId === userId ? null : prev));
  }

  /**
   * Preset de launch: o backend abre pela mesma fila do `launch_multiple` e
   * anota quais clientes esta execução abriu (é o que "fechar" usa). Aqui só o
   * mesmo retorno visual do lote e os recentes.
   */
  async function launchPreset(_preset: LaunchPresetView): Promise<LaunchAttempt> {
    // Rodar preset é PRO (`launch_presets`, 13/11/2026). Na build grátis nem
    // o comando existe: a página Plans abre no lugar.
    {
      openUpgradeDialog("launch_presets");
      return "refused";
    }
  }

  async function launchMultiple(userIds: number[], target?: LaunchTarget) {
    if (userIds.length === 0) return;
    const caps = platformCapabilities;
    if (userIds.length > 1 && caps?.os === "linux" && !caps.supportsMultiLaunch) {
      const reason =
        caps.reasons[0] ||
        caps.warnings[0] ||
        "Linux multi-launch requires a compatible custom runner and experimental Multi Roblox";
      setError(reason);
      setActionStatusMessage(reason, "error", 5000);
      throw new Error(reason);
    }
    // Ver `joinServer`: com a fila rodando, o lote vai para o fim dela e o
    // progresso na tela segue sendo o da conta que a fila está abrindo.
    const queueRunning = launchQueue?.active === true;
    if (!queueRunning) {
      clearLaunchTimeout();
      setJoiningAccounts(new Set([userIds[0]]));
      setLaunchProgress({ mode: "multi", current: 0, total: userIds.length, userId: userIds[0] });
    }
    const launchingLine = tr("Opening {{count}} accounts...", { count: userIds.length });
    setActionStatusMessage(launchingLine, "info", 5000);
    try {
      const pid = parseInt(target?.placeId ?? placeId) || 5315046213;
      const rawJobId = (target?.jobId ?? jobId).trim();
      // `launch_multiple` has no joinVip/linkCode parameters: the backend's
      // resolve_launch_job understands the `vip:<code>` job prefix instead.
      // A code can come from the resolved target OR from a link pasted into
      // the Job ID field — a single launch accepts both, so this must too.
      const explicitCode = target?.joinVip ? (target.linkCode || "").trim() : "";
      const vipCode = explicitCode || parsePrivateServerCode(rawJobId);
      const followUserId = target?.followUserId && target.followUserId > 0 ? target.followUserId : null;
      const outcome = await invoke<LaunchOutcome | null>("launch_multiple", {
        userIds,
        placeId: pid,
        // Seguindo, o Roblox escolhe o servidor do amigo: nenhum Job ID vai.
        jobId: followUserId ? "" : vipCode ? `vip:${vipCode}` : rawJobId,
        launchData: target?.launchData ?? launchData,
        // Cada conta sorteia o próprio servidor público (o backend ignora o
        // shuffle quando há Job ID, VIP ou "seguir").
        shuffleJob: shuffleJobId,
        followUserId,
        askRobloxUpdate: target?.askRobloxUpdate === true,
        // Servidor escolhido pela tela: a fila confere a vaga a cada conta.
        // Só com o Job ID público que veio dessa escolha (nunca VIP/seguir).
        ...(target?.autoServer && rawJobId && !vipCode && !followUserId
          ? { autoServer: target.autoServer }
          : {}),
      });
      await loadAccounts();
      const recentGamesCap = parseInt(settings?.General?.MaxRecentGames || "8") || 8;
      void recordRecentGame(pid, userIds[0], recentGamesCap).catch(() => {});
      // O alvo é das contas **todas** que entraram: é isso que decide para quem
      // um servidor privado volta a aparecer nos recentes.
      const recentJob = vipCode ? `vip:${vipCode}` : rawJobId;
      if (recentJob) {
        // Como no launch único, e aqui é pior: este `catch` **relança**, então
        // uma escrita recusada interromperia o que vem depois de um lote que já
        // subiu os clientes.
        try {
          addRecentJob(recentJob, pid, parseInt(settings?.General?.MaxRecentJobs || "12") || 12, userIds);
        } catch {
          // Guardar recentes é conveniência; nunca derruba o launch.
        }
      }
      if (outcome?.appended) {
        // Entrou no fim da fila que já roda (ver `reportAddedToQueue`).
        withdrawActionStatus(launchingLine);
        reportAddedToQueue(outcome.added);
        return;
      }
      addToast(tr("Opening {{count}} accounts...", { count: userIds.length }));
    } catch (e) {
      if (!queueRunning) {
        clearLaunchTimeout();
        setJoiningAccounts(new Set<number>());
        setLaunchProgress(null);
      }
      if (isLaunchAlreadyActiveError(e)) {
        // Ver `joinServer`: recusa por sequência já em andamento é aviso, e o
        // "Launching N accounts…" deste lote sai do rodapé. O erro original é
        // relançado com o código intacto para quem chamou reconhecer (a tela de
        // Choose Game não repete o toast).
        withdrawActionStatus(launchingLine);
        reportLaunchAlreadyActive();
        throw e;
      }
      setError(launchErrorText(e, tr));
      setActionStatusMessage(tr("Launch error: {{error}}", { error: launchErrorText(e, tr) }), "error", 5000);
      throw e;
    }
  }

  async function killAllRobloxProcesses(options?: ActionReportOptions) {
    // Fecha todos os clientes, não só os das contas escolhidas: a janela lista
    // as contas que estavam com cliente aberto.
    const openIds = Array.from(launchedByProgram);
    if (options?.report) startActionReport("close-all", tr("Close all Roblox clients"), openIds);
    try {
      const killed = await invoke<number>("cmd_kill_all_roblox");
      clearLaunchTimeout();
      setJoiningAccounts(new Set<number>());
      setLaunchProgress(null);
      const summary = killed > 0
        ? tr(killed === 1 ? "{{count}} Roblox client closed" : "{{count}} Roblox clients closed", { count: killed })
        : tr("No Roblox client is open");
      if (options?.report) {
        finishActionReport({
          rows: openIds.map((userId) => ({ userId, outcome: "ok" as const, detail: tr("Client closed") })),
          summary,
        });
      } else {
        addToast(summary);
      }
      setError(null);
    } catch (e) {
      if (options?.report) finishActionReport({ summary: tr("Closing Roblox failed: {{error}}", { error: String(e) }) });
      setError(String(e));
      setActionStatusMessage(tr("Closing Roblox failed: {{error}}", { error: String(e) }), "error", 5000);
    }
  }

  async function identifyExternalClient(pid: number, userId: number): Promise<boolean> {
    const ok = await invoke<boolean>("identify_external_client", { pid, userId });
    await refreshRunningRef.current();
    return ok;
  }

  async function focusClientWindow(pid: number): Promise<boolean> {
    return await invoke<boolean>("focus_client_window", { pid });
  }

  async function focusRobloxClient(userId: number): Promise<boolean> {
    try {
      return await invoke<boolean>("focus_roblox_window", { userId });
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  /**
   * Fecha os clientes das contas informadas, uma a uma. Diferente de
   * `killAllRobloxProcesses`, não toca em clientes de contas fora da lista.
   */
  async function closeRobloxClients(userIds: number[]): Promise<number> {
    const uniqueIds = Array.from(new Set(userIds));
    let closed = 0;
    let failures = 0;
    for (const userId of uniqueIds) {
      try {
        if (await invoke<boolean>("cmd_kill_roblox", { userId })) closed += 1;
        else failures += 1;
      } catch {
        failures += 1;
      }
    }
    if (failures > 0) {
      addToast(
        tr("{{count}} client(s) could not be closed", { count: failures })
      );
    }
    return closed;
  }

  async function refreshLaunchQueue(): Promise<void> {
    try {
      const payload = await invoke<LaunchQueuePayload>("get_launch_queue");
      setLaunchQueue(payload ?? null);
    } catch {
      // Backend sem fila ativa (ou comando indisponível): não é erro de usuário.
    }
  }

  /**
   * Cancela a entrada de UMA conta. Regra do produto: cancelar nunca fecha um
   * cliente que já abriu — por isso aqui não há `cmd_kill_roblox`.
   */
  async function cancelAccountLaunch(userId: number): Promise<boolean> {
    const ok = await invoke<boolean>("cancel_account_launch", { userId });
    await refreshLaunchQueue();
    return ok;
  }

  /** Para a fila inteira. Também não fecha nenhum cliente já aberto. */
  async function setLaunchQueuePaused(paused: boolean): Promise<boolean> {
    const changed = await invoke<boolean>("set_launch_queue_paused", { paused });
    await refreshLaunchQueue();
    return changed;
  }

  async function stopLaunchQueue(): Promise<number> {
    const removed = await invoke<number>("stop_launch_queue");
    await refreshLaunchQueue();
    return removed;
  }

  async function stopAutoReconnect(userId: number): Promise<boolean> {
    return invoke<boolean>("stop_auto_reconnect", { userId });
  }

  async function retryAutoReconnect(userId: number): Promise<boolean> {
    return invoke<boolean>("retry_auto_reconnect", { userId });
  }

  async function dismissClosedClient(userId: number): Promise<boolean> {
    // Some na hora; o evento do backend confirma (ou traz de volta).
    setClosedClients((prev) => {
      if (!prev.has(userId)) return prev;
      const next = new Map(prev);
      next.delete(userId);
      return next;
    });
    return invoke<boolean>("dismiss_closed_client", { userId });
  }

  async function restartRobloxClients(userIds: number[], options?: ActionReportOptions) {
    const uniqueIds = Array.from(new Set(userIds));
    // Só reinicia o que o app abriu: os outros clientes não são dele.
    const launched = uniqueIds.filter((id) => launchedByProgram.has(id));
    if (launched.length === 0) {
      addToast(tr("None of the selected accounts has a launched client"));
      return;
    }
    const report = options?.report === true;
    if (report) {
      startActionReport("restart-clients", tr("Restart clients"), uniqueIds);
      for (const userId of uniqueIds) {
        if (!launchedByProgram.has(userId)) {
          patchActionRow({ userId, outcome: "skipped", detail: tr("No client open by the app") });
        }
      }
    }
    let closeFailures = 0;
    for (const userId of launched) {
      try {
        const closed = await invoke<boolean>("cmd_kill_roblox", { userId });
        if (!closed) closeFailures += 1;
        if (report) {
          patchActionRow(
            closed
              ? { userId, outcome: "ok", detail: tr("Closed and sent to the launch queue (see Session)") }
              : { userId, outcome: "failed", detail: tr("The client could not be closed") }
          );
        }
      } catch (e) {
        closeFailures += 1;
        if (report) patchActionRow({ userId, outcome: "failed", detail: String(e) });
      }
    }
    // Um respiro para o processo sair antes do launch novo.
    await new Promise((resolve) => setTimeout(resolve, 250));
    if (report) finishActionReport();
    if (closeFailures > 0 && !report) {
      addToast(tr("{{count}} client(s) could not be closed", { count: closeFailures }));
    }
    if (launched.length === 1) {
      // O que deu errado (recusa ou falha) já foi reportado pelo próprio
      // `joinServer`, e aqui não há nada a fazer com o resultado.
      await joinServer(launched[0]);
    } else {
      await launchMultiple(launched).catch(() => {});
    }
  }

  // ── Auto Rejoin ──────────────────────────────────────────────────────────
  async function refreshBottingStatus() {
    try {
      const status = await invoke<BottingStatus>("get_botting_mode_status");
      setBottingStatus((prev) => newerBottingStatus(prev, status));
    } catch (reason) {
      showError(reason);
    }
  }

  async function startBottingMode(config: BottingStartConfig) {
    const caps = platformCapabilities;
    if (caps?.os === "linux" && !caps.supportsBotting) {
      const reason = caps.reasons[0] || caps.warnings[0] || "Auto Rejoin is unavailable for the active Linux runner";
      setError(reason);
      throw new Error(reason);
    }
    try {
      const status = await invoke<BottingStatus>("start_botting_mode", {
        userIds: config.userIds,
        playerUserIds: config.playerUserIds,
        placeId: config.placeId,
        jobId: config.jobId,
        launchData: config.launchData,
        intervalMinutes: config.intervalMinutes,
        launchDelaySeconds: config.launchDelaySeconds,
        playerGraceMinutes: config.playerGraceMinutes,
        adoptRunning: config.adoptRunning ?? false,
        intervalMaxMinutes: config.intervalMaxMinutes ?? 0,
        launchDelayMaxSeconds: config.launchDelayMaxSeconds ?? 0,
      });
      setBottingStatus((prev) => newerBottingStatus(prev, status));
      const started = config.userIds.length;
      addToast(tr("Auto Rejoin started with {{count}} accounts", { count: started }));
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  /**
   * Adota no Auto Rejoin contas que já estão jogando.
   *
   * O caminho antigo era abrir o diálogo, colar o Place ID e dar Start — e o
   * Start **fecha e relança** todo mundo, tirando as contas do servidor em que
   * já estavam. Aqui nada é fechado.
   */
  async function detectRunningGamePlace(userIds: number[]): Promise<number | null> {
    for (const id of [...new Set(userIds)].filter((it) => it > 0)) {
      try {
        const found = await invoke<AccountGameLocation>("get_account_game_location", {
          userId: id,
        });
        if (found?.inGame && found.placeId) return found.placeId;
      } catch {
        // Presença indisponível para esta conta; tenta a próxima.
      }
    }
    return null;
  }

  async function adoptRunningIntoBotting(userIds: number[], options: AdoptBottingOptions = {}) {
    const ids = [...new Set(userIds)].filter((id) => id > 0);
    if (ids.length === 0) return;

    // Já existe sessão: `add_botting_accounts` adota sem relançar.
    if (bottingStatus?.active) {
      await addBottingAccounts(ids);
      return;
    }

    // O place vem de onde a conta ESTÁ, não do campo da tela principal: com o
    // place errado, o primeiro reinício do ciclo a jogaria em outro jogo. Quem
    // passa `placeId` é a tela do Modo AFK, que mostrou esse place (detectado
    // pela mesma presença, ou digitado) antes do Start.
    const placeId =
      options.placeId && options.placeId > 0 ? options.placeId : await detectRunningGamePlace(ids);

    if (!placeId) {
      const message = tr(
        "Could not tell which game these accounts are in. Open the Auto Rejoin dialog and set the Place ID."
      );
      addToast(message);
      throw new Error(message);
    }

    const general = settings?.General || {};
    const intervalMinutes =
      options.intervalMinutes ?? (parseInt(general.BottingDefaultIntervalMinutes || "19", 10) || 19);
    const launchDelaySeconds =
      options.launchDelaySeconds ?? (parseInt(general.BottingLaunchDelaySeconds || "20", 10) || 20);
    await startBottingMode({
      userIds: ids,
      placeId,
      // O job fica de fora de propósito: o ciclo relança no place, e fixar o
      // servidor atual mandaria todo reinício para um servidor que pode não
      // existir mais.
      jobId: "",
      launchData: "",
      playerUserIds: (options.playerUserIds ?? []).filter((id) => ids.includes(id)),
      intervalMinutes,
      launchDelaySeconds,
      // Opção Random: sem o teto na chamada, vale o gravado em Settings.
      intervalMaxMinutes:
        options.intervalMaxMinutes ??
        randomMaxFor(
          general.BottingIntervalRandom === "true",
          parseInt(general.BottingIntervalMaxMinutes || "0", 10),
          intervalMinutes
        ),
      launchDelayMaxSeconds:
        options.launchDelayMaxSeconds ??
        randomMaxFor(
          general.BottingLaunchDelayRandom === "true",
          parseInt(general.BottingLaunchDelayMaxSeconds || "0", 10),
          launchDelaySeconds
        ),
      playerGraceMinutes:
        options.playerGraceMinutes ??
        (parseInt(general.BottingPlayerGraceMinutes || "15", 10) || 15),
      adoptRunning: true,
    });
  }

  async function stopBottingMode(closeBotAccounts: boolean) {
    try {
      await invoke("stop_botting_mode", { closeBotAccounts });
      await refreshBottingStatus();
      addToast(tr(closeBotAccounts
        ? "Auto Rejoin is off and the alts were closed" // só as alts da sessão
        : "Auto Rejoin is now off"));
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  async function addBottingAccounts(userIds: number[], options?: ActionReportOptions) {
    if (userIds.length === 0) return;
    if (options?.report) startActionReport("add-auto-rejoin", tr("Add to Auto Rejoin"), userIds);
    try {
      const status = await invoke<BottingStatus>("add_botting_accounts", { userIds });
      setBottingStatus((prev) => newerBottingStatus(prev, status));
      if (options?.report) {
        const inRun = new Set(status?.userIds ?? []);
        finishActionReport({
          rows: Array.from(new Set(userIds)).map((userId) =>
            inRun.has(userId)
              ? { userId, outcome: "ok" as const }
              : { userId, outcome: "failed" as const, detail: tr("Auto Rejoin did not take this account") }
          ),
        });
        return;
      }
      const added = userIds.length;
      addToast(
        tr(added === 1 ? "{{count}} account joined Auto Rejoin" : "{{count}} accounts joined Auto Rejoin", {
          count: added,
        })
      );
    } catch (e) {
      setError(String(e));
      if (options?.report) {
        finishActionReport({
          rows: Array.from(new Set(userIds)).map((userId) => ({ userId, outcome: "failed" as const, detail: String(e) })),
        });
      }
      throw e;
    }
  }

  async function setBottingPlayerAccounts(userIds: number[]) {
    try {
      const status = await invoke<BottingStatus>("set_botting_player_accounts", { playerUserIds: userIds });
      setBottingStatus((prev) => newerBottingStatus(prev, status));
      addToast(tr(userIds.length > 0 ? "Updated the main accounts" : "No main accounts now"));
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  async function bottingAccountAction(
    userId: number,
    action: "disconnect" | "close" | "closeDisconnect" | "restartClient" | "restartLoop"
  ) {
    try {
      const status = await invoke<BottingStatus>("botting_account_action", { userId, action });
      setBottingStatus((prev) => newerBottingStatus(prev, status));
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  // ── Modo AFK ─────────────────────────────────────────────────────────────
  async function refreshAfkStatus(): Promise<void> {
    try {
      const status: AfkStatus = await invoke("get_afk_mode_status");
      setAfkStatus(status);
    } catch (reason) {
      showError(reason);
    }
  }

  async function startAfkMode(config: AfkStartConfig): Promise<void> {
    try {
      const status: AfkStatus = await invoke("start_afk_mode", {
        userIds: config.userIds, intervalSeconds: config.intervalSeconds,
        key: config.key,
        mode: config.mode,
        clickX: config.clickX,
        clickY: config.clickY,
      });
      setAfkStatus(status);
      // Ligou de novo: o aviso da parada de emergência anterior já não vale.
      setAfkEmergencyStop(null);
      addToast(
        config.userIds.length === 1
          ? tr("AFK mode started for 1 account")
          : tr("AFK mode started for {{count}} accounts", { count: config.userIds.length })
      );
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  async function stopAfkMode(): Promise<void> {
    try {
      await invoke<void>("stop_afk_mode");
      await refreshAfkStatus();
      addToast(tr("AFK mode off"));
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  async function afkTriggerNow(userIds: number[]): Promise<number> {
    try {
      return await invoke<number>("afk_trigger_now", { userIds });
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }

  // Sem `setError`: o erro é um código, e quem escreve a frase é a tela.
  function captureAfkPoint(): Promise<AfkCapturedPoint> {
    return invoke<AfkCapturedPoint>("afk_capture_point");
  }

  async function setAfkAccounts(userIds: number[]) {
    try {
      const status = await invoke<AfkStatus>("set_afk_accounts", { userIds });
      setAfkStatus(status);
    } catch (reason) {
      showError(reason);
      throw reason;
    }
  }



  // ── Settings e tema ──────────────────────────────────────────────────────
  /**
   * As settings de agora, para quem precisa do valor anterior (desfazer uma
   * gravação recusada) sem depender de quando o React roda o atualizador.
   */
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  /** Muda um valor do INI só na tela (`undefined` tira a chave). Não grava. */
  const applyLocalSetting = useCallback((section: string, key: string, value: string | undefined) => {
    const patch = (all: Record<string, Record<string, string>> | null) => {
      const sectionValues = { ...(all?.[section] ?? {}) };
      if (value === undefined) delete sectionValues[key];
      else sectionValues[key] = value;
      return { ...(all ?? {}), [section]: sectionValues };
    };
    settingsRef.current = patch(settingsRef.current);
    setSettings(patch);
  }, []);

  /** Pinta o app com o tema (já corrigido pelo `normalizeTheme`) sem gravar nada. */
  const applyThemePreview = useCallback((candidate: ThemeData) => {
    const ready = normalizeTheme(candidate);
    applyThemeCssVariables(ready);
    setTheme(ready);
  }, []);

  /** Grava o tema primeiro; só pinta depois que o backend aceitou. */
  const saveTheme = useCallback(
    async (candidate: ThemeData) => {
      const ready = normalizeTheme(candidate);
      await invoke("update_theme", { theme: ready });
      applyThemePreview(ready);
    },
    [applyThemePreview]
  );

  const refreshCapabilities = useCallback(async () => {
    try {
      setPlatformCapabilities(await invoke<PlatformCapabilities>("get_platform_capabilities"));
    } catch {
      // Sem as capacidades a tela assume o padrão; não é erro para mostrar.
    }
  }, []);

  async function updateSetting(section: string, key: string, value: string) {
    // D3 (B16): o valor a restaurar sai das settings de agora, não de dentro do
    // atualizador do React (que pode rodar depois e deixar `previous` vazio).
    const previous = settingsRef.current?.[section]?.[key];
    applyLocalSetting(section, key, value);
    try {
      await invoke("update_setting", { section, key, value });
    } catch (e) {
      setSettings((prev) => {
        const rest = { ...(prev?.[section] || {}) };
        if (previous === undefined) delete rest[key];
        else rest[key] = previous;
        return { ...(prev || {}), [section]: rest };
      });
      addToast(tr("Could not save the setting: {{error}}", { error: String(e) }), "error");
    }
  }

  async function reloadSettings() {
    try {
      const s = await invoke<Record<string, Record<string, string>>>("get_all_settings");
      setSettings(s);
      publishShowProTagsFrom(s);
      void i18n.changeLanguage(normalizeLanguage(s?.General?.Language));
      await refreshCapabilities();
    } catch {
      // Leitura de fundo: a tela segue com o que já tinha.
    }
  }

  /**
   * Versão padrão do Roblox. Grava pelo `versions_set_default` (que também
   * mexe no INI), nunca pelo `update_setting`. `null` = a versão oficial.
   */
  function setDefaultVersion(versionId: string | null) {
    const before = settingsRef.current?.Versions?.DefaultVersion;
    applyLocalSetting("Versions", "DefaultVersion", versionId ?? "");
    return invoke("versions_set_default", { versionId }).then(
      () => undefined,
      (e) => {
        applyLocalSetting("Versions", "DefaultVersion", before);
        addToast(tr("Failed to set version: {{error}}", { error: String(e) }));
      }
    );
  }

  // ── Criptografia e tour do primeiro uso ─────────────────────────────────
  /** Relê se o cofre tem senha da pessoa; devolve `null` quando não deu para saber. */
  async function refreshEncryptionState(): Promise<boolean | null> {
    try {
      const encrypted = await invoke<boolean>("is_accounts_encrypted");
      setAccountsEncrypted(encrypted);
      return encrypted;
    } catch {
      return null;
    }
  }

  function openEncryptionSetupFromSettings() {
    setEncryptionSetupMode("settings");
    setEncryptionSetupError(null);
    setEncryptionSetupOpen(true);
    void refreshEncryptionState();
  }

  /** No primeiro uso a escolha é obrigatória: fechar não faz nada. */
  function closeEncryptionSetup() {
    if (encryptionSetupMode === "firstRun") return;
    setEncryptionSetupOpen(false);
    setEncryptionSetupError(null);
  }

  function openFirstRunWalkthroughFromSettings() {
    // O tour começa na lista de contas (é lá que ficam o Add e a lista), de
    // qualquer página que a Ajuda tenha sido clicada.
    setActivePageState("accounts");
    setFirstRunWalkthroughMode("manual");
    setFirstRunWalkthroughOpen(false);
    if (walkthroughTimerRef.current !== null) window.clearTimeout(walkthroughTimerRef.current);
    // Fecha e abre de novo: o tour recomeça do primeiro passo.
    walkthroughTimerRef.current = window.setTimeout(() => {
      walkthroughTimerRef.current = null;
      setFirstRunWalkthroughOpen(true);
    }, 120);
  }

  function closeFirstRunWalkthrough() {
    setFirstRunWalkthroughOpen(false);
    setFirstRunWalkthroughMode("manual");
  }

  /**
   * Fim do tour. Só grava quando ele era o do primeiro uso (ou o INI ainda o
   * marca como pendente): reabrir pela Settings e fechar não muda nada no INI.
   */
  async function endFirstRunWalkthrough(outcome: "completed" | "skipped") {
    const stillPending = settingsRef.current?.General?.FirstRunWalkthroughState === "pending";
    if (firstRunWalkthroughMode === "firstRun" || stillPending) {
      applyLocalSetting("General", "FirstRunWalkthroughState", outcome);
      try {
        await invoke("update_setting", { section: "General", key: "FirstRunWalkthroughState", value: outcome });
      } catch {
        // O tour não volta por causa disso; na pior hipótese ele reaparece no próximo boot.
      }
      addToast(tr(outcome === "completed" ? "Tour finished" : "Tour skipped"));
    }
    closeFirstRunWalkthrough();
  }
  const completeFirstRunWalkthrough = () => endFirstRunWalkthrough("completed");
  const skipFirstRunWalkthrough = () => endFirstRunWalkthrough("skipped");

  const applyEncryptionMethod = useCallback(
    async (method: "default" | "password", password?: string) => {
      setApplyingEncryption(true);
      setEncryptionSetupError(null);
      setError(null);
      try {
        // A senha nova (ou a volta para a chave do aparelho) vem antes de o INI dizer que terminou.
        await invoke("set_encryption_password", { password: method === "password" ? (password ?? "") : null });
        await Promise.all([
          invoke("update_setting", { section: "General", key: "EncryptionOnboardingState", value: "completed" }),
          invoke("update_setting", { section: "General", key: "EncryptionMethod", value: method }),
        ]);
        applyLocalSetting("General", "EncryptionOnboardingState", "completed");
        applyLocalSetting("General", "EncryptionMethod", method);
        await refreshEncryptionState();
        await loadAccounts();
        const cameFromFirstRun = encryptionSetupMode === "firstRun";
        setEncryptionSetupOpen(false);
        setEncryptionSetupMode("settings");
        const walkthroughState = settingsRef.current?.General?.FirstRunWalkthroughState ?? "pending";
        if (cameFromFirstRun && walkthroughState === "pending") {
          setFirstRunWalkthroughMode("firstRun");
          setFirstRunWalkthroughOpen(true);
        }
        addToast(tr(method === "password" ? "Password lock is on" : "Device key encryption is on"), "success");
      } catch (e) {
        setEncryptionSetupError(String(e));
      // **Também no erro.** O caminho que falha é justamente o que pode ter
      // deixado um aviso novo (chave que não pôde ser criada), e antes o aviso só
      // era lido no sucesso — então ele só apareceria no próximo boot, depois de o
      // usuário já ter fechado o app achando que era só "deu erro, tento outra
      // vez".
      await refreshVaultKeyWarning();
        throw e;
      } finally {
        setApplyingEncryption(false);
      }
    },
    [
    refreshVaultKeyWarning,
      encryptionSetupMode,
      applyLocalSetting,
    ]
  );

  async function unlock(password: string, rememberHours?: number) {
    setUnlocking(true);
    setError(null);
    try {
      await invoke("unlock_accounts", { password, rememberHours: rememberHours ?? null });
      setNeedsPassword(false);
      await loadAccounts();
      const hasOwnPassword = await refreshEncryptionState();
      if (hasOwnPassword === false) {
        // B01 D11: o cofre abriu pela chave do aparelho e a senha digitada não
        // foi adotada. A tela leva a Privacy & security, onde a senha se define.
        addToast(
          tr("Your accounts are open, but the password you typed is not set on them yet. Set one in Privacy & security."),
          "info",
          {
            durationMs: 10_000,
            action: { label: tr("Open Privacy & security"), run: () => openSettingsSection("privacy") },
          }
        );
      }
    } catch (e) {
      // Senha errada (ou cofre ilegível): continua trancado, com o motivo na faixa.
      setError(String(e));
    } finally {
      setUnlocking(false);
    }
  }

  async function startOverForgottenPassword() {
    await invoke("start_over_forgotten_password");
    // A escolha da proteção volta a ser a do primeiro uso, também no INI: se o
    // app fechar antes da escolha, o próximo início abre a mesma tela.
    applyLocalSetting("General", "EncryptionOnboardingState", "pending");
    try {
      await invoke("update_setting", { section: "General", key: "EncryptionOnboardingState", value: "pending" });
    } catch {
      // A tela abre do mesmo jeito; só o próximo início não a reabriria.
    }
    setError(null);
    setNeedsPassword(false);
    await loadAccounts();
    await refreshEncryptionState();
    await refreshVaultKeyWarning();
    setEncryptionSetupMode("firstRun");
    setEncryptionSetupError(null);
    setEncryptionSetupOpen(true);
  }

  // ── Boot ─────────────────────────────────────────────────────────────────
  // Uma vez, na montagem. A ordem é contrato (ver docs/gpl-rewrite/specs/B16).
  useEffect(() => {
    applyThemePreview(DEFAULT_THEME);
    void (async () => {
      let locked = true;
      let bootAccounts: Account[] | null = null;
      try {
        let needs = await invoke<boolean>("needs_password");
        // Senha lembrada (e ainda no prazo) destranca sem mostrar a tela.
        if (needs) {
          try {
            if (await invoke<boolean>("try_remembered_unlock")) needs = false;
          } catch {}
        }
        setNeedsPassword(needs);
        locked = needs;
        if (!needs) {
          bootAccounts = await invoke<Account[]>("get_accounts");
          await showAccounts(bootAccounts);
        }
      } catch (reason) {
        showError(reason);
      }
      // **No boot, e fora do try acima.** O backend descobre o problema com o
      // `AccountData.key` durante o `load()` do startup, e este efeito não passa
      // por `loadAccounts` — chama `get_accounts` direto. Sem esta linha o aviso
      // só apareceria depois de uma mutação, e quem usa a chave do aparelho (o
      // único afetado) pode passar a sessão inteira sem fazer nenhuma.
      await refreshVaultKeyWarning();

      let general: Record<string, string> = {};
      try {
        const s = await invoke<Record<string, Record<string, string>>>("get_all_settings");
        // Primeira abertura: o idioma do sistema entra antes de a tela escolher o dela.
        const firstOpenLanguage = await applyFirstOpenLanguage(s?.General, invoke);
        if (firstOpenLanguage && s?.General) {
          s.General = { ...s.General, Language: firstOpenLanguage, LanguageAutoDetect: "done" };
        }
        setSettings(s);
        publishShowProTagsFrom(s);
        await refreshCapabilities();
        void i18n.changeLanguage(normalizeLanguage(s?.General?.Language));
        general = s?.General ?? {};
        // Só o estado: ler do INI não grava de volta.
        setHideUsernamesValue(general.HideUsernames === "true");
        _setServerPreference(normalizeServerPreference(s?.General?.ServerPreference));
        _setServerRegionFilter((s?.General?.ServerRegionFilter || "").trim().toUpperCase());
        _setServerScanPages(normalizeServerScanPages(Number(s?.General?.ServerScanPages)));
        if (general.SavedPlaceId) setPlaceIdValue(general.SavedPlaceId);
        if (general.SavedJobId) setJobIdValue(general.SavedJobId);
        if (general.SavedLaunchData) setLaunchDataValue(general.SavedLaunchData);
      } catch {
        // Sem settings o app abre com os padrões.
      }
      await refreshEncryptionState();

      const encryptionPending = general.EncryptionOnboardingState === "pending";
      if (!locked && bootAccounts !== null && bootAccounts.length === 0 && encryptionPending) {
        setEncryptionSetupMode("firstRun");
        setEncryptionSetupOpen(true);
      } else if (!locked && general.FirstRunWalkthroughState === "pending" && !encryptionPending) {
        setFirstRunWalkthroughMode("firstRun");
        setFirstRunWalkthroughOpen(true);
      }

      try {
        applyThemePreview(await invoke<ThemeData>("get_theme"));
      } catch {
        // Fica o tema padrão aplicado no começo.
      }
      setInitialized(true);
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // O tour do primeiro uso que ficou pendente (por exemplo, depois da tela de
  // criptografia) abre assim que nada mais está na frente.
  useEffect(() => {
    if (!initialized || needsPassword || encryptionSetupOpen || firstRunWalkthroughOpen) return;
    if (firstRunWalkthroughMode !== "firstRun") return;
    const general = settings?.General;
    if (general?.FirstRunWalkthroughState === "pending" && general?.EncryptionOnboardingState !== "pending") {
      setFirstRunWalkthroughOpen(true);
    }
  }, [
    initialized,
    needsPassword,
    encryptionSetupOpen,
    firstRunWalkthroughOpen,
    firstRunWalkthroughMode,
    settings?.General,
  ]);

  // O idioma acompanha o INI (a Settings grava e o evento `settings-changed` relê).
  const languageSetting = settings?.General?.Language;
  useEffect(() => {
    if (languageSetting === undefined) return;
    void i18n.changeLanguage(normalizeLanguage(languageSetting));
  }, [languageSetting]);

  // Linux: trocar o runner muda o que a plataforma consegue fazer.
  const linuxRunnerKey = ["PreferredRunner", "CustomLaunchCommand", "CustomProcessMatch", "CustomLogDir", "EnableExperimentalMultiRbx", "WindowControlBackend"]
    .map((name) => settings?.Linux?.[name] ?? "")
    .join("\u0001");
  useEffect(() => {
    if (initialized) void refreshCapabilities();
  }, [initialized, linuxRunnerKey, refreshCapabilities]);

  // Cores da barra de título (variáveis CSS que o TitleBar lê).
  const themedNavbar = settings?.General?.ThemeWindowsNavbar === "true";
  useEffect(() => {
    if (!theme) return;
    const normalized = normalizeTheme(theme);
    const style = document.documentElement.style;
    if (themedNavbar) {
      style.setProperty("--titlebar-bg", normalized.forms_background);
      style.setProperty("--titlebar-fg", normalized.forms_foreground);
      style.setProperty("--titlebar-ink", normalized.forms_foreground);
    } else {
      style.setProperty("--titlebar-bg", normalized.dark_top_bar ? "#09090b" : normalized.forms_background);
      style.setProperty("--titlebar-fg", normalized.dark_top_bar ? "#a1a1aa" : normalized.forms_foreground);
      // O nome do app na barra: claro sobre a barra escura, a cor do texto sobre a do tema.
      style.setProperty("--titlebar-ink", normalized.dark_top_bar ? "#f2f3f5" : normalized.forms_foreground);
    }
  }, [theme, themedNavbar]);

  // A barra nativa do Windows acompanha a mesma escolha.
  const darkTopBar = theme?.dark_top_bar;
  useEffect(() => {
    if (!initialized) return;
    void invoke("sync_windows_navbar_theme").catch(() => {});
  }, [initialized, themedNavbar, darkTopBar]);


  // ── Ouvintes que valem desde a montagem (inclusive com o cofre trancado) ─
  /** Espera entre duas leituras do cookie depois do login no navegador. */
  const BROWSER_COOKIE_TRIES = 8;
  const BROWSER_COOKIE_GAP_MS = 350;
  useEffect(() => {
    const unlisten = listen("browser-login-detected", async () => {
      // O cookie pode demorar um instante para aparecer depois do login.
      let cookie = "";
      for (let attempt = 0; attempt < BROWSER_COOKIE_TRIES; attempt++) {
        try {
          cookie = ((await invoke<string | null>("extract_browser_cookie")) ?? "").trim();
        } catch {
          cookie = "";
        }
        if (cookie) break;
        await new Promise((resolve) => setTimeout(resolve, BROWSER_COOKIE_GAP_MS));
      }
      if (!cookie) {
        // A frase antiga ("No .ROBLOSECURITY cookie found after login...") não
        // casava com nenhum marcador de `toneFromMessage`, então uma falha de
        // login saía cinza de `info`. O "Login failed" à frente é o que dá o
        // tom — em inglês, em português ("Falha") e em alemão ("Fehler").
        addToast("Login failed: no .ROBLOSECURITY cookie found. Please try again.");
        void invoke("close_login_browser").catch(() => {});
        return;
      }
      // A senha que entrou no navegador (o backend só devolve quando a resposta
      // do login é da mesma conta do cookie). Sem ela, a conta entra só com o
      // cookie, como sempre.
      const password = await invoke<string | null>("extract_browser_login_password").catch(() => null);
      await addAccountByCookie(cookie, password ?? undefined);
      // A conta já foi gravada: só então o navegador fecha.
      void invoke("close_login_browser").catch(() => {});
    });
    return () => {
      void unlisten.then((stop) => stop()).catch(() => {});
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    // O backend também emite este evento durante um login/browser normal
    // (download automático na primeira vez), não só pelo botão de Settings —
    // por isso `browserDownload` fica de fora da dependência: ele só reflete o
    // que chegou pelo evento, nunca reinicia o listener.
    let lastPercent = -1;
    const unlisten = listen<{ stage: string; downloaded: number; total: number }>(
      "chromium-download-progress",
      (e) => {
        const { stage, downloaded, total } = e.payload ?? { stage: "", downloaded: 0, total: 0 };
        if (stage === "resolving") {
          lastPercent = -1;
          setBrowserDownload(downloadAt("resolving"));
        } else if (stage === "downloading") { // porcentagem nova a cada bloco
          const pct = total > 0 ? Math.round((downloaded / total) * 100) : 0;
          // Um `chromium-download-progress` por bloco de ~2MB baixado geraria
          // uma re-render por bloco; sem o dedupe, uma conexão rápida virava
          // uma barra de progresso "tremendo" em vez de andar suave.
          if (lastPercent === pct) return;
          lastPercent = pct;
          setActionStatusMessage(tr("Getting the browser ({{percent}}%)", { percent: pct }), "info", 4000);
          setBrowserDownload(downloadAt("downloading", pct));
        } else if (stage === "extracting") {
          setActionStatusMessage(tr("Preparing browser..."));
          setBrowserDownload((prev) => ({ active: true, stage: "extracting", percent: prev?.percent ?? null, error: null }));
        } else if (stage === "ready") {
          setActionStatusMessage(tr("Browser ready"), "success", 3000);
          setBrowserDownload(downloadAt("ready", 100));
        } else if (stage === "error") { // o texto do erro já está guardado
          // O texto do erro vem só do `catch` de `ensureBrowserDownload`
          // (`invoke` rejeita com a mensagem do backend); este evento é
          // disparado antes disso e não carrega o texto, então preserva o que
          // já estava guardado em vez de apagar.
          setBrowserDownload((prev): BrowserDownloadState => ({
            active: false,
            stage: "error",
            percent: null,
            error: prev?.error ?? null,
          }));
        }
      }
    );
    return () => {
      void unlisten.then((stop) => stop()).catch(() => {});
    };
  }, [setActionStatusMessage]);

  useEffect(() => {
    // Disparado por `resolve_browser_binary` quando o download falhou (ou
    // ninguém baixou nada ainda) e um Chrome/Edge/Chromium/Brave instalado foi
    // usado no lugar. O usuário continua conseguindo logar; só o navegador por
    // trás é outro, com flags e versão fora do nosso controle.
    const unlisten = listen<{ browser: string; error: string }>("chromium-fallback", (e) => {
      addToast(
        tr(
          "Browser download failed, using {{browser}} instead. You can point Settings > Accounts > Login browser at your own copy, or retry the download.",
          { browser: e.payload.browser }
        ),
        "warn"
      );
    });
    return () => {
      void unlisten.then((stop) => stop()).catch(() => {});
    };
  }, [addToast]);

  // ── Ouvintes do app: só com o boot pronto e o cofre aberto ──────────────
  // Leem contas e nomes pelos refs: o efeito monta uma vez por desbloqueio.
  useEffect(() => {
    if (!initialized || needsPassword) return;
    const unsubs: Array<() => void> = [];
    const listeners: Array<Promise<() => void>> = [
      listen<{
        userId: number | null;
        level: LaunchLogLevel;
        step: string;
        message: string;
        key?: string;
        params?: Record<string, unknown>;
      }>(
        "launch-log",
        (e) => {
          const p = e.payload;
          setLaunchLogs((prev) => {
            const entry: LaunchLogEntry = {
              id: launchLogIdRef.current++,
              userId: p.userId ?? null,
              level: p.level ?? "info",
              step: p.step ?? "",
              message: p.message ?? "",
              // Sem `key` (linha antiga ou texto de fora) a tela mostra o `message`.
              ...(p.key ? { key: p.key, params: p.params ?? {} } : {}),
              ts: Date.now(),
            };
            // Cap the buffer so a long botting session can't grow unbounded.
            const next = prev.length >= 500 ? prev.slice(prev.length - 499) : prev;
            return [...next, entry];
          });
        }
      ),
      // Queda lida do log do Roblox (commands/client_health.rs): vale com o
      // Watcher desligado também — só avisa, não fecha nada.
      listen<{ userId: number; drop?: ClientDrop | null; notResponding?: boolean; challenge?: boolean }>("roblox-client-health", (e) => {
        const { userId, drop, notResponding, challenge } = e.payload;
        void refreshRunningRef.current();
        const awayEvent = clientHealthEvent(e.payload, Date.now());
        if (awayEvent) dispatchAway({ type: "add", event: awayEvent });
        // A verificação "confirme que é humano" apareceu (bateria de
        // 25/10/2026: 3 de 4 contas paradas nela, e o app só dizia "ainda fora
        // de um jogo"). O botão traz a janela certa para frente.
        if (challenge === true) {
          const acct = accountsRef.current.find((a) => a.UserID === userId);
          const name = accountLabel(acct, nameMaskingRef.current, userId);
          addToast(
            tr("{{name}}: Roblox is asking to confirm you're human. Solve it in the game window.", { name }),
            "warn",
            { action: { label: tr("Show window"), run: () => void focusRobloxClient(userId) } }
          );
          return;
        }
        if (!drop && !notResponding) return;
        const status = clientHealthLabel({ pid: 0, logFound: true, drop: drop ?? null, notResponding }, tr);
        if (!status) return;
        const acct = accountsRef.current.find((a) => a.UserID === userId);
        const name = accountLabel(acct, nameMaskingRef.current, userId);
        addToast(tr("{{name}} in Roblox — {{status}}", { name, status: status.label }), "warn");
      }),
      // O cliente que o app abriu entrou como outra conta (commands/client_health.rs):
      // o backend perguntou (WrongAccountQueueConfirm mostra), seguiu ou parou a
      // fila (só quem esperava a vez), e não fechou nada.
      listen<{ userId: number; loggedUserId: number; queueStopped: boolean; queueAsked?: boolean }>("roblox-client-wrong-account", (e) => {
        const { userId, loggedUserId, queueStopped, queueAsked } = e.payload;
        void refreshRunningRef.current();
        if (queueAsked === true) return;
        const acct = accountsRef.current.find((a) => a.UserID === userId);
        const name = accountLabel(acct, nameMaskingRef.current, userId);
        addToast(wrongAccountToast(name, loggedUserId, queueStopped === true, tr), "warn");
      }),
      ...([]),
      // Moderação lida pelo backend (painel, "conferir contas", antes do launch).
      listen<{ userId: number; status: ModerationStatus }>("account-moderation", (e) => {
        if (e.payload?.status) rememberModeration(e.payload.userId, e.payload.status);
      }),
      listen<{ userId: number; standing: AccountStanding }>("account-standing", (e) => {
        const standing = asAccountStanding(e.payload?.standing);
        if (standing) rememberStanding(e.payload.userId, standing);
      }),
      // Acordos pendentes lidos em lote: a janela de termos enche conforme chegam.
      listen<TermsCheckEntry>("account-terms", (e) => {
        if (e.payload) rememberTerms(e.payload.userId, termsStateOf(e.payload));
      }),
      // Conta jogada fora do app (pelo site, ou "em jogo" pela presença): o
      // backend regrava o "usado há" e avisa — a linha anda sem recarregar.
      // Launch que falhou com a sessão morta: o backend marcou `Valid=false`.
      listen<{ userId: number }>("account-session-dead", (e) => {
        const userId = e.payload?.userId;
        if (typeof userId !== "number") return;
        setAccounts((prev) => prev.map((a) => (a.UserID === userId ? { ...a, Valid: false } : a)));
      }),
      // A conferência automática das sessões (commands/session_watch.rs, as duas builds)
      // achou viva de novo uma conta marcada como inválida.
      listen<{ userId: number }>("account-session-alive", (e) => {
        const userId = e.payload?.userId;
        if (typeof userId !== "number") return;
        setAccounts((prev) => prev.map((a) => (a.UserID === userId ? { ...a, Valid: true } : a)));
      }),
      // Verificação "confirme que é humano" que ficou sem resolver (ou saiu).
      listen<{ userId: number; at: string | null }>("account-human-check", (e) => {
        const userId = e.payload?.userId;
        if (typeof userId !== "number") return;
        const at = e.payload?.at ?? null;
        setAccounts((prev) => prev.map((a) => (a.UserID === userId ? { ...a, HumanCheckAt: at } : a)));
      }),
      listen<{ userId: number }>("account-used", (e) => {
        const userId = e.payload?.userId;
        if (typeof userId !== "number") return;
        const now = new Date().toISOString();
        setAccounts((prev) => prev.map((a) => (a.UserID === userId ? { ...a, LastUse: now } : a)));
      }),
      // "Check accounts" em lote (as duas builds desde 03/12/2026).
      listen<{ done: number; total: number }>("account-check-progress", (e) => {
        const { done, total } = e.payload ?? { done: 0, total: 0 };
        // Só atualiza um check em andamento: um evento atrasado depois do fim
        // não pode reacender o "Checking…".
        setAccountCheckProgress((prev) => (prev ? { done, total } : prev));
      }),
      listen<{ userId: number; group?: string; state?: string }>("account-moderated", (e) => {
        const userId = e.payload.userId;
        // The backend already moved the account into the moderated group and
        // persisted it — reload so the list reflects the new grouping right away.
        void loadAccounts().catch(() => {});
        // Travada ("confirme que é humano") também vai para o grupo, mas não é
        // ban: o toast diz o que fazer, sem chamar de banida (07/12/2026).
        if (movedToModeratedIsLock(e.payload.state)) {
          const name = accountLabel(accountsRef.current.find((a) => a.UserID === userId), nameMaskingRef.current, userId);
          addToast(`${lockedNoticeText([name], tr)} ${lockedHintText(1, tr)}`, "warn", {
            action: { label: tr("Open in browser"), run: () => void openAccountRestriction(userId) },
          });
          return;
        }
        reportAccountsModerated([userId]);
      }),
      listen<{ userId: number; index: number; total: number }>("launch-progress", (e) => {
        const { userId, index, total } = e.payload;
        const shownTotal = Math.max(1, total);
        const current = Math.min(index + 1, total);
        setJoiningAccounts(new Set([userId]));
        setLaunchProgress({ mode: "multi", current, total: shownTotal, userId });
        setActionStatusMessage(
          tr("Opening account {{current}} of {{total}}...", { current, total: shownTotal }),
          "info",
          2000
        );
      }),
      listen("launch-complete", () => {
        setJoiningAccounts(new Set<number>());
        setLaunchProgress((prev) => (prev ? { ...prev, current: prev.total } : prev));
        setActionStatusMessage(tr("All accounts were sent to launch"), "success", 3000);
        // A barra cheia fica um instante antes de sumir.
        clearLaunchTimeout();
        launchClearTimeoutRef.current = window.setTimeout(() => {
          launchClearTimeoutRef.current = null;
          setLaunchProgress((prev) => (prev?.mode === "multi" ? null : prev));
        }, 1500);
      }),
      // The launcher installs a new Roblox production build by itself (so the
      // Roblox installer never runs and closes the other clients); a big
      // download would otherwise look like a frozen launch.
      listen<{ version: string; stage: string; current: number; total: number; message?: string | null }>(
        "roblox-build-install",
        (e) => {
          const { stage, current, total, message } = e.payload || ({} as never);
          if (stage === "starting" || stage === "resolving") {
            setActionStatusMessage(tr("Downloading the new Roblox version..."), "info", 60000);
          } else if (stage === "installing" && total > 0) {
            setActionStatusMessage(
              tr("Downloading the new Roblox version... {{current}}/{{total}}", { current, total }),
              "info",
              60000
            );
          } else if (stage === "ready") {
            setActionStatusMessage(tr("New Roblox version installed"), "success", 4000);
          } else if (stage === "error") { // o motivo vai num toast
            addToast(tr("Could not install the Roblox version: {{error}}", { error: message || "" }));
          }
        }
      ),
      listen<{ pid?: number | null; message?: string | null }>("roblox-optimization-warning", (e) => {
        const text = (e.payload?.message ?? "").trim() || tr("Unknown");
        const pid = e.payload?.pid;
        addToast(
          pid
            ? tr("Optimization warning (PID {{pid}}): {{message}}", { pid, message: text })
            : tr("Optimization warning — {{message}}", { message: text })
        );
      }),
    ];
    // listen() resolves asynchronously: if cleanup already ran, unsubscribe
    // immediately instead of leaking a duplicate handler.
    let disposed = false;
    Promise.all(listeners)
      .then((fns) => (disposed ? fns.forEach((fn) => fn()) : fns.forEach((fn) => unsubs.push(fn))))
      .catch(() => {});
    return () => {
      disposed = true;
      for (const stop of unsubs) stop();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialized, needsPassword]);

  // Auto Rejoin e Modo AFK: retrato ao entrar e os eventos de cada um.
  useEffect(() => {
    if (!initialized || needsPassword) return;
    void refreshBottingStatus();
    refreshAfkStatus();
    // A lista de teclas do AFK mode é do backend: a tela oferece exatamente o
    // que ele aceita, em vez de manter uma segunda lista que sai do lugar.
    invoke<string[]>("get_afk_keys")
      .then((keys) => setAfkKeys(keys))
      .catch(() => {});
    const unsubs: Array<() => void> = [];
    const listeners: Array<Promise<() => void>> = [
      listen<BottingStatus>("botting-status", (e) => {
        setBottingStatus((prev) => newerBottingStatus(prev, e.payload));
      }),
      listen<AfkStatus>("afk-status", (e) => { // o retrato vem inteiro
        setAfkStatus(e.payload);
      }),
      // Ciclo concluído: o bipe é opcional e explica o piscar de foco que o
      // usuário acabou de ver. A chave é lida na hora porque este ouvinte é
      // montado uma vez e leria um `settings` velho do closure.
      listen<{ sent?: number }>("afk-cycle", async (e) => {
        if ((e.payload?.sent ?? 0) <= 0) return;
        try {
          const enabled = await invoke<string | null>("get_setting", {
            section: "Afk",
            key: "BeepOnCycle",
          });
          if (enabled === "true") playAfkBeep();
        } catch {
          // Sem som é perda aceitável; nada a mostrar na tela.
        }
      }),
      // Aviso de 3 s antes do ciclo: o backend só emite com
      // `Afk.BeepBeforeCycle` ligado.
      listen("afk-cycle-soon", () => {
        playAfkWarningBeep();
      }),
      listen<unknown>("afk-stopped", () => {
        setAfkStatus((prev) => (prev ? { ...prev, active: false, accounts: [] } : prev));
      }),
      // Opção gravada fora desta janela (o intervalo do Modo AFK mudado pelo
      // overlay, commands/overlay.rs): relê o INI para a página não ficar velha.
      listen("settings-changed", () => {
        void reloadSettings();
      }),
      // Chacoalhar o mouse parou o Modo AFK e/ou a gravação (commands/shake_stop.rs).
      // O backend já parou tudo; aqui só o porquê: o alerta no meio da janela
      // (EmergencyStopAlert) e a linha nas abas do Modo AFK. Sem toast: sumia
      // em um segundo, antes de dar para ler.
      listen<{ reason?: string; afk?: boolean; recordings?: boolean }>("afk-emergency-stop", (e) => {
        setAfkEmergencyStop({
          reason: e.payload?.reason ?? "shake",
          afk: e.payload?.afk === true,
          recordings: e.payload?.recordings === true,
          atMs: Date.now(),
        });
        dispatchAway({
          type: "add",
          event: {
            kind: "emergencyStop",
            userId: null,
            atMs: Date.now(),
            afk: e.payload?.afk === true,
            recordings: e.payload?.recordings === true,
          },
        });
      }),
      // Uma gravação começou a tocar: o aviso da parada anterior já não vale.
      listen<{ active?: boolean }>("recording-playback", (e) => {
        if (e.payload?.active === true) setAfkEmergencyStop(null);
      }),
      listen("generator-account-added", () => {
        void loadAccounts();
      }),
      // Criador de contas: o Roblox pediu algo que só a pessoa responde
      // (termos, idade, verificação). O painel mostra em destaque; o toast
      // avisa quem fechou o diálogo. O backend só manda quando o pedido muda.
      listen("signup-attention", () => {
        addToast(tr("Roblox needs you in the browser"), "warn");
      }),
      // F-08: conta criada que a gravação recusou. O backend já a pôs no arquivo
      // de resgate; o aviso guarda usuário e senha na tela até a pessoa fechar.
      listen<UnsavedAccount>(ACCOUNT_NOT_SAVED_EVENT, (e) => {
        if (e.payload) setUnsavedAccounts((list) => [...list, e.payload]);
      }),
      listen("botting-stopped", () => {
        setBottingStatus((prev) => (prev ? { ...prev, active: false } : STOPPED_BOTTING_STATUS));
      }),
      listen<{ userId?: number; ok?: boolean; error?: string }>("botting-account-cycle", (e) => {
        const uid = e.payload?.userId;
        if (e.payload?.ok !== false || typeof uid !== "number") return;
          const rawError = typeof e.payload?.error === "string" ? e.payload.error.trim() : "";
          dispatchAway({
            type: "add",
            event: { kind: "rejoinFailed", userId: uid, atMs: Date.now(), error: rawError || null },
          });
        // D5 (B16): o nome mascarado no lugar do número, no mesmo parâmetro.
        const who = accountLabel(accountsRef.current.find((a) => a.UserID === uid), nameMaskingRef.current, uid);
        const line = tr("Auto Rejoin failed on {{userId}}", { userId: who });
        setActionStatusMessage(rawError ? `${line}: ${rawError}` : line, "warn");
      }),
    ];
    // listen() resolves asynchronously: if cleanup already ran, unsubscribe
    // immediately instead of leaking a duplicate handler.
    let disposed = false;
    Promise.all(listeners)
      .then((fns) => (disposed ? fns.forEach((fn) => fn()) : fns.forEach((fn) => unsubs.push(fn))))
      .catch(() => {});
    return () => {
      disposed = true;
      for (const stop of unsubs) stop();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialized, needsPassword]);

  // Retratos que o backend empurra inteiros (fila, amigos, follow, reconexão,
  // clientes fechados): pergunta o estado ao entrar e segue o evento.
  useEffect(() => {
    if (!initialized || needsPassword) return;
    const unsubs: Array<() => void> = [];
    // Fila de launch: estado inicial + evento. O Painel de Sessão (Console e
    // diálogo da barra) lê daqui, então os dois mostram sempre a mesma coisa.
    let disposed = false;
    // D2 (B16): o retrato pedido ao entrar é mais velho que qualquer evento que
    // chegue antes dele — com o evento já recebido, a resposta é descartada.
    const eventSeen = { queue: false, friends: false, follow: false, reconnect: false, closed: false };
    invoke<LaunchQueuePayload>("get_launch_queue")
      .then((payload) => {
        if (!disposed && !eventSeen.queue) setLaunchQueue(payload ?? null);
      })
      .catch(() => {});
    // listen() resolve de forma assíncrona: se o cleanup já rodou, desinscreve
    // na hora em vez de deixar um handler duplicado vivo.
    listen<LaunchQueuePayload>("launch-queue", (e) => {
      eventSeen.queue = true;
      setLaunchQueue(e.payload ?? null);
    })
      .then((fn) => (disposed ? fn() : unsubs.push(fn)))
      .catch(() => {});

    // Make Friends: mesmo par (retrato inicial + evento), pelo mesmo motivo.
    // Grátis nas duas builds desde 03/12/2026 (decisão do dono).
    invoke<FriendLinkState>("get_friend_link_state")
      .then((payload) => {
        if (!disposed && !eventSeen.friends) setFriendLinkState(payload ?? null);
      })
      .catch(() => {});
    listen<FriendLinkState>("friend-link-state", (e) => {
      eventSeen.friends = true;
      setFriendLinkState(e.payload ?? null);
    })
      .then((fn) => (disposed ? fn() : unsubs.push(fn)))
      .catch(() => {});

    // Reconexão automática (commands/reconnect.rs): mesmo par. Avisa quando
    // uma conta desiste, para de vez ou volta ao jogo depois de relançada.
    // Só aceita a lista de verdade: um `[]` no lugar do objeto tem `.entries`
    // (o método do Array), e uma função no setState vira updater do React.
    const entriesOf = (payload: AutoReconnectPayload | null | undefined): AutoReconnectEntry[] =>
      Array.isArray(payload?.entries) ? payload.entries : [];
    invoke<AutoReconnectPayload>("get_auto_reconnect_status")
      .then((payload) => {
        if (disposed || eventSeen.reconnect) return;
        autoReconnectRef.current = entriesOf(payload);
        setAutoReconnect(autoReconnectRef.current);
      })
      .catch(() => {});
    listen<AutoReconnectPayload>("auto-reconnect", (e) => {
      eventSeen.reconnect = true;
      const next = entriesOf(e.payload);
      const before = new Map(autoReconnectRef.current.map((entry) => [entry.userId, entry]));
      autoReconnectRef.current = next;
      setAutoReconnect(next);
      const nameOf = (userId: number) =>
        accountLabel(accountsRef.current.find((a) => a.UserID === userId), nameMaskingRef.current, userId);
      for (const entry of next) {
        const previous = before.get(entry.userId);
        const final = entry.phase === "gaveUp" || entry.phase === "stopped";
        if (!final || previous?.phase === entry.phase) continue;
        const status = autoReconnectLabel(entry, Date.now(), tr).label;
        dispatchAway({
          type: "add",
          event: { kind: "reconnectEnded", userId: entry.userId, atMs: Date.now(), reconnect: entry },
        });
        addToast(tr("Auto-reconnect ({{name}}) — {{status}}", { name: nameOf(entry.userId), status }), "warn");
      }
      // Relançada e conferida: ficou no jogo.
      for (const userId of Array.isArray(e.payload?.reconnected) ? e.payload.reconnected : []) {
        dispatchAway({ type: "add", event: { kind: "reconnected", userId, atMs: Date.now() } });
        addToast(tr("{{name}} is back in the game", { name: nameOf(userId) }), "success");
      }
    })
      .then((fn) => (disposed ? fn() : unsubs.push(fn)))
      .catch(() => {});

    // Contas cujo cliente fechou no meio do jogo (commands/closed_clients.rs):
    // mesmo par. A lista vem inteira; nada é anotado aqui.
    const closedOf = (payload: { entries?: unknown } | null | undefined): Map<number, ClosedClient> =>
      new Map(
        (Array.isArray(payload?.entries) ? (payload.entries as ClosedClient[]) : [])
          .filter((entry) => typeof entry?.userId === "number")
          .map((entry) => [entry.userId, entry] as const)
      );
    invoke<{ entries: ClosedClient[] }>("get_closed_clients")
      .then((payload) => {
        if (!disposed && !eventSeen.closed) setClosedClients(closedOf(payload));
      })
      .catch(() => {});
    listen<{ entries: ClosedClient[] }>("closed-clients", (e) => {
      eventSeen.closed = true;
      setClosedClients(closedOf(e.payload));
    })
      .then((fn) => (disposed ? fn() : unsubs.push(fn)))
      .catch(() => {});

    return () => {
      disposed = true;
      for (const stop of unsubs) stop();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialized, needsPassword]);

  // ── Clientes abertos: na hora e a cada 2,5 s ─────────────────────────────
  useEffect(() => {
    if (!initialized || needsPassword) return;
    let cancelled = false;
    const refreshRunningInstances = async () => {
      try {
        const rows = await invoke<RunningInstanceRow[]>("get_running_instances");
        if (!cancelled) {
          const running = new Set<number>();
        const adopted = new Set<number>();
        const health = new Map<number, ClientHealth>();
        const memory = new Map<number, ClientMemory>();
        const cpu = new Map<number, ClientCpu>();
        const usage = new Map<number, ProcessUsage>();
          for (const row of Array.isArray(rows) ? rows : []) {
            const userId = row.userId ?? row.user_id;
            if (typeof userId !== "number") continue;
            running.add(userId);
            if (row.adopted) adopted.add(userId);
            if (row.health) health.set(userId, row.health);
            if (row.memory) memory.set(userId, row.memory);
            if (row.cpu) cpu.set(userId, row.cpu);
            if (row.usage) usage.set(userId, row.usage);
          }
          setLaunchedByProgram(running);
          setAdoptedClients(adopted);
          setClientHealth(health);
          setClientMemory(memory);
          // Easy setup: a média real das janelas neste PC (no máximo 1×/min).
          rememberClientMemory(memory);
          setClientCpu(cpu);
          setClientUsage(usage);
        }
      } catch {
        // Leitura que falhou: fica o que a tela já mostrava.
      }
      // Separado: um backend sem o comando não pode apagar a lista acima.
      try {
        const unidentified = await invoke<UnidentifiedClient[]>("get_unidentified_clients");
        if (!cancelled) setUnidentifiedClients(Array.isArray(unidentified) ? unidentified : []);
      } catch {
        if (!cancelled) setUnidentifiedClients([]);
      }
    };
    refreshRunningRef.current = refreshRunningInstances;
    void refreshRunningInstances();
    const timer = window.setInterval(() => void refreshRunningInstances(), 2500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      refreshRunningRef.current = async () => {};
    };
  }, [initialized, needsPassword]);

  // Refs para os laços longos lerem o estado de agora.
  const launchedRef = useRef(launchedByProgram);
  launchedRef.current = launchedByProgram;
  const presenceRef = useRef(presenceByUserId);
  presenceRef.current = presenceByUserId;
  /** Ids das contas em texto: muda só quando entra ou sai conta (D6). */
  const accountIdsKey = accounts.map((a) => a.UserID).join(",");

  // ── Presença (com `General.ShowPresence`) ────────────────────────────────
  const showPresence = settings?.General?.ShowPresence === "true";
  const presenceRateMinutes = parseInt(settings?.General?.PresenceUpdateRate ?? "", 10) || 5;
  useEffect(() => {
    if (!initialized || needsPassword) return;
    if (!showPresence) {
      setPresenceByUserId(new Map());
      return;
    }
    const ids = accountIdsKey ? accountIdsKey.split(",").map(Number) : [];
    let cancelled = false;
    const readPresence = async () => {
      try {
        const next = new Map<number, number>();
        for (let from = 0; from < ids.length; from += 100) {
          const rows = await invoke<PresenceRow[]>("get_presence", { userIds: ids.slice(from, from + 100) });
          for (const row of Array.isArray(rows) ? rows : []) {
            const userId = row.userId ?? row.user_id;
            if (typeof userId === "number") next.set(userId, row.userPresenceType ?? row.user_presence_type ?? 0);
          }
        }
        if (!cancelled) setPresenceByUserId(next);
      } catch {
        // Presença é só informativa: a falha não muda nada na tela.
      }
    };
    void readPresence();
    const timer = window.setInterval(() => void readPresence(), Math.max(30_000, presenceRateMinutes * 60_000));
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [initialized, needsPassword, showPresence, presenceRateMinutes, accountIdsKey]);

  // ── Refresh automático de cookie ─────────────────────────────────────────
  // Derruba as outras sessões da conta (CLAUDE.md): só conta parada há 20 dias,
  // sem tentativa há 7, e nunca com o cliente aberto (D4). Uma passada por vez.
  const cookieRefreshOn = settings?.General?.AutoCookieRefresh !== "false";
  const cookiePassRunningRef = useRef(false);
  useEffect(() => {
    if (!initialized || needsPassword || !cookieRefreshOn) return;
    let cancelled = false;
    const runPass = async () => {
      if (cookiePassRunningRef.current) return;
      cookiePassRunningRef.current = true;
      try {
        let first = true;
        for (const account of accountsRef.current) {
          if (cancelled) return;
          const now = Date.now();
          if (account.Fields?.NoCookieRefresh === "true") continue;
          if (launchedRef.current.has(account.UserID)) continue;
          if (presenceRef.current.get(account.UserID) === 2) continue;
        const daysSinceUse = (now - parseAccountDate(account.LastUse).getTime()) / 86400000;
          if (daysSinceUse < 20) continue;
          const daysSinceTry =
          (now - parseAccountDate(account.LastAttemptedRefresh).getTime()) / 86400000;
          if (daysSinceTry < 7) continue;
          if (!first) await new Promise((resolve) => setTimeout(resolve, 5000));
          first = false;
          if (cancelled) return;
          try {
            await refreshCookie(account.UserID);
          } catch {
            // D7: a conta que falhou fica para a próxima passada; as outras seguem.
          }
        }
      } finally {
        cookiePassRunningRef.current = false;
      }
    };
    const timer = window.setInterval(() => void runPass(), 5 * 60_000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialized, needsPassword, cookieRefreshOn, accountIdsKey]);

  // ── Watcher ──────────────────────────────────────────────────────────────
  const watcherEnabled = settings?.Watcher?.Enabled === "true";
  useEffect(() => {
    if (!initialized || needsPassword) return;
    if (!watcherEnabled) {
      void invoke("stop_watcher").catch(() => {});
      return;
    }
    void invoke("start_watcher").catch(() => {});
    // D5 (B16): os avisos dizem o nome da conta (mascarado), não o número.
    const nameOf = (userId: number) =>
      accountLabel(accountsRef.current.find((a) => a.UserID === userId), nameMaskingRef.current, userId);
    const unsubs: Array<() => void> = [];
    const listeners: Array<Promise<() => void>> = [
      listen<{ userId: number }>("roblox-process-died", (e) => {
        addToast(tr("Watcher: the client of {{userId}} closed", { userId: nameOf(e.payload.userId) }));
      }),
      listen<{ userId: number; memoryMb: number }>("roblox-low-memory", (e) => {
        addToast(
          tr("Watcher: {{userId}} is low on memory ({{memoryMb}} MB)", {
            memoryMb: e.payload.memoryMb,
            userId: nameOf(e.payload.userId),
          })
        );
      }),
      // Teto de memória (memory_ceiling.rs): continuou acima depois de liberar.
      listen<{ userId: number; memoryMb: number; limitMb: number }>("roblox-memory-limit", (e) => {
        addToast(
          tr("Closed {{name}}: memory stayed over its limit after it was freed", {
            name: accountLabel(accountsRef.current.find((a) => a.UserID === e.payload.userId), nameMaskingRef.current, e.payload.userId),
          }),
          "warn"
        );
      }),
      listen<{ userId: number; expected: string }>("roblox-title-mismatch", (e) => {
        addToast(
          tr("Watcher: the window of {{userId}} is not titled {{expected}}", {
            userId: nameOf(e.payload.userId),
            expected: e.payload.expected,
          })
        );
      }),
      listen<{ userId: number }>("roblox-beta-detected", (e) => {
        addToast(tr("Watcher: {{userId}} opened a beta build", { userId: nameOf(e.payload.userId) }));
      }),
      listen<{ userId: number; timeout: number }>("roblox-no-connection", (e) => {
        addToast(
          tr("Watcher: {{userId}} went {{timeout}}s without a connection", {
            timeout: e.payload.timeout,
            userId: nameOf(e.payload.userId),
          })
        );
      }),
      listen<{ userId: number; seconds: number }>("roblox-not-responding", (e) => {
        addToast(tr("Watcher: closed a client that stopped responding ({{userId}})", { userId: nameOf(e.payload.userId) }));
      }),
    ];
    let disposed = false;
    Promise.all(listeners)
      .then((fns) => (disposed ? fns.forEach((stop) => stop()) : unsubs.push(...fns)))
      .catch(() => {});
    return () => {
      disposed = true;
      for (const stop of unsubs) stop();
      // Desligar o Watcher não fecha cliente nenhum: só para de vigiar.
      void invoke("stop_watcher").catch(() => {});
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialized, needsPassword, watcherEnabled]);

  // Outras telas escrevem no rodapé por um evento da janela (`useSettings`).
  useEffect(() => {
    const onActionStatus = (event: Event) => {
      const detail = (event as CustomEvent<{ message?: string; tone?: ActionStatusTone; timeoutMs?: number }>).detail;
      if (!detail?.message) return;
      setActionStatusMessage(detail.message, detail.tone ?? "success", detail.timeoutMs ?? 2800);
    };
    window.addEventListener("ram-action-status", onActionStatus);
    return () => window.removeEventListener("ram-action-status", onActionStatus);
  }, [setActionStatusMessage]);

  // Valor que uma tela gravou pelo próprio `useSettings` (o backend já aceitou): a store acompanha, porque a barra lateral
  // (ponto verde do Discord alerts) e outras telas leem daqui.
  useEffect(() => {
    const onSettingsWritten = (event: Event) => {
      const writes = (event as CustomEvent<{ writes?: { section: string; key: string; value: string }[] }>).detail?.writes;
      for (const w of writes ?? []) applyLocalSetting(w.section, w.key, w.value);
    };
    window.addEventListener("ram-settings-written", onSettingsWritten);
    return () => window.removeEventListener("ram-settings-written", onSettingsWritten);
  }, [applyLocalSetting]);

  // Desmontar não deixa timer nenhum vivo.
  useEffect(
    () => () => {
      clearLaunchTimeout();
      for (const ref of [actionStatusTimerRef, walkthroughTimerRef]) {
        if (ref.current !== null) window.clearTimeout(ref.current);
        ref.current = null;
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    []
  );

  // ── Atualizador ──────────────────────────────────────────────────────────
  const runUpdateCheck = useCallback(async (
    manual?: boolean,
    channels?: { releaseChannel?: string; featureChannel?: string },
    options?: { autoInstall?: boolean; noUpdateMessage?: string; quiet?: boolean }
  ): Promise<UpdateCheckOutcome> => {
    if (!manual && settings?.General?.CheckForUpdates === "false") return "skipped";
    // Avisos só na checagem pedida e quando quem chama não mostra o resultado.
    const toastable = manual === true && options?.quiet !== true;

    // Sem Beta × Stable na tela (14/11/2026): o `UpdaterReleaseChannel` do INI
    // fica guardado, mas não prende ninguém num canal (ver UPDATER_RELEASE_CHANNEL).
    const releaseChannel = normalizeUpdaterReleaseChannel(channels?.releaseChannel ?? UPDATER_RELEASE_CHANNEL);
    // Sem escolha da pessoa, a edição instalada (relato do dono, 28/10/2026).
    const featureChannel = channels?.featureChannel
      ? normalizeUpdaterFeatureChannel(channels.featureChannel)
      : resolveUpdaterFeatureChannel(
          settings?.General?.UpdaterFeatureChannel,
          settings?.General?.UpdaterFeatureChannelChosen,
          runningFeatureChannel
        );
    try {
      const update = await invoke<{
        version: string; currentVersion: string;
        date?: string | null;
        body?: string | null;
        releaseChannel?: string | null;
        featureChannel?: string | null;
      } | null>("check_for_updates_with_channels", {
        releaseChannel,
        featureChannel,
        // Só a checagem pedida pela pessoa troca de edição na mesma versão; a
        // automática do boot nunca (ver `update_is_offered` no updater.rs).
        allowEditionSwitch: manual === true,
      });
      if (!update) {
        if (toastable) addToast(options?.noUpdateMessage ?? tr("You have the latest version"));
        return "none";
      }
      const skipped = localStorage.getItem(getUpdaterSkipVersionKey(releaseChannel, featureChannel));
      if (!manual && skipped === update.version) return "skipped";
      const toFreeEdition = installsFreeOverPro(PRO_COMPILED, runningEdition, update.featureChannel);
      setUpdateInfo({
        version: update.version,
        currentVersion: update.currentVersion,
        date: update.date ?? "",
        body: update.body ?? "",
        // Os canais da release que veio (o backend pode responder por outro).
        releaseChannel: update.releaseChannel ? normalizeUpdaterReleaseChannel(update.releaseChannel) : releaseChannel,
        featureChannel: update.featureChannel ? normalizeUpdaterFeatureChannel(update.featureChannel) : featureChannel,
        // Trocar a PRO pela grátis é sempre depois do clique.
        autoInstall: options?.autoInstall === true && !toFreeEdition,
        toFreeEdition,
      });
      setUpdateDialogOpenState(true);
      return "opened";
    } catch (e) {
      if (toastable) addToast(tr("Looking for updates failed"));
      return "failed";
    }
  }, [
    addToast,
    settings?.General?.CheckForUpdates,
    settings?.General?.UpdaterFeatureChannel,
    settings?.General?.UpdaterFeatureChannelChosen,
    runningFeatureChannel,
    runningEdition,
  ]);

  const checkForUpdates = useCallback(
    async (
      manual?: boolean,
      channels?: { releaseChannel?: string; featureChannel?: string },
      options?: { autoInstall?: boolean; noUpdateMessage?: string }
    ): Promise<boolean> => (await runUpdateCheck(manual, channels, options)) === "opened",
    [runUpdateCheck]
  );

  /** Grava a edição escolhida de propósito: as próximas atualizações seguem nela. */
  const saveEditionChoice = useCallback(async (channel: UpdaterFeatureChannel) => {
    await invoke("update_setting", { section: "General", key: "UpdaterFeatureChannel", value: channel });
    await invoke("update_setting", { section: "General", key: "UpdaterFeatureChannelChosen", value: "true" });
    setSettings((prev) => ({
      ...(prev || {}),
      General: { ...(prev?.General || {}), UpdaterFeatureChannel: channel, UpdaterFeatureChannelChosen: "true" },
    }));
  }, []);

  const switchEdition = useCallback(
    async (target: UpdaterFeatureChannel): Promise<EditionSwitchOutcome> => {
      try {
        await saveEditionChoice(target);
      } catch {
        return "failed";
      }
      const outcome = await runUpdateCheck(true, { featureChannel: target }, { autoInstall: true, quiet: true });
      return outcome === "opened" ? "started" : outcome === "none" ? "unavailable" : "failed";
    },
    [saveEditionChoice, runUpdateCheck]
  );

  const switchToCompleteEdition = useCallback(async (): Promise<boolean> => {
    // Gravada antes da checagem: a setting mora no INI da pasta de dados e
    // sobrevive à atualização, então toda checagem depois desta (inclusive a
    // automática do boot, na edição completa) continua no canal completo.
    try {
      await saveEditionChoice("nexus-ws");
    } catch (e) {
      addToast(tr("Could not switch to the complete edition: {{error}}", { error: String(e) }), "error");
      return false;
    }
    return checkForUpdates(
      true,
      { featureChannel: "nexus-ws" },
      {
        autoInstall: true,
        noUpdateMessage: tr("The complete edition is not available right now. Try again later."),
      }
    );
  }, [checkForUpdates, saveEditionChoice, addToast]);

  /**
   * Fechar o diálogo depois de "Skip This Version" tira também a faixa: a
   * versão pulada não fica lembrada no store (pedido B12 D2).
   */
  const setUpdateDialogOpen = useCallback((open: boolean) => {
    setUpdateDialogOpenState(open);
    if (!open) setUpdateInfo((info) => (info && isUpdateVersionSkipped(info) ? null : info));
  }, []);

  /**
   * Botão do Developer: abre o diálogo com uma release de exemplo, para ver
   * como ele desenha. D9 (B16): exemplo neutro, montado na hora a partir da
   * versão instalada, com cada elemento de markdown que o diálogo sabe mostrar.
   */
  const openUpdatePreviewDialog = useCallback(() => {
    void getVersion()
      .catch(() => "")
      .then((installed) => {
        const current = installed || "1.0.0";
        const parts = /^(\d+)\.(\d+)\.(\d+)(.*)$/.exec(current);
        const next = parts ? `${parts[1]}.${parts[2]}.${Number(parts[3]) + 1}${parts[4]}` : `${current}-next`;
        setUpdateInfo({
          version: next,
          currentVersion: current,
          date: new Date().toISOString(),
          releaseChannel: UPDATER_RELEASE_CHANNEL,
          featureChannel: runningFeatureChannel,
          body: [
            "## What's new",
            "",
            "> [!WARNING]",
            "> This is a sample release, shown by the Developer preview button.",
            "",
            "- **Sample item:** a short line about a change.",
            "- Fixed: another sample line, with `inline code`.",
            "",
            `**Full Changelog**: ${REPO_URL}/releases`,
          ].join("\n"),
        });
      });
    setUpdateDialogOpenState(true);
  }, [runningFeatureChannel]);

  // ── O valor do contexto, montado por parte (as mesmas do `StoreValue`) ──
  const accountListPart: AccountListPart = {
    accounts,
    groups,
    loadAccounts,
    saveAccounts,
    updateAccount,
    refreshCookie,
    sortGroupAlphabetically,
    reorderAccounts,
    openLoginBrowser,
    openAccountBrowser,
    browserDownload,
    avatarUrls,
    presenceByUserId,
    setMainAccount,
    pinnedAccounts,
    setAccountPinned,
    lockedGroups,
    setGroupLocked,
  };
  const selectionPart: SelectionPart = {
    searchQuery,
    setSearchQuery,
    selectedIds,
    setSelectedIds,
    selectedAccount,
    selectedAccounts,
    handleSelect,
    selectSingle,
    selectAll,
    deselectAll,
    toggleSelectAll,
    navigateSelection,
    orderedUserIds,
    showGroups,
    setShowGroups,
    collapsedGroups,
    toggleGroup,
    hideUsernames,
    setHideUsernames,
    hiddenNameLetters,
    showAvatarsWhenHidden,
    streamerMode,
    setStreamerMode,
  };
  const screenPart: ScreenPart = {
    sidebarOpen,
    setSidebarOpen,
    contextMenu,
    openContextMenu,
    closeContextMenu,
    actionStatus,
    error,
    setError,
    modal,
    showModal,
    closeModal,
    serverListOpen,
    setServerListOpen,
    accountUtilsOpen,
    setAccountUtilsOpen,
    accountFieldsOpen,
    setAccountFieldsOpen,
    importDialogOpen,
    setImportDialogOpen,
    generatorDialogOpen,
    setGeneratorDialogOpen,
    versionsDialogOpen,
    setVersionsDialogOpen,
    missingAssets,
    setMissingAssets,
  };
  const launchFieldsPart: LaunchFieldsPart = {
    placeId,
    setPlaceId,
    jobId,
    setJobId,
    launchData,
    setLaunchData,
    shuffleJobId,
    setShuffleJobId,
  };
  const runPart: RunPart = {
    joiningAccounts,
    launchProgress,
    launchedByProgram,
    focusRobloxClient,
    bottingStatus,
    refreshBottingStatus,
    startBottingMode,
    stopBottingMode,
    setBottingPlayerAccounts,
    bottingAccountAction,
    afkStatus,
    refreshAfkStatus,
    unsavedAccounts,
    dismissUnsavedAccounts,
  };
  const settingsPart: SettingsPart = {
    settings,
    reloadSettings,
    setDefaultVersion,
    platformCapabilities,
    theme,
    applyThemePreview,
    saveTheme,
    devMode,
    needsPassword,
    unlocking,
    encryptionSetupOpen,
    encryptionSetupMode,
    encryptionSetupError,
    applyingEncryption,
    accountsEncrypted,
    openEncryptionSetupFromSettings,
    closeEncryptionSetup,
    applyEncryptionMethod,
    firstRunWalkthroughOpen, firstRunWalkthroughMode,
    openFirstRunWalkthroughFromSettings,
    closeFirstRunWalkthrough,
    completeFirstRunWalkthrough,
    skipFirstRunWalkthrough,
    initialized,
  };
  const updaterPart: UpdaterPart = { openUpdatePreviewDialog };

  const value: StoreValue = {
    ...accountListPart,
    ...selectionPart,
    ...screenPart,
    ...launchFieldsPart,
    ...runPart,
    ...settingsPart,
    ...updaterPart,
    // O resto do corpo de `StoreValue`.
    addAccountByCookie,
    removeAccounts,
    joinServer,
    launchMultiple,
    restartRobloxClients,
    killAllRobloxProcesses,
    addBottingAccounts,
    moveToGroup,
    toasts,
    addToast,
    unlock,
    startOverForgottenPassword,
    setSettingsOpen,
    setThemeEditorOpen,
    setNexusOpen,
    setScriptsOpen,
    importDialogTab,
    setImportDialogTab,
    updateInfo,
    updateDialogOpen,
    setUpdateDialogOpen,
    checkForUpdates,
    undoRemoveAccounts,
    chooseGameOpen,
    setChooseGameOpen,
    showRobux,
    serverPreference,
    setServerPreference,
    serverRegionFilter,
    setServerRegionFilter,
    serverScanPages,
    setServerScanPages,
    moderationByUserId: shownModeration,
    checkModeration,
    standingByUserId: shownStanding,
    checkAccountStanding,
    openAccountAppeals,
    checkAccounts,
    termsByUserId,
    checkTerms,
    checkTermsBatch,
    termsChecking,
    termsDialogIds,
    setTermsDialogIds,
    acceptTerms,
    accountCheckProgress,
    accountCheckReport,
    setAccountCheckReport,
    actionReport,
    setActionReport,
    startActionReport,
    patchActionRow,
    finishActionReport,
    refreshCookies,
    recheckInvalidAccounts,
    reloginAccounts,
    reloginRunning,
    cancelRelogin,
    adoptedClients,
    unidentifiedClients,
    clientHealth,
    clientMemory,
    clientCpu,
    clientUsage,
    identifyExternalClient,
    focusClientWindow,
    presetsDialog,
    openPresetsDialog,
    closePresetsDialog,
    presetsRevision,
    launchPreset,
    closeRobloxClients,
    launchQueue,
    friendLinkState,
    followUserState,
    refreshLaunchQueue,
    cancelAccountLaunch,
    stopLaunchQueue,
    setLaunchQueuePaused,
    autoReconnect,
    stopAutoReconnect,
    retryAutoReconnect,
    closedClients,
    dismissClosedClient,
    adoptRunningIntoBotting,
    detectRunningGamePlace,
    startAfkMode,
    stopAfkMode,
    setAfkAccounts,
    refreshAfkStatus,
    afkTriggerNow,
    captureAfkPoint,
    afkStatus,
    afkEmergencyStop,
    dismissAfkEmergencyStop,
    awayEvents: awayDigest.events,
    awayUnread: awayUnreadCount(awayDigest),
    markAwaySeen,
    clearAwayEvents,
    afkKeys,
    setAfkDialogOpen,
    setAvatarsDialogOpen,
    refreshAvatarHeadshots,
    renameGroup,
    placeAccounts,
    reorderGroups,
    launchPreparing,
    setLaunchPreparing,
    launchLogs,
    clearLaunchLogs,
    groupDragState,
    setGroupDragState,
    dismissToast,
    appLocked,
    lockApp,
    unlockApp,
    vaultKeyWarning,
    activePage,
    setActivePage,
    settingsSectionRequest,
    openSettingsSection,
    updateSetting,
    applyLocalSetting,
    bulkCredentialsOpen,
    setBulkCredentialsOpen,
    afkModeDialog,
    openAfkMode,
    closeAfkMode,
    openBottingDialog,
    openGeneratorDialog,
    diagnosticsOpen,
    setDiagnosticsOpen,
    browserCheckOpen,
    setBrowserCheckOpen,
    quickLoginOpen,
    setQuickLoginOpen,
    setSessionDialogOpen,
    runningFeatureChannel,
    runningEdition,
    switchToCompleteEdition,
    switchEdition,
    openAccountRestriction,
    browserDownload,
    ensureBrowserDownload,
  };

  return <StoreContext.Provider value={value}>{children}</StoreContext.Provider>;
}

