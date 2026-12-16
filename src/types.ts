/** Teto do apelido: acima disso a UI corta ou quebra a linha, conforme `WrapLongNames`. */
export const MAX_ALIAS_LENGTH = 240; // caracteres

/**
 * Uma conta como o backend a entrega à tela (`get_accounts`). Os nomes em
 * PascalCase são os do `AccountData.json` e do IPC: renomear quebra a leitura
 * do arquivo de quem já tem contas salvas.
 *
 * **Sem credenciais** (auditoria de 19/11/2026, A-03): o cookie, a senha e o
 * histórico de senhas ficam no backend e nunca chegam aqui. A tela recebe só
 * os indicadores abaixo, e o que precisa do valor de verdade (copiar, validar
 * a sessão, trocar senha) manda o `UserID` para um comando que o usa lá.
 */
export interface Account {
  /** Id numérico da conta no Roblox: é a chave de tudo no app. */
  UserID: number;
  Username: string;
  /** Apelido dado pela pessoa (vazio = sem apelido). */
  Alias: string;
  Description: string;
  /** Nome do grupo da lista ("" e "Default" caem no grupo padrão). */
  Group: string;
  /** Há um cookie `.ROBLOSECURITY` guardado (o valor não vem para a tela). */
  HasCookie: boolean;
  /** Há uma senha guardada (o valor não vem para a tela). */
  HasPassword: boolean;
  /** Quantas senhas anteriores a conta guarda (os valores não vêm para a tela). */
  PasswordHistoryCount: number;
  /** `false` quando o Roblox derrubou a sessão. */
  Valid: boolean;
  /** Último uso e última tentativa de refresh, como o backend grava (ver `parseAccountDate`). */
  LastUse: string;
  LastAttemptedRefresh: string;
  BrowserTrackerID: string;
  /** Campos livres por conta (`Account Fields`) e preferências por conta. */
  Fields: Record<string, string>;
  /**
   * Quando o Roblox pediu a verificação "confirme que é humano" e ela ficou sem
   * resolver (RFC 3339). Ausente sem marca. Ver `human_check_mark` no backend.
   */
  HumanCheckAt?: string | null;
  /**
   * O último resultado da conferência (moderação e situação), gravado pelo backend com a hora (RFC 3339). Some numa
   * conferência nova ou num launch. Ver `utils/savedCheck.ts`.
   */
  LastCheck?: { At: string; Moderation?: ModerationStatus | null; Standing?: AccountStanding | null } | null;
}
/**
 * Moderação da conta, como o backend lê de `usermoderation/v1/not-approved`
 * (ver `commands/moderation.rs`). A última lida também fica na conta
 * (`Account.LastCheck`), só para a tela.
 */
/** `locked`: a trava "Account locked — confirm you're human" do site (não é ban). */
export type ModerationState = "clean" | "warned" | "banned" | "terminated" | "locked";

/** "Account status" do Roblox (`usermoderation/v1/account-standing`). Só em memória. */
export interface AccountStanding {
  /** Como o Roblox escreve: `all_good`, `critical`… */
  status: string;
  /** A frase do Roblox para essa situação. */
  description: string | null;
}

export interface ModerationStatus {
  state: ModerationState;
  /** Fim do ban (ISO 8601), quando o Roblox informa. */
  until: string | null;
  /** Nota do moderador. */
  note: string | null;
  /** O tipo como o Roblox escreve ("Ban 3 Days", "Warn", "Delete"…). */
  punishment: string | null;
}

/**
 * Um acordo (Termos de Uso / Política de Privacidade) que o Roblox pede para a
 * conta aceitar: o aviso "Acordos atualizados". Vem de `check_account_terms`
 * (ver `commands/agreements.rs`).
 */
export interface PendingAgreement {
  /** Vazio quando o Roblox não deu um id que reconhecemos. */
  id: string;
  title: string;
}

/** A resposta exata do Roblox a uma tentativa de aceite. */
export interface TermsAttempt {
  shape: string;
  status: number;
  body: string;
}

export interface TermsAcceptResult {
  /** Aceite confirmado: 2xx e a conferência seguinte não achou mais nada. */
  accepted: boolean;
  /** O que sobrou pendente; `null` quando a conferência depois do aceite falhou. */
  remaining: PendingAgreement[] | null;
  attempts: TermsAttempt[];
}

/** O que se sabe dos acordos de uma conta nesta sessão. Só em memória. */
export type TermsState =
  | { kind: "none" }
  | { kind: "pending"; pending: PendingAgreement[] }
  | { kind: "error"; message: string };

/** Uma conta do lote de `check_accounts_terms` (e do evento `account-terms`). */
export interface TermsCheckEntry {
  userId: number;
  status: { pending: PendingAgreement[] } | null;
  error: string | null;
}

/**
 * Tema da interface como o `RAMTheme.ini` guarda e o `get_theme` devolve: os
 * nomes em snake_case vêm do arquivo e não mudam.
 */
export interface ThemeData {
  // Cores por área da janela.
  forms_background: string;
  forms_foreground: string;
  accounts_background: string;
  accounts_foreground: string;
  label_background: string;
  label_foreground: string;
  textboxes_background: string;
  textboxes_foreground: string;
  textboxes_border: string;
  buttons_background: string;
  buttons_foreground: string;
  buttons_border: string;
  /** Cores dos interruptores; ausentes = derivadas das cores dos botões. */
  toggle_on_background?: string;
  toggle_off_background?: string;
  toggle_knob_background?: string;
  // Chaves liga/desliga.
  label_transparent: boolean;
  dark_top_bar: boolean;
  show_headers: boolean;
  light_images: boolean;
  /** Estilo dos botões, como o editor de tema grava. */
  button_style: string;
  /**
   * Cor de destaque (foco, toggles, item ativo). Vazia ou ausente = derivada da
   * cor do texto dos botões, como era antes do redesign — tema antigo não muda.
   */
  accent_color?: string;
  /** Fontes escolhidas no editor; ausentes = as fontes padrão do app. */
  font_sans?: ThemeFontSpec;
  font_mono?: ThemeFontSpec;
}

/** De onde vem uma fonte do tema. */
export type ThemeFontSource = "google" | "local" | "system";

/** Fonte do Google Fonts: quais pesos carregar. */
export interface ThemeFontGoogleSpec {
  weights: number[];
}

/** Arquivo de fonte que a pessoa importou (fica na pasta de dados). */
export interface ThemeFontLocalSpec {
  file: string;
  weight: number;
  style: "normal" | "italic";
}

/** Uma fonte do tema: a família, as alternativas e os detalhes de cada origem. */
export interface ThemeFontSpec {
  source: ThemeFontSource;
  family: string;
  fallbacks: string[];
  google?: ThemeFontGoogleSpec;
  local?: ThemeFontLocalSpec;
}

/** Uma imagem pedida à API de thumbnails do Roblox (`imageUrl` nulo enquanto não fica pronta). */
export interface ThumbnailData {
  targetId: number;
  state: string;
  imageUrl: string | null;
}

/** Um grupo da lista de contas, já com o nome de exibição e a chave de ordem. */
export interface ParsedGroup {
  /** O nome gravado nas contas (é o que se manda de volta ao backend). */
  key: string;
  displayName: string;
  sortKey: number;
  accounts: Account[];
}

/**
 * O que a plataforma atual consegue fazer (`get_platform_capabilities`, em
 * camelCase). A tela esconde ou explica o que não roda aqui.
 */
