/**
 * Aba Webview da Choose Game (grátis desde 03/12/2026): a parte pura — retângulo da aba em px
 * físicos, quando a janela nativa pode aparecer, o que cada aviso do site vira
 * na tela e como um launch do site vira o `launchAll` da Choose Game.
 *
 * O backend é `src-tauri/src/commands/roblox_web.rs`; o desenho e os riscos
 * estão em docs/features/roblox-webview.md.
 */
import { tr } from "../../i18n/text";

/** Retângulo da aba em px físicos, relativo à área da janela principal. */
export interface WebviewBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * `getBoundingClientRect()` está em px CSS; a janela nativa anda em px
 * físicos. O `devicePixelRatio` do WebView2 já soma a escala do monitor e o
 * zoom da interface (tamanho da UI), então basta multiplicar.
 */
export function physicalBounds(
  rect: { left: number; top: number; right: number; bottom: number },
  devicePixelRatio: number
): WebviewBounds {
  const scale = Number.isFinite(devicePixelRatio) && devicePixelRatio > 0 ? devicePixelRatio : 1;
  const x = Math.round(rect.left * scale);
  const y = Math.round(rect.top * scale);
  return {
    x,
    y,
    width: Math.max(0, Math.round(rect.right * scale) - x),
    height: Math.max(0, Math.round(rect.bottom * scale) - y),
  };
}

type Rect = { left: number; top: number; right: number; bottom: number };

/**
 * Corta o retângulo da aba pela área visível de quem a rola. Com a janela
 * baixa demais a Choose Game rola, e a janela nativa — que não é cortada pelo
 * HTML — subiria por cima das abas e da dica.
 */
export function clipRect(rect: Rect, clip: Rect | null): Rect {
  if (!clip) return rect;
  const left = Math.max(rect.left, clip.left);
  const top = Math.max(rect.top, clip.top);
  return {
    left,
    top,
    right: Math.max(left, Math.min(rect.right, clip.right)),
    bottom: Math.max(top, Math.min(rect.bottom, clip.bottom)),
  };
}

/**
 * A janela nativa fica por cima de todo o HTML do app: com um diálogo ou
 * popover aberto por cima da Choose Game (a pilha do Escape cresceu desde que
 * a aba montou), ela some até fechar. (A página Plans tira a Choose Game de
 * vista inteira, então não precisa de caso próprio.)
 */
export function shouldShowWebview(state: {
  escapeDepth: number;
  baseEscapeDepth: number;
  documentHidden: boolean;
  /** App trancado pela senha: o site logado não pode ficar por cima da tela de senha. */
  appLocked?: boolean;
  /** Entradas da própria aba na pilha do Escape (a vista ampliada põe uma). */
  ownEscapeEntries?: number;
}): boolean {
  const base = state.baseEscapeDepth + (state.ownEscapeEntries ?? 0);
  return !state.documentHidden && !state.appLocked && state.escapeDepth <= base;
}

// ── Vista ampliada e zoom (lembrados entre aberturas, no localStorage) ─────

export const EXPANDED_KEY = "multialt.webview.expanded";
export const ZOOM_KEY = "multialt.webview.zoom";
export const ZOOM_MIN = 0.5;
export const ZOOM_MAX = 2;
/** Os degraus do − e do + (os mesmos do Chrome, dentro de 50%–200%). */
export const ZOOM_STEPS: readonly number[] = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];

/** Zoom dentro de 50%–200%, com duas casas; lixo vira 100%. */
export function clampZoom(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 1;
  const clamped = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, value));
  return Math.round(clamped * 100) / 100;
}

/** O próximo degrau acima (`1`) ou abaixo (`-1`) do zoom atual. */
export function stepZoom(current: number, direction: 1 | -1): number {
  const now = clampZoom(current);
  if (direction > 0) return ZOOM_STEPS.find((step) => step > now + 0.001) ?? ZOOM_MAX;
  return [...ZOOM_STEPS].reverse().find((step) => step < now - 0.001) ?? ZOOM_MIN;
}

