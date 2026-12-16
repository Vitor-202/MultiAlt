// Cola da release com ela em RASCUNHO (draft). A release só fica
// visível quando o workflow inteiro deu certo: ela nasce como rascunho, recebe
// todos os anexos, e só no fim vira pública; os manifestos do updater são
// escritos depois disso (generate-update-manifest.mjs).
//
// Por que não `gh release ...`: rascunho não tem tag no git até ser publicado, e
// `gh release view/upload <tag>` procura pela tag (o endpoint `releases/tags/{tag}`
// não devolve rascunhos). Aqui a release é achada na lista (`GET /releases`, que
// mostra rascunhos para quem tem escrita) e tudo é feito pelo id.
//
// Uso (CLI, rodado pelo workflow com `bun`): `bun .github/scripts/release-draft.mjs <comando> [args]`
//   discard-draft          apaga rascunho(s) com esta tag, deixado(s) por uma execução que falhou
//   create-draft           cria o rascunho da tag (RELEASE_TITLE, RELEASE_BODY_FILE, GITHUB_SHA)
//   discard-other-drafts   apaga rascunhos de outras tags
//   wait-draft             espera o rascunho aparecer na API
//   upload <arquivo...>    sobe anexos ao rascunho (troca o de mesmo nome)
//   save-asset <nome> <saida>  grava um anexo (só `latest.json` ou `.sig`) em um arquivo local
//   sigs-to-bottom         renomeia as assinaturas para `zz-...` (vão para o fim da lista)
//   cleanup                tira do rascunho a cópia do MSI com versão e o latest.json do tauri-action
//   publish                rascunho -> pública, marcada como latest, sem pré-lançamento
//
// Entradas: GH_TOKEN (ou GITHUB_TOKEN), GITHUB_REPOSITORY, RELEASE_TAG; publish usa
// GITHUB_SHA. A conferência dos anexos publicados (`verifyPublished`) é chamada pelo `release:launch`.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";

const API = "https://api.github.com";
const UPLOADS = "https://uploads.github.com";

/** Só o que o updater precisa pode ser baixado daqui: o contador de downloads da release é o número que o dono acompanha. */
export function isDownloadAllowed(name) {
  return name === "latest.json" || name.endsWith(".sig");
}

/** Rascunhos com esta tag. Só rascunho: release publicada nunca entra aqui. */
export function draftsWithTag(releases, tag) {
  return releases.filter((r) => r.draft === true && r.tag_name === tag);
}

/** O rascunho mais novo com a tag, ou erro. */
export function pickDraft(releases, tag) {
  const drafts = draftsWithTag(releases, tag).sort((a, b) => Date.parse(b.created_at) - Date.parse(a.created_at));
  if (drafts.length === 0) throw new Error(`No draft release with tag ${tag}`);
  return drafts[0];
}

/** Anexos que a release publicada precisa ter (nomes), na ordem em que o updater e o README os usam. */
export function requiredAssetNames({ version, publishPortable }) {
  // Um arquivo por edição (29/11/2026): a completa deixou de subir a cópia com a versão no nome.
  const names = ["MultiAlt-Setup.msi", "MultiAlt-Full-Setup.msi"];
  if (publishPortable) names.push(`MultiAlt_${version}_x64_portable.exe`, `MultiAlt_${version}_x64_portable_full.exe`);
  return names;
}

/** Os anexos que a release grátis tem de ter, nem mais nem menos (desde a 3.0.1, a completa é um arquivo só). */
export function expectedAssets(version) {
  return ["MultiAlt-Setup.msi", "MultiAlt-Full-Setup.msi", `zz-MultiAlt_${version}_x64_en-US.msi.sig`, `zz-MultiAlt_${version}_Full-Setup.msi.sig`];
}

/** Anexos que o "cleanup" tira do rascunho. */
export function isCleanupTarget(name) {
  return name === "latest.json" || /^MultiAlt_.*_x64_en-US\.msi$/.test(name);
}