export interface PlatformCapabilities {
  os: string;
  /** Linux: o tipo de sessão gráfica (x11, wayland...). */
  sessionType: string;
  /** Linux: o runner escolhido, o detectado e o caminho dele (nulo sem runner). */
  preferredRunner: string;
  detectedRunner: string;
  runnerPath: string | null;
  supportsSingleLaunch: boolean;
  supportsMultiLaunch: boolean;
  supportsBotting: boolean;
  supportsWatcher: boolean;
  supportsWatcherMemory: boolean;
  supportsWindowControls: boolean;
  supportsClientSettings: boolean;
  supportsUpdater: boolean;
  /** Volume ao vivo por cliente: só com a feature `live-audio` no binário. */
  supportsLiveAudio: boolean;
  supportsMemoryTrim: boolean;
  /** Por que algo está desligado aqui, e avisos para mostrar (já em inglês, a tela traduz). */
  reasons: string[];
  warnings: string[];
}

/**
 * Espelho de `SafeModeReport` em `src-tauri/src/lib.rs` (`get_webview_safe_mode`).
 *
 * `active`: este boot está com a aceleração de vídeo desligada.
 * `sticky`: existe o marcador `webview.safemode` em disco, então a próxima
 * abertura também vem em safe mode — é o que decide se vale oferecer a saída.
 */
export interface WebviewSafeModeState {
  active: boolean;
  sticky: boolean;
}

/** Kind of target a pasted join link resolved to. */
export type JoinTargetKind = "invite" | "private" | "job" | "place";

/**
 * Launchable target resolved from a pasted Roblox link by the
 * `resolve_join_link` command (experience invites, VIP/private servers,
 * plain game links, `roblox://` deep links and `ro.blox.com` short links).
 */
export interface JoinTarget {
  kind: JoinTargetKind;
  placeId: number;
  /** Roblox `gameInstanceId`; empty when the link carries none. */
  jobId: string;
  accessCode: string;
  linkCode: string;
  launchData: string;
  inviterId: number | null;
  /** Non-fatal warning, e.g. "Expired" / "InviterNotInExperience". */
  note: string | null;
}

/**
 * Amigo **online** de uma conta, como o backend devolve em
 * `get_online_friends` / `get_online_friends_for_accounts`.
 *
 * `presenceType`: `0` offline, `1` online no site, `2` em jogo, `3` no Studio.
 * `gameId` é o Job ID do servidor; vem `null` quando a privacidade do amigo
 * esconde o servidor — nesse caso não há como entrar junto.
 */
export interface OnlineFriend {
  userId: number;
  name: string;
  displayName: string;
  presenceType: number;
  lastLocation: string;
  placeId: number | null;
  /** Place "raiz" da experiência; tem prioridade sobre `placeId` no launch. */
  rootPlaceId: number | null;
  gameId: string | null;
}

/**
 * Amigos online de UMA conta selecionada. `error` isola a falha daquela conta
 * para que uma conta com cookie morto não apague a lista das outras.
 */
export interface AccountFriends {
  userId: number;
  friends: OnlineFriend[];
  error: string | null;
}

/**
 * Payload do evento `friends-online-progress` (contas já consultadas).
 *
 * `entry` é a conta que acabou de voltar — a aba Friends a desenha na hora,
 * sem esperar o lote. `requestId` é o que a tela mandou no comando, para
 * descartar o que sobrou de uma rodada anterior. Os dois são opcionais porque
 * o zero inicial não traz conta.
 */
export interface FriendsOnlineProgress {
  done: number;
  total: number;
  requestId?: number | null;
  entry?: AccountFriends | null;
}

/**
 * Um numero no comeco do nome do grupo ordena o grupo e some da exibicao
 * (`1 Main` mostra `Main`) — convencao herdada do RAM antigo.
 *
 * Pega a sequencia INTEIRA de digitos, nao um pedaco dela: parando em 3, o nome
 * "2024 Alts" aparecia como "4 Alts" e o usuario via o proprio texto partido.
 */
export function parseGroupName(group: string): { sortKey: number; displayName: string } {
  const match = group.match(/^(\d+)\s*/);
  if (!match) return { sortKey: 999999, displayName: group };
  const rest = group.slice(match[0].length);
  return { sortKey: Number(match[1]), displayName: rest || group };
}
/** Grupo para onde o backend move a conta moderada (`MODERATED_GROUP` em launch_shared.rs). */
export const MODERATED_GROUP = "moderadas";

/**
 * Rótulo de um grupo na tela. Os grupos que o app cria sozinho (`Default` e o
 * das moderadas) têm o nome gravado fixo — outras partes do código e o arquivo
 * de contas dependem dele — e só a exibição é traduzida. Até 31/10/2026 o das
 * moderadas aparecia como "moderadas" em todo idioma (relato do Discord).
 */
export function groupLabel(group: string, t: (key: string) => string): string {
  const { displayName } = parseGroupName(group || "Default");
  if (displayName === "Default") return t("Default");
  if (displayName === MODERATED_GROUP) return t("Moderated");
  return displayName;
}

/**
 * Nomes de grupo distintos entre as contas, para oferecer como sugestão
 * (`<datalist>`) num campo que ainda precisa ficar editável para criar grupo
 * novo — mesma fonte que `BottomActionBar.tsx` usa em `allGroups` (antes cada
 * tela calculava a sua, e a sidebar de multi-seleção, hoje apagada, tinha a
 * terceira cópia).
 *
 * Devolve o texto **cru** de `Account.Group`, nunca o resultado de
 * `parseGroupName`: essa função só existe para decidir ordenação/rótulo de
 * exibição de um grupo já formado, e passar o `displayName` dela para uma
 * opção de sugestão foi o bug de P0 — a pessoa escolhia "Alts" na lista, mas
 * a conta continuava marcada com "10 Alts" (ou pior, ganhava um grupo novo
 * sem o prefixo). O agrupamento é por texto literal (`store.tsx`), então
 * "spare" e "Spare" aparecem como duas opções diferentes de propósito.
 */
export function collectGroupNames(accounts: Account[]): string[] {
  const set = new Set<string>();
  for (const account of accounts) set.add(account.Group || "Default");
  return [...set].sort();
}

/**
 * Ordem manual dos grupos, como fica guardada em `General.GroupOrder`.
 *
 * **JSON, não lista separada por vírgula** (que é o padrão das outras chaves de
 * lista do INI): nome de grupo é texto livre digitado pelo usuário e pode conter
 * vírgula. O INI mantém tudo depois do primeiro `=`, então o JSON passa intacto.
 *
 * Valor estragado (chave apagada, texto que não é JSON, JSON que não é lista)
 * vira "sem ordem manual" em vez de erro: a lista de contas não pode deixar de
 * abrir por causa de uma linha torta no arquivo de settings.
 */
export function parseGroupOrder(raw: string | null | undefined): string[] {
  if (!raw) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of parsed) {
    if (typeof item !== "string" || !item || seen.has(item)) continue;
    seen.add(item);
    out.push(item);
  }
  return out;
}

export function serializeGroupOrder(keys: string[]): string {
  return JSON.stringify(keys);
}

/**
 * Ordem final dos grupos: primeiro os que o usuário arrastou (na ordem que ele
 * deixou), depois os que ele nunca tocou, na ordem automática de sempre
 * (prefixo numérico, e alfabética pelo nome exibido).
 *
 * Grupo que não existe mais **sai** da ordem manual, e grupo novo entra no fim
 * — não no meio, onde ninguém o pôs.
 */
