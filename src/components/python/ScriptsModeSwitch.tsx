import { useCallback, useState } from "react";
import { Braces, Gamepad2 } from "lucide-react";
import { ENABLE_PYTHON_SCRIPTS } from "../../featureFlags";
import { ProBadge } from "../../upgrade/ProBadge";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";

export const PYTHON_PAGE_INTRO = (
  <>
    <span className="block text-[var(--panel-fg)] opacity-80">
      Python automation for the Roblox windows of your accounts
    </span>
    <span className="block mt-0.5">
      Scripts read pixels, find images and send keys and clicks to one window at a time. They do not inject code and do
      not read the game&apos;s memory.
    </span>
  </>
);

export type ScriptsMode = "python" | "javascript";

/** Where the choice is remembered (per viewer, in the webview only). */
export const SCRIPTS_MODE_STORAGE_KEY = "ram_scripts_mode";

function readStoredMode(): ScriptsMode {
  try {
    return window.localStorage.getItem(SCRIPTS_MODE_STORAGE_KEY) === "python" ? "python" : "javascript";
  } catch {
    return "javascript";
  }
}

/**
 * The mode of the Scripts page. JavaScript is the default so the page behaves
 * exactly as before until someone switches; with the feature flag off it is
 * always JavaScript, whatever is stored.
 */
export function useScriptsMode(enabled: boolean = ENABLE_PYTHON_SCRIPTS): [ScriptsMode, (mode: ScriptsMode) => void] {
  const [stored, setStored] = useState<ScriptsMode>(readStoredMode);
  const setMode = useCallback((next: ScriptsMode) => {
    setStored(next);
    try {
      window.localStorage.setItem(SCRIPTS_MODE_STORAGE_KEY, next);
    } catch {
      // Private window or blocked storage: the choice just lasts until reload.
    }
  }, []);
  return [enabled ? stored : "javascript", setMode];
}

const OPTIONS: {
  id: ScriptsMode;
  title: string;
  description: string;
  icon: typeof Gamepad2;
}[] = [
  {
    id: "python",
    title: "Window and launch automation (Python)",
    description: "Controls your accounts' Roblox windows: pixels, images, keys and clicks.",
    icon: Gamepad2,
  },
  {
    id: "javascript",
    title: "MultiAlt automation (JavaScript)",
    description: "Runs inside MultiAlt and automates the app through the ram.* API.",
    icon: Braces,
  },
];

/** Segmented switch shown in the toolbar of the Scripts page. */
export function ScriptsModeSwitch({ mode, onChange }: {
  mode: ScriptsMode;
  onChange: (mode: ScriptsMode) => void;
  enabled?: boolean;
}) {
  // Segmentado de duas opções (index.css, `.scr-mode`): ícone, nome e a frase
  // de cada modo, curta e em até duas linhas (cortada com "…" na janela
  // padrão, ela não dizia o que o modo faz); a frase também fica no `title`.
  return (
    <div role="tablist" aria-label="Scripts mode" className="scr-mode">
      {OPTIONS.map((option) => {
        const isLocked = option.id === "python";
        const selected = option.id === mode;
        const Icon = option.icon;
        return (
          <button
            key={option.id}
            type="button"
            role="tab"
            aria-selected={selected}
            title={option.description}
            onClick={() => (isLocked ? openUpgradeDialog("python_scripts") : onChange(option.id))}
            className="scr-mode-item"
          >
            <span aria-hidden="true" className="scr-mode-icon">
              <Icon size={16} strokeWidth={1.9} />
            </span>
            <span className="scr-mode-text">
              <span className="scr-mode-title">
                <span>{option.title}</span>
                {option.id === "python" ? <ProBadge feature="python_scripts" /> : null}
              </span>
              <span className="scr-mode-hint">{option.description}</span>
            </span>
          </button>
        );
      })}
    </div>
  );
}
