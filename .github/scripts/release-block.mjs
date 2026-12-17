// Executor único dos blocos da release (grátis). O workflow do aberto, o workflow do runner e o `release:prepare`
// chamam o mesmo comando, então um bloco faz a mesma coisa onde quer que rode:
//   bun .github/scripts/release-block.mjs <id> --work <pasta>
// Entradas (ambiente): RELEASE_VERSION (número-núcleo, ex.: 3.2.1), RELEASE_CHANNEL (beta|stable), GITHUB_REPOSITORY,
// RELEASE_KIND (opcional) e, na prateleira, GH_TOKEN, CANDIDATE_SHA, PR_NUMBER e PREVIOUS_TAG.
// Os arquivos da edição única ficam em `<work>/standard/`: é o "artefato" quando roda no PC. A edição completa saiu
// na 3.3.0 (decisão do dono, 16/12/2026): os manifestos antigos dela recebem este mesmo instalador.
//
// `blockCommands` é pura: devolve os passos (um comando por passo). Valores `${NOME}` no `env` de um passo são
// trocados pelo ambiente na hora de rodar. O canário da PRO é privado e nunca entra aqui.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { RELEASE_BLOCKS } from "./release-blocks.mjs";
import { resolveReleaseControls, whatsNewSection, formatWhatsNew } from "./release-kind.mjs";
import { nextReleaseVersion } from "./release-version.mjs";
import { buildReleaseBody } from "./release-notes-body.mjs";
import { SHELF_MARKER } from "./release-draft.mjs";

const EDITIONS = {
  standard: {
    dir: "standard",
    features: ["--no-default-features", "--features", "standard"],
    vite: { VITE_ENABLE_WEBSERVER: "true", VITE_ENABLE_AVATAR_BATCH: "true", VITE_ENABLE_PYTHON_SCRIPTS: "true" },
  },
};
const EXE = "roblox-account-manager.exe";
const SELF = ".github/scripts/release-block.mjs";

/** Os nomes finais do instalador e da assinatura de uma edição (os mesmos de `expectedAssets`). */
export function editionFiles(edition, version) {
  if (edition === "standard") return { msi: "MultiAlt-Setup.msi", sig: `zz-MultiAlt_${version}_x64_en-US.msi.sig` };
  throw new Error(`Unknown edition: ${edition}`);
}

/** Tipo, bump, canal, número e tag, sem precisar das saídas de um job (o PC e o job `meta` calculam igual). */
export function releaseMeta({ labels = [], prBody = "", tags = [], packageVersion, message = "" }) {
  const { kind, bump, channel } = resolveReleaseControls({ message, labels, prBody });
  const { version: appVersion, previousTag } = nextReleaseVersion({ current: packageVersion, tags, bump });
  const tag = `v${channel === "beta" ? `${appVersion}-beta` : appVersion}`;
  return { kind, bump, channel, appVersion, tag, previousTag };
}

/** Passos das primitivas que a PRO reusa (a PRO é privada e importa daqui, nunca o contrário). */
export const bootCheck = (exe) => ({ cmd: "bun", args: [".github/scripts/boot-check.mjs", "--exe", exe], env: {} });
export const stackCheck = (exe) => ({ cmd: "bun", args: ["scripts/check-stack-frames.ts", exe], env: {} });

const posix = (...parts) => parts.join("/");

function buildSteps(edition, { work, version, channel, repository, kind }) {
  const e = EDITIONS[edition];
  const arg = (name, value) => [`--${name}`, value];
  return [
    {
      cmd: "bun",
      args: [".github/scripts/prepare-release.mjs"],
      env: { RELEASE_VERSION: version, RELEASE_CHANNEL: channel, RELEASE_KIND: kind || "mixed", GITHUB_REPOSITORY: repository },
    },
    { cmd: "bun", args: [SELF, "configure-tauri", ...arg("edition", edition), ...arg("channel", channel), ...arg("repository", repository)], env: {} },
    { cmd: "bun", args: ["tauri", "build", "--", ...e.features], env: { ...e.vite } },
    { cmd: "bun", args: [SELF, "stage-edition", ...arg("edition", edition), ...arg("version", version), ...arg("work", work)], env: {} },
  ];
}

