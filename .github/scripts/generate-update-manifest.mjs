// Publica os `latest.json` do updater no ramo órfão `update-manifests`: os
// QUATRO canais (stable, beta e os antigos stable-nexus-ws e beta-nexus-ws da
// edição completa que saiu na 3.3.0), todos com o instalador da edição única,
// num commit só, num push só. O app consulta
// raw.githubusercontent.com/<repo>/update-manifests/<canal>/latest.json.
//
// Roda no fim da release, DEPOIS de a release ser publicada e de os
// anexos responderem: um manifesto que aponta para um rascunho daria 404 em
// todo app instalado. Por isso as URLs são sempre as finais
// (`releases/download/<tag>/<arquivo>`), nunca as `untagged-...` do rascunho.
//
// Entradas: RELEASE_TAG, GITHUB_REPOSITORY e GH_TOKEN/GITHUB_TOKEN.
// Opcional: RELEASE_MANIFEST_STANDARD_PATH (o manifesto que o workflow
// guardou). Sem ele, o manifesto é refeito só com o
// que a release publicada guarda (a assinatura do MSI, `zz-*.sig`) — é assim
// que se reescrevem os manifestos depois de uma falha, sem refazer a release:
//   RELEASE_TAG=v3.0.1 GITHUB_REPOSITORY=<dono/nome> GH_TOKEN=<token> bun .github/scripts/generate-update-manifest.mjs
// Rodar de novo é seguro: sem mudança, não faz commit.
//
// O token entra só na URL do remoto, que nenhum comando abaixo imprime.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { createClient, readAssetText } from "./release-draft.mjs";
import {
  buildEditionManifest,
  rebuildBaseManifest,
  signatureAssetName,
  updateManifestChannels,
  writeChannelManifests,
} from "./update-manifest-platforms.mjs";

export const BRANCH = "update-manifests";
export const EDITIONS = ["standard"];

/** Comando de git sem eco de argumentos; a saída do próprio git aparece. */
const git = (args, cwd) => execFileSync("git", args, { cwd, stdio: "inherit" });

/** O ramo dos manifestos já existe no remoto? (`ls-remote --exit-code` sai != 0 quando não.) */
function remoteHasBranch(remote) {
  try {
    execFileSync("git", ["ls-remote", "--exit-code", "--heads", remote, BRANCH], { stdio: "ignore" });
  } catch {
    return false;
  }
  return true;
}

/**
 * Grava os manifestos de todas as edições no ramo e empurra UM commit, se algo
 * mudou. `entries` = [{ edition, manifest }]. Devolve os arquivos gravados.
 */
export function pushManifests({ remote, version, entries }) {
  const workDir = mkdtempSync(path.join(os.tmpdir(), "update-manifests-"));
  // A pasta temporária some mesmo se o push falhar.
  try {
    if (remoteHasBranch(remote)) {
      git(["clone", "--quiet", "--depth", "1", "--single-branch", "--branch", BRANCH, remote, workDir]);
    } else {
      git(["init", "--quiet", "-b", BRANCH], workDir);
      git(["remote", "add", "origin", remote], workDir);
      writeFileSync(path.join(workDir, "README.md"), "Update manifests read by the MultiAlt updater (one folder per channel).\n");
    }
    git(["config", "user.name", "github-actions[bot]"], workDir);
    git(["config", "user.email", "41898282+github-actions[bot]@users.noreply.github.com"], workDir);

    const written = entries.flatMap(({ edition, manifest }) => writeChannelManifests(workDir, updateManifestChannels(edition), manifest));
    git(["add", "-A"], workDir);

    const changed = execFileSync("git", ["status", "--porcelain"], { cwd: workDir, encoding: "utf8" }).trim() !== "";
    if (!changed) {
      console.log("No changes to update manifests");
      return written;
    }
    git(["commit", "--quiet", "-m", `update ${written.map((f) => f.split("/")[0]).join(", ")} latest.json to ${version}`], workDir);
    git(["push", "--quiet", "-u", "origin", BRANCH], workDir);
    console.log(`Published ${written.join(", ")} for ${version}`);
    return written;
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

async function main() {
  const repository = process.env.GITHUB_REPOSITORY;
  const tag = process.env.RELEASE_TAG?.trim();
  if (!tag || !repository) throw new Error("RELEASE_TAG and GITHUB_REPOSITORY are required");
  const token = process.env.GH_TOKEN ?? process.env.GITHUB_TOKEN ?? "";
  if (!token) throw new Error("GH_TOKEN (or GITHUB_TOKEN) is required to push the update manifests");

  const client = createClient({ token, repository });
  // Publicada: é o que o app vai baixar. Um rascunho aqui seria erro de ordem no workflow.
  const release = await client.getPublishedByTag(tag);
  if (release.draft) throw new Error(`Release ${tag} is still a draft; publish it before writing the manifests`);

  const entries = [];
  for (const edition of EDITIONS) {
    const localPath = process.env[`RELEASE_MANIFEST_${edition.toUpperCase()}_PATH`];
    const base = localPath
      ? JSON.parse(readFileSync(localPath, "utf8"))
      : rebuildBaseManifest({
          edition,
          repository,
          tag,
          signature: await readAssetText(client, release, signatureAssetName(edition, tag)),
          publishedAt: release.published_at,
        });
    entries.push({ edition, manifest: buildEditionManifest({ base, repository, tag, release }) });
  }

  pushManifests({
    remote: `https://x-access-token:${token}@github.com/${repository}.git`,
    version: tag.replace(/^v/, ""),
    entries,
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main().catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