/** Assinaturas que ainda não têm o prefixo `zz-`. */
export function isSignatureToMove(name) {
  return name.endsWith(".sig") && !name.startsWith("zz-");
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Cliente mínimo da API REST do GitHub; `fetchImpl` e `wait` entram nos testes. */
export function createClient({ token, repository, fetchImpl = globalThis.fetch, wait = sleep }) {
  if (!token) throw new Error("GH_TOKEN (or GITHUB_TOKEN) is required");
  if (!repository) throw new Error("GITHUB_REPOSITORY is required");
  const base = {
    Authorization: `Bearer ${token}`,
    Accept: "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
    "User-Agent": "multialt-release",
  };

  async function call(method, url, { headers = {}, body } = {}) {
    const res = await fetchImpl(url, { method, headers: { ...base, ...headers }, body });
    if (!res.ok) {
      // Só o método e o caminho: nunca o cabeçalho de autorização.
      throw new Error(`${method} ${new URL(url).pathname} answered ${res.status}`);
    }
    return res;
  }
  const json = async (method, url, payload) =>
    (await call(method, url, payload === undefined ? {} : { headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) })).json();

  const repoUrl = `${API}/repos/${repository}`;

  return {
    /** Todas as releases (rascunhos inclusos, para quem tem escrita). */
    async listReleases() {
      const all = [];
      for (let page = 1; page <= 20; page++) {
        const batch = await json("GET", `${repoUrl}/releases?per_page=100&page=${page}`);
        all.push(...batch);
        if (batch.length < 100) break;
      }
      return all;
    },
    getRelease: (id) => json("GET", `${repoUrl}/releases/${id}`),
    /** Release publicada pela tag (rascunho não aparece aqui, de propósito). */
    getPublishedByTag: (tag) => json("GET", `${repoUrl}/releases/tags/${encodeURIComponent(tag)}`),
    deleteRelease: (id) => call("DELETE", `${repoUrl}/releases/${id}`),
    /** Troca campos de uma release (o texto do rascunho antes de publicar). */
    updateRelease: (id, payload) => json("PATCH", `${repoUrl}/releases/${id}`, payload),
    deleteAsset: (assetId) => call("DELETE", `${repoUrl}/releases/assets/${assetId}`),
    renameAsset: (assetId, name) => json("PATCH", `${repoUrl}/releases/assets/${assetId}`, { name }),
    /** Cria um rascunho (a tag só nasce ao publicar, no commit dado por `target_commitish`). */
    createRelease: (payload) => json("POST", `${repoUrl}/releases`, payload),
    publish: (id, { sha, tag }) =>
      json("PATCH", `${repoUrl}/releases/${id}`, {
        // Sempre com a tag: sem ela o GitHub pode escolher outra (lição da v3.0.0).
        ...(tag ? { tag_name: tag } : {}),
        draft: false,
        prerelease: false,
        make_latest: "true",
        // Só vale se a tag ainda não existir: é ela que cria a tag no commit certo ao publicar.
        ...(sha ? { target_commitish: sha } : {}),
      }),
    /** Sobe um arquivo; um anexo de mesmo nome é trocado. */
    async uploadAsset(release, file) {
      const name = path.basename(file);
      const current = await this.getRelease(release.id);
      for (const asset of current.assets ?? []) {
        if (asset.name === name) await this.deleteAsset(asset.id);
      }
      await call("POST", `${UPLOADS}/repos/${repository}/releases/${release.id}/assets?name=${encodeURIComponent(name)}`, {
        headers: { "Content-Type": "application/octet-stream" },
        body: readFileSync(file),
      });
    },
    /** Baixa um anexo permitido (`isDownloadAllowed`); o redirecionamento é seguido sem o token. */
    async downloadAsset(asset) {
      if (!isDownloadAllowed(asset.name)) throw new Error(`Refusing to download ${asset.name}: only latest.json and signatures`);
      const url = `${repoUrl}/releases/assets/${asset.id}`;
      const first = await fetchImpl(url, { method: "GET", headers: { ...base, Accept: "application/octet-stream" }, redirect: "manual" });
      if (first.status >= 300 && first.status < 400 && first.headers.get("location")) {
        const res = await fetchImpl(first.headers.get("location"), { method: "GET" });
        if (!res.ok) throw new Error(`Download of ${asset.name} answered ${res.status}`);
        return Buffer.from(await res.arrayBuffer());
      }
      if (!first.ok) throw new Error(`Download of ${asset.name} answered ${first.status}`);
      return Buffer.from(await first.arrayBuffer());
    },
    /** HEAD (não conta como download) com algumas tentativas: o GitHub demora um pouco para servir o anexo novo. */
    async headOk(url, { attempts = 10, delayMs = 6000 } = {}) {
      let last = "no answer";
      for (let i = 1; i <= attempts; i++) {
        try {
          const res = await fetchImpl(url, { method: "HEAD", redirect: "follow", headers: { "User-Agent": base["User-Agent"] } });
          if (res.ok) return true;
          last = String(res.status);
        } catch (error) {
          last = error.message;
        }
        if (i < attempts) await wait(delayMs);
      }
      console.error(`${url} did not answer (last: ${last})`);
      return false;
    },
    wait,
  };
}

