import type { UseSettingsReturn } from "../../../hooks/useSettings";
import { Select } from "../../ui/Select";
import { TextField } from "../../ui/TextField";
import { Toggle } from "../../ui/Toggle";
import { useTr } from "../../../i18n/text";
import { SettingRow } from "../settingsLayout";

/** Valores de `General.RobloxBuildSource` (`bootstrapper_versions_dir`). */
const BUILD_SOURCE_OPTIONS = [
  { value: "", label: "Official (downloaded by the app)" },
  { value: "Bloxstrap", label: "Bloxstrap" },
  { value: "Corestrap", label: "Corestrap" },
  { value: "Fishstrap", label: "Fishstrap" },
  { value: "Voidstrap", label: "Voidstrap" },
  { value: "Froststrap", label: "Froststrap" },
  { value: "custom", label: "Another bootstrapper (pick its folder)" },
];

/**
 * `General.RobloxBuildSource` (platform/windows/core.rs,
 * `bootstrapper_versions_dir`): pedido do Discord, 05/11/2026. O exe do
 * bootstrapper nunca roda (ele fecha os clientes ao se atualizar): o app abre o
 * RobloxPlayerBeta.exe da pasta Versions dele. Nas duas builds (voltou a ser
 * grátis em 12/11/2026). Pasta que sumiu ou sem a build atual: o launch abre a
 * build oficial, em silêncio (regra nº 1).
 */
export function BootstrapperBuildSetting({ s }: { s: UseSettingsReturn }) {
  const t = useTr();
  const savedSource = s.get("General", "RobloxBuildSource", "");
  // Nome digitado à mão no INI que a tela não conhece conta como oficial (é o
  // que o backend faz).
  const buildSource = BUILD_SOURCE_OPTIONS.some((o) => o.value === savedSource) ? savedSource : "";
  return (
    <>
      {/* `General.LaunchThroughBootstrapper` (platform/windows/protocol_handler.rs). */}
      <Toggle
        checked={s.get("General", "LaunchThroughBootstrapper", "false") === "true"}
        onChange={(on) => s.setBool("General", "LaunchThroughBootstrapper", on)}
        label="Launch through the default bootstrapper"
        description="Opens accounts with the bootstrapper Windows uses for Roblox (Fishstrap, Bloxstrap...), with its own screen, updates and integrations. If it updates Roblox, it can close the clients already open."
      />
      <SettingRow
        label={t("Roblox build")}
        description={t(
          "Open accounts with the Roblox installed by a bootstrapper, with its mods and FastFlags. The bootstrapper itself never runs. If it doesn't have the current Roblox version yet, the regular build opens and the Console says so."
        )}
        control={
          <Select
            ariaLabel="Roblox build"
            value={buildSource}
            options={BUILD_SOURCE_OPTIONS}
            onChange={(value) => s.set("General", "RobloxBuildSource", value)}
            className="set-select"
          />
        }
      />
      {buildSource === "custom" && (
        <TextField
          value={s.get("General", "RobloxBuildSourcePath", "")}
          onChange={(v) => s.set("General", "RobloxBuildSourcePath", v)}
          label="Bootstrapper folder"
          // `{}` para o escape ser processado uma vez: uma barra por nível,
          // igual à chave do catálogo (sem as barras dobradas, o exemplo saía
          // "C:UsersyouAppData...").
          placeholder={"C:\\Users\\you\\AppData\\Local\\Voidstrap"}
        />
      )}
    </>
  );
}
