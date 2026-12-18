/** Release channel of a manifest: the app always reads `beta`, which also looks at `stable`. */
export type UpdaterReleaseChannel = "stable" | "beta";
/**
 * The free edition, as the update manifests name it. Since 3.3.0 there is one
 * edition (owner, 16/12/2026); the old complete edition (`nexus-ws`) is gone and
 * every name it had reads as this one.
 */
export type UpdaterFeatureChannel = "standard";
/**
 * O canal de release que o app usa. Settings › Updates não oferece mais Beta ×
 * Stable (pedido do dono, 14/11/2026): quem tinha escolhido `stable` ficaria
 * preso nele, sem saída, e o release sai no `beta` por padrão. O `beta` olha
 * também o `stable` e fica com a mais nova (`select_preferred_update` no
 * updater.rs), então ninguém perde versão. O `UpdaterReleaseChannel` do INI
 * fica onde está, ignorado.
 */
export const UPDATER_RELEASE_CHANNEL: UpdaterReleaseChannel = "beta";

export type ProEdition = "pro";
export type AppEdition = UpdaterFeatureChannel | ProEdition;

export function isProEdition(edition: AppEdition): edition is ProEdition {
  return edition === "pro";
}

/** Os nomes antigos das PRO (as duas edições até a 3.2.x e os apelidos do backend). */
const PRO_ALIASES = new Set(["pro", "pro-standard", "pro-full", "pro-nexus-ws"]);

/** A edição que o backend diz estar rodando (`get_running_feature_channel`), sem perder a PRO. */
export function normalizeAppEdition(value: string | null | undefined): AppEdition {
  return PRO_ALIASES.has((value ?? "").toLowerCase()) ? "pro" : "standard";
}

/** Lower case, no trim: only the exact word `stable` picks the stable channel. */
export function normalizeUpdaterReleaseChannel(raw: string | null | undefined): UpdaterReleaseChannel {
  return (raw ?? "").toLowerCase() === "stable" ? "stable" : "beta";
}

/** The free vocabulary only: there is one free edition, whatever the old setting says. */
export function normalizeUpdaterFeatureChannel(_raw: string | null | undefined): UpdaterFeatureChannel {
  return "standard";
}

/** localStorage key holding the version the person chose to skip on this pair of channels. */
export function getUpdaterSkipVersionKey(release: UpdaterReleaseChannel, feature: UpdaterFeatureChannel): string {
  return ["skipped-update-version", release, feature].join(":");
}
