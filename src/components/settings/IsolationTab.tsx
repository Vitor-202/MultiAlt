import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { type UseSettingsReturn } from "../../hooks/useSettings";
import { useTr } from "../../i18n/text";
import { Button } from "../ui/Button";
import { Toggle } from "../ui/Toggle";
import { Select } from "../ui/Select";
import { SectionLabel } from "../ui/SectionLabel";
import {
  ResultText,
  SettingRow,
  SettingsCallout,
  SettingsChip,
  SettingsChoice,
  SettingsChoices,
  SettingsDisclosure,
  SettingsLinkButton,
  SettingsNote,
  SettingsOutput,
  SettingsPane,
} from "./settingsLayout";
import { SettingsGroup } from "./SettingsGroup";

/**
 * Settings › Isolation: o que o app apaga antes de cada launch e a troca do
 * MachineGuid/MAC (docs/features/isolation.md). Tudo grava pelo `useSettings`
 * (`[Isolation]` do INI); os comandos só fazem a prévia, a lista de
 * adaptadores e a volta dos identificadores.
 *
 * Decisões da reescrita B03: abrir a aba não grava nada (D1 — um Light/Medium
 * antigo fica como está e é dito na tela, em vez de virar Full sozinho), o Full
 * diz que limpa Bloxstrap/Fishstrap/Voidstrap (D7) e a troca do MachineGuid
 * avisa que outros programas podem sentir (D15).
 */

interface NetworkAdapter {
  subkey: string;
  description: string;
  currentMac: string | null;
  netCfgInstanceId: string | null;
}

interface WipePreview {
  paths: string[];
  registryKeys: string[];
}

type PreviewState = { kind: "result"; preview: WipePreview } | { kind: "error"; message: string };
type RestoreState = { ok: boolean; text: string };

const ISOLATION = "Isolation";

/** O modo salvo como a tela o vê: os dois que ela oferece, ou um antigo que ela só mostra. */
function readMode(raw: string): { choice: "Off" | "Full" | null; legacy: "Light" | "Medium" | null } {
  const mode = raw.trim().toLowerCase();
  if (mode === "light") return { choice: null, legacy: "Light" };
  if (mode === "medium") return { choice: null, legacy: "Medium" };
  return { choice: mode === "full" ? "Full" : "Off", legacy: null };
}

function adapterLabel(adapter: NetworkAdapter): string {
  return adapter.currentMac ? `${adapter.description} (${adapter.currentMac})` : adapter.description;
}

