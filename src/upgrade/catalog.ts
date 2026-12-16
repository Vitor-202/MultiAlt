/**
 * Vitrine das funções PRO: nome e descrição curta de cada uma. É **só isto**
 * que a build grátis leva de cada função paga — o selo, a tela de bloqueio e a
 * página Plans usam este catálogo. Os códigos batem com `ProFeature::code`
 * em src-tauri/src/license/mod.rs.
 *
 * Grátis desde 05/12/2026 (decisão do dono), fora do catálogo: reconectar as
 * contas que caem, teto de memória, controle de CPU, reiniciar cliente que
 * vaza memória, otimização de um clique, padrões prontos de FastFlags e
 * configurações por conta. Grátis desde 07/12/2026: o "Find my maximum", a
 * eficiência extrema, "Ignore the reserve limit" e as FastFlags de desempenho
 * do Easy setup (o antigo `easy_setup_max`).
 *
 * PRO desde 05/12/2026 (decisão do dono): o guarda-roupa com desfazer e o
 * código de roupa da aba Avatar da conta (onda 7 do lote RAM+). O filtro de
 * gênero e a troca Grade/Prateleiras do Descobrir continuam grátis.
 */
export type ProFeatureCode =
  | "live"
  | "python_scripts"
  | "account_creator"
  | "recordings"
  | "discord_webhook"
  | "groups"
  | "background_windows"
  | "js_editor"
  | "batch_actions"
  | "launch_presets"
  | "vip_link_check"
  | "session_history"
  | "backups"
  | "drop_report"
  | "overlay"
  | "hide_from_capture"
  | "custom_gradient"
  | "usage_report"
  | "launch_settle"
  | "phone_remote"
  | "advanced_client_settings"
  | "avatar_wardrobe"
  | "outfit_codes"
  | "execution_overlay"
  | "auto_clicker_pro"
  | "live_recording";

export interface ProFeatureInfo {
  code: ProFeatureCode;
  /** Texto em inglês (chave do i18n). */
  title: string;
  description: string;
}

export const PRO_FEATURES: readonly ProFeatureInfo[] = [
  { code: "live", title: "MultiAlt Live", description: "A live grid of every account's window, ready to stream." },
  { code: "python_scripts", title: "Python automations", description: "Automate your accounts and Roblox windows with Python, with an editor, inspector and dashboard." },
  { code: "account_creator", title: "Sign-up autofill", description: "The app fills in Roblox's sign-up form for you. You solve the CAPTCHA, verify the account and press Create Account." },
  { code: "recordings", title: "AFK recordings", description: "Record clicks and keys once and replay them on every account." },
  { code: "discord_webhook", title: "Discord alerts", description: "Get Discord alerts, a live status message and a daily summary." },
  { code: "groups", title: "Groups", description: "Find a Roblox group and join it with the accounts you pick, one account at a time." },
  { code: "background_windows", title: "Background windows", description: "Free memory from the Roblox windows you're not using and mute them: only the window you're playing makes sound." },
  { code: "js_editor", title: "JavaScript workspace", description: "Script folders with an Explorer, global functions every script can use, a dashboard, a terminal with filters, and a code editor with Ctrl+Space and API docs on hover." },
  { code: "batch_actions", title: "Batch actions", description: "Follow a user and change passwords or emails on many accounts at once." },
  { code: "launch_presets", title: "Launch presets", description: "Open and close a saved set of accounts and games with one click or on a schedule." },
  { code: "vip_link_check", title: "VIP link check", description: "MultiAlt checks whether the VIP server links saved in your favorites still work and flags the ones that changed, expired or whose server was turned off." },
  { code: "session_history", title: "Session history", description: "Every game session you played, with each account's join and leave times, time in game, drops, rejoins and server." },
  { code: "backups", title: "Backups", description: "Keep copies of your accounts, settings, scripts and themes, and restore any of them in one click with a safety copy made first." },
  { code: "drop_report", title: "Drop report", description: "Why your accounts dropped: the reasons ranked, when it happened, each drop with what explains it, and findings that point to the fix." },
  { code: "overlay", title: "Overlay", description: "A small always-on-top panel in a corner of the screen, opened with Ctrl+Shift+O: AFK mode, accounts in game, dropped and reconnecting, and recent drops, while you use the PC." },
  { code: "hide_from_capture", title: "Hide from recordings", description: "Keep MultiAlt's window and the overlay out of OBS, Discord and other recordings and streams, while you still see them on your screen." },
  { code: "custom_gradient", title: "Custom gradient", description: "Paint the app's background with your own gradient: pick 2 to 4 colors, the direction and the intensity, or let Surprise me find a palette that keeps every text readable." },
  { code: "usage_report", title: "Usage report", description: "See what each Roblox window really uses on this PC, by setting and by game, with a before and after when you change a setting, and let Easy setup plan with these numbers." },
  { code: "phone_remote", title: "Phone remote", description: "Control MultiAlt from your phone's browser: see your accounts, launch, close and turn AFK mode on. Each new phone needs your OK on the PC, and cookies and passwords never leave the PC." },
  { code: "advanced_client_settings", title: "Advanced Roblox settings", description: "Pin settings from Roblox's own settings file, like the chat, the camera mode or the mouse sensitivity, and MultiAlt writes them before each launch." },
  { code: "avatar_wardrobe", title: "Wardrobe", description: "Wear and take off items each account already owns, straight from its inventory, with Undo. Nothing is ever bought." },
  { code: "outfit_codes", title: "Outfit codes", description: "Copy an account's look as a short code, paste a code to see what it would wear before anything changes, and wear it, with Undo." },
  { code: "execution_overlay", title: "Run overlay", description: "While a recording or a Python automation runs, a small panel in a corner of that account's window shows the step running now, what's done and what's next." },
  { code: "auto_clicker_pro", title: "Auto clicker: positions and rotation", description: "Click several positions in turn, and move the auto clicker from account to account, a few clicks on each." },
  { code: "live_recording", title: "Record live", description: "Play the game with the account's window in front and MultiAlt writes the keys and clicks as a recording. A shortcut you pick begins and ends it." },
  { code: "launch_settle", title: "Wait for the PC to settle", description: "Before each next account, the launch queue waits until the PC's CPU and memory calm down, with a time limit, so big batches don't freeze the PC." },
];

export function proFeature(code: ProFeatureCode): ProFeatureInfo {
  return PRO_FEATURES.find((f) => f.code === code) ?? PRO_FEATURES[0];
}

const PRO_REQUIRED = "PRO_REQUIRED:";

/** O comando recusou por falta de PRO? Devolve qual função, ou `null`. */
export function proRequiredFeature(error: unknown): ProFeatureCode | null {
  const text = typeof error === "string" ? error : error instanceof Error ? error.message : "";
  if (!text.startsWith(PRO_REQUIRED)) return null;
  const code = text.slice(PRO_REQUIRED.length).trim();
  return PRO_FEATURES.some((f) => f.code === code) ? (code as ProFeatureCode) : null;
}
