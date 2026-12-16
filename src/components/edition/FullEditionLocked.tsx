import { useState } from "react";
import { Download, Layers, Loader2, Server } from "lucide-react";
import { useStore } from "../../store";
import { useTr } from "../../i18n/text";
import { PRO_COMPILED } from "../../upgrade/compiledEdition";
import { FullEditionBadge } from "./FullEditionBadge";

export type FullEditionFeature = "nexus" | "webserver";

const INFO: Record<FullEditionFeature, { title: string; description: string; icon: typeof Layers }> = {
  nexus: {
    title: "Nexus",
    description:
      "Nexus connects MultiAlt to the Nexus.lua connector running in your Roblox clients. From one page you see which accounts are connected, send them commands, run your saved automations on many accounts at once and rejoin an account automatically when it drops.",
    icon: Layers,
  },
  webserver: {
    title: "Web Server",
    description:
      "The Web Server is a local HTTP API on this PC. Your own scripts and tools can call it to list, launch and edit your accounts without clicking through the app.",
    icon: Server,
  },
};

export function FullEditionLocked({ feature }: { feature: FullEditionFeature }) {
  const t = useTr();
  const store = useStore();
  const [busy, setBusy] = useState(false);
  const info = INFO[feature];
  const Icon = info.icon;

  async function handleSwitch() {
    if (busy) return;
    if (PRO_COMPILED) {
      store.setActivePage("settings");
      store.openSettingsSection("updates");
      return;
    }
    setBusy(true);
    try {
      await store.switchToCompleteEdition();
    } finally {
      setBusy(false);
    }
  }

  return (
    <div data-testid={`full-edition-${feature}`} className="flex h-full w-full items-center justify-center p-8">
      <section aria-labelledby={`full-edition-${feature}-title`} className="max-w-[460px] text-center">
        <div className="mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl border theme-border bg-[var(--panel-soft)]">
          <Icon size={20} strokeWidth={1.8} aria-hidden="true" className="theme-muted" />
        </div>
        <h2
          id={`full-edition-${feature}-title`}
          className="flex items-center justify-center gap-2 text-base font-semibold text-[var(--panel-fg)]"
        >
          {t(info.title)}
          <FullEditionBadge />
        </h2>
        <p className="mt-2 text-[13px] leading-relaxed theme-muted">{t(info.description)}</p>
        <p className="mt-3 text-[13px] font-medium text-[var(--panel-fg)]">
          {t("Free in the full version. To use this, switch to the full version.")}
        </p>
        <p className="mt-3 rounded-lg border theme-border bg-[var(--panel-soft)] px-3 py-2 text-start text-[12px] leading-relaxed theme-muted">
          {t(
            "Nexus and the Web Server let other tools control MultiAlt, so they only come in the full edition. Switch only if you want these features."
          )}
        </p>
        <button
          type="button"
          onClick={() => void handleSwitch()}
          disabled={busy}
          className="mt-5 inline-flex items-center justify-center gap-2 rounded-[var(--button-radius)] border theme-accent-border theme-accent-bg px-4 py-2 text-[13px] font-semibold text-[var(--panel-fg)] transition-all hover:brightness-110 active:scale-[0.98] disabled:cursor-wait disabled:opacity-60"
        >
          {busy ? (
            <Loader2 size={15} className="animate-spin" aria-hidden="true" />
          ) : (
            <Download size={15} strokeWidth={1.75} className="theme-accent" aria-hidden="true" />
          )}
          {t("Switch to the full version")}
        </button>
        <p className="mt-3 text-[11px] leading-4 theme-muted">
          {t("The update downloads the complete installer from this project's GitHub releases. Your accounts and settings are kept.")}
        </p>
      </section>
    </div>
  );
}
