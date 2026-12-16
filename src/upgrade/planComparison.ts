import { PRO_FEATURES, type ProFeatureCode } from "./catalog";

/** Nome de produto: igual em todos os idiomas. */
const AUTO_REJOIN = "Auto Rejoin";

/**
 * A comparação **Free × PRO**, em seções, como a do Nitro do Discord (pedido do
 * dono, 14/11/2026). Mostrada na página Plans do app
 * (src/components/pages/PlansPage.tsx) e, no site, pela loja do servidor de
 * licenças. Por isso este arquivo é **só dado**: sem React, sem DOM, sem i18next
 * — só importa o catálogo PRO (também puro). O Worker o importa na build.
 *
 * - Cada linha é uma coisa que a pessoa reconhece: nome curto, uma frase de
 *   apoio (no app, só ao passar o mouse ou com "Show details") e o que cada
 *   plano tem.
 * - Funções grátis também entram (✓ nas duas colunas): a comparação é honesta e
 *   mostra quanto a grátis já faz.
 * - Toda função do catálogo PRO (`PRO_FEATURES`) aparece **uma vez** — o teste
 *   `planComparison.test.ts` falha quando uma função PRO nova fica fora.
 * - Os textos ficam em inglês aqui e as traduções em `planComparisonStrings`
 *   (pt, es), não no `src/locales`: assim o site usa o mesmo texto sem depender
 *   do i18n do app. Os campos se chamam `name`/`hint`/`value` de propósito — o
 *   `scripts/i18n/extract-keys.ts` não os recolhe para o `common.json`.
 */

export type PlanLang = "en" | "pt" | "es";

/** `true` = tem; `false` = não tem; `{ value }` = tem em parte, numa palavra curta. */
export type PlanCell = boolean | { value: string };

export interface PlanRow {
  /** Identificador estável (o código PRO, quando há um). */
  id: string;
  /** Função PRO desta linha: é a que o `openUpgradeDialog(code)` acende. */
  code?: ProFeatureCode;
  /** Nome curto (inglês; tradução em `planComparisonStrings`). */
  name: string;
  /** Uma frase curta, sem parágrafo. */
  hint: string;
  free: PlanCell;
  pro: PlanCell;
}

export interface PlanSection {
  id: string;
  name: string;
  rows: readonly PlanRow[];
}

const both = { free: true, pro: true } as const;
const proOnly = { free: false, pro: true } as const;