/** Os passos de um bloco grátis do workflow do aberto. `meta` não tem passos: o workflow o calcula. */
export function blockCommands(id, ctx) {
  const block = RELEASE_BLOCKS.find((b) => b.id === id && b.product === "free" && b.where === "open");
  if (!block) throw new Error(`Unknown release block: ${id}`);
  const { work, version, channel, repository } = ctx;
  const tag = `v${channel === "beta" ? `${version}-beta` : version}`;
  const exe = (edition) => posix(work, EDITIONS[edition].dir, EXE);
  switch (id) {
    case "meta":
      return [];
    case "testes-frontend-win":
      return [
        { cmd: "cargo", args: ["fetch", "--locked"], env: {}, cwd: "src-tauri" },
        { cmd: "bun", args: ["run", "test"], env: {} },
      ];
    case "build-padrao":
      return buildSteps("standard", ctx);
    case "abrir-padrao":
      return [{ cmd: "bun", args: [SELF, "ensure-webview2"], env: {} }, bootCheck(exe("standard"))];
    case "pilha-padrao":
      return [stackCheck(exe("standard"))];
    case "prateleira-gratis": {
      const files = [
        posix(work, "standard", editionFiles("standard", version).msi),
        posix(work, "standard", editionFiles("standard", version).sig),
      ];
      const body = posix(work, "release-body.md");
      return [
        {
          cmd: "bun",
          args: [SELF, "notes", "--out", body, "--version", version, "--channel", channel, "--tag", tag, "--repository", repository],
          env: { GH_TOKEN: "${GH_TOKEN}", CANDIDATE_SHA: "${CANDIDATE_SHA}", PR_NUMBER: "${PR_NUMBER}", PREVIOUS_TAG: "${PREVIOUS_TAG}", RELEASE_KIND: "${RELEASE_KIND}" },
        },
        { cmd: "bun", args: [".github/scripts/release-draft.mjs", "discard-other-drafts"], env: { RELEASE_TAG: tag, GITHUB_REPOSITORY: repository, GH_TOKEN: "${GH_TOKEN}" } },
        {
          cmd: "bun",
          args: [".github/scripts/release-draft.mjs", "create-draft"],
          env: {
            RELEASE_TAG: tag,
            RELEASE_TITLE: `MultiAlt (Roblox Account Manager) ${tag}`,
            RELEASE_BODY_FILE: body,
            GITHUB_SHA: "${CANDIDATE_SHA}",
            GITHUB_REPOSITORY: repository,
            GH_TOKEN: "${GH_TOKEN}",
          },
        },
        {
          cmd: "bun",
          args: [".github/scripts/release-draft.mjs", "upload", ...files],
          env: { RELEASE_TAG: tag, GITHUB_REPOSITORY: repository, GH_TOKEN: "${GH_TOKEN}" },
        },
      ];
    }
    default:
      throw new Error(`Block ${id} has no commands`);
  }
}

// --- Passos de dentro (subcomandos do próprio arquivo) ---------------------------------------------------------

/** Alvo `msi` e a chave pública do updater (se houver). Os endereços do updater o app escolhe a cada checagem. */
export function configureTauri({ file, edition, channel, repository, pubkey = "" }) {
  void edition, channel, repository;
  const conf = JSON.parse(readFileSync(file, "utf8"));
  conf.bundle ??= {};
  conf.bundle.targets = ["msi"];
  conf.plugins ??= {};
  conf.plugins.updater ??= {};
  if (pubkey.trim()) conf.plugins.updater.pubkey = pubkey.trim();
  writeFileSync(file, `${JSON.stringify(conf, null, 2)}\n`);
}