export function loadExpanded(): boolean {
  try {
    return window.localStorage.getItem(EXPANDED_KEY) === "1";
  } catch {
    return false;
  }
}

export function saveExpanded(expanded: boolean): void {
  try {
    if (expanded) window.localStorage.setItem(EXPANDED_KEY, "1");
    else window.localStorage.removeItem(EXPANDED_KEY);
  } catch {
    // Sem storage: vale até fechar o app.
  }
}

export function loadZoom(): number {
  try {
    const raw = window.localStorage.getItem(ZOOM_KEY);
    return raw === null || raw.trim() === "" ? 1 : clampZoom(Number(raw));
  } catch {
    return 1;
  }
}

export function saveZoom(zoom: number): void {
  try {
    const value = clampZoom(zoom);
    if (value === 1) window.localStorage.removeItem(ZOOM_KEY);
    else window.localStorage.setItem(ZOOM_KEY, String(value));
  } catch {
    // Sem storage: vale até fechar o app.
  }
}

/** Espelho de `LaunchTarget` em roblox_web.rs. */
export interface RobloxWebLaunchTarget {
  placeId: number;
  jobId: string;
  /** Código do servidor privado (access code ou link code); vazio no público. */
  privateCode: string;
  followUserId: number | null;
  launchData: string;
}

export type RobloxWebRefusal = "studio" | "noGame" | "unreadable" | "shareLink";
export type RobloxWebBlocked = "download" | "link" | "logout" | "password";

/** Espelho de `Notice` em roblox_web.rs (evento `roblox-web`). */
export type RobloxWebNotice =
  | { kind: "launch"; userId: number; target: RobloxWebLaunchTarget }
  | { kind: "refused"; userId: number; reason: RobloxWebRefusal }
  | { kind: "external"; userId: number; host: string }
  | { kind: "blocked"; userId: number; what: RobloxWebBlocked }
  | { kind: "page"; userId: number; address: string; loading: boolean }
  | { kind: "zoom"; userId: number; factor: number }
  | { kind: "ready"; userId: number; times: RobloxWebOpenTimes }
  /** O Roblox recusou (401) o cookie guardado: o site fechou e a conta ficou inválida. */
  | { kind: "sessionExpired"; userId: number };

/** Espelho de `OpenTimes` em roblox_web.rs: onde foi o tempo de abrir (ms). */
export interface RobloxWebOpenTimes {
  warm: boolean;
  keeperMs: number;
  buildMs: number;
  prepareMs: number;
  firstContentMs: number;
  /** O site já carregava escondido antes de a aba abrir. */
  preloaded?: boolean;
  /** Quanto a aba esperou, depois de aberta (0 = já estava pronto). */
  tabWaitMs?: number;
}

/** Espelho de `OpenState` em roblox_web.rs: o que o `roblox_web_open` devolve. */
export interface RobloxWebOpenState {
  ready: boolean;
  address: string;
  times: RobloxWebOpenTimes | null;
}

/** Lê a resposta do abrir sem confiar no formato (build antiga devolvia nada). */
export function readOpenState(value: unknown): RobloxWebOpenState {
  const raw = (value && typeof value === "object" ? value : {}) as Partial<RobloxWebOpenState>;
  return {
    ready: raw.ready === true,
    address: typeof raw.address === "string" ? raw.address : "",
    times: raw.times && typeof raw.times === "object" ? raw.times : null,
  };
}

/**
 * `Webview.Preload` no INI: só `true` liga (sem a chave = desligado, desde
 * 21/12/2026, para não abrir uma sessão web com o cookie a cada troca de
 * conta). Espelho de `preload_enabled`.
 */
export const PRELOAD_SECTION = "Webview";
export const PRELOAD_KEY = "Preload";
export function preloadEnabled(settings: Record<string, Record<string, string>> | null | undefined): boolean {
  return (settings?.[PRELOAD_SECTION]?.[PRELOAD_KEY] ?? "").trim().toLowerCase() === "true";
}

