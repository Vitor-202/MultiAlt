import type { StoreValue } from "../../store";

/*
 * Os passos do tour de boas-vindas (FirstRunWalkthrough.tsx fica com o motor).
 * Refeito em 06/12/2026 (item 22 do lote de referência, pedido do
 * dono): o tour mostra o essencial — adicionar contas, entrar num jogo
 * (selecionar → Play → jogo e servidor), o assistente que economiza o PC,
 * organizar as janelas, o Anti-AFK e acompanhar as contas na Session — e cada
 * passo aponta um elemento de verdade da tela. `walkthroughAnchors.test.ts`
 * falha se um alvo some do código.
 *
 * Saíram: "Launching from the panel" (dizia que o painel lateral era o jeito
 * de jogar e que o Place ID era obrigatório: nunca foi o caminho), "What the
 * account list tells you" (as cores foram para `join-select`) e "Advanced
 * settings, with care" (o Multi Roblox já vem ligado).
 *
 * Nenhum passo lança conta, liga o Modo AFK, arruma janela ou aplica o Easy
 * setup: as ações só abrem telas.
 */

export type WalkthroughCorner = "bottom-right" | "bottom-left" | "top-left";

export type WalkthroughStepId =
  | "language"
  | "add-account"
  | "join-select"
  | "join-play"
  | "join-pick"
  | "optimize"
  | "arrange-windows"
  | "anti-afk"
  | "session-preview"
  | "ready";

export interface WalkthroughStep {
  id: WalkthroughStepId;
  title: string;
  summary: string;
  points: string[];
  /**
   * Alvos em ordem de preferência: um `data-tour` (`"accounts-list"`) ou um
   * seletor CSS cru que começa com `[` (`"[data-account-row='true']"`).
   */
  targets: string[];
  /** Mostrado quando nenhum alvo está na tela. */
  missingTargetHint?: string;
  /** Mostrado quando ainda não há conta nenhuma (o estado normal da primeira vez). */
  noAccountsHint?: string;
  action?: {
    label: string;
    run: (store: StoreValue) => void;
    /** Sem isto, o botão aparece sempre. */
    when?: (store: StoreValue) => boolean;
  };
  /** Ao entrar no passo. */
  onEnter?: (store: StoreValue) => void;
  /** Ao sair do passo (para a frente, para trás ou fechando o tour). */
  onLeave?: (store: StoreValue) => void;
  corner: WalkthroughCorner;
  /** Passos que só fazem sentido na página de contas. */
  onAccountsPage?: boolean;
}

const NO_ACCOUNTS_JOIN = "Once you add an account, select it here, then Play";