export function orderGroupKeys(keys: Iterable<string>, manualOrder: string[]): string[] {
  const existing = new Set(keys);
  const manual = manualOrder.filter((key) => existing.has(key));
  const placed = new Set(manual);
  const rest = [...existing]
    .filter((key) => !placed.has(key))
    .map((key) => ({ key, ...parseGroupName(key) }))
    .sort((a, b) => a.sortKey - b.sortKey || a.displayName.localeCompare(b.displayName))
    .map((entry) => entry.key);
  return [...manual, ...rest];
}

/**
 * Data de uma conta (`LastUse`, `LastAttemptedRefresh`). O backend grava em UTC
 * **sem** fuso (`csharp_datetime`, herdado do RAM: "2026-10-26T07:40:00.123");
 * o `new Date` leria isso como hora local, e no Brasil (UTC-3) a conta jogada
 * há menos de 3 h ficava no futuro — "just now" (26/10/2026). Sem fuso, vale
 * UTC; com "Z" ou "±hh:mm", vale o que está escrito. Frações com mais de 3
 * casas (o C# grava 7) são cortadas.
 */
export function parseAccountDate(value: string): Date {
  const text = value.trim().replace(/(\.\d{3})\d+/, "$1");
  const hasZone = /(?:[zZ]|[+-]\d{2}:?\d{2})$/.test(text);
  return new Date(hasZone || !text.includes("T") ? text : `${text}Z`);
}

/**
 * Há quanto tempo foi a data, no formato curto da lista ("5m", "3h", "2d",
 * "6mo", "1y"). Vazio = "never"; data no futuro (relógio adiantado) = "just now".
 */
export function timeAgo(dateStr: string): string {
  if (!dateStr) return "never";
  const date = parseAccountDate(dateStr);
  const elapsedMs = Date.now() - date.getTime();
  if (elapsedMs < 0) return "just now";
  const minutes = Math.floor(elapsedMs / 60_000);
  const hours = Math.floor(minutes / 60);
  const days = Math.floor(hours / 24);
  const steps: Array<[boolean, () => string]> = [
    [days > 365, () => `${Math.floor(days / 365)}y`],
    [days > 30, () => `${Math.floor(days / 30)}mo`],
    [days > 0, () => `${days}d`],
    [hours > 0, () => `${hours}h`],
    [minutes > 0, () => `${minutes}m`],
  ];
  const hit = steps.find(([matches]) => matches);
  return hit ? hit[1]() : "now";
}

/** A partir de quantos dias sem uso a conta ganha a bolinha de envelhecimento. */
export const AGED_AFTER_DAYS = 20;
/** Em quantos dias a rampa de cor chega no extremo (20 → 30 dias). */
const AGED_RAMP_DAYS = 10;
/** Âmbar do começo da rampa (20 dias). */
const AGED_FROM: [number, number, number] = [255, 204, 77];
/** Laranja do fim da rampa (30 dias ou mais). */
const AGED_TO: [number, number, number] = [249, 115, 22];
/** Extremos da rampa em CSS, para a legenda desenhar o degradê de verdade. */
export const AGED_COLOR_FROM = `rgb(${AGED_FROM.join(",")})`;
export const AGED_COLOR_TO = `rgb(${AGED_TO.join(",")})`;

/**
 * Cor da bolinha de "parada há muito tempo", ou `null` quando não há nada a dizer.
 *
 * A rampa termina em **laranja**, nunca em vermelho: vermelho é a bolinha de
 * sessão inválida, que é outro problema. Antes as duas ficavam visualmente
 * iguais e conta velha parecia conta quebrada.
 *
 * Conta sem `LastUse` não tem idade conhecida — fica sem bolinha, em vez de
 * nascer vermelha assim que é importada.
 */
export function getFreshnessColor(lastUse: string): string | null {
  if (!lastUse) return null;
  const days = (Date.now() - parseAccountDate(lastUse).getTime()) / 86400000;
  if (days < AGED_AFTER_DAYS) return null;
  const t = Math.min((days - AGED_AFTER_DAYS) / AGED_RAMP_DAYS, 1);
  const [r, g, b] = AGED_FROM.map((from, i) => Math.round(from + (AGED_TO[i] - from) * t));
  return `rgb(${r},${g},${b})`;
}


/**
 * Um arquivo de backup gravado na pasta de backups.
 * Espelha `BackupEntry` em `src-tauri/src/commands/backups.rs` (serde camelCase).
 */
export interface BackupEntry {
  id: string;
  fileName: string;
  /** ISO-8601 de quando o backup foi criado. */
  createdAt: string;
  /** Rótulo do usuário; `null` quando o backup foi criado sem nome. */
  label: string | null;
  sizeBytes: number;
  /** Nomes dos arquivos de dados guardados dentro do backup. */
  files: string[];
  /** `false` quando o arquivo está corrompido/incompleto — não pode ser restaurado. */
  valid: boolean;
  /** `true` para backups criados pelo próprio app (segurança / retenção). */
  automatic?: boolean;
  /** A versão do app que fez o backup ("v2.4.0"), quando o backup diz. */
  appVersion?: string | null;
}

/** Resultado de `restore_backup`. */
export interface RestoreReport {
  backupId: string;
  /** Backup automático dos dados substituídos; `null` se não deu para criar. */
  safetyBackupId: string | null;
  /** Arquivos efetivamente gravados de volta. */
  restored: string[];
  /** Arquivos do zip que foram ignorados (caminho inesperado, falha de escrita). */
  skipped: string[];
  accountsReloaded: boolean;
  requiresRestart: boolean;
  /** Por que o reinício é necessário (um motivo por arquivo). */
  restartReasons: string[];
  /** O que a restauração fez com as contas (`null`: as contas não voltaram). */
  accounts?: AccountRestoreSummary | null;
  /** As contas do backup não abriram com a senha/chave de agora: não voltaram. */
  accountsHeldBack?: boolean;
}

/**
 * Restaurar backup nunca troca a senha guardada de agora pela do backup (e2e
 * da PRO, 21/11/2026): a de agora fica, a do backup vai para o histórico, e a
 * conta que só existe agora fica.
 */
export interface AccountRestoreSummary {
  /** Contas cuja senha guardada de agora difere da do backup. */
  passwordsKept: number;
  /** Contas de agora que não estão no backup (ficam). */
  accountsKept: number;
  /** Contas que só existem no backup (voltam). */
  accountsBack: number;
}

/** Resultado de `preview_backup_restore`: a conta da confirmação, antes de restaurar. */
export interface AccountRestorePreview {
  accounts: AccountRestoreSummary | null;
  accountsHeldBack: boolean;
}

/**
 * Como cada backup saiu no `.txt` das contas dos backups
 * (`export_backup_accounts_txt`, grátis).
 */
export type BackupTxtStatus = "exported" | "noAccounts" | "locked" | "damaged";

export interface BackupTxtEntry {
  fileName: string;
  label: string | null;
  createdAt: string;
  status: BackupTxtStatus;
  /** Linhas de conta que o backup deu. */
  accounts: number;
}

/** Resposta do `export_backup_accounts_txt`: `path` nulo = nenhuma conta, nada gravado. */
export interface BackupAccountsExport {
  path: string | null;
  accounts: number;
  backups: BackupTxtEntry[];
}

/** Onde os backups moram e quanto ocupam (`backups_info`). */
export interface BackupsInfo {
  dir: string;
  /** `true` quando os dados ainda vivem ao lado do executável. */
  portable: boolean;
  totalBytes: number;
  count: number;
}

