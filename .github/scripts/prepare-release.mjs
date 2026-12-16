// Número, tag e texto inicial da release (rodado com `bun`; o workflow único release-v4.yml foi aposentado). Decide o número da release, grava esse número nos três arquivos que
// o carregam e entrega ao workflow a tag, o título e o texto inicial da
// release, que também vira o `notes` do manifesto do updater.
//
// Entradas (variáveis de ambiente): RELEASE_BUMP (patch|minor), RELEASE_CHANNEL
// (beta|stable), RELEASE_KIND (ver release-kind.mjs), GITHUB_REPOSITORY,
// GITHUB_SHA e GITHUB_OUTPUT. Testado de verdade em release-workflow.test.mjs.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync, appendFileSync } from "node:fs";
import * as path from "node:path";
import { nextReleaseVersion, setCargoPackageVersion } from "./release-version.mjs";
import { RELEASE_KINDS, releaseKindHeader } from "./release-kind.mjs";

/** Lê uma variável que só aceita alguns valores; vazia vale o padrão. */
function choice(name, allowed, fallback) {
  const value = (process.env[name] || "").trim() || fallback;
  if (!allowed.includes(value)) {
    throw new Error(`Unsupported ${name} value: ${value}`);
  }
  return value;
}

const bump = choice("RELEASE_BUMP", ["patch", "minor"], "patch");
const channel = choice("RELEASE_CHANNEL", ["beta", "stable"], "beta");
const kind = choice("RELEASE_KIND", RELEASE_KINDS, "mixed");

const repository = process.env.GITHUB_REPOSITORY;
if (!repository) throw new Error("Missing GITHUB_REPOSITORY");

// O workflow roda na raiz do checkout; fora dele (teste, uso local), a raiz é
// a pasta dois níveis acima deste arquivo.
const isRepoRoot = (dir) =>
  existsSync(path.join(dir, "package.json")) && existsSync(path.join(dir, "src-tauri", "Cargo.toml"));
const scriptRoot = path.resolve(import.meta.dirname, "..", "..");
const root = isRepoRoot(process.cwd()) ? process.cwd() : scriptRoot;

const files = {
  pkg: path.join(root, "package.json"),
  tauri: path.join(root, "src-tauri", "tauri.conf.json"),
  cargo: path.join(root, "src-tauri", "Cargo.toml"),
};
const missing = Object.values(files).filter((file) => !existsSync(file));
if (missing.length > 0) {
  throw new Error(`Missing required release files: ${missing.map((f) => path.relative(root, f)).join(", ")}`);
}

const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));
const writeJson = (file, data) => writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`);

const pkg = readJson(files.pkg);

// Release rápida: com RELEASE_VERSION o número vem de fora (o `meta` calcula uma vez; o checkout dos blocos de build
// é raso e não tem tag). Sem ela, nada muda.
const forced = (process.env.RELEASE_VERSION || "").trim();
if (forced && !/^\d+\.\d+\.\d+$/.test(forced)) throw new Error(`Invalid RELEASE_VERSION: ${forced}`);
// Só sem número forçado se lê a tag: no modo PC os blocos rodam na árvore exportada, que não é um repositório git.
const tags = forced
  ? []
  : execFileSync("git", ["tag", "--list", "v*"], { cwd: root, encoding: "utf8" }).split("\n").map((t) => t.trim()).filter((t) => t.length > 0);
const { version: appVersion, previousTag } = forced
  ? { version: forced, previousTag: process.env.PREVIOUS_TAG || "" }
  : nextReleaseVersion({ current: pkg.version, tags, bump });
const version = channel === "beta" ? `${appVersion}-beta` : appVersion;
const tag = `v${version}`;
const releaseTitle = `MultiAlt (Roblox Account Manager) ${tag}`;
const updaterEndpoint = ["https://raw.githubusercontent.com", repository, "update-manifests", channel, "latest.json"].join("/");

// Os três arquivos levam só o número-núcleo; o "-beta" fica na tag.
pkg.version = appVersion;
writeJson(files.pkg, pkg);

const tauriConf = readJson(files.tauri);
tauriConf.version = appVersion;
tauriConf.plugins ??= {};
tauriConf.plugins.updater ??= {};
tauriConf.plugins.updater.endpoints = [updaterEndpoint];
writeJson(files.tauri, tauriConf);

writeFileSync(files.cargo, setCargoPackageVersion(readFileSync(files.cargo, "utf8"), appVersion));

const shortSha = (process.env.GITHUB_SHA || "").slice(0, 7) || "unknown";
const channelNote =
  channel === "beta"
    ? ["> [!WARNING]", "> This is a beta release. It may still have rough edges; report anything odd in the issues."]
    : ["> [!NOTE]", "> This is a stable release intended for general use."];

const bodyLines = [
  releaseKindHeader(kind),
  "",
  ...channelNote,
  "",
  // Ficha técnica: uma linha "Rótulo: valor" por item, nesta ordem.
  ...[
    ["Channel", channel === "beta" ? "Beta" : "Stable"],
    ["Release commit", shortSha],
    ["App version", appVersion],
  ].map(([label, value]) => `${label}: ${value}`),
];
const releaseBody = bodyLines.join("\n");

const outputs = {
  version,
  kind,
  app_version: appVersion,
  tag,
  release_title: releaseTitle,
  updater_endpoint: updaterEndpoint,
  previous_tag: previousTag,
};

const outputFile = process.env.GITHUB_OUTPUT;
if (outputFile) {
  const lines = Object.entries(outputs).map(([name, value]) => `${name}=${value}`);
  lines.push(`release_body<<EOF`, releaseBody, `EOF`);
  appendFileSync(outputFile, `${lines.join("\n")}\n`);
}

console.log(`Release ${tag} (${kind}, ${bump} bump, ${channel} channel); previous tag: ${previousTag || "none"}`);
