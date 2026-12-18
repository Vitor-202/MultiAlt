/**
 * Contrato B16 para `src/types.ts`: os valores exportados (funções e
 * constantes) e o formato dos tipos herdados que viajam pelo IPC ou pelo
 * `AccountData.json` (`Account`, `ThemeData`, `PlatformCapabilities`,
 * `ThumbnailData`, `ParsedGroup`). O comportamento das funções herdadas
 * (`parseGroupName`, `timeAgo`, `getFreshnessColor`) já está preso em
 * `src/types.test.ts`; aqui só os pontos que a reescrita não pode mexer.
 */
import { describe, expect, it } from "vitest";
import * as typesModule from "../../types";
import {
  getFreshnessColor,
  parseGroupName,
  timeAgo,
  type Account,
  type ParsedGroup,
  type PlatformCapabilities,
  type ThemeData,
  type ThemeFontSpec,
  type ThumbnailData,
} from "../../types";

/** O `tsc` confere os dois sentidos (campo a mais ou a menos quebra). */
// A-03 (19/11/2026): `SecurityToken` e `Password` saíram do que a tela recebe;
// no lugar vêm os três indicadores.
const ACCOUNT_FIELDS: Record<keyof Account, true> = {
  Valid: true,
  HasCookie: true,
  HasPassword: true,
  PasswordHistoryCount: true,
  Username: true,
  LastUse: true,
  Alias: true,
  Description: true,
  Group: true,
  UserID: true,
  Fields: true,
  LastAttemptedRefresh: true,
  BrowserTrackerID: true,
  HumanCheckAt: true,
  LastCheck: true,
};

const THEME_FIELDS: Record<keyof ThemeData, true> = {
  accounts_background: true,
  accounts_foreground: true,
  buttons_background: true,
  buttons_foreground: true,
  buttons_border: true,
  toggle_on_background: true,
  toggle_off_background: true,
  toggle_knob_background: true,
  forms_background: true,
  forms_foreground: true,
  textboxes_background: true,
  textboxes_foreground: true,
  textboxes_border: true,
  label_background: true,
  label_foreground: true,
  label_transparent: true,
  dark_top_bar: true,
  show_headers: true,
  light_images: true,
  button_style: true,
  accent_color: true,
  font_sans: true,
  font_mono: true,
};

const CAPABILITY_FIELDS: Record<keyof PlatformCapabilities, true> = {
  os: true,
  sessionType: true,
  preferredRunner: true,
  detectedRunner: true,
  runnerPath: true,
  supportsSingleLaunch: true,
  supportsMultiLaunch: true,
  supportsWatcher: true,
  supportsWatcherMemory: true,
  supportsWindowControls: true,
  supportsBotting: true,
  supportsUpdater: true,
  supportsClientSettings: true,
  supportsLiveAudio: true,
  supportsMemoryTrim: true,
  reasons: true,
  warnings: true,
};

const THUMBNAIL_FIELDS: Record<keyof ThumbnailData, true> = { targetId: true, imageUrl: true, state: true };
const GROUP_FIELDS: Record<keyof ParsedGroup, true> = { key: true, displayName: true, sortKey: true, accounts: true };
const FONT_FIELDS: Record<keyof ThemeFontSpec, true> = { source: true, family: true, fallbacks: true, google: true, local: true };

describe("B16 — types.ts", () => {
  it("exporta exatamente estes valores", () => {
    expect(Object.keys(typesModule).sort()).toEqual(
      [
        "ACCOUNT_OVERRIDE_FIELDS",
        "ACCOUNT_SAVE_FAILURE_EVENT",
        "AGED_AFTER_DAYS",
        "AGED_COLOR_FROM",
        "AGED_COLOR_TO",
        "EMPTY_ACCOUNT_LAUNCH_OVERRIDES",
        "MAIN_ACCOUNT_FIELD",
        "MAX_ALIAS_LENGTH",
        "MODERATED_GROUP",
        "VAULT_KEY_WARNING_EVENT",
        "collectGroupNames",
        "getFreshnessColor",
        "groupLabel",
        "isMainAccount",
        "orderGroupKeys",
        "parseAccountDate",
        "parseGroupName",
        "parseGroupOrder",
        "readAccountLaunchOverrides",
        "serializeGroupOrder",
        "timeAgo",
        "writeAccountLaunchOverrides",
      ].sort()
    );
  });

  it("constantes que são dado (evento do backend, grupo gravado, teto do apelido)", () => {
    expect(typesModule.VAULT_KEY_WARNING_EVENT).toBe("vault-key-warning-changed");
    expect(typesModule.MODERATED_GROUP).toBe("moderadas");
    expect(typesModule.MAX_ALIAS_LENGTH).toBe(240);
    expect(typesModule.AGED_AFTER_DAYS).toBe(20);
  });

  it("os campos dos tipos que viajam pelo IPC", () => {
    expect(Object.keys(ACCOUNT_FIELDS)).toHaveLength(15);
    expect(Object.keys(THEME_FIELDS)).toHaveLength(23);
    expect(Object.keys(CAPABILITY_FIELDS)).toHaveLength(17);
    expect(Object.keys(THUMBNAIL_FIELDS)).toHaveLength(3);
    expect(Object.keys(GROUP_FIELDS)).toHaveLength(4);
    expect(Object.keys(FONT_FIELDS)).toHaveLength(5);
  });

  it("parseGroupName: o número inteiro do começo ordena e some do nome; sem número, 999999", () => {
    expect(parseGroupName("10 Main")).toEqual({ sortKey: 10, displayName: "Main" });
    expect(parseGroupName("2024 Alts")).toEqual({ sortKey: 2024, displayName: "Alts" });
    expect(parseGroupName("42")).toEqual({ sortKey: 42, displayName: "42" });
    expect(parseGroupName("Farm")).toEqual({ sortKey: 999999, displayName: "Farm" });
  });

  it("timeAgo: vazio é 'never' e o futuro é 'just now'", () => {
    expect(timeAgo("")).toBe("never");
    expect(timeAgo(new Date(Date.now() + 60_000).toISOString())).toBe("just now");
    expect(timeAgo(new Date(Date.now() - 3 * 86_400_000).toISOString())).toBe("3d");
  });

  it("getFreshnessColor: nada antes de 20 dias; âmbar em 20; laranja de 30 em diante", () => {
    const daysAgo = (d: number) => new Date(Date.now() - d * 86_400_000).toISOString();
    expect(getFreshnessColor("")).toBeNull();
    expect(getFreshnessColor(daysAgo(19))).toBeNull();
    expect(getFreshnessColor(daysAgo(20.0001))).toBe("rgb(255,204,77)");
    expect(getFreshnessColor(daysAgo(45))).toBe("rgb(249,115,22)");
  });
});
