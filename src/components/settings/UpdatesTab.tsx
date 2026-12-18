import { Suspense, lazy, useRef, useState } from "react";
import { type UseSettingsReturn } from "../../hooks/useSettings";
import { useTr } from "../../i18n/text";
import { PRO_COMPILED } from "../../upgrade/compiledEdition";
import { useStore } from "../../store";
import { Toggle } from "../ui/Toggle";
import { SettingsPane } from "./settingsLayout";
import { ActionCard } from "./settingsParts";
import { SettingsGroup } from "./SettingsGroup";

const LicenseSettingsRow = PRO_COMPILED
  ? lazy(() => Promise.resolve({} as Record<string, import("react").ComponentType<any> & ((...args: any[]) => any) & Record<string, any>>).then((m) => ({ default: m.LicenseSettingsRow })))
  : null;

/**
 * Settings › Updates: licença (PRO), checagem automática na abertura e a
 * checagem pedida agora. A escolha de edição saiu na 3.3.0 (uma edição só). O canal Beta × Stable saiu em
 * 14/11/2026 (o app sempre lê `beta`, que também olha o `stable`).
 */
export function UpdatesTab({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const store = useStore();
  const [checking, setChecking] = useState(false);
  const running = useRef(false);

  const checkNow = async () => {
    if (running.current) return;
    running.current = true;
    setChecking(true);
    // Uma edição só (3.3.0): a checagem segue a instalada.
    try {
      await store.checkForUpdates(true, { featureChannel: store.runningFeatureChannel ?? "standard" });
    } catch {
      // O store mostra o resultado; uma rejeição aqui não tem mais o que dizer.
    } finally {
      running.current = false;
      setChecking(false);
    }
  };

  return (
    <SettingsPane>
      <SettingsGroup id="updates-version-and-edition" title={t("Your version")}>
      {LicenseSettingsRow && (
        <Suspense fallback={null}>
          <LicenseSettingsRow />
        </Suspense>
      )}
      <Toggle
        label="Look for updates on their own"
        description="Looks for a new version each time the app opens"
        checked={s.getBool("General", "CheckForUpdates")}
        onChange={(on) => s.setBool("General", "CheckForUpdates", on)}
      />
      <ActionCard
        title={t("Look for updates now")}
        description={t("Checks for a new version right now")}
        action={checking ? t("Checking...") : t("Check Now")}
        onAction={() => void checkNow()}
        disabled={checking}
      />
      </SettingsGroup>
    </SettingsPane>
  );
}