export const WALKTHROUGH_STEPS: WalkthroughStep[] = [
  {
    id: "language",
    title: "Select language",
    summary: "Pick your language, then the setup goes on from there.",
    points: ["The tour switches to the language you pick", "Settings can change it again whenever you want"],
    targets: [],
    corner: "bottom-right",
  },
  {
    id: "add-account",
    title: "Start with one account",
    summary: "Signing in through the browser is the simplest and safest start.",
    points: [
      "Use Add above the account list for Quick Add, Browser Login, and imports",
      "With an empty list, the Add button in the middle does the same",
    ],
    targets: ["add-browser-login", "toolbar-add", "empty-add"],
    missingTargetHint: "Add is above the account list",
    action: { label: "Open the sign-in browser", run: (store) => void store.openLoginBrowser() },
    corner: "bottom-right",
    onAccountsPage: true,
  },
  {
    id: "join-select",
    title: "Pick the accounts to play",
    summary: "Click an account to select it. Ctrl+click adds one more; Shift+click picks a range.",
    points: [
      "Red means invalid session, orange means idle 20d+, amber means launched by this app, sky/green/violet means online, in game, in Studio",
    ],
    targets: ["[data-account-row='true']", "accounts-list"],
    missingTargetHint: NO_ACCOUNTS_JOIN,
    noAccountsHint: NO_ACCOUNTS_JOIN,
    // Uma conta selecionada mostra o botão Choose Game do passo seguinte.
    onEnter: (store) => {
      if (store.selectedIds.size > 0) return;
      const first = store.orderedUserIds[0] ?? store.accounts[0]?.UserID;
      if (first !== undefined) store.selectSingle(first);
    },
    corner: "bottom-right",
    onAccountsPage: true,
  },
  {
    id: "join-play",
    title: "Play opens Choose Game",
    summary: "With accounts selected, the big Choose Game button at the bottom opens the game picker. Nothing starts yet.",
    points: ["The button says how many accounts will play", "Ctrl+G opens it too"],
    targets: ["choose-game-button", "accounts-list"],
    missingTargetHint: NO_ACCOUNTS_JOIN,
    noAccountsHint: NO_ACCOUNTS_JOIN,
    action: {
      label: "Open Choose Game",
      run: (store) => store.setChooseGameOpen(true),
      when: (store) => store.selectedIds.size > 0,
    },
    corner: "top-left",
    onAccountsPage: true,
  },
  {
    id: "join-pick",
    title: "Choose the game, then the server",
    summary: "Find the game in Favorites, Games or Recent. Play on a game joins a server for you; clicking the game lists its servers so you can pick one.",
    points: ["The accounts start only after you pick", "Friends and Follow join where a friend or another account is playing"],
    targets: ["cg-tabs", "cg-panel"],
    missingTargetHint: "Choose Game opens once an account is selected",
    noAccountsHint: NO_ACCOUNTS_JOIN,
    onEnter: (store) => {
      if (store.selectedIds.size > 0) store.setChooseGameOpen(true);
    },
    onLeave: (store) => store.setChooseGameOpen(false),
    corner: "bottom-left",
    onAccountsPage: true,
  },
  {
    id: "optimize",
    title: "Use less of your PC",
    summary: "Easy setup looks at your PC and shows what it would change to run more accounts. Nothing changes until you press Apply.",
    points: ["It lists every change, the old value and the new one", "FPS, graphics and memory per client are where most of the savings come from"],
    targets: ["easy-setup-plan", "nav-easy-setup"],
    missingTargetHint: "Easy setup is in the sidebar",
    action: { label: "Open Easy setup", run: (store) => store.setActivePage("easySetup") },
    corner: "bottom-right",
  },
  {
    id: "arrange-windows",
    title: "Put the windows in a grid",
    summary: "Window management places every Roblox window side by side, on the monitors you pick.",
    points: ["Arrange in grid does it right now; Ctrl+Shift+W does the same", "With Arrange in grid on launch, new windows take their place by themselves"],
    // O botão "Organizar janelas" da barra do topo vem primeiro
    // (a frente A juntou; o teste walkthroughAnchors.test.ts trava a ordem).
    targets: ["titlebar-arrange", "arrange-now", "nav-windows"],
    missingTargetHint: "Window management is in the sidebar",
    action: { label: "Open Window management", run: (store) => store.setActivePage("windows") },
    corner: "bottom-right",
  },
  {
    id: "anti-afk",
    title: "Stay in game while you're away",
    summary: "AFK Mode presses a key or clicks in each account's window from time to time, to keep the session active while you are away.",
    points: ["It only starts when you press Start", "It works on the Roblox windows MultiAlt opened"],
    // A chave do Anti-AFK da barra do topo vem primeiro.
    targets: ["titlebar-afk", "nav-afk"],
    missingTargetHint: "AFK Mode is in the sidebar",
    action: { label: "Open AFK Mode", run: (store) => store.setActivePage("afk") },
    corner: "bottom-right",
  },
  {
    // RE-VERIFY depois que a Frente A juntar (wip/front-a-session): o texto
    // segue o layout planejado dela (preview ao vivo de cada conta e a aba
    // "Session settings"); os alvos dela vêm primeiro.
    id: "session-preview",
    title: "Watch your accounts in Session",
    summary: "Session shows every account that is running, with a preview of its window.",
    points: [
      "Cancel an account that is still joining, before it ever opens a client",
      "The Session settings tab gathers the options for the accounts in game",
    ],
    targets: ["session-preview-grid", "session-tab-settings", "session-page", "nav-session"],
    missingTargetHint: "Session is in the sidebar",
    action: { label: "Open Session", run: (store) => store.setActivePage("session") },
    corner: "bottom-right",
  },
  {
    id: "ready",
    title: "All set",
    summary: "The status bar at the bottom is your dashboard from here on.",
    points: [
      "It counts your accounts, how many are online, in game or launched by this app",
      "Its color legend matches the dots on every row in the list",
      "Ctrl+/ shows every keyboard shortcut",
    ],
    targets: ["status-bar"],
    missingTargetHint: "The status bar is at the bottom of the window",
    corner: "top-left",
    onAccountsPage: true,
  },
];
