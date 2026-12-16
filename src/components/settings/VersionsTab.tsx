import { Package } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { shortHash, type VersionEntry } from "./versions/versionsShared";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState, useCallback } from "react";
import { NumberField } from "../ui/NumberField";
import { type UseSettingsReturn } from "../../hooks/useSettings";
import { Select } from "../ui/Select";
import { useStore } from "../../store";
import { Toggle } from "../ui/Toggle";
import { useTr } from "../../i18n/text";
import { Button } from "../ui/Button";
import { SettingRow, SettingsPane } from "./settingsLayout";
import { VersionUpdateCheck } from "./versions/VersionUpdateCheck";
import { ExecutorVersion, VersionFolder, versionIdOf, versionName } from "./versions/ExecutorVersion";
import { SettingsGroup } from "./SettingsGroup";

/**
 * Settings › Versions: a versão do Roblox que todas as contas abrem, a lista
 * das instaladas pelo app (o diálogo "Roblox Versions" faz o resto) e o
 * download. Chaves em `[Versions]`; ver docs/features/roblox-versions.md.
 *
 * D1 da reescrita B04: `ShowPreReleaseVersions` e `PreferOldJoinForVersioned`
 * não são lidos por nada no backend e saíram da tela (as chaves gravadas ficam
 * no INI).
 */
export function VersionsTab({ s }: { s: UseSettingsReturn }) {
  const [installed, setInstalled] = useState<VersionEntry[]>([]);
  const store = useStore();
  const t = useTr();

  const reload = useCallback(async () => {
    try {
      setInstalled(await invoke<VersionEntry[]>("versions_list_installed"));
    } catch {
      // Fica a lista que já estava na tela.
    }
  }, []);

  // `s.load` é estável (useCallback sem dependências).
  const reloadSettings = s.load;

  useEffect(() => {
    void reload();
    const onVisible = () => {
      if (!document.hidden) void reload();
    };
    document.addEventListener("visibilitychange", onVisible);
    const stops: Array<() => void> = [];
    let gone = false;
    const keep = (unlisten: () => void) => {
      if (gone) unlisten();
      else stops.push(unlisten);
    };
    void listen<{ stage?: string }>("version-install-progress", (event) => {
      if (event.payload?.stage === "ready") void reload();
    }).then(keep);
    // O backend mudou o catálogo ou o padrão por outro caminho (o diálogo
    // "Roblox Versions", o aviso de versão velha do launch): relê a lista e o
    // `DefaultVersion`, senão o seletor mostra uma versão que já saiu.
    void listen("versions-changed", () => {
      void reload();
      void reloadSettings();
    }).then(keep);
    return () => {
      gone = true;
      document.removeEventListener("visibilitychange", onVisible);
      for (const stop of stops) stop();
    };
  }, [reload, reloadSettings]);

  const choices = [
    { value: "", label: "Roblox official install" },
    ...installed.map((v) => ({
      value: `${v.channel}:${v.versionHash}`,
      // Com o número, o hash curto fica como texto secundário; linha antiga sem número: só o hash.
      label:
        v.userLabel ??
        (v.displayVersion
          ? `${v.channel} · ${v.displayVersion} (${shortHash(v.versionHash)})`
          : `${v.channel} · ${shortHash(v.versionHash)}`),
    })),
  ];

  const kept = installed.filter((v) => v.keepOutdated);

  // Desfaz o "manter esta versão": o launch volta a perguntar quando ela ficar velha.
  const stopKeeping = async (version: VersionEntry) => {
    try {
      await invoke("versions_set_keep_outdated", { versionId: versionIdOf(version), keep: false });
    } catch (error) {
      store.addToast(String(error));
    }
    await reload();
  };

  // O padrão vai pelo comando próprio (que apara e grava), nunca por `update_setting`.
  const chooseDefault = async (value: string) => {
    try {
      await invoke("versions_set_default", { versionId: value || null });
    } catch (error) {
      store.addToast(String(error));
    }
    await s.load();
  };

  return (
    <SettingsPane>
      <SettingsGroup id="versions-default" title={t("Default Roblox version")} description={t("Launch every account with this version unless an account has its own override. Pick 'Roblox official install' to use the version Roblox installs itself.")}>
      <SettingRow
        label={t("Default")}
        control={
          <Select
            ariaLabel="Default"
            value={s.get("Versions", "DefaultVersion", "")}
            options={choices}
            onChange={(value) => void chooseDefault(value)}
          />
        }
      />
      <VersionUpdateCheck installed={installed}>
        {({ button, results }) => (
          <SettingRow
            label={t("Installed versions")}
            control={
              <div className="flex items-center gap-2">
                {button}
                <Button size="sm" aria-label={t("Manage installed versions")} onClick={() => store.setVersionsDialogOpen(true)}>
                  <Package size={14} aria-hidden="true" />
                  {t("Manage")}
                </Button>
              </div>
            }
            below={results}
          />
        )}
      </VersionUpdateCheck>

      {kept.map((version) => (
        <SettingRow
          key={versionIdOf(version)}
          testId="kept-version"
          label={t("{{name}}: kept on purpose", { name: versionName(version) })}
          description={t(
            "Opens without asking, launch and Auto Rejoin, even when Roblox has a newer version. Roblox has banned accounts for old versions."
          )}
          control={
            <Button size="sm" onClick={() => void stopKeeping(version)}>
              {t("Stop keeping")}
            </Button>
          }
          below={<VersionFolder path={version.installPath} />}
        />
      ))}
      <ExecutorVersion
        installed={installed}
        onChanged={async () => {
          await reload();
          await s.load();
        }}
      />

      </SettingsGroup>
      <SettingsGroup id="versions-downloader" title={t("Downloader")}>
      <NumberField
        label="Max parallel downloads"
        value={s.getNumber("Versions", "MaxParallelDownloads", 4)}
        min={1}
        max={8}
        onChange={(value) => s.setNumber("Versions", "MaxParallelDownloads", value)}
      />
      <Toggle
        label="Allow launching on an already open version"
        description="With clients open on different Roblox versions, each launch asks before opening. On: an account opens without asking when its version already has a client open."
        checked={s.getBool("Versions", "AllowLaunchOnOpenVersion")}
        onChange={(value) => s.setBool("Versions", "AllowLaunchOnOpenVersion", value)}
      />
      <Toggle
        label="Open outdated versions without asking"
        description="Off: before opening a version older than the current Roblox, MultiAlt asks, and Auto Rejoin opens the current one. Roblox has banned accounts for using old versions, and an old build can make Roblox's own installer run, which closes every open client."
        checked={s.getBool("Versions", "AllowOutdated")}
        onChange={(value) => s.setBool("Versions", "AllowOutdated", value)}
      />

      <p className="set-heading-hint">
        {t("Version numbers and dates from Roblox.")}
      </p>
      </SettingsGroup>
    </SettingsPane>
  );
}