/** Tira do `target` o MSI mais novo, a assinatura, o exe e o pdb, com os nomes finais, para `<work>/<edição>/`. */
export function stageEdition({ edition, version, work, targetDir = process.env.CARGO_TARGET_DIR || "src-tauri/target" }) {
  const names = editionFiles(edition, version);
  const release = path.join(targetDir, "release");
  const msiDir = path.join(release, "bundle", "msi");
  const msis = existsSync(msiDir) ? readdirSync(msiDir).filter((f) => f.endsWith(".msi")) : [];
  if (msis.length === 0) throw new Error(`No MSI found after the ${edition} build`);
  msis.sort((a, b) => statSync(path.join(msiDir, b)).mtimeMs - statSync(path.join(msiDir, a)).mtimeMs);
  const msi = path.join(msiDir, msis[0]);
  if (!existsSync(`${msi}.sig`)) throw new Error(`The ${edition} MSI was not signed`);
  const out = path.join(work, EDITIONS[edition].dir);
  mkdirSync(out, { recursive: true });
  copyFileSync(msi, path.join(out, names.msi));
  copyFileSync(`${msi}.sig`, path.join(out, names.sig));
  copyFileSync(path.join(release, EXE), path.join(out, EXE));
  const pdb = path.join(release, "roblox_account_manager.pdb");
  if (existsSync(pdb)) copyFileSync(pdb, path.join(out, "roblox_account_manager.pdb"));
  return out;
}

/** Login e dono primeiro, depois quem escreveu os commits desde a release anterior (sem bots). */
export function contributorsFrom(owner, commits) {
  const set = new Set([owner]);
  for (const c of commits) {
    const login = c.author?.login;
    if (login && !login.endsWith("[bot]")) set.add(login);
  }
  return [...set];
}

async function githubApi(method, apiPath, payload) {
  const res = await fetch(`https://api.github.com${apiPath}`, {
    method,
    headers: {
      Authorization: `Bearer ${process.env.GH_TOKEN ?? ""}`,
      Accept: "application/vnd.github+json",
      "X-GitHub-Api-Version": "2022-11-28",
      "User-Agent": "multialt-release",
      ...(payload ? { "Content-Type": "application/json" } : {}),
    },
    body: payload ? JSON.stringify(payload) : undefined,
  });
  if (!res.ok) throw new Error(`${method} ${apiPath} answered ${res.status}`);
  return res.json();
}

/** O texto da página da release: o "What's new" do PR, as notas técnicas geradas e quem contribuiu. */
async function writeNotes({ out, version, channel, tag, repository }) {
  const [owner, repo] = repository.split("/");
  const sha = process.env.CANDIDATE_SHA;
  const previousTag = process.env.PREVIOUS_TAG || "";
  let whatsNew = "";
  if (process.env.PR_NUMBER) {
    try {
      const pr = await githubApi("GET", `/repos/${repository}/pulls/${process.env.PR_NUMBER}`);
      whatsNew = formatWhatsNew(whatsNewSection(pr.body ?? ""));
    } catch (error) {
      console.warn(`Could not read the release PR: ${error.message}`);
    }
  }
  let generatedBody = "";
  try {
    const data = await githubApi("POST", `/repos/${repository}/releases/generate-notes`, {
      tag_name: tag,
      target_commitish: sha,
      ...(previousTag ? { previous_tag_name: previousTag } : {}),
    });
    generatedBody = String(data.body ?? "").trim();
  } catch (error) {
    console.warn(`Could not generate the technical list: ${error.message}`);
  }
  let commits = [];
  if (previousTag) {
    try {
      commits = (await githubApi("GET", `/repos/${repository}/compare/${previousTag}...${sha}`)).commits ?? [];
    } catch (error) {
      console.warn(`Could not list the contributors since ${previousTag}: ${error.message}`);
    }
  }
  const text = buildReleaseBody({
    kind: process.env.RELEASE_KIND || "mixed",
    channel,
    tag,
    version,
    owner,
    repo,
    publishPortable: false,
    whatsNew,
    generatedBody,
    contributors: contributorsFrom(owner, commits),
  });
  const body = `${text}\n\n${SHELF_MARKER}\n`;
  mkdirSync(path.dirname(out), { recursive: true });
  writeFileSync(out, body);
  console.log(`Release text written to ${out} (${body.length} chars)`);
}