/** Texto (assinatura ou latest.json) de um anexo do rascunho/da release, pelo nome. */
export async function readAssetText(client, release, name) {
  const asset = (release.assets ?? []).find((a) => a.name === name);
  if (!asset) throw new Error(`Release ${release.tag_name} has no asset ${name}`);
  return (await client.downloadAsset(asset)).toString("utf8");
}

// --- Comandos ------------------------------------------------------------

export async function discardDraft(client, tag, log = console.log) {
  const drafts = draftsWithTag(await client.listReleases(), tag);
  if (drafts.length === 0) return log(`No leftover draft for ${tag}`);
  for (const draft of drafts) {
    // Defesa dupla: `draftsWithTag` já só devolve rascunhos.
    if (draft.draft !== true) throw new Error("Refusing to delete a published release");
    await client.deleteRelease(draft.id);
    log(`Deleted leftover draft ${draft.id} for ${tag}`);
  }
}

/**
 * O `discard-draft` (herdado do antigo workflow único): apaga a sobra de uma execução anterior, mas NUNCA uma prateleira
 * do Preparar (a marca no texto). Com prateleira na tag, para: lançar (`release:launch`) ou descartar
 * (`release:discard`) é decisão do dono.
 */
export async function discardDraftForRelease(client, tag, log = console.log) {
  const shelf = draftsWithTag(await client.listReleases(), tag).filter((d) => String(d.body ?? "").includes(SHELF_MARKER));
  if (shelf.length > 0) {
    throw new Error(`A prepared shelf exists for ${tag}: launch it or discard it from the Prepare tools; the Release workflow never deletes it.`);
  }
  return discardDraft(client, tag, log);
}

/** Cria o rascunho da tag no commit `sha`, depois de apagar o que uma execução anterior deixou com a mesma tag. */
export async function createDraft(client, { tag, name, body, sha }, log = console.log) {
  await discardDraft(client, tag, log);
  const made = await client.createRelease({
    tag_name: tag,
    name,
    body,
    draft: true,
    prerelease: false,
    ...(sha ? { target_commitish: sha } : {}),
  });
  log(`Created draft ${made.id} for ${tag}`);
  return made;
}

/** Marca no texto do rascunho que ele é uma prateleira do Preparar (e não de um Release em andamento). */
export const SHELF_MARKER = "<!-- release-shelf -->";

/** Apaga as prateleiras velhas, de outra tag (sobra de ensaio). Nunca toca release publicada nem rascunho que não seja prateleira. */
export async function discardDraftsExcept(client, keepTag, log = console.log) {
  const others = (await client.listReleases()).filter((r) => r.draft === true && r.tag_name !== keepTag && String(r.body ?? "").includes(SHELF_MARKER));
  if (others.length === 0) return log("No other shelf drafts");
  for (const draft of others) {
    if (draft.draft !== true) throw new Error("Refusing to delete a published release");
    await client.deleteRelease(draft.id);
    log(`Deleted draft ${draft.id} (${draft.tag_name})`);
  }
}

/** SHA-256 de cada anexo, como a API informa (hex sem o prefixo). Nunca baixa o arquivo: o contador de downloads é do dono. */
export function assetDigests(release) {
  const digests = {};
  for (const asset of release.assets ?? []) {
    const m = /^sha256:([0-9a-f]+)$/i.exec(asset.digest ?? "");
    if (!m) throw new Error(`Asset ${asset.name} has no sha256 digest in the API answer`);
    digests[asset.name] = m[1].toLowerCase();
  }
  return digests;
}

export async function waitDraft(client, tag, { attempts = 20, delayMs = 3000, log = console.log } = {}) {
  for (let i = 1; i <= attempts; i++) {
    const releases = await client.listReleases();
    if (draftsWithTag(releases, tag).length > 0) return log(`Draft release found (try ${i})`);
    if (i < attempts) await client.wait(delayMs);
  }
  throw new Error(`Draft release ${tag} did not show up`);
}

async function currentDraft(client, tag) {
  return pickDraft(await client.listReleases(), tag);
}

/** O rascunho recém-criado pode demorar a aparecer na listagem: tenta de novo antes de desistir. */
async function currentDraftWithRetry(client, tag, { attempts = 6, delayMs = 2000 } = {}) {
  let last;
  for (let i = 0; i < attempts; i += 1) {
    try {
      return await currentDraft(client, tag);
    } catch (error) {
      last = error;
      if (i < attempts - 1) await new Promise((resolve) => setTimeout(resolve, delayMs));
    }
  }
  throw last;
}