/**
 * Fila de launch (Painel de Sessão).
 *
 * O backend mantém uma entrada por conta do lote atual e emite o evento
 * `launch-queue` com o payload completo a cada mudança de estado.
 */
export type LaunchQueueState = "queued" | "launching" | "done" | "failed" | "cancelled";

export interface LaunchQueueEntry {
  userId: number;
  state: LaunchQueueState;
  /**
   * Mensagem de erro quando `state === "failed"`. Em `queued` pode trazer a nota
   * do 429 do Roblox (a conta espera a vez de novo, commands/launch_rate_limit.rs);
   * `null` nos demais estados.
   */
  error: string | null;
  updatedAtMs: number;
  /**
   * O jogo **desta** conta. A fila pode misturar jogos: um launch disparado com
   * outro rodando entra no fim da mesma fila, com o alvo dele.
   */
  placeId?: number;
  jobId?: string;
}

/**
 * Retorno de `launch_roblox` e `launch_multiple`. `appended` = havia uma fila
 * rodando e as contas entraram no fim dela (o comando volta na hora); `added`
 * não conta as que já esperavam a vez.
 */
export interface LaunchOutcome {
  appended: boolean;
  added: number;
}

/**
 * Cliente do Roblox aberto fora do app (pelo site) que o backend não conseguiu
 * reconhecer pelo log do Roblox (`get_unidentified_clients`). Os reconhecidos
 * já entram direto em `launchedByProgram`. Ver docs/features/external-clients.md.
 *
 * - `noLog`: nenhum log casou com o processo;
 * - `waitingForGame`: log achado, mas o cliente ainda não entrou num jogo;
 * - `unknownAccount`: a conta do log (`userId`) não está entre as salvas;
 * - `accountBusy`: a conta do log já tem outro cliente aberto pelo app.
 */
export type UnidentifiedReason = "noLog" | "waitingForGame" | "unknownAccount" | "accountBusy";

export interface UnidentifiedClient {
  pid: number;
  reason: UnidentifiedReason;
  userId: number | null;
  placeId: number | null;
  jobId: string | null;
  startedAtMs: number | null;
}

/**
 * Queda de um cliente, lida do log do Roblox pelo backend
 * (`commands/client_health.rs`). `crashed`: o processo terminou dentro de um
 * jogo sem a conta sair e sem o app fechá-lo.
 */
export type ClientDropKind = "disconnected" | "kicked" | "serverShutdown" | "crashed";
export type ClientDropReason = "connectionLost" | "joinedElsewhere" | "idle" | "noAccess" | "other";

export interface ClientDrop {
  kind: ClientDropKind;
  reason: ClientDropReason | null;
  code: number | null;
  /** Mensagem do kick, quando o jogo mandou uma. */
  message: string | null;
  sinceMs: number;
}

/**
 * Para onde "Entrar novamente" manda a conta (`RejoinTargetView`,
 * commands/closed_clients.rs): o mesmo destino da reconexão automática.
 */
export interface RejoinTarget {
  placeId: number;
  /** Job ID do servidor público, ou o `vip:<código>`/link que o launch pediu. */
  jobId: string;
  launchData: string;
  joinVip: boolean;
  linkCode: string;
}

/**
 * Conta cujo cliente (aberto pelo app) fechou no meio do jogo e não está sendo
 * reconectado (`get_closed_clients` / evento `closed-clients`). Só memória:
 * some quando a conta abre de novo, ao dispensar ou ao reabrir o app.
 */
export interface ClosedClient {
  userId: number;
  closedAtMs: number;
  /** O motivo; `crashed` = fechou sem sair do jogo. */
  drop: ClientDrop;
  /** O jogo em que estava. */
  placeId: number | null;
  /** `null`: nem o log nem o launch dizem para onde voltar. */
  rejoin: RejoinTarget | null;
}

/** Saúde de um cliente rastreado (vem junto de `get_running_instances`). */
/**
 * O jogo em que a conta está agora e desde quando (`get_current_sessions`,
 * commands/session_history.rs): a sessão aberta do histórico.
 */
export interface CurrentSession {
  userId: number;
  placeId: number;
  jobId: string | null;
  /** Início da sessão (entrou no jogo, ou teleportou). */
  sinceMs: number;
  /** Servidor privado/VIP; `null` = não se sabe (aberta pelo site, teleporte). */
  privateServer: boolean | null;
}

/**
 * O último jogo em que a conta entrou (`get_last_places`, histórico de
 * sessões): é para onde o Play da lista de contas manda uma conta parada.
 */
export interface LastPlace {
  userId: number;
  placeId: number;
  /** Quando entrou (ms). */
  at: number;
}

/** Memória e limite de um cliente que o app abriu (`ClientMemoryView`, memory_ceiling.rs). */
export interface ClientMemory {
  /**
   * Memória privada agora, em MB — o número da coluna "Memória" do Gerenciador
   * de Tarefas (`get_process_memory_mb`); `null` se não deu para ler. Relida a
   * cada 2 s no backend e a cada 2,5 s pela store.
   */
  memoryMb: number | null;
  /** O limite que vale agora; `null` = sem limite. */
  limitMb: number | null;
  /** Acima do limite nesta passada. */
  over: boolean;
  /**
   * Quando o app pediu ao Windows para liberar pela última vez (neste cliente).
   * Fica depois de a memória cair: abaixo do limite, a tela explica que ela
   * fica mais baixa até o jogo precisar de novo.
   */
  trimmedAtMs: number | null;
}

/**
 * Controle de CPU de um cliente que o app abriu (`ClientCpuView`,
 * cpu_control.rs, PRO). A escolha a tela lê dos campos da conta; isto diz se o
 * Windows já aplicou.
 */
export interface ClientCpu {
  /** A escolha de agora está aplicada. */
  applied: boolean;
  /** Ainda não (cliente recém-aberto, na carência). */
  pending: boolean;
  /** O Windows recusou (o Console diz o motivo). */
  failed: boolean;
  /** Modo de eficiência (EcoQoS) do controle ligado agora. Ausente em build antiga. */
  eco?: boolean;
  /** Núcleos em que o controle o pôs (`efficiency`/`performance`); `null` = todos. */
  cores?: string | null;
  /** "Só no fundo": é o cliente em uso, e roda sem os limites. */
  lifted?: boolean;
}

/**
 * Uso de um cliente aberto (`ProcessUsage`, commands/process_usage.rs): vem no
 * campo `usage` de cada linha do `get_running_instances`. Só leitura.
 */
export interface ProcessUsage {
  /** CPU do processo em % do PC inteiro (0–100); `null` na primeira leitura. */
  cpuPercent: number | null;
  /** Memória em MB, a coluna "Memória" do Gerenciador de Tarefas. */
  ramMb: number;
  /** Segundos desde que o processo abriu. */
  uptimeSecs: number;
}

/** CPU e RAM do PC inteiro (`get_system_usage`; `null` fora do Windows). */
export interface SystemUsage {
  /** CPU do PC em % (0–100); `null` na primeira leitura. */
  cpuPercent: number | null;
  /** RAM física em uso, em MB. */
  ramUsedMb: number | null;
  /** RAM física total, em MB. */
  ramTotalMb: number | null;
}