export function IsolationTab({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const { choice, legacy } = readMode(s.get(ISOLATION, "Mode", "Off"));
  const spoofGuid = s.getBool(ISOLATION, "SpoofMachineGuid");
  const spoofMac = s.getBool(ISOLATION, "SpoofMacAddress");
  // Preservações: ausente = ligada; só "false" desliga.
  const keepFastFlags = s.get(ISOLATION, "PreserveFastFlags", "true") !== "false";
  const keepBasicSettings = s.get(ISOLATION, "PreserveBasicSettings", "true") !== "false";
  const hasBackup =
    s.get(ISOLATION, "BackupMachineGuid").trim() !== "" || s.get(ISOLATION, "BackupAdapterId").trim() !== "";

  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [previewing, setPreviewing] = useState(false);
  const [preview, setPreview] = useState<PreviewState | null>(null);
  const [restoring, setRestoring] = useState(false);
  const [restoreResult, setRestoreResult] = useState<RestoreState | null>(null);
  const [adapters, setAdapters] = useState<NetworkAdapter[]>([]);
  const [loadingAdapters, setLoadingAdapters] = useState(false);

  const loadAdapters = async () => {
    setLoadingAdapters(true);
    try {
      setAdapters(await invoke<NetworkAdapter[]>("isolation_list_adapters"));
    } catch {
      setAdapters([]);
    } finally {
      setLoadingAdapters(false);
    }
  };

  // A lista só interessa com a troca de MAC ligada.
  useEffect(() => {
    if (spoofMac && adapters.length === 0) void loadAdapters();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [spoofMac]);

  const runPreview = async () => {
    setPreviewing(true);
    try {
      const result = await invoke<WipePreview>("isolation_dry_run", {
        mode: legacy ?? choice ?? "Off",
        spoofMachineGuid: spoofGuid,
        spoofMac,
        targetAdapter: s.get(ISOLATION, "TargetAdapter"),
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

  const restoreIdentifiers = async () => {
    setRestoring(true);
    setRestoreResult(null);
    try {
      await invoke("isolation_restore_network_identifiers");
      setRestoreResult({ ok: true, text: t("Original network identifiers restored") });
      await s.load();
    } catch (error) {
      setRestoreResult({ ok: false, text: String(error) });
    } finally {
      setRestoring(false);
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
          "Isolation keeps each account's Roblox data and this PC's identifiers separate. Full clears Roblox's local data before each launch, and the identifiers below can be changed and restored from a backup. It only changes data on your PC."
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

      </SettingsGroup>
      <SettingsGroup id="isolation-hardware" title={t("Hardware Identifiers")} description={t("Change this PC's hardware identifiers, separately from cleanup. The originals are backed up so you can restore them at any time.")}>
      <Toggle
        label={
          <>
            {"Change MachineGuid"}
            <SettingsChip inline>{"Requires UAC"}</SettingsChip>
          </>
        }
        description="Gives Windows a new MachineGuid (HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid) before each launch. The original is backed up, and Restore puts it back."
        checked={spoofGuid}
        onChange={(value) => s.setBool(ISOLATION, "SpoofMachineGuid", value)}
      />
      <SettingsNote>
        {t(
          "Other programs that use the MachineGuid (licenses, some security tools) may ask you to activate or sign in again. Restore puts the original back."
        )}
      </SettingsNote>
      <Toggle
        label={
          <>
            {"Change MAC address"}
            <SettingsChip inline>{"Briefly interrupts network"}</SettingsChip>
          </>
        }
        description="Gives the selected network adapter a new MAC address before each launch (it sets NetworkAddress and restarts the adapter, so the network drops for a moment). The original is backed up, and Restore puts it back."
        checked={spoofMac}
        onChange={(value) => s.setBool(ISOLATION, "SpoofMacAddress", value)}
      />
      <SettingRow
        label={t("Restore original network identifiers")}
        description={
          hasBackup
            ? t("Reverts MachineGuid and MAC address to the values captured before the first change")
            : t("No backups stored yet. Turn on a device identifier option and launch once to capture originals.")
        }
        control={
          <Button
            size="sm"
            aria-label={t("Restore original network identifiers")}
            disabled={!hasBackup || restoring}
            onClick={() => void restoreIdentifiers()}
          >
            {restoring ? t("Restoring...") : t("Restore")}
          </Button>
        }
        below={restoreResult ? <ResultText ok={restoreResult.ok}>{restoreResult.text}</ResultText> : undefined}
      />

      <SettingsDisclosure open={advancedOpen} onToggle={() => setAdvancedOpen((open) => !open)} label={t("Advanced")}>
        {spoofMac ? (
          <SettingRow
            label={t("Target adapter")}
            control={
              <Select
                ariaLabel="Target adapter"
                value={s.get(ISOLATION, "TargetAdapter")}
                options={[
                  { value: "", label: "Primary active adapter" },
                  ...adapters.map((adapter) => ({ value: adapter.subkey, label: adapterLabel(adapter) })),
                ]}
                onChange={(value) => void s.set(ISOLATION, "TargetAdapter", value)}
              />
            }
            below={
              <SettingsLinkButton disabled={loadingAdapters} onClick={() => void loadAdapters()}>
                {loadingAdapters ? t("Loading...") : t("Refresh adapter list")}
              </SettingsLinkButton>
            }
          />
        ) : null}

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