export async function uploadFiles(client, tag, files, retry = {}) {
  const draft = await currentDraftWithRetry(client, tag, retry);
  for (const file of files) {
    await client.uploadAsset(draft, file);
    console.log(`Uploaded ${path.basename(file)}`);
  }
}

export async function saveAsset(client, tag, name, outFile) {
  const draft = await currentDraft(client, tag);
  const text = await readAssetText(client, await client.getRelease(draft.id), name);
  mkdirSync(path.dirname(outFile), { recursive: true });
  writeFileSync(outFile, text);
  console.log(`Saved ${name} to ${outFile}`);
}

/** As assinaturas ficam no fim da lista de arquivos: o nome `zz-` e o reenvio por último fazem isso. */
export async function signaturesToBottom(client, tag, workDir) {
  const draft = await currentDraft(client, tag);
  const release = await client.getRelease(draft.id);
  mkdirSync(workDir, { recursive: true });
  for (const asset of (release.assets ?? []).filter((a) => isSignatureToMove(a.name))) {
    const local = path.join(workDir, `zz-${asset.name}`);
    writeFileSync(local, await client.downloadAsset(asset));
    await client.deleteAsset(asset.id);
    await client.uploadAsset(draft, local);
    console.log(`Moved ${asset.name} to zz-${asset.name}`);
  }
}

/** Falha numa remoção não derruba a release: vira aviso. */
export async function cleanup(client, tag) {
  const draft = await currentDraft(client, tag);
  const release = await client.getRelease(draft.id);
  for (const asset of (release.assets ?? []).filter((a) => isCleanupTarget(a.name))) {
    try {
      await client.deleteAsset(asset.id);
      console.log(`removed ${asset.name}`);
    } catch (error) {
      console.warn(`Could not remove ${asset.name}: ${error.message}`);
    }
  }
}

/** O único ponto que torna a release pública. Antes dele, nada do que o usuário vê mudou. */
export async function publishDraft(client, tag, sha, expectedId = undefined) {
  const draft = await currentDraft(client, tag);
  if (expectedId !== undefined && draft.id !== expectedId) {
    throw new Error(`The newest draft of ${tag} is #${draft.id}, not the draft that was checked (#${expectedId}): nothing was published.`);
  }
  const done = await client.publish(draft.id, { sha, tag });
  if (done.draft !== false) throw new Error(`Release ${tag} is still a draft after publishing`);
  console.log(`Published ${tag}: ${done.html_url ?? ""}`);
}

export async function verifyPublished(client, { repository, tag, version, publishPortable }, options) {
  const published = await client.getPublishedByTag(tag);
  if (published.draft) throw new Error(`Release ${tag} is still a draft`);
  const present = new Set((published.assets ?? []).map((a) => a.name));
  const names = requiredAssetNames({ version, publishPortable });
  const missing = names.filter((n) => !present.has(n));
  if (missing.length > 0) throw new Error(`Published release ${tag} lacks: ${missing.join(", ")}`);
  const bad = [];
  for (const name of names) {
    const url = `https://github.com/${repository}/releases/download/${tag}/${name}`;
    if (!(await client.headOk(url, options))) bad.push(name);
  }
  if (bad.length > 0) throw new Error(`These assets do not answer: ${bad.join(", ")}`);
  console.log(`All ${names.length} assets of ${tag} answer`);
}

// --- CLI -----------------------------------------------------------------

async function main(argv) {
  const [command, ...args] = argv;
  const repository = process.env.GITHUB_REPOSITORY;
  const tag = process.env.RELEASE_TAG?.trim();
  if (!tag) throw new Error("RELEASE_TAG is required");
  const client = createClient({ token: process.env.GH_TOKEN ?? process.env.GITHUB_TOKEN ?? "", repository });
  switch (command) {
    case "discard-draft": return discardDraftForRelease(client, tag);
    case "create-draft":
      return createDraft(client, {
        tag,
        name: process.env.RELEASE_TITLE,
        body: readFileSync(process.env.RELEASE_BODY_FILE, "utf8"),
        sha: process.env.GITHUB_SHA,
      });
    case "discard-other-drafts": return discardDraftsExcept(client, tag);
    case "wait-draft": return waitDraft(client, tag);
    case "upload": return uploadFiles(client, tag, args);
    case "save-asset": return saveAsset(client, tag, args[0], args[1]);
    case "sigs-to-bottom": return signaturesToBottom(client, tag, "release-assets/sigs");
    case "cleanup": return cleanup(client, tag);
    case "publish": return publishDraft(client, tag, process.env.GITHUB_SHA);
    default:
      throw new Error(`Unknown command: ${command ?? "(none)"}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