export interface ClientHealth {
  pid: number;
  /** O log foi achado: a queda vem dele, e não do título da janela. */
  logFound: boolean;
  drop: ClientDrop | null;
  /** A janela está "Não respondendo" há 30 s (só clientes abertos pelo app). */
  notResponding?: boolean;
  /** O log diz que a conta está num jogo agora (entrou, sem queda nem saída). */
  inGame?: boolean;
  /**
   * O cliente que o app abriu entrou no jogo como **outra** conta do Roblox (o
   * `userid` do log). O cliente continua aberto; `null`/ausente = a conta certa
   * ou o log ainda não disse.
   */
  wrongAccountUserId?: number | null;
  /**
   * O servidor em que está, pelo log: região (já formatada por
   * `General.ServerRegionFormat`, `null` enquanto não se sabe) e quando o
   * servidor subiu (`Server Prefix`). Ausente/`null` = o log não disse.
   */
  server?: ClientServer | null;
  /**
   * A tela "confirme que é humano" do Roblox está na janela, esperando a
   * pessoa (lido do log do cliente: `challengeDisplayed` até `challengeCompleted`
   * ou a entrada no jogo).
   */
  challenge?: boolean;
}

/** O servidor de um cliente (`ClientServerView`, commands/client_health.rs). */
export interface ClientServer {
  region: string | null;
  startedAtMs: number | null;
}

/**
 * Reconexão automática de uma conta que caiu (`commands/reconnect.rs`).
 * `waiting`: espera a próxima tentativa; `waitingForInternet`: sem internet,
 * sem gastar tentativa; `launching`: tentativa em andamento; `checking`:
 * relançou e confere se fica 2 min no jogo; `gaveUp`/`stopped`: parou.
 */
export type AutoReconnectPhase =
  | "waiting"
  | "waitingForInternet"
  | "waitingForMemory"
  | "waitingForLaunchQueue"
  | "launching"
  | "checking"
  | "gaveUp"
  | "stopped";
export type AutoReconnectStopReason =
  | "joinedElsewhere"
  | "closedByUser"
  | "banned"
  | "locked"
  | "sessionExpired"
  | "noDestination"
  | "openedOutsideApp"
  | "noAccess";

export interface AutoReconnectEntry {
  userId: number;
  phase: AutoReconnectPhase;
  /** A tentativa (1, 2, ...): sem teto desde 14/11/2026 (ideia 55). */
  attempt: number;
  /** Quando sai a próxima (em espera): a tela mostra a contagem ou o horário. */
  nextAttemptAtMs: number | null;
  reason: AutoReconnectStopReason | null;
  /** O erro da última tentativa, quando houve. */
  error: string | null;
  /** A queda que começou a reconexão. */
  drop: ClientDrop;
}

export interface AutoReconnectPayload {
  entries: AutoReconnectEntry[];
  /** Contas que acabaram de ficar 2 min no jogo depois de relançadas. */
  reconnected?: number[];
}

export interface LaunchQueuePayload {
  entries: LaunchQueueEntry[];
  /** `true` enquanto a fila está processando contas. */
  active: boolean;
  /** A pessoa pausou a fila (ideia 52): a próxima conta espera retomar. */
  paused?: boolean;
  placeId: number;
  jobId: string;
}

/**
 * Vinculação de amizades em andamento (Make Friends), no Painel de Sessão.
 *
 * Mesmo desenho da fila de launch: o backend guarda o estado e emite
 * `friend-link-state` com o retrato **completo** a cada mudança; a tela só
 * substitui. Antes o progresso era `{phase, done, total}` guardado em `useState`
 * de dois componentes — a tela que remontava no meio perdia tudo, e na fase de
 * envio o `done` contava **pares**, não contas.
 */
export type FriendLinkAccountState = "pending" | "processing" | "done" | "failed";

export interface FriendLinkAccountEntry {
  userId: number;
  state: FriendLinkAccountState;
  /** Mensagem quando `state === "failed"`. */
  error: string | null;
}

export interface FriendLinkState {
  /** `true` enquanto a operação roda. */
  active: boolean;
  phase: "idle" | "checking" | "linking" | "verifying" | "done";
  /** Contas que já terminaram (concluídas ou com erro). */
  processed: number;
  total: number;
  accounts: FriendLinkAccountEntry[];
  mode: string;
  /** Conta principal no modo `star`. */
  mainUserId: number | null;
}

/**
 * Lote "Follow a user" (Actions): várias contas seguem um mesmo usuário, que
 * não precisa estar no app. Mesmo desenho do Make Friends: o backend emite
 * `follow-user-state` com o retrato completo a cada mudança.
 */
/** `browser`: a janela do navegador da conta apareceu e espera a pessoa. */
export type FollowUserAccountState = "pending" | "processing" | "browser" | "followed" | "already" | "failed";

export interface FollowUserAccountEntry {
  userId: number;
  state: FollowUserAccountState;
  error: string | null;
}

export interface FollowUserState {
  active: boolean;
  processed: number;
  total: number;
  accounts: FollowUserAccountEntry[];
  targetUserId: number | null;
  targetName: string | null;
}

// ── Escolha de servidor ──────────────────────────────────────────────────────

/**
 * Preferência de servidor do lote.
 *
 * `bestfit` é o padrão: o servidor **mais cheio que ainda caiba o lote com uma
 * vaga de folga** — joga junto de outras pessoas sem arriscar deixar conta de
 * fora. `none` é o comportamento antigo (Job ID vazio, o Roblox escolhe).
 *
 * Todas menos `none` resolvem UM servidor para o lote inteiro antes de lançar,
 * para as contas caírem juntas — ver `pick_server` no backend.
 *
 * `lowestping` e `pingemptiest` usam o ping que a lista de servidores traz;
 * sem ping nenhum, o backend escolhe como o `bestfit` (nunca falha).
 */
export type ServerPreference = "bestfit" | "random" | "emptiest" | "fullest" | "lowestping" | "pingemptiest" | "none";

/** Geolocalização do IP da máquina que hospeda o servidor. */
export interface IpRegion {
  ip: string;
  city: string;
  /** Estado/província, quando o serviço informa. */
  region: string;
  country: string;
  countryCode: string;
}

/** Região de um servidor (`get_server_regions`). */
export interface ServerRegion {
  jobId: string;
  region: IpRegion | null;
  /** Texto já formatado por `General.ServerRegionFormat`. */
  label: string;
  error: string | null;
  /**
   * O Roblox recusou o join por falta de permissão (o erro 524) para a conta
   * que fez a consulta. Vem da mesma chamada da região.
   */
  denied?: boolean;
}

/** Resposta de `check_place_access`: uma conta pode entrar naquele servidor? */
export interface AccountAccess {
  userId: number;
  /** Recusada por falta de permissão (o erro 524). */
  denied: boolean;
  /** Outro motivo de não dar para saber (servidor cheio, rede, cookie). */
  error: string | null;
}

/** Um servidor privado que a conta pode acessar (`get_private_servers`). */
export interface PrivateServer {
  /** Job ID — nulo quando não há ninguém dentro. */
  id: string | null;
  name: string | null;
  vipServerId: number | null;
  /** O que o launch usa (`vip:<accessCode>`). */
  accessCode: string | null;
  maxPlayers: number;
  playing: number;
  owner: { id: number; name?: string | null; displayName?: string | null } | null;
}

/** Uma página de `get_private_servers`. */
export interface PrivateServersPage {
  data: PrivateServer[];
  nextPageCursor: string | null;
}

/** Progresso do evento `server-region-progress`. */
export interface ServerRegionProgress {
  done: number;
  total: number;
}

