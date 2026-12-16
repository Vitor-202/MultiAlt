import type { ReactNode } from "react";
import {
  AppWindow,
  Code,
  DatabaseBackup,
  Download,
  Eye,
  Gauge,
  House,
  Keyboard,
  Lock,
  Package,
  Power,
  Repeat,
  Rocket,
  Server,
  ShieldCheck,
  Stethoscope,
  Users,
  Zap,
} from "lucide-react";

/**
 * Seções da página Settings (eram as abas do antigo SettingsDialog).
 *
 * General e Misc viraram as seis primeiras em 11/10/2026: General era um
 * paredão de ~40 opções sem ordem. Cada controle mudou só de lugar — a chave
 * do INI é a mesma (ver docs/features/settings.md).
 */
export type TabId =
  // Itens 4, 5, 15 e 18 do lote de referência (06/12/2026): a página
  // abre na Home, e Startup, Performance e Shortcuts juntam o que estava espalhado.
  | "home"
  | "startup"
  | "performance"
  | "shortcuts"
  | "launch"
  | "keep-in-game"
  | "accounts"
  | "privacy"
  | "updates"
  | "app"
  | "backups"
  | "checks"
  // Advanced group
  | "developer" | "webserver" | "watcher"
  | "isolation" | "versions" | "optimization";

const ALL_TABS: TabId[] = [
  "home",
  "startup",
  "launch",
  "keep-in-game",
  "performance",
  "accounts",
  "privacy",
  "shortcuts",
  "app",
  "updates",
  "backups",
  "checks",
  "developer",
  "webserver",
  "watcher",
  "isolation",
  "versions",
  "optimization",
];

/**
 * Seções montadas pela página, na ordem. O Web
 * Server aparece nas duas edições desde 03/12/2026: a seção só leva à página,
 * que na padrão explica a função e oferece a versão completa.
 */
export const TAB_ORDER: TabId[] = ALL_TABS;

export interface TabDef {
  id: TabId;
  /** Chave de tradução (inglês). */
  label: string;
  icon: ReactNode;
  /**
   * As seções técnicas ficam num grupo "Advanced" abaixo das do dia a dia,
   * separadas na barra — a lista tem 13 itens e sem grupo nada se destacava.
   */
  advanced?: boolean;
  /**
   * Grupo do dia a dia na barra (06/12/2026): Play (jogar), You (contas e
   * privacidade) e App. A Home fica solta no topo; as técnicas em `advanced`.
   */
  group?: SettingsNavGroup;
}

export type SettingsNavGroup = "play" | "you" | "app";

/** Título de cada grupo da barra (chave de tradução, inglês). */
export const NAV_GROUP_LABEL: Record<SettingsNavGroup, string> = {
  play: "Play",
  you: "You",
  app: "App",
};

const ICON = { size: 16, strokeWidth: 1.75 } as const;

export const SETTINGS_TABS: TabDef[] = [
  // Nomes em sentence case, como no resto do app.
  // A tela inicial: o essencial (configuração pronta, desempenho, compartilhar).
  { id: "home", label: "Home", icon: <House {...ICON} /> },
  { id: "startup", label: "Startup", icon: <Power {...ICON} />, group: "play" },
  { id: "launch", label: "Launch", icon: <Rocket {...ICON} />, group: "play" },
  { id: "keep-in-game", label: "Keep in game", icon: <Repeat {...ICON} />, group: "play" },
  // Opções de desempenho fáceis de achar (item 4): antes só na última seção técnica.
  { id: "performance", label: "Performance", icon: <Zap {...ICON} />, group: "play" },
  // Os avisos no Discord saíram daqui para a página Discord alerts (27/10/2026).
  { id: "accounts", label: "Accounts", icon: <Users {...ICON} />, group: "you" },
  { id: "privacy", label: "Privacy & security", icon: <Lock {...ICON} />, group: "you" },
  { id: "shortcuts", label: "Shortcuts", icon: <Keyboard {...ICON} />, group: "you" },
  { id: "app", label: "App", icon: <AppWindow {...ICON} />, group: "app" },
  { id: "updates", label: "Updates", icon: <Download {...ICON} />, group: "app" },
  // Backup é o que salva o usuário quando algo dá errado; como diálogo aberto
  // por "Manage" na antiga Misc ninguém o achava.
  { id: "backups", label: "Backups", icon: <DatabaseBackup {...ICON} />, group: "app" },
  // Os checklists do launch e do navegador de login juntos (26/10/2026): um
  // ficava em Launch e o outro em Accounts, e eram difíceis de achar.
  { id: "checks", label: "Checks and cleanup", icon: <Stethoscope {...ICON} />, group: "app" },
  { id: "developer", label: "Developer", icon: <Code {...ICON} />, advanced: true },
  {
    id: "webserver",
    // Rótulo de tela separado da seção [WebServer] do INI (B18 D6).
    label: "Web Server",
    icon: <Server {...ICON} />,
    advanced: true,
    // A seção fica visível mesmo trancada: escondê-la fazia a API HTTP local
    // depender do usuário descobrir sozinho o Developer Mode. Quem guarda o
    // acesso é o conteúdo (WebServerTab), não a ausência da seção. Na edição
    // padrão também (03/12/2026): leva à página que explica a versão completa.
  },
  { id: "watcher", label: "Watcher", icon: <Eye {...ICON} />, advanced: true },
  { id: "isolation", label: "Isolation", icon: <ShieldCheck {...ICON} />, advanced: true },
  { id: "versions", label: "Versions", icon: <Package {...ICON} />, advanced: true },
  { id: "optimization", label: "Optimization", icon: <Gauge {...ICON} />, advanced: true },
];