export const PLAN_SECTIONS: readonly PlanSection[] = [
  {
    id: "play",
    name: "Play with many accounts",
    rows: [
      { id: "accounts", name: "All your accounts in one place", hint: "Add, group and sort accounts, saved encrypted on this PC.", ...both },
      { id: "multi_roblox", name: "Multi Roblox", hint: "Several Roblox clients open at the same time.", ...both },
      { id: "choose_game", name: "Choose Game and server finder", hint: "Pick a game and a server: emptiest, fullest or by region.", ...both },
      { id: "friends_vip", name: "Friends and VIP servers", hint: "Join friends in their game and keep VIP links in favorites.", ...both },
      { id: "webview", name: "Roblox website in the app", hint: "Browse roblox.com signed in as the selected account.", ...both },
      { id: "vip_link_check", code: "vip_link_check", name: "VIP link check", hint: "Flags saved VIP links that expired, changed or were turned off.", ...proOnly },
      {
        id: "launch_presets",
        code: "launch_presets",
        name: "Launch presets",
        hint: "Open a saved set of accounts and games in one click or on a schedule.",
        free: { value: "Save only" },
        pro: true,
      },
      { id: "launch_settle", code: "launch_settle", name: "Wait for the PC to settle", hint: "Waits for CPU and memory to calm down before the next account.", ...proOnly },
    ],
  },
  {
    id: "keep",
    name: "Keep accounts in game",
    rows: [
      { id: "afk_mode", name: "AFK mode", hint: "Keeps every account active with timed key presses.", ...both },
      { id: "auto_rejoin", name: "Auto Rejoin", hint: "Rejoins your alts to the game on a timer.", ...both },
      { id: "session", name: "Session page and launch log", hint: "See who is in game and what each launch did.", ...both },
      { id: "auto_reconnect", name: "Reconnect accounts that drop", hint: "Opens a dropped, kicked or crashed account again in the same game.", ...both },
      { id: "memory_growth_restart", name: "Restart clients that leak memory", hint: "Restarts a bloated client and rejoins the same server.", ...both },
      { id: "recordings", code: "recordings", name: "AFK recordings", hint: "Record clicks and keys once and replay them on every account.", ...proOnly },
      {
        id: "session_history",
        code: "session_history",
        name: "Session history",
        hint: "Every session with each account's join, leave and drop times.",
        free: { value: "Last session" },
        pro: true,
      },
      { id: "drop_report", code: "drop_report", name: "Drop report", hint: "Why accounts dropped, ranked, with what to fix.", ...proOnly },
    ],
  },
  {
    id: "performance",
    name: "Performance and optimization",
    rows: [
      // Dono, 05/12/2026: o diagnóstico e a otimização de um clique são grátis
      // (com a prévia das mudanças); 07/12/2026: o "Find my maximum" também.
      { id: "easy_setup_diagnosis", name: "Easy setup diagnosis", hint: "How many accounts this PC handles, and the plan to run them.", ...both },
      {
        id: "easy_setup",
        name: "One-click optimization",
        hint: "Easy setup applies the plan for you, shows each change first, and undoes it in one click.",
        ...both,
      },
      { id: "easy_setup_max", name: "Find my maximum", hint: "The most accounts this PC runs comfortably, plus Extreme efficiency.", ...both },
      { id: "usage_report", code: "usage_report", name: "Usage report", hint: "What each window really uses on this PC, by setting and game.", ...proOnly },
      { id: "optimization_profiles", name: "Optimization profiles", hint: "FPS limit, graphics and volume for main and alt accounts.", ...both },
      { id: "fastflag_presets", name: "Ready-made graphics profiles", hint: "Add a set of lighter graphics FastFlags in one click.", ...both },
      { id: "advanced_client_settings", code: "advanced_client_settings", name: "Advanced Roblox settings", hint: "Pin chat, camera, mouse and other Roblox settings before each launch.", ...proOnly },
      { id: "account_overrides", name: "Per-account settings", hint: "Each account gets its own FPS, volume, quality and screen mode.", ...both },
      { id: "memory_limit", name: "Memory limit", hint: "A memory ceiling for each Roblox client.", ...both },
      { id: "cpu_control", name: "CPU control", hint: "CPU priority per client, and a hard cap for AFK alts.", ...both },
      { id: "background_windows", code: "background_windows", name: "Background windows", hint: "Frees memory and mutes the windows you're not using.", ...proOnly },
      { id: "restore_roblox_settings", name: "Restore Roblox settings", hint: "Puts your own Roblox settings back once no client is open.", ...both },
      { id: "window_grid", name: "Window grid", hint: "Arrange every Roblox window across your monitors.", ...both },
      { id: "best_window_size", name: "Best window size", hint: "The largest window size that still fits every account.", ...both },
    ],
  },
  {
    id: "accounts",
    name: "Accounts and management",
    rows: [
      { id: "import", name: "Import accounts", hint: "Bring accounts in with a cookie or a username and password.", ...both },
      { id: "account_creator", code: "account_creator", name: "Sign-up autofill", hint: "The app fills in the sign-up form; you solve the CAPTCHA.", ...proOnly },
      { id: "bulk_checks_friends", name: "Bulk checks and friends", hint: "Check accounts and terms, and make friends, on many accounts at once.", ...both },
      { id: "batch_actions", code: "batch_actions", name: "Batch actions", hint: "Follow a user and change passwords or emails on many accounts at once.", ...proOnly },
      { id: "session_watch", name: "Automatic session check", hint: "Every account's login checked on its own, now and then.", ...both },
      { id: "account_status", name: "Account status", hint: "Session, bans and terms checked in one click, with a verdict.", ...both },
      { id: "groups", code: "groups", name: "Groups", hint: "Find Roblox groups and join them with many accounts.", ...proOnly },
      { id: "avatars", name: "Avatars", hint: "Build free avatars and dress many accounts at once.", ...both },
      { id: "avatar_wardrobe", code: "avatar_wardrobe", name: "Wardrobe", hint: "Wear and take off what an account owns, with Undo.", ...proOnly },
      { id: "outfit_codes", code: "outfit_codes", name: "Outfit codes", hint: "Share a look as a code, preview it and wear it.", ...proOnly },
      {
        id: "backups",
        code: "backups",
        name: "Backups",
        hint: "Copies of accounts, settings, scripts and themes, restored in one click.",
        free: { value: "Export only" },
        pro: true,
      },
    ],
  },
  {
    id: "automation",
    name: "Automation and scripts",
    rows: [
      {
        id: "js_editor",
        code: "js_editor",
        name: "JavaScript scripts",
        hint: "PRO adds the full workspace: editor, Explorer, global functions and a terminal.",
        free: { value: "Basic" },
        pro: { value: "Full workspace" },
      },
      { id: "python_scripts", code: "python_scripts", name: "Python automations", hint: "Automate your accounts and Roblox windows with Python, with an inspector and dashboard.", ...proOnly },
    ],
  },
  {
    id: "streaming",
    name: "Streaming and alerts",
    rows: [
      { id: "live", code: "live", name: "MultiAlt Live", hint: "A live grid of every account's window, ready to stream.", ...proOnly },
      { id: "phone_remote", code: "phone_remote", name: "Phone remote", hint: "See your accounts, launch, close and AFK from your phone's browser.", ...proOnly },
      { id: "overlay", code: "overlay", name: "Overlay", hint: "A small always-on-top status panel, opened with Ctrl+Shift+O.", ...proOnly },
      { id: "hide_from_capture", code: "hide_from_capture", name: "Hide from recordings", hint: "Keep MultiAlt out of OBS, Discord and other streams.", ...proOnly },
      { id: "execution_overlay", code: "execution_overlay", name: "Run overlay", hint: "The steps of a recording or Python script, on the account's window while it runs.", ...proOnly },
      { id: "auto_clicker_pro", code: "auto_clicker_pro", name: "Auto clicker rotation", hint: "Several positions in a cycle, and rotating through your accounts.", ...proOnly },
      { id: "live_recording", code: "live_recording", name: "Record live", hint: "Play once with a shortcut and get the keys and clicks as a recording.", ...proOnly },
      { id: "discord_webhook", code: "discord_webhook", name: "Discord alerts", hint: "Alerts, a live status message and a daily summary.", ...proOnly },
    ],
  },
  {
    id: "design",
    name: "Design and customization",
    rows: [
      { id: "themes", name: "Themes and fonts", hint: "Recolor the app and pick its fonts on the Theme page.", ...both },
      {
        id: "gradient_finish",
        name: "Gradient finish",
        hint: "The app's brand gradients and the soft light behind every page.",
        free: { value: "Flat" },
        pro: true,
      },
      { id: "custom_gradient", code: "custom_gradient", name: "Custom gradient", hint: "Paint the background with your own 2 to 4 colors.", ...proOnly },
    ],
  },
];