/** Resultado de `pick_server`. */
export interface PickedServer {
  jobId: string;
  playing: number;
  maxPlayers: number;
  region: ServerRegion | null;
  /** `true` quando não havia servidor na região pedida e a escolha caiu no
   * melhor disponível — a UI pergunta antes de entrar. */
  regionFallback: boolean;
}

// ── Criação de contas no navegador ───────────────────────────────────────────

/**
 * Conta que nasceu no Roblox (criador de contas ou gerador) e não pôde ser
 * gravada na lista (`UnsavedAccount` em data/accounts/rescue.rs, evento
 * `account-not-saved`). O backend já a gravou no arquivo de resgate antes de
 * avisar; a tela mostra usuário e senha até a pessoa fechar o aviso.
 */
export interface UnsavedAccount {
  username: string;
  password: string;
  userId: number | null;
  /** Por que a gravação falhou. */
  reason: string;
  /** Onde o resgate foi gravado; `null` quando nem ele pôde ser gravado. */
  rescueFile: string | null;
  rescueError: string | null;
  /**
   * Conta possível: o cadastro terminou antes de o app ver o cookie (navegador
   * fechado, "Parar", tempo esgotado). A conta pode existir no Roblox; o
   * resgate leva só usuário e senha.
   */
  possible?: boolean;
}

/**
 * Se as contas novas podem ser gravadas agora e se ficou um arquivo de resgate
 * de antes (`NewAccountsSaveState` em data/accounts/rescue.rs, comando
 * `get_new_accounts_save_state`). Só o caminho do arquivo, nunca o conteúdo.
 */
export interface NewAccountsSaveState {
  canSave: boolean;
  /** Por que não (em inglês, do backend). */
  reason: string | null;
  rescueFile: string | null;
}

/** Evento do backend com a conta criada e não guardada. */
export const ACCOUNT_NOT_SAVED_EVENT = "account-not-saved";

/** Identidade gerada para um cadastro (`SignupIdentity` no backend). */
export interface SignupIdentity {
  username: string;
  password: string;
  /** Dia com dois dígitos, como o `<select>` do Roblox espera. */
  day: string;
  /** Mês em três letras em inglês — é o `value` do `<select>`, não o rótulo. */
  month: string;
  year: string;
  gender: string;
}

/** Estado da sessão de cadastro (evento `signup-progress`). */
export interface SignupStatus {
  active: boolean;
  /** Conta atual (1-based) e total pedido. */
  current: number;
  total: number;
  created: number;
  /** `idle` | `opening` | `filling` | `waiting-user` | `saving` | `stopping` | `done` | `error` */
  phase: string;
  identity: SignupIdentity | null;
  /** O último erro em inglês (para quem não traduz). */
  lastError: string | null;
  /**
   * A mesma frase como chave do catálogo + valores (como as linhas do
   * Console): a tela traduz. Ausente/`null` = texto de fora, mostrado cru.
   */
  lastErrorKey?: string | null;
  lastErrorParams?: Record<string, unknown> | null;
  createdUsernames: string[];
  /**
   * Um aviso do Roblox no navegador que só a pessoa pode responder (termos,
   * idade/consentimento, verificação, CAPTCHA, cookies, outro). O app nunca o
   * aceita; mostra em destaque e traz a janela para a frente.
   */
  attention?: SignupPrompt | null;
  /** O último aviso bobo (só um X ou "Agora não") que o app fechou. */
  lastDismissed?: string | null;
}

/** `kind`: `terms` | `age-consent` | `verification` | `captcha` | `cookies` | `other`. */
export interface SignupPrompt {
  kind: string;
  /** O texto do aviso, como o Roblox mostrou. */
  text: string;
}

/**
 * Estado do "lembrar de mim" da tela de senha (`remembered_unlock_state`).
 *
 * A senha fica cifrada pelo DPAPI do usuário do Windows, com o prazo dentro do
 * blob — ver `data/accounts/remember.rs`.
 */
export interface RememberState {
  /** `false` fora do Windows: sem proteção do SO, a caixa não aparece. */
  supported: boolean;
  /** Há um lembrete guardado agora. */
  active: boolean;
  defaultHours: number;
}

/**
 * Problema com o `AccountData.key` (`vault_key_warning`).
 *
 * É a **única** rede contra o lockout de quem usa a chave do aparelho: sem o
 * arquivo de chave, um vault sem senha não abre e não existe senha para digitar.
 * Por isso vem estruturado — a frase mora no catálogo de i18n, não no backend —
 * e por isso aparece como faixa fixa, não como toast que passa.
 */
export interface VaultKeyWarning {
  /**
   * - `writeFailed`: o arquivo não pôde ser gravado. É o grave.
   * - `writeFailedTransient`: falhou agora (antivírus, indexador); a gravação
   *   seguinte tenta de novo. Tom brando de propósito: alarme falso treina o
   *   usuário a ignorar alarme.
   * - `weakWrapper`: gravou, mas sem o embrulho do DPAPI.
   */
  code:
    | "writeFailed"
    | "writeFailedTransient"
    | "weakWrapper"
    /**
     * A migração para o formato cifrado falhou e o `AccountData.json` **continua
     * em texto puro**, com o cookie de todas as contas legível. Era o pior
     * fail-open da tarefa: o app subia normal e a tela dizia "Device Key".
     */
    | "migrationFailed"
    /** Gravou, mas sem confirmação do `fsync`. */
    | "syncUnconfirmed";
  path: string;
  /** Detalhe do SO, para reportar. Nunca contém segredo. */
  detail?: string;
}

/**
 * Evento com cada mudança do aviso acima: o aviso novo, ou `null` quando sumiu.
 *
 * Existe porque o aviso também nasce em gravação **de fundo** (Auto Rejoin,
 * Watcher, servidor HTTP), que não passa por nenhuma leitura da UI. O backend
 * publica pelo mesmo nome (`VAULT_KEY_WARNING_EVENT` em
 * `src-tauri/src/data/accounts/commands.rs`), e um teste confere os dois lados.
 */
export const VAULT_KEY_WARNING_EVENT = "vault-key-warning-changed";

/**
 * A última gravação do `AccountData.json` falhou (RAM+ item B). A faixa vermelha
 * (`AccountSaveBanner`) fica até a próxima gravação boa; o backend tenta de novo
 * sozinho (`retry_save_if_due`) e grava o pendente ao fechar o app.
 */
export interface AccountSaveFailure {
  code: "diskFull" | "noPermission" | "fileBusy" | "verifyFailed" | "writeFailed";
  path: string;
  /** Detalhe do sistema, para reportar. Nunca contém cookie nem senha. */
  detail?: string;
}

/** Evento com cada mudança da falha acima (`null` = voltou a gravar). Mesmo nome que
 * `ACCOUNT_SAVE_FAILURE_EVENT` em `src-tauri/src/data/accounts/commands.rs`. */
export const ACCOUNT_SAVE_FAILURE_EVENT = "account-save-failure-changed";

/**
 * Uma página da varredura de servidores (evento `server-scan`).
 *
 * A lista vem **já ordenada pelo backend** e cresce a cada página: num jogo
 * grande as primeiras páginas podem não ter nenhum servidor que caiba o lote.
 */
export interface ServerScanUpdate {
  scanId: number;
  placeId: number;
  servers: {
    id: string;
    playing: number;
    maxPlayers: number;
    ping?: number | null;
  }[];
  /** Quantos servidores foram examinados até agora. */
  scanned: number;
  /** Quantos deles cabem o lote inteiro. */
  fitting: number;
  done: boolean;
  /** Parou por bater o limite de páginas, não por acabarem os servidores. */
  stoppedAtLimit: boolean;
  error: string | null;
}

