import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { type UseSettingsReturn } from "../../hooks/useSettings";
import { useTr } from "../../i18n/text";
import { Button } from "../ui/Button";
import { Toggle } from "../ui/Toggle";
import { SectionLabel } from "../ui/SectionLabel";
import {
  SettingRow,
  SettingsCallout,
  SettingsChoice,
  SettingsChoices,
  SettingsDisclosure,
  SettingsNote,
  SettingsOutput,
  SettingsPane,
} from "./settingsLayout";
import { SettingsGroup } from "./SettingsGroup";

/**
 * Settings › Isolation: o que o app apaga antes de cada launch
 * (docs/features/isolation.md). Tudo grava pelo `useSettings` (`[Isolation]`
 * do INI); o único comando é a prévia do que seria apagado.
 *
 * Decisões da reescrita B03: abrir a aba não grava nada (D1 — um Light/Medium
 * antigo fica como está e é dito na tela, em vez de virar Full sozinho) e o
 * Full diz que limpa Bloxstrap/Fishstrap/Voidstrap (D7).
 *
 * 3.3.0: a troca do MachineGuid/MAC saiu e a tela não fala mais nisso. O que
 * uma versão antiga deixou no INI fica lá, intocado: nada aqui lê, mostra ou grava.
 */

interface WipePreview {
  paths: string[];
  registryKeys: string[];
}

type PreviewState = { kind: "result"; preview: WipePreview } | { kind: "error"; message: string };

const ISOLATION = "Isolation";

/** O modo salvo como a tela o vê: os dois que ela oferece, ou um antigo que ela só mostra. */
function readMode(raw: string): { choice: "Off" | "Full" | null; legacy: "Light" | "Medium" | null } {
  const mode = raw.trim().toLowerCase();
  if (mode === "light") return { choice: null, legacy: "Light" };
  if (mode === "medium") return { choice: null, legacy: "Medium" };
  return { choice: mode === "full" ? "Full" : "Off", legacy: null };
}

export function IsolationTab({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const { choice, legacy } = readMode(s.get(ISOLATION, "Mode", "Off"));
  // Preservações: ausente = ligada; só "false" desliga.
  const keepFastFlags = s.get(ISOLATION, "PreserveFastFlags", "true") !== "false";
  const keepBasicSettings = s.get(ISOLATION, "PreserveBasicSettings", "true") !== "false";

  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [previewing, setPreviewing] = useState(false);
  const [preview, setPreview] = useState<PreviewState | null>(null);

  const runPreview = async () => {
    setPreviewing(true);
    try {
      const result = await invoke<WipePreview>("isolation_dry_run", {
        mode: legacy ?? choice ?? "Off",
        includeStudio: s.getBool(ISOLATION, "IncludeStudio"),
        preserveFastFlags: keepFastFlags,
        preserveBasicSettings: keepBasicSettings,
      });
      setPreview({ kind: "result", preview: { paths: result?.paths ?? [], registryKeys: result?.registryKeys ?? [] } });
    } catch (error) {
      setPreview({ kind: "error", message: String(error) });
    } finally {
      setPreviewing(false);
    }
  };

  const previewLines = (() => {
    if (!preview) return null;
    if (preview.kind === "error") {
      return <div className="text-[var(--status-launching-ink)]">{preview.message}</div>;
    }
    const { paths, registryKeys } = preview.preview;
    if (paths.length === 0 && registryKeys.length === 0) return <div>{t("Nothing would be removed")}</div>;
    return (
      <>
        {paths.map((path) => (
          <div key={`p:${path}`}>{path}</div>
        ))}
        {registryKeys.map((key) => (
          <div key={`k:${key}`} className="text-[var(--status-launching-ink)]">
            {key}
          </div>
        ))}
      </>
    );
  })();

  const page = (
    <SettingsPane>
      <SettingsCallout tone="amber">
        {t(
          "Isolation keeps each account's Roblox data separate. Full clears Roblox's local data before each launch. It only changes data on your PC."
        )}
      </SettingsCallout>

      <SettingsGroup id="isolation-mode" title={t("Isolation")} description={t("Off leaves Roblox untouched. Full clears local Roblox data before each launch so each account starts clean, which may force a Roblox reinstall.")}>
      <SettingsChoices label={t("Isolation")}>
        <SettingsChoice
          checked={choice === "Off"}
          onSelect={() => void s.set(ISOLATION, "Mode", "Off")}
          title={t("Off")}
          description={t("No cleanup before launch")}
        />
        <SettingsChoice
          checked={choice === "Full"}
          onSelect={() => void s.set(ISOLATION, "Mode", "Full")}
          title={t("Full")}
          description={t(
            "Clear Roblox's cache, logs and downloads before each launch, including those of Bloxstrap, Fishstrap and Voidstrap"
          )}
        />
      </SettingsChoices>
      {legacy === "Light" ? (
        <SettingsNote>
          {t("Your saved mode is Light, which only clears the Roblox cache and logs. It stays until you pick Off or Full.")}
        </SettingsNote>
      ) : null}
      {legacy === "Medium" ? (
        <SettingsNote>
          {t(
            "Your saved mode is Medium, which clears the Roblox cache, logs and registry key. It stays until you pick Off or Full."
          )}
        </SettingsNote>
      ) : null}

      <SettingRow
        label={t("Preview what gets wiped")}
        description={t("Show what would be deleted without actually deleting anything")}
        control={
          <Button
            size="sm"
            aria-label={t("Preview what gets wiped")}
            disabled={previewing}
            onClick={() => void runPreview()}
          >
            {previewing ? t("Checking...") : t("Preview")}
          </Button>
        }
        below={previewLines ? <SettingsOutput mono>{previewLines}</SettingsOutput> : undefined}
      />

      <SettingsDisclosure open={advancedOpen} onToggle={() => setAdvancedOpen((open) => !open)} label={t("Advanced")}>
        <SectionLabel>Preservation</SectionLabel>
        <Toggle
          label="Preserve fast flags"
          description="Back up ClientAppSettings.json before Full mode wipes the Versions folder"
          checked={keepFastFlags}
          onChange={(value) => s.setBool(ISOLATION, "PreserveFastFlags", value)}
        />
        <Toggle
          label="Preserve basic settings"
          description="Back up GlobalBasicSettings_13.xml (graphics quality, volume, window size)"
          checked={keepBasicSettings}
          onChange={(value) => s.setBool(ISOLATION, "PreserveBasicSettings", value)}
        />
        <Toggle
          label="Include Roblox Studio in Full wipe"
          description="By default Studio installs are skipped to avoid forcing a Studio reinstall"
          checked={s.getBool(ISOLATION, "IncludeStudio")}
          disabled={choice !== "Full"}
          onChange={(value) => s.setBool(ISOLATION, "IncludeStudio", value)}
        />

      </SettingsDisclosure>

      </SettingsGroup>
    </SettingsPane>
  );
  return page;
}
