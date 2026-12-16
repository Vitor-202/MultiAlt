import { useState, type ReactNode } from "react";
import type { UseSettingsReturn } from "../../hooks/useSettings.ts";
import { useTr } from "../../i18n/text";
import { FieldLayoutContext } from "../ui/fieldLayout";
import { AccountsTab } from "./AccountsTab";
import { AppTab } from "./AppTab";
import { BackupsTab } from "./BackupsTab";
import { ChecksTab } from "./ChecksTab";
import { DeveloperTab } from "./DeveloperTab";
import { HomeTab } from "./HomeTab";
import { IsolationTab } from "./IsolationTab";
import { KeepInGameTab } from "./KeepInGameTab";
import { LaunchTab } from "./LaunchTab";
import { OptimizationTab } from "./OptimizationTab";
import { PerformanceTab } from "./PerformanceTab";
import { PrivacyTab } from "./PrivacyTab";
import { ShortcutsTab } from "./ShortcutsTab";
import { StartupTab } from "./StartupTab";
import { TAB_ORDER, type TabId } from "./tabs";
import { UpdatesTab } from "./UpdatesTab";
import { VersionsTab } from "./VersionsTab";
import { WatcherTab } from "./WatcherTab";
import { WebServerMoved } from "./WebServerTab";

type TabContentProps = {
  /** The section on screen; the others stay mounted, hidden. */
  activeTab: TabId;
  /** Shared settings of the page (one `useSettings` for every section). */
  s: UseSettingsReturn;
  /** False until the first read of RAMSettings.ini arrives. */
  loaded: boolean;
  /** Privacy › "Set up encryption" opens the app's own setup screen. */
  onRequestEncryptionSetup?: () => void;
  /** Home › "Reset to default" abre o mesmo diálogo do botão do topo. */
  onRequestReset?: () => void;
};

/**
 * Every section of the Settings page stays mounted, stacked in the same grid
 * cell, so switching keeps each one's state (open disclosures, typed text).
 * Only the current one is shown and takes the pointer.
 */
export function TabContent({ activeTab, s, loaded, onRequestEncryptionSetup, onRequestReset }: TabContentProps) {
  const t = useTr();
  // Which way the new section slides in: from the right when it is further down the list.
  const [entering, setEntering] = useState<{ tab: TabId; motion: string }>({ tab: activeTab, motion: "" });
  if (entering.tab !== activeTab) {
    const forward = TAB_ORDER.indexOf(activeTab) > TAB_ORDER.indexOf(entering.tab);
    setEntering({ tab: activeTab, motion: forward ? "settings-slide-in-right" : "settings-slide-in-left" });
  }

  if (!loaded) {
    return (
      <p role="status" className="set-heading-hint">
        {t("Loading settings...")}
      </p>
    );
  }

  const paneFor = (id: TabId): ReactNode => {
    switch (id) {
      case "home":
        return <HomeTab s={s} onRequestReset={onRequestReset} />;
      case "startup":
        return <StartupTab s={s} />;
      case "performance":
        return <PerformanceTab s={s} />;
      case "shortcuts":
        return <ShortcutsTab s={s} />;
      case "launch":
        return <LaunchTab s={s} />;
      case "keep-in-game":
        return <KeepInGameTab s={s} />;
      case "accounts":
        return <AccountsTab s={s} />;
      case "privacy":
        return <PrivacyTab s={s} onRequestEncryptionSetup={onRequestEncryptionSetup} />;
      case "updates":
        return <UpdatesTab s={s} />;
      case "app":
        return <AppTab s={s} />;
      case "backups":
        return <BackupsTab active={activeTab === "backups"} />;
      case "checks":
        return <ChecksTab s={s} active={activeTab === "checks"} />;
      case "developer":
        return <DeveloperTab s={s} />;
      case "webserver":
        return <WebServerMoved />;
      case "watcher":
        return <WatcherTab s={s} />;
      case "isolation":
        return <IsolationTab s={s} />;
      case "versions":
        return <VersionsTab s={s} />;
      case "optimization":
        return <OptimizationTab s={s} />;
    }
  };

  return (
    <FieldLayoutContext.Provider value="settings">
      <div className="grid">
        {TAB_ORDER.map((id) => {
          const current = id === activeTab;
          return (
            <div
              key={id}
              data-settings-pane={id}
              className={current && entering.motion ? entering.motion : undefined}
              style={{ gridArea: "1 / 1", minWidth: 0, display: current ? "block" : "none", pointerEvents: current ? "auto" : "none" }}
            >
              {paneFor(id)}
            </div>
          );
        })}
      </div>
    </FieldLayoutContext.Provider>
  );
}