/** `Webview.DarkMode` (sem a chave = escuro). Espelho de `dark_mode_enabled`. */
export const DARK_MODE_KEY = "DarkMode";
export function darkModeEnabled(settings: Record<string, Record<string, string>> | null | undefined): boolean {
  return (settings?.[PRELOAD_SECTION]?.[DARK_MODE_KEY] ?? "").trim().toLowerCase() !== "false";
}

let tabMounts = 0;
/** Número de uma montagem da aba: o mover e o sair de uma montagem velha não mexem na nova. */
export function nextTabMount(): number {
  tabMounts += 1;
  return tabMounts;
}

/**
 * "Jogar" puro do site: só o place, sem servidor, código privado, pessoa a
 * seguir nem launch data. Esse abre a nossa página do jogo (item 1, dono
 * 06/12/2026), de onde a pessoa clica em Jogar; o resto entra direto.
 */
export function isPlainPlay(target: RobloxWebLaunchTarget): boolean {
  return (
    target.placeId > 0 &&
    target.jobId.trim() === "" &&
    target.privateCode.trim() === "" &&
    !(target.followUserId && target.followUserId > 0) &&
    !target.launchData
  );
}

/** O que o `launchAll` da Choose Game recebe para um launch pedido pelo site. */
export interface RobloxWebLaunchCall {
  placeId: number;
  jobId: string;
  extras: { launchData?: string; joinVip?: boolean; linkCode?: string; followUserId?: number };
}

/**
 * Mesmo formato do "Join link" da aba Follow: servidor privado vai como
 * `joinVip` + código (o backend aceita access code e link code), "seguir"
 * vai sem Job ID (quem acha o servidor é o Roblox).
 */
export function launchCall(target: RobloxWebLaunchTarget): RobloxWebLaunchCall {
  const code = target.privateCode.trim();
  const isPrivate = code !== "";
  const follow = target.followUserId && target.followUserId > 0 ? target.followUserId : undefined;
  return {
    placeId: target.placeId,
    jobId: isPrivate || follow ? "" : target.jobId.trim(),
    extras: {
      launchData: target.launchData || undefined,
      joinVip: isPrivate || undefined,
      linkCode: isPrivate ? code : undefined,
      followUserId: follow,
    },
  };
}

export type NoteTone = "danger" | "warn" | "accent";

/** A frase que um aviso do site mostra na barra da aba (`null` = nenhuma). */
export function noticeNote(notice: RobloxWebNotice): { tone: NoteTone; text: string } | null {
  switch (notice.kind) {
    case "refused":
      switch (notice.reason) {
        case "studio":
          return { tone: "warn", text: tr("MultiAlt only opens Roblox Player games. Roblox Studio links are not opened from here.") };
        case "noGame":
          return { tone: "warn", text: tr("That link opens the Roblox app without a game, so nothing was opened. Pick a game and press Play.") };
        case "shareLink":
          return { tone: "danger", text: tr("Roblox couldn't resolve this share link, so nothing was opened.") };
        default:
          return { tone: "danger", text: tr("MultiAlt couldn't read which game this link opens, so nothing was opened.") };
      }
    case "blocked":
      switch (notice.what) {
        case "download":
          return { tone: "warn", text: tr("Downloads are blocked here. MultiAlt installs and updates Roblox by itself.") };
        case "logout":
          return { tone: "warn", text: tr("Logging out here would end this account's saved session in MultiAlt, so it was blocked.") };
        case "password":
          return { tone: "warn", text: tr("Change this account's password from MultiAlt, so the new password is saved with the account.") };
        default:
          return { tone: "warn", text: tr("This kind of link can't be opened here.") };
      }
    case "external":
      return { tone: "accent", text: tr("Opened {{host}} in your browser.", { host: notice.host }) };
    default:
      return null;
  }
}