/**
 * Exceções de launch de **uma conta só**, por cima do perfil global.
 *
 * Ficam em `Account.Fields` (o mesmo lugar de `RobloxVersion`), e o backend as
 * lê em `account_client_overrides` (`commands/launch_shared.rs`) no instante em
 * que aquela conta vai abrir. Campo vazio quer dizer "herda o global" — não
 * "zero": um FPS vazio não é FPS 0.
 *
 * `volume` aqui é a escala que aparece na tela, 0 a 10, igual ao controle de
 * dentro do jogo; no `Fields` ele é gravado como fração de 0 a 1, que é o que o
 * `GlobalBasicSettings_13.xml` guarda.
 */
export interface AccountLaunchOverrides {
  enabled: boolean;
  maxFps: string;
  volume: string;
  /** `""` herda, `"auto"` é a qualidade automática, `"1"`–`"10"` é nível fixo. */
  graphics: string;
  /**
   * `""` herda, `"true"` tela cheia, `"false"` em janela, `"maximized"` janela
   * maximizada (ocupa o monitor com a moldura; 14/11/2026). Na maximizada o
   * W×H guardado fica no arquivo mas não vale.
   */
  fullscreen: string;
  /** `""` herda, `"true"` minimiza ao abrir, `"false"` não minimiza. */
  startMinimized: string;
  windowWidth: string;
  windowHeight: string;
  /**
   * FastFlags desta conta: `""` segue o perfil global, `"off"` abre sem
   * nenhuma FastFlag do app, `"custom"` põe `fastFlags` por cima das globais.
   */
  fastFlagsMode: "" | "off" | "custom";
  /** Objeto JSON das FastFlags da conta, como digitado (só vale em `custom`). */
  fastFlags: string;
}

/** Chaves de `Account.Fields` usadas pelas exceções (as mesmas do Rust). */
export const ACCOUNT_OVERRIDE_FIELDS = {
  enabled: "ClientOverridesEnabled",
  maxFps: "ClientOverrideMaxFPS",
  volume: "ClientOverrideVolume",
  graphics: "ClientOverrideGraphics",
  fullscreen: "ClientOverrideFullscreen",
  startMinimized: "ClientOverrideStartMinimized",
  windowWidth: "ClientOverrideWindowWidth",
  windowHeight: "ClientOverrideWindowHeight",
  fastFlagsMode: "ClientOverrideFastFlagsMode",
  fastFlags: "ClientOverrideFastFlags",
} as const;

export const EMPTY_ACCOUNT_LAUNCH_OVERRIDES: AccountLaunchOverrides = {
  enabled: false,
  maxFps: "",
  volume: "",
  graphics: "",
  fullscreen: "",
  startMinimized: "",
  windowWidth: "",
  windowHeight: "",
  fastFlagsMode: "",
  fastFlags: "",
};

function overrideFastFlagsMode(raw: string | undefined): AccountLaunchOverrides["fastFlagsMode"] {
  const v = (raw ?? "").trim().toLowerCase();
  return v === "off" || v === "custom" ? v : "";
}

function overrideScreen(raw: string | undefined): string {
  const v = (raw ?? "").trim().toLowerCase();
  return v === "maximized" ? v : overrideBool(v);
}

function overrideBool(raw: string | undefined): string {
  const v = (raw ?? "").trim().toLowerCase();
  return v === "true" || v === "false" ? v : "";
}

/** Campo livre que marca a conta principal (só o backend o muda: `set_main_account`). */
export const MAIN_ACCOUNT_FIELD = "MainAccount";

/** Esta é a conta principal? (no máximo uma por lista) */
export function isMainAccount(account: Pick<Account, "Fields">): boolean {
  return account.Fields?.[MAIN_ACCOUNT_FIELD] === "1";
}

export function readAccountLaunchOverrides(
  fields: Record<string, string> | undefined
): AccountLaunchOverrides {
  const f = fields ?? {};
  const volumeFraction = parseFloat((f[ACCOUNT_OVERRIDE_FIELDS.volume] ?? "").trim());
  return {
    enabled: overrideBool(f[ACCOUNT_OVERRIDE_FIELDS.enabled]) === "true",
    maxFps: (f[ACCOUNT_OVERRIDE_FIELDS.maxFps] ?? "").trim(),
    // Fração → escala da tela. `1` virando `10` é o esperado: o XML guarda o
    // volume cheio como 1.0.
    volume: Number.isFinite(volumeFraction)
      ? String(Math.round(volumeFraction * 100) / 10)
      : "",
    graphics: (f[ACCOUNT_OVERRIDE_FIELDS.graphics] ?? "").trim().toLowerCase(),
    fullscreen: overrideScreen(f[ACCOUNT_OVERRIDE_FIELDS.fullscreen]),
    startMinimized: overrideBool(f[ACCOUNT_OVERRIDE_FIELDS.startMinimized]),
    windowWidth: (f[ACCOUNT_OVERRIDE_FIELDS.windowWidth] ?? "").trim(),
    windowHeight: (f[ACCOUNT_OVERRIDE_FIELDS.windowHeight] ?? "").trim(),
    fastFlagsMode: overrideFastFlagsMode(f[ACCOUNT_OVERRIDE_FIELDS.fastFlagsMode]),
    fastFlags: f[ACCOUNT_OVERRIDE_FIELDS.fastFlags] ?? "",
  };
}

/**
 * Devolve um `Fields` novo com as exceções gravadas. Campo vazio **apaga** a
 * chave em vez de gravar `""`, para o arquivo de contas não juntar entulho de
 * configuração que ninguém usa.
 */
export function writeAccountLaunchOverrides(
  fields: Record<string, string> | undefined,
  overrides: AccountLaunchOverrides
): Record<string, string> {
  const out = { ...(fields ?? {}) };

  const set = (key: string, value: string) => {
    if (value === "") delete out[key];
    else out[key] = value;
  };

  set(ACCOUNT_OVERRIDE_FIELDS.enabled, overrides.enabled ? "true" : "");
  set(ACCOUNT_OVERRIDE_FIELDS.maxFps, overrides.maxFps.trim());
  const volume = parseFloat(overrides.volume.trim());
  set(
    ACCOUNT_OVERRIDE_FIELDS.volume,
    Number.isFinite(volume) ? (Math.min(Math.max(volume, 0), 10) / 10).toFixed(3) : ""
  );
  set(ACCOUNT_OVERRIDE_FIELDS.graphics, overrides.graphics);
  set(ACCOUNT_OVERRIDE_FIELDS.fullscreen, overrides.fullscreen);
  set(ACCOUNT_OVERRIDE_FIELDS.startMinimized, overrides.startMinimized);
  set(ACCOUNT_OVERRIDE_FIELDS.windowWidth, overrides.windowWidth.trim());
  set(ACCOUNT_OVERRIDE_FIELDS.windowHeight, overrides.windowHeight.trim());
  set(ACCOUNT_OVERRIDE_FIELDS.fastFlagsMode, overrides.fastFlagsMode);
  // O JSON fica guardado mesmo de volta ao Global: trocar de modo não apaga o
  // que a pessoa escreveu (o backend só o lê em `custom`).
  set(ACCOUNT_OVERRIDE_FIELDS.fastFlags, overrides.fastFlags.trim() === "" ? "" : overrides.fastFlags);

  return out;
}