/**
 * O convite para o Discord da comunidade (pedido do dono, 14/11/2026): eventos e
 * sorteios, com keys PRO de prêmio. No app abre o convite pelo mesmo comando da
 * barra lateral (`open_discord_invite`); o site usa o endereço que já tem.
 */
export const PLAN_DISCORD_CALLOUT = {
  message: "Join our Discord for events and giveaways. You can win free PRO keys.",
  cta: "Join Discord",
} as const;

/** Quantas funções o PRO soma à grátis (o catálogo inteiro). */
export const PRO_FEATURE_COUNT = PRO_FEATURES.length;

/** A seção e a linha de uma função PRO (`null` se ela ficou fora da tabela). */
export function planRowFor(code: ProFeatureCode): { section: PlanSection; row: PlanRow } | null {
  for (const section of PLAN_SECTIONS) {
    const row = section.rows.find((r) => r.code === code);
    if (row) return { section, row };
  }
  return null;
}

/**
 * Traduções dos textos da tabela, pela frase em inglês. O inglês é a própria
 * chave. O teste confere que cada texto da tabela tem pt e es, e que nada sobra.
 */
export const planComparisonStrings: Record<Exclude<PlanLang, "en">, Readonly<Record<string, string>>> = {
  pt: {
    "Play with many accounts": "Jogar com muitas contas",
    "All your accounts in one place": "Todas as suas contas num lugar só",
    "Add, group and sort accounts, saved encrypted on this PC.": "Adicione, agrupe e organize contas, salvas com criptografia neste PC.",
    "Multi Roblox": "Multi Roblox",
    "Several Roblox clients open at the same time.": "Vários clientes do Roblox abertos ao mesmo tempo.",
    "Choose Game and server finder": "Escolher jogo e achar servidor",
    "Pick a game and a server: emptiest, fullest or by region.": "Escolha o jogo e o servidor: o mais vazio, o mais cheio ou por região.",
    "Friends and VIP servers": "Amigos e servidores VIP",
    "Join friends in their game and keep VIP links in favorites.": "Entre no jogo dos amigos e guarde links VIP nos favoritos.",
    "Roblox website in the app": "Site do Roblox dentro do app",
    "Browse roblox.com signed in as the selected account.": "Navegue no roblox.com logado na conta selecionada.",
    "VIP link check": "Conferência de links VIP",
    "Flags saved VIP links that expired, changed or were turned off.": "Marca os links VIP salvos que venceram, mudaram ou foram desligados.",
    "Launch presets": "Presets para iniciar",
    "Open a saved set of accounts and games in one click or on a schedule.": "Abra um conjunto salvo de contas e jogos com um clique ou num horário.",
    "Save only": "Só salvar",
    "Keep accounts in game": "Manter as contas no jogo",
    "AFK mode": "Modo AFK",
    "Keeps every account active with timed key presses.": "Mantém cada conta ativa com teclas apertadas de tempos em tempos.",
    "Auto Rejoin": AUTO_REJOIN,
    "Rejoins your alts to the game on a timer.": "Põe suas alts de volta no jogo de tempos em tempos.",
    "Session page and launch log": "Página Session e log de launch",
    "See who is in game and what each launch did.": "Veja quem está no jogo e o que cada launch fez.",
    "Reconnect accounts that drop": "Reconectar contas que caírem",
    "Opens a dropped, kicked or crashed account again in the same game.": "Abre de novo, no mesmo jogo, a conta que caiu, foi expulsa ou travou.",
    "Restart clients that leak memory": "Reiniciar clientes que vazam memória",
    "Restarts a bloated client and rejoins the same server.": "Reinicia o cliente inchado e volta ao mesmo servidor.",
    "Wait for the PC to settle": "Esperar o PC assentar",
    "Waits for CPU and memory to calm down before the next account.": "Espera a CPU e a memória baixarem antes da próxima conta.",
    "AFK recordings": "Gravações AFK",
    "Record clicks and keys once and replay them on every account.": "Grave cliques e teclas uma vez e repita em todas as contas.",
    "Session history": "Histórico de sessões",
    "Every session with each account's join, leave and drop times.": "Cada sessão, com a hora de entrada, saída e queda de cada conta.",
    "Last session": "Última sessão",
    "Drop report": "Relatório de quedas",
    "Why accounts dropped, ranked, with what to fix.": "Por que as contas caíram, em ordem, com o que corrigir.",
    "Performance and optimization": "Desempenho e otimização",
    "Easy setup diagnosis": "Diagnóstico do Easy setup",
    "How many accounts this PC handles, and the plan to run them.": "Quantas contas este PC aguenta, e o plano para rodá-las.",
    "One-click optimization": "Otimização em um clique",
    "Easy setup applies the plan for you, shows each change first, and undoes it in one click.": "O Easy setup aplica o plano para você, mostra cada mudança antes e desfaz em um clique.",
    "Find my maximum": "Descobrir meu máximo",
    "The most accounts this PC runs comfortably, plus Extreme efficiency.": "O máximo de contas que este PC roda com folga, e a Eficiência extrema.",
    "Usage report": "Relatório de uso",
    "What each window really uses on this PC, by setting and game.": "O que cada janela usa de verdade neste PC, por configuração e jogo.",
    "Optimization profiles": "Perfis de otimização",
    "FPS limit, graphics and volume for main and alt accounts.": "Limite de FPS, gráficos e volume para a conta principal e as alts.",
    "Ready-made graphics profiles": "Perfis de gráficos prontos",
    "Add a set of lighter graphics FastFlags in one click.": "Adicione um conjunto de FastFlags de gráficos mais leves com um clique.",
    "Advanced Roblox settings": "Configurações avançadas do Roblox",
    "Pin chat, camera, mouse and other Roblox settings before each launch.": "Fixe chat, câmera, mouse e outras configurações do Roblox antes de cada launch.",
    "Per-account settings": "Configurações por conta",
    "Each account gets its own FPS, volume, quality and screen mode.": "Cada conta com o próprio FPS, volume, qualidade e modo de tela.",
    "Memory limit": "Limite de memória",
    "A memory ceiling for each Roblox client.": "Um teto de memória para cada cliente do Roblox.",
    "CPU control": "Controle de CPU",
    "CPU priority per client, and a hard cap for AFK alts.": "Prioridade de CPU por cliente e um limite fixo para as alts AFK.",
    "Background windows": "Janelas em segundo plano",
    "Frees memory and mutes the windows you're not using.": "Libera memória e silencia as janelas que você não está usando.",
    "Restore Roblox settings": "Devolver as configurações do Roblox",
    "Puts your own Roblox settings back once no client is open.": "Devolve as suas configurações do Roblox quando nenhum cliente está aberto.",
    "Window grid": "Grade de janelas",
    "Arrange every Roblox window across your monitors.": "Arrume todas as janelas do Roblox nos seus monitores.",
    "Best window size": "Melhor tamanho de janela",
    "The largest window size that still fits every account.": "O maior tamanho de janela em que todas as contas ainda cabem.",
    "Accounts and management": "Contas e gerenciamento",
    "Import accounts": "Importar contas",
    "Bring accounts in with a cookie or a username and password.": "Traga contas com um cookie ou com usuário e senha.",
    "Sign-up autofill": "Criador de contas",
    "The app fills in the sign-up form; you solve the CAPTCHA.": "O app preenche o cadastro; você resolve o CAPTCHA.",
    "Batch actions": "Ações em lote",
    "Follow a user and change passwords or emails on many accounts at once.": "Siga um usuário e troque senhas ou e-mails de várias contas de uma vez.",
    "Bulk checks and friends": "Conferir e fazer amigos em lote",
    "Check accounts and terms, and make friends, on many accounts at once.": "Confira contas e termos e faça amizades entre várias contas de uma vez.",
    "Automatic session check": "Conferência automática das sessões",
    "Every account's login checked on its own, now and then.": "O login de cada conta conferido sozinho, de tempos em tempos.",
    "Account status": "Situação da conta",
    "Session, bans and terms checked in one click, with a verdict.": "Sessão, banimentos e termos conferidos num clique, com um veredito.",
    "Groups": "Grupos",
    "Find Roblox groups and join them with many accounts.": "Ache grupos do Roblox e entre neles com várias contas.",
    "Avatars": "Avatares",
    "Build free avatars and dress many accounts at once.": "Monte avatares grátis e vista várias contas de uma vez.",
    "Wardrobe": "Guarda-roupa",
    "Wear and take off what an account owns, with Undo.": "Vista e tire o que a conta já tem, com desfazer.",
    "Outfit codes": "Códigos de roupa",
    "Share a look as a code, preview it and wear it.": "Compartilhe um visual num código, veja antes e vista.",
    "Backups": "Backups",
    "Copies of accounts, settings, scripts and themes, restored in one click.": "Cópias de contas, configurações, scripts e temas, restauradas num clique.",
    "Export only": "Só exportar",
    "Automation and scripts": "Automação e scripts",
    "JavaScript scripts": "Scripts em JavaScript",
    "PRO adds the full workspace: editor, Explorer, global functions and a terminal.": "O PRO soma o espaço de trabalho completo: editor, Explorer, funções globais e terminal.",
    "Basic": "Básico",
    "Full workspace": "Completo",
    "Python automations": "Automações em Python",
    "Automate your accounts and Roblox windows with Python, with an inspector and dashboard.": "Automatize suas contas e janelas do Roblox com Python, com inspetor e painel.",
    "Streaming and alerts": "Transmissão e avisos",
    "MultiAlt Live": "MultiAlt Live",
    "A live grid of every account's window, ready to stream.": "Uma grade ao vivo da janela de cada conta, pronta para transmitir.",
    "Phone remote": "Controle pelo celular",
    "See your accounts, launch, close and AFK from your phone's browser.": "Veja suas contas, abra, feche e ligue o AFK pelo navegador do celular.",
    "Overlay": "Overlay",
    "A small always-on-top status panel, opened with Ctrl+Shift+O.": "Um painel pequeno sempre por cima, aberto com Ctrl+Shift+O.",
    "Hide from recordings": "Esconder das gravações",
    "Run overlay": "Overlay de execução",
    "Auto clicker rotation": "Auto clicker com revezamento",
    "Several positions in a cycle, and rotating through your accounts.": "Várias posições em ciclo e revezar entre as suas contas.",
    "Record live": "Gravar ao vivo",
    "Play once with a shortcut and get the keys and clicks as a recording.": "Jogue uma vez com um atalho e as teclas e os cliques viram uma gravação.",
    "The steps of a recording or Python script, on the account's window while it runs.": "Os passos da gravação ou do script Python, na janela da conta enquanto ele roda.",
    "Keep MultiAlt out of OBS, Discord and other streams.": "Deixe o MultiAlt fora do OBS, do Discord e de outras transmissões.",
    "Discord alerts": "Avisos no Discord",
    "Alerts, a live status message and a daily summary.": "Avisos, uma mensagem de status ao vivo e um resumo do dia.",
    "Design and customization": "Visual e personalização",
    "Themes and fonts": "Temas e fontes",
    "Recolor the app and pick its fonts on the Theme page.": "Mude as cores do app e escolha as fontes na página Theme.",
    "Gradient finish": "Acabamento em degradê",
    "The app's brand gradients and the soft light behind every page.": "Os degradês da marca e a luz suave atrás de cada página.",
    "Flat": "Chapado",
    "Custom gradient": "Degradê personalizado",
    "Paint the background with your own 2 to 4 colors.": "Pinte o fundo com 2 a 4 cores suas.",
    "Join our Discord for events and giveaways. You can win free PRO keys.": "Entre no nosso Discord para eventos e sorteios. Dá para ganhar keys PRO de graça.",
    "Join Discord": "Entrar no Discord",
  },
  es: {
    "Play with many accounts": "Jugar con muchas cuentas",
    "All your accounts in one place": "Todas tus cuentas en un solo lugar",
    "Add, group and sort accounts, saved encrypted on this PC.": "Agrega, agrupa y ordena cuentas, guardadas con cifrado en esta PC.",
    "Multi Roblox": "Multi Roblox",
    "Several Roblox clients open at the same time.": "Varios clientes de Roblox abiertos a la vez.",
    "Choose Game and server finder": "Elegir juego y buscar servidor",
    "Pick a game and a server: emptiest, fullest or by region.": "Elige el juego y el servidor: el más vacío, el más lleno o por región.",
    "Friends and VIP servers": "Amigos y servidores VIP",
    "Join friends in their game and keep VIP links in favorites.": "Entra al juego de tus amigos y guarda enlaces VIP en favoritos.",
    "Roblox website in the app": "Sitio de Roblox dentro de la app",
    "Browse roblox.com signed in as the selected account.": "Navega por roblox.com con la sesión de la cuenta seleccionada.",
    "VIP link check": "Comprobación de enlaces VIP",
    "Flags saved VIP links that expired, changed or were turned off.": "Marca los enlaces VIP guardados que vencieron, cambiaron o se apagaron.",
    "Launch presets": "Preajustes de inicio",
    "Open a saved set of accounts and games in one click or on a schedule.": "Abre un grupo guardado de cuentas y juegos con un clic o a una hora fija.",
    "Save only": "Solo guardar",
    "Keep accounts in game": "Mantener las cuentas en el juego",
    "AFK mode": "Modo AFK",
    "Keeps every account active with timed key presses.": "Mantiene activa cada cuenta pulsando teclas cada cierto tiempo.",
    "Auto Rejoin": AUTO_REJOIN,
    "Rejoins your alts to the game on a timer.": "Vuelve a meter tus alts en el juego cada cierto tiempo.",
    "Session page and launch log": "Página Session y registro de inicio",
    "See who is in game and what each launch did.": "Mira quién está en el juego y qué hizo cada inicio.",
    "Reconnect accounts that drop": "Reconectar las cuentas que se caigan",
    "Opens a dropped, kicked or crashed account again in the same game.": "Vuelve a abrir en el mismo juego la cuenta que se cayó, fue expulsada o se colgó.",
    "Restart clients that leak memory": "Reiniciar clientes con fugas de memoria",
    "Restarts a bloated client and rejoins the same server.": "Reinicia el cliente inflado y vuelve al mismo servidor.",
    "Wait for the PC to settle": "Esperar a que el PC se calme",
    "Waits for CPU and memory to calm down before the next account.": "Espera a que la CPU y la memoria bajen antes de la siguiente cuenta.",
    "AFK recordings": "Grabaciones AFK",
    "Record clicks and keys once and replay them on every account.": "Graba clics y teclas una vez y repítelos en todas las cuentas.",
    "Session history": "Historial de sesiones",
    "Every session with each account's join, leave and drop times.": "Cada sesión, con la hora de entrada, salida y caída de cada cuenta.",
    "Last session": "Última sesión",
    "Drop report": "Informe de caídas",
    "Why accounts dropped, ranked, with what to fix.": "Por qué se cayeron las cuentas, en orden, con qué corregir.",
    "Performance and optimization": "Rendimiento y optimización",
    "Easy setup diagnosis": "Diagnóstico de Easy setup",
    "How many accounts this PC handles, and the plan to run them.": "Cuántas cuentas aguanta este PC, y el plan para ejecutarlas.",
    "One-click optimization": "Optimización en un clic",
    "Easy setup applies the plan for you, shows each change first, and undoes it in one click.": "Easy setup aplica el plan por ti, muestra cada cambio antes y lo deshace en un clic.",
    "Find my maximum": "Encontrar mi máximo",
    "The most accounts this PC runs comfortably, plus Extreme efficiency.": "El máximo de cuentas que esta PC mueve con holgura, y la Eficiencia extrema.",
    "Usage report": "Informe de uso",
    "What each window really uses on this PC, by setting and game.": "Lo que cada ventana usa de verdad en esta PC, por ajuste y juego.",
    "Optimization profiles": "Perfiles de optimización",
    "FPS limit, graphics and volume for main and alt accounts.": "Límite de FPS, gráficos y volumen para la cuenta principal y las alts.",
    "Ready-made graphics profiles": "Perfiles de gráficos listos",
    "Add a set of lighter graphics FastFlags in one click.": "Agrega un conjunto de FastFlags de gráficos más ligeros con un clic.",
    "Advanced Roblox settings": "Ajustes avanzados de Roblox",
    "Pin chat, camera, mouse and other Roblox settings before each launch.": "Fija el chat, la cámara, el ratón y otros ajustes de Roblox antes de cada inicio.",
    "Per-account settings": "Ajustes por cuenta",
    "Each account gets its own FPS, volume, quality and screen mode.": "Cada cuenta con su propio FPS, volumen, calidad y modo de pantalla.",
    "Memory limit": "Límite de memoria",
    "A memory ceiling for each Roblox client.": "Un tope de memoria para cada cliente de Roblox.",
    "CPU control": "Control de CPU",
    "CPU priority per client, and a hard cap for AFK alts.": "Prioridad de CPU por cliente y un límite fijo para las alts AFK.",
    "Background windows": "Ventanas en segundo plano",
    "Frees memory and mutes the windows you're not using.": "Libera memoria y silencia las ventanas que no estás usando.",
    "Restore Roblox settings": "Devolver los ajustes de Roblox",
    "Puts your own Roblox settings back once no client is open.": "Devuelve tus ajustes de Roblox cuando no hay ningún cliente abierto.",
    "Window grid": "Cuadrícula de ventanas",
    "Arrange every Roblox window across your monitors.": "Ordena todas las ventanas de Roblox en tus monitores.",
    "Best window size": "Mejor tamaño de ventana",
    "The largest window size that still fits every account.": "El mayor tamaño de ventana en el que todavía caben todas las cuentas.",
    "Accounts and management": "Cuentas y gestión",
    "Import accounts": "Importar cuentas",
    "Bring accounts in with a cookie or a username and password.": "Trae cuentas con una cookie o con usuario y contraseña.",
    "Sign-up autofill": "Creador de cuentas",
    "The app fills in the sign-up form; you solve the CAPTCHA.": "La app rellena el registro; tú resuelves el CAPTCHA.",
    "Batch actions": "Acciones en lote",
    "Follow a user and change passwords or emails on many accounts at once.": "Sigue a un usuario y cambia contraseñas o correos de varias cuentas a la vez.",
    "Bulk checks and friends": "Revisar y hacer amigos en lote",
    "Check accounts and terms, and make friends, on many accounts at once.": "Revisa cuentas y términos, y haz amigos entre varias cuentas a la vez.",
    "Automatic session check": "Revisión automática de sesiones",
    "Every account's login checked on its own, now and then.": "El inicio de sesión de cada cuenta revisado solo, cada cierto tiempo.",
    "Account status": "Estado de la cuenta",
    "Session, bans and terms checked in one click, with a verdict.": "Sesión, baneos y términos revisados en un clic, con un veredicto.",
    "Groups": "Grupos",
    "Find Roblox groups and join them with many accounts.": "Encuentra grupos de Roblox y únete con varias cuentas.",
    "Avatars": "Avatares",
    "Build free avatars and dress many accounts at once.": "Crea avatares gratis y viste varias cuentas a la vez.",
    "Wardrobe": "Armario",
    "Wear and take off what an account owns, with Undo.": "Ponte y quítate lo que la cuenta ya tiene, con deshacer.",
    "Outfit codes": "Códigos de atuendo",
    "Share a look as a code, preview it and wear it.": "Comparte un look en un código, revísalo y póntelo.",
    "Backups": "Copias de seguridad",
    "Copies of accounts, settings, scripts and themes, restored in one click.": "Copias de cuentas, ajustes, scripts y temas, restauradas en un clic.",
    "Export only": "Solo exportar",
    "Automation and scripts": "Automatización y scripts",
    "JavaScript scripts": "Scripts de JavaScript",
    "PRO adds the full workspace: editor, Explorer, global functions and a terminal.": "PRO suma el espacio de trabajo completo: editor, Explorer, funciones globales y terminal.",
    "Basic": "Básico",
    "Full workspace": "Completo",
    "Python automations": "Automatizaciones con Python",
    "Automate your accounts and Roblox windows with Python, with an inspector and dashboard.": "Automatiza tus cuentas y ventanas de Roblox con Python, con inspector y panel.",
    "Streaming and alerts": "Transmisión y avisos",
    "MultiAlt Live": "MultiAlt Live",
    "A live grid of every account's window, ready to stream.": "Una cuadrícula en vivo de la ventana de cada cuenta, lista para transmitir.",
    "Phone remote": "Control desde el celular",
    "See your accounts, launch, close and AFK from your phone's browser.": "Mira tus cuentas, abre, cierra y activa el AFK desde el navegador del celular.",
    "Overlay": "Overlay",
    "A small always-on-top status panel, opened with Ctrl+Shift+O.": "Un panel pequeño siempre encima, que se abre con Ctrl+Shift+O.",
    "Hide from recordings": "Ocultar de las grabaciones",
    "Run overlay": "Overlay de ejecución",
    "Auto clicker rotation": "Auto clicker con rotación",
    "Several positions in a cycle, and rotating through your accounts.": "Varias posiciones en ciclo y rotar entre tus cuentas.",
    "Record live": "Grabar en vivo",
    "Play once with a shortcut and get the keys and clicks as a recording.": "Juega una vez con un atajo y las teclas y los clics se vuelven una grabación.",
    "The steps of a recording or Python script, on the account's window while it runs.": "Los pasos de la grabación o del script de Python, en la ventana de la cuenta mientras se ejecuta.",
    "Keep MultiAlt out of OBS, Discord and other streams.": "Deja MultiAlt fuera de OBS, Discord y otras transmisiones.",
    "Discord alerts": "Avisos en Discord",
    "Alerts, a live status message and a daily summary.": "Avisos, un mensaje de estado en vivo y un resumen del día.",
    "Design and customization": "Diseño y personalización",
    "Themes and fonts": "Temas y fuentes",
    "Recolor the app and pick its fonts on the Theme page.": "Cambia los colores de la app y elige sus fuentes en la página Theme.",
    "Gradient finish": "Acabado en degradado",
    "The app's brand gradients and the soft light behind every page.": "Los degradados de la marca y la luz suave detrás de cada página.",
    "Flat": "Plano",
    "Custom gradient": "Degradado personalizado",
    "Paint the background with your own 2 to 4 colors.": "Pinta el fondo con 2 a 4 colores tuyos.",
    "Join our Discord for events and giveaways. You can win free PRO keys.": "Únete a nuestro Discord para eventos y sorteos. Puedes ganar keys PRO gratis.",
    "Join Discord": "Unirse a Discord",
  },
};

/** O texto da tabela no idioma pedido (`pt-BR` vale `pt`); sem tradução, o inglês. */
export function planText(text: string, lang: string): string {
  const base = lang.slice(0, 2).toLowerCase();
  if (base === "pt" || base === "es") return planComparisonStrings[base][text] ?? text;
  return text;
}

/** Todo texto da comparação (seções, linhas, frases, valores das células e o convite do Discord). */
export function planComparisonTexts(): string[] {
  const out = new Set<string>([PLAN_DISCORD_CALLOUT.message, PLAN_DISCORD_CALLOUT.cta]);
  for (const section of PLAN_SECTIONS) {
    out.add(section.name);
    for (const row of section.rows) {
      out.add(row.name);
      out.add(row.hint);
      for (const cell of [row.free, row.pro]) if (typeof cell === "object") out.add(cell.value);
    }
  }
  return [...out];
}
