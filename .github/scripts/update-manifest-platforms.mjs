import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/**
 * O MSI e o unico instalador publicado desde 03/10/2026 (o setup NSIS saiu:
 * levava marcacao heuristica no VirusTotal). O manifesto do updater, entao, so
 * carrega a chave `windows-x86_64-msi`.
 *
 * - O tauri-action escreve tambem a chave generica `windows-x86_64` apontando
 *   para o MSI. Ela e a que o updater usa quando o app nao sabe o proprio
 *   formato — o portatil, ou um NSIS antigo — e mandar o MSI para esses
 *   instalaria uma **segunda copia** ao lado da atual. Sai.
 * - Quem instalou pelo setup NSIS deixa de receber atualizacao (decisao do dono,
 *   03/10/2026): o README orienta a instalar o MSI uma vez.
 */

/** Nome fixo do MSI na release: o botao de download do README aponta para ele. */
export const STABLE_MSI_NAME = "MultiAlt-Setup.msi";

/**
 * Um setup só na release (pedido do dono, 03/10/2026): o `MultiAlt_<v>_x64_en-US.msi`
 * que o tauri-action sobe é byte a byte o `MultiAlt-Setup.msi` (o "en-US" é só o
 * idioma da janela do instalador). A cópia com versão sai da release, então o
 * updater baixa o de nome fixo da mesma tag; a assinatura é do conteúdo e vale
 * igual.
 */
export function toStableMsiUrl(url) {
  return url.replace(/\/MultiAlt_[^/]*_x64_en-US\.msi$/, `/${STABLE_MSI_NAME}`);
}

export function msiOnlyPlatforms(platforms) {
  // Com um formato so, o tauri-action pode escrever apenas a chave generica;
  // se ela aponta para um .msi, e a do MSI.
  const msi = platforms?.["windows-x86_64-msi"] ?? platforms?.["windows-x86_64"];
  if (!msi) {
    throw new Error("update manifest has no windows-x86_64-msi entry");
  }
  if (!String(msi.url || "").toLowerCase().endsWith(".msi")) {
    throw new Error(`windows-x86_64-msi must point at an .msi, got ${msi.url}`);
  }
  return { "windows-x86_64-msi": { ...msi, url: toStableMsiUrl(String(msi.url)) } };
}

/**
 * Canais do updater (`update_endpoint` em src-tauri/src/commands/updater.rs).
 * Desde a 3.3.0 (dono, 16/12/2026) ha uma edicao so, e ela escreve os quatro
 * canais: o app novo so consulta `stable`/`beta`, mas toda instalacao antiga
 * continua lendo o endereco dela, inclusive a antiga edicao completa
 * (`stable-nexus-ws`/`beta-nexus-ws`). Os quatro recebem o MESMO instalador,
 * para que toda instalada chegue a edicao unica. Os enderecos estao congelados
 * em src-tauri/src/commands/__contract__/fixtures/legacy_update_endpoints.json
 * (teste: single-edition-migration.test.mjs). Nunca tire um canal daqui.
 */
const EDITION_CHANNELS = {
  standard: ["stable", "beta", "stable-nexus-ws", "beta-nexus-ws"],
};

export const ALL_UPDATE_MANIFEST_CHANNELS = Object.freeze([...EDITION_CHANNELS.standard]);

export function updateManifestChannels(edition) {
  const channels = EDITION_CHANNELS[String(edition || "").toLowerCase()];
  if (!channels) {
    throw new Error(`Unknown release edition "${edition}" (expected standard)`);
  }
  return [...channels];
}

/**
 * Grava o mesmo `latest.json` em `<root>/<canal>/latest.json` para cada canal
 * e devolve os caminhos relativos gravados.
 */
export function writeChannelManifests(rootDir, channels, manifest) {
  if (!Array.isArray(channels) || channels.length === 0) {
    throw new Error("writeChannelManifests needs at least one channel");
  }
  const text = JSON.stringify(manifest, null, 2) + "\n";
  return channels.map((channel) => {
    const dir = join(rootDir, channel);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "latest.json"), text);
    return `${channel}/latest.json`;
  });
}

/**
 * Endereço público e definitivo de um anexo: é o que o app instalado baixa.
 * Rascunho de release guarda os anexos num endereço `untagged-<hash>` que deixa
 * de existir quando a release é publicada; o manifesto nunca pode citá-lo.
 */
export function finalDownloadUrl(repository, tag, name) {
  return `https://github.com/${repository}/releases/download/${tag}/${name}`;
}

/** Reescreve a URL de cada plataforma para o endereço final da release (mesmo nome de arquivo). */
export function withFinalDownloadUrls(platforms, repository, tag) {
  return Object.fromEntries(
    Object.entries(platforms).map(([key, entry]) => {
      const name = decodeURIComponent(String(entry.url).split("?")[0].split("/").pop());
      return [key, { ...entry, url: finalDownloadUrl(repository, tag, name) }];
    })
  );
}

/**
 * Manifesto de uma edição, pronto para gravar: a base (o `latest.json` do
 * tauri-action ou o montado pelo workflow) com a versão da tag, só o MSI, as
 * URLs finais e o texto da release.
 */
export function buildEditionManifest({ base, repository, tag, release }) {
  const manifest = { ...base };
  manifest.version = tag.replace(/^v/, "");
  manifest.platforms = withFinalDownloadUrls(msiOnlyPlatforms(base.platforms), repository, tag);
  manifest.notes = release?.body || base.notes || "";
  manifest.pub_date = base.pub_date || release?.published_at || new Date().toISOString();
  return manifest;
}

/**
 * Refaz o manifesto de uma edição só com o que a release publicada guarda: o
 * MSI e a assinatura dele (o `zz-<msi>.sig`). Serve para reescrever os
 * manifestos depois de uma falha, sem refazer a release. A assinatura da
 * padrão é a do `MultiAlt_<v>_x64_en-US.msi`, que é o mesmo arquivo do
 * `MultiAlt-Setup.msi`.
 */
export function rebuildBaseManifest({ edition, repository, tag, signature, publishedAt }) {
  const core = tag.replace(/^v/, "").replace(/-.*$/, "");
  updateManifestChannels(edition);
  return {
    version: core,
    notes: "",
    pub_date: publishedAt || undefined,
    platforms: { "windows-x86_64-msi": { signature: signature.trim(), url: finalDownloadUrl(repository, tag, STABLE_MSI_NAME) } },
  };
}

/** Nome do anexo com a assinatura que `rebuildBaseManifest` usa. */
export function signatureAssetName(edition, tag) {
  updateManifestChannels(edition);
  const core = tag.replace(/^v/, "").replace(/-.*$/, "");
  return `zz-MultiAlt_${core}_x64_en-US.msi.sig`;
}