/**
 * Preset de launch: "estas contas → este jogo/servidor", com horário opcional
 * de abrir e de fechar. Espelha `data::launch_presets::LaunchPreset` (camelCase).
 * Ver docs/features/presets.md.
 */
export interface PresetSchedule {
  openEnabled: boolean;
  /** `HH:MM`, 24 h, hora local. */
  openAt: string;
  /** Dias de abrir: 0 = segunda … 6 = domingo. Fechar vale todo dia. */
  days: number[];
  closeEnabled: boolean;
  closeAt: string;
}

export interface LaunchPreset {
  /** Vazio num preset novo: o backend gera. */
  id: string;
  name: string;
  /** Contas fixas. Vazio num preset de grupo. */
  userIds: number[];
  /**
   * Grupo de contas (ideia 42): com ele, as contas saem do grupo a cada launch
   * (quem está nele agora, na ordem da lista). Ausente/nulo = contas fixas.
   */
  group?: string | null;
  placeId: number;
  /** Vazio = servidor público; Job ID; ou `vip:<código>` de um VIP dos favoritos. */
  jobId: string;
  gameName?: string | null;
  vipName?: string | null;
  arrangeGrid: boolean;
  schedule?: PresetSchedule | null;
  createdAt?: number;
}

/** `get_launch_presets`: o preset e o que a tela mostra ao lado dele. */
export interface LaunchPresetView extends LaunchPreset {
  nextOpenAt: number | null;
  nextCloseAt: number | null;
  /** Clientes que as execuções deste preset abriram e que seguem abertos. */
  openClients: number;
  /** As contas desses clientes — o "fechar" pergunta antes nomeando cada uma. */
  openUserIds: number[];
}

/**
 * Uma sessão do histórico (ideia 6): de quando a conta entrou num jogo até
 * como terminou. Espelha `data::session_history::SessionRecord`.
 */
export type SessionEnd =
  | "ongoing"
  | "left"
  | "dropped"
  | "teleported"
  | "closed"
  | "appClosed"
  | "unknown"
  | "moderated";

export interface SessionRecord {
  startedAt: number;
  endedAt: number | null;
  placeId: number | null;
  jobId: string | null;
  end: SessionEnd;
  /** Só com `end = dropped`: o que o log do Roblox disse. */
  dropKind: ClientDropKind | null;
  reason: ClientDropReason | null;
  code: number | null;
  message: string | null;
}

/**
 * Uma conta dentro de uma sessão de jogo da página Session (PRO). Espelha
 * `data::session_history::GameSessionAccount`.
 */
export interface GameSessionAccount {
  userId: number;
  joinedAt: number;
  /** `null` em jogo ou sem fim registrado. */
  leftAt: number | null;
  playMs: number;
  drops: number;
  rejoins: number;
  teleports: number;
  /** Job IDs por onde a conta passou, na ordem. */
  servers: string[];
  region: string | null;
  end: SessionEnd;
  dropKind: ClientDropKind | null;
  reason: ClientDropReason | null;
  code: number | null;
  message: string | null;
}

/**
 * Uma sessão de jogo (uma ou mais contas no mesmo jogo, sem pausa maior que
 * 5 min). Espelha `data::session_history::GameSession`; na grátis vem só o
 * resumo (`accounts` vazio, `playMs`/`drops`/`rejoins` zerados).
 */
export interface GameSession {
  id: string;
  placeId: number | null;
  startedAt: number;
  endedAt: number | null;
  ongoing: boolean;
  accountCount: number;
  durationMs: number;
  playMs: number;
  playingAccounts: number;
  drops: number;
  rejoins: number;
  end: SessionEnd;
  accounts: GameSessionAccount[];
}

/** `get_game_sessions`: PRO = todas com detalhes (`full`); grátis = só a última. */
export interface GameSessionsPage {
  sessions: GameSession[];
  /** Quantas sessões existem no arquivo (a grátis vê uma). */
  total: number;
  full: boolean;
  /** Quando o backend contou o tempo. */
  asOf: number;
}

/** Motivo de queda em linguagem simples (`data::session_history::DropCategory`). */
export type DropCategory =
  | "network"
  | "kicked"
  | "idle"
  | "elsewhere"
  | "serverShutdown"
  | "client"
  | "joinFailed"
  | "blocked"
  | "unknown";

export interface DropCount {
  id: number;
  count: number;
}

export interface DropCodeCount {
  code: number | null;
  count: number;
  /** O grupo deste código não é certo (ver `category_for_code`). */
  uncertain: boolean;
}

export interface DropCategoryRow {
  category: DropCategory;
  count: number;
  /** Destas, quantas caíram junto com outra conta (±60 s). */
  together: number;
  codes: DropCodeCount[];
  accounts: DropCount[];
  games: DropCount[];
  message: string | null;
}

export interface DropPoint {
  at: number;
  userId: number;
  category: DropCategory;
  together: boolean;
}

/**
 * Uma queda com os fatos dela (`DropRecord` do backend): a lista "Each drop"
 * da página Drops, com a autópsia do cliente que quebrou ou fechou sozinho
 * (ideias 37 e 57). Só fatos — as conclusões são do diagnóstico PRO.
 */
export interface DropDetail {
  at: number;
  userId: number;
  placeId: number | null;
  region: string | null;
  category: DropCategory;
  uncertain: boolean;
  code: number | null;
  message: string | null;
  /** `log`, `crashDialog`, `errorDialog`, `processEnded`, `closedByApp`, `connectionClosed`, `presence`. */
  detected: string | null;
  inGameMs: number;
  othersNearby: number;
  concurrent: number;
  freeMemoryMb: number | null;
  totalMemoryMb: number | null;
  lowMemory: boolean;
  dialogTitle: string | null;
  dialogText: string | null;
  lastLogError: string | null;
  ranMs: number | null;
  crashDump: boolean | null;
  afterRejoin: boolean;
  /** `reconnected`, `backByItself`, `gaveUp`, `stopped`, `rejoined`. */
  recovery: string | null;
}

export type DropFix = "memoryLimit" | "easySetup" | "reconnect";

/** Uma conclusão do diagnóstico PRO, com a evidência (a tela escreve a frase). */
export interface DropFinding {
  kind: string;
  confidence: "high" | "medium";
  count: number;
  of: number;
  userId: number | null;
  placeId: number | null;
  value: number | null;
  fixes: DropFix[];
}

export interface DropDiagnosis {
  enoughData: boolean;
  minDrops: number;
  findings: DropFinding[];
}

/** `get_drop_report`: por que as contas caíram num período (Session › Drop report). */
export interface DropReport {
  periodDays: number;
  since: number;
  asOf: number;
  total: number;
  accountsDropped: number;
  accountsPlayed: number;
  playMs: number;
  togetherMoments: number;
  togetherDrops: number;
  recovered: number;
  notRecovered: number;
  lowMemoryDrops: number;
  categories: DropCategoryRow[];
  points: DropPoint[];
  /** As últimas quedas do período (até 50), a mais nova primeiro. */
  recent: DropDetail[];
  /** Só na PRO com licença; senão `null` e `diagnosisLocked`. */
  diagnosis: DropDiagnosis | null;
  diagnosisLocked: boolean;
}

/** Evento `launch-preset`: resultado de abrir/fechar (pelo horário ou à mão). */
export interface LaunchPresetEvent {
  presetId: string;
  name: string;
  action: "open" | "close";
  scheduled: boolean;
  /** De onde veio: botão da tela, horário ou menu da bandeja. */
  source?: "button" | "schedule" | "tray";
  ok: boolean;
  count: number;
  error: string | null;
}