/** O runner do GitHub não traz o WebView2 garantido: sem ele o exe abre e nenhuma página aparece (3.0.1). */
async function ensureWebview2() {
  if (process.platform !== "win32") return;
  const keys = [
    "HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    "HKLM\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
  ];
  const version = () => {
    for (const key of keys) {
      const r = spawnSync("reg", ["query", key, "/v", "pv"], { encoding: "utf8" });
      const m = /pv\s+REG_SZ\s+(\S+)/.exec(r.stdout ?? "");
      if (m && m[1] !== "0.0.0.0") return m[1];
    }
    return null;
  };
  const found = version();
  if (found) return console.log(`WebView2 runtime already installed: ${found}`);
  console.log("WebView2 runtime not found; installing the evergreen bootstrapper");
  const setup = path.join(process.env.RUNNER_TEMP || process.env.TEMP || ".", "MicrosoftEdgeWebview2Setup.exe");
  const res = await fetch("https://go.microsoft.com/fwlink/p/?LinkId=2124703");
  if (!res.ok) throw new Error(`WebView2 bootstrapper answered ${res.status}`);
  writeFileSync(setup, Buffer.from(await res.arrayBuffer()));
  spawnSync(setup, ["/silent", "/install"], { stdio: "inherit" });
  const after = version();
  if (!after) throw new Error("WebView2 runtime still missing after the install");
  console.log(`WebView2 runtime installed: ${after}`);
}

// --- Linha de comando ------------------------------------------------------------------------------------------

const flag = (argv, name) => {
  const at = argv.indexOf(`--${name}`);
  return at >= 0 ? argv[at + 1] : undefined;
};
const need = (value, name) => {
  if (!value) throw new Error(`Missing --${name}`);
  return value;
};

function run(step) {
  const env = { ...process.env };
  for (const [k, v] of Object.entries(step.env ?? {})) {
    env[k] = String(v).replace(/\$\{(\w+)\}/g, (_, name) => process.env[name] ?? "");
  }
  console.log(`> ${[step.cmd, ...step.args].join(" ")}`);
  // No Windows `bun` e `cargo` são executáveis; `shell` só para achar o .cmd quando for o caso.
  const r = spawnSync(step.cmd, step.args, { cwd: step.cwd, env, stdio: "inherit", shell: process.platform === "win32" && step.cmd === "bun" });
  if (r.status !== 0) throw new Error(`Step failed (${r.status ?? r.signal}): ${step.cmd} ${step.args.join(" ")}`);
}

async function main(argv) {
  const [command] = argv;
  switch (command) {
    case "configure-tauri":
      return configureTauri({
        file: path.join("src-tauri", "tauri.conf.json"),
        edition: need(flag(argv, "edition"), "edition"),
        channel: need(flag(argv, "channel"), "channel"),
        repository: need(flag(argv, "repository"), "repository"),
        pubkey: process.env.TAURI_SIGNING_PUBLIC_KEY ?? "",
      });
    case "stage-edition":
      return void console.log(`Staged in ${stageEdition({ edition: need(flag(argv, "edition"), "edition"), version: need(flag(argv, "version"), "version"), work: need(flag(argv, "work"), "work") })}`);
    case "ensure-webview2":
      return ensureWebview2();
    case "notes":
      return writeNotes({
        out: need(flag(argv, "out"), "out"),
        version: need(flag(argv, "version"), "version"),
        channel: need(flag(argv, "channel"), "channel"),
        tag: need(flag(argv, "tag"), "tag"),
        repository: need(flag(argv, "repository"), "repository"),
      });
    default: {
      const ctx = {
        work: flag(argv, "work") || "release-work",
        version: need(process.env.RELEASE_VERSION, "RELEASE_VERSION (env)"),
        channel: need(process.env.RELEASE_CHANNEL, "RELEASE_CHANNEL (env)"),
        repository: need(process.env.GITHUB_REPOSITORY, "GITHUB_REPOSITORY (env)"),
        kind: process.env.RELEASE_KIND || "mixed",
      };
      for (const step of blockCommands(command ?? "", ctx)) run(step);
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
