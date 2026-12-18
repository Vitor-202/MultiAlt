/**
 * `bun run notices`: gera o THIRD-PARTY-NOTICES.md (avisos de licença de tudo o que vai dentro do app) e o
 * inventário que o teste confere (scripts/notices/inventory.json).
 *
 * Pedido do jurídico (02/12/2026): as licenças MIT, Apache, BSD, ISC, Unicode, MPL etc. exigem o aviso em toda
 * cópia distribuída. O arquivo vai na raiz do repositório (público, vai para o repo aberto) e **dentro do exe**
 * (`get_third_party_notices`, Settings › App › Open-source licenses), então segue em toda cópia: MSI, update,
 * portátil.
 *
 * - Rust: `cargo metadata` de cada edição publicada (a única = `standard`, PRO = `standard,pro`), só
 *   o que entra no binário: dependências normais, sem dev/build e sem proc-macro (que só rodam na compilação).
 *   O arquivo cobre a edição única. O que só a PRO compila (o controle pelo celular, 05/12/2026)
 *   vai num anexo privado (`src-tauri/notices/pro.md`) que só o exe PRO leva, junto do arquivo público.
 * - npm: o fecho das `dependencies` do package.json (o que o Vite empacota), mais o Tailwind (o CSS base dele vai
 *   no bundle) e o ajudante de carregamento do Vite.
 * - Texto de licença: os arquivos LICENSE/COPYING/NOTICE do próprio pacote, iguais juntos uma vez só. Pacote sem
 *   arquivo: o texto padrão da licença, com os autores do pacote.
 * - MPL-2.0: diz onde está o código-fonte (a MPL pede isso para o arquivo coberto, mesmo sem modificação).
 *
 * `--check`: não grava; sai com erro se o arquivo ou o inventário estiverem velhos.
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export const ROOT = join(import.meta.dirname, "..");
export const NOTICES_FILE = join(ROOT, "THIRD-PARTY-NOTICES.md");
export const INVENTORY_FILE = join(ROOT, "scripts", "notices", "inventory.json");
/** O anexo da PRO (privado, só no exe PRO): os crates que só ela compila. */
export const PRO_NOTICES_FILE = join(ROOT, "src-tauri", "notices", "pro.md");
const MANUAL_FILE = join(ROOT, "scripts", "notices", "manual.md");
const TAURI_DIR = join(ROOT, "src-tauri");
const TARGET = "x86_64-pc-windows-msvc";

/** O que vai no bundle sem estar nas `dependencies`. */
export const BUNDLED_DEV_PACKAGES = ["tailwindcss", "vite"];

const LICENSE_FILE = /^(licen[cs]e|copying|notice|copyright|unlicense)([-._].*)?$/i;

export interface Pkg {
  name: string;
  version: string;
  license: string;
  authors: string[];
  repository: string | null;
  dir: string;
}

export interface Inventory {
  rust: { included: string[]; excluded: string[] };
  npm: { included: string[] };
}

const id = (p: { name: string; version: string }) => `${p.name}@${p.version}`;
const byId = (a: Pkg, b: Pkg) => (a.name === b.name ? cmpVersion(a.version, b.version) : a.name < b.name ? -1 : 1);
function cmpVersion(a: string, b: string) {
  const pa = a.split(/[.+-]/).map((x) => (/^\d+$/.test(x) ? Number(x) : x));
  const pb = b.split(/[.+-]/).map((x) => (/^\d+$/.test(x) ? Number(x) : x));
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if (pa[i] === pb[i]) continue;
    if (pa[i] === undefined) return -1;
    if (pb[i] === undefined) return 1;
    return pa[i]! < pb[i]! ? -1 : 1;
  }
  return 0;
}

// ── Rust ───────────────────────────────────────────────────────────────────────

function cargoFeatures(): Set<string> {
  const toml = readFileSync(join(TAURI_DIR, "Cargo.toml"), "utf8");
  const section = toml.split(/^\[features\]/m)[1]?.split(/^\[/m)[0] ?? "";
  return new Set([...section.matchAll(/^([A-Za-z0-9_-]+)\s*=/gm)].map((m) => m[1]!));
}

/** As edições publicadas que existem nesta árvore (a aberta não tem a feature `pro`). */
export function editions(): { name: string; args: string[] }[] {
  const features = cargoFeatures();
  const list = [
    { name: "standard", args: ["--no-default-features", "--features", "standard"] },
  ];
  if (features.has("pro")) list.push({ name: "pro", args: ["--no-default-features", "--features", "standard,pro"] });
  return list;
}

/** Os crates que vão no binário de uma edição. */
export function rustPackages(args: string[]): Pkg[] {
  const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", TARGET, ...args], {
    cwd: TAURI_DIR,
    maxBuffer: 256 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  }).toString("utf8");
  const meta = JSON.parse(out);
  const packages = new Map<string, any>(meta.packages.map((p: any) => [p.id, p]));
  const nodes = new Map<string, any>(meta.resolve.nodes.map((n: any) => [n.id, n]));
  const isProcMacro = (p: any) => p.targets.every((t: any) => t.kind.includes("proc-macro"));
  const seen = new Set<string>();
  const stack = [meta.resolve.root as string];
  while (stack.length) {
    const cur = stack.pop()!;
    if (seen.has(cur)) continue;
    seen.add(cur);
    for (const dep of nodes.get(cur).deps) {
      if (!dep.dep_kinds.some((k: any) => k.kind === null)) continue;
      if (isProcMacro(packages.get(dep.pkg))) continue;
      stack.push(dep.pkg);
    }
  }
  seen.delete(meta.resolve.root);
  return [...seen]
    .map((pid) => packages.get(pid))
    .map((p: any) => ({
      name: p.name,
      version: p.version,
      license: p.license ?? (p.license_file ? `see ${p.license_file}` : "UNKNOWN"),
      authors: p.authors ?? [],
      repository: p.repository ?? null,
      dir: dirname(p.manifest_path),
    }))
    .sort(byId);
}

/**
 * O que o `cargo build` compila de fato para o Windows. O `cargo metadata` junta as features de dependência por alvo
 * (o `str0m` com `rust-crypto` de fora do Windows liga o aws-lc também no Windows, só na listagem); o `cargo tree`
 * com `--target` segue o resolvedor 2, que é o que o build usa. Só para o anexo da PRO: o arquivo público não muda.
 */
function compiledForWindows(args: string[]): Set<string> {
  const out = execFileSync("cargo", ["tree", "--offline", "--locked", "--target", TARGET, "-e", "normal", "--prefix", "none", "-f", "{p}", ...args], {
    cwd: TAURI_DIR,
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  }).toString("utf8");
  const ids = new Set<string>();
  for (const line of out.split(String.fromCharCode(10))) {
    const m = /^(\S+) v(\S+)/.exec(line.trim());
    if (m) ids.add(`${m[1]}@${m[2]}`);
  }
  return ids;
}

/** Todo `name@version` do Cargo.lock, menos o próprio app. */
export function cargoLockPackages(): string[] {
  const lock = readFileSync(join(TAURI_DIR, "Cargo.lock"), "utf8");
  const list: string[] = [];
  for (const block of lock.split(/^\[\[package\]\]/m).slice(1)) {
    const name = /^name = "([^"]+)"/m.exec(block)?.[1];
    const version = /^version = "([^"]+)"/m.exec(block)?.[1];
    const source = /^source = /m.test(block);
    if (name && version && source) list.push(`${name}@${version}`);
  }
  return [...new Set(list)].sort();
}

// ── npm ────────────────────────────────────────────────────────────────────────

function resolveNpm(name: string, from: string): string | null {
  let dir = from;
  for (;;) {
    const candidate = join(dir, "node_modules", name, "package.json");
    if (existsSync(candidate)) return candidate;
    const up = dirname(dir);
    if (up === dir) return null;
    dir = up;
  }
}

export function npmPackages(): Pkg[] {
  const root = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));
  const found = new Map<string, Pkg>();
  const walk = (name: string, from: string) => {
    const pj = resolveNpm(name, from);
    if (!pj) throw new Error(`npm package not installed: ${name} (run bun install)`);
    const p = JSON.parse(readFileSync(pj, "utf8"));
    const key = id(p);
    if (found.has(key)) return;
    const license =
      typeof p.license === "string" ? p.license : p.license?.type ?? (Array.isArray(p.licenses) ? p.licenses.map((l: any) => l.type ?? l).join(" OR ") : "UNKNOWN");
    const author = typeof p.author === "string" ? p.author : p.author?.name;
    const repo = typeof p.repository === "string" ? p.repository : p.repository?.url ?? null;
    found.set(key, { name: p.name, version: p.version, license, authors: author ? [author] : [], repository: repo, dir: dirname(pj) });
    for (const dep of Object.keys({ ...(p.dependencies ?? {}), ...(p.optionalDependencies ?? {}) })) {
      // Opcional de plataforma (binário nativo de ferramenta de build: esbuild, rollup...; declara `os`/`cpu`): muda
      // de SO para SO e não vai no bundle. Fica de fora sempre, para a lista ser a mesma no Windows e no CI do Linux.
      if (p.optionalDependencies?.[dep]) {
        const opt = resolveNpm(dep, dirname(pj));
        if (!opt) continue;
        const o = JSON.parse(readFileSync(opt, "utf8"));
        if (o.os || o.cpu) continue;
      }
      walk(dep, dirname(pj));
    }
  };
  for (const dep of [...Object.keys(root.dependencies ?? {}), ...BUNDLED_DEV_PACKAGES]) walk(dep, ROOT);
  return [...found.values()].sort(byId);
}

// ── textos ─────────────────────────────────────────────────────────────────────

const normalize = (text: string) =>
  text
    .replace(/^﻿/, "")
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((l) => l.replace(/[ \t]+$/, ""))
    .join("\n")
    .trim();

/** O Vite junta no LICENSE.md as licenças de tudo o que ele mesmo empacota (que não vai no nosso bundle). */
function trimLicense(pkg: Pkg, text: string) {
  if (pkg.name === "vite") return text.split(/\n#+ Licenses of bundled dependencies/)[0]!.trim();
  return text;
}

function licenseFiles(pkg: Pkg): string[] {
  return readdirSync(pkg.dir)
    .filter((f) => LICENSE_FILE.test(f) && statSync(join(pkg.dir, f)).isFile())
    .sort()
    .map((f) => trimLicense(pkg, normalize(readFileSync(join(pkg.dir, f), "utf8"))))
    .filter((t) => t.length > 0);
}

const MIT_BODY = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;

const BSD3_BODY = `Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

/** O texto canônico mais comum entre os pacotes que trazem o arquivo (Apache-2.0, MPL-2.0). */
function canonical(all: Pkg[], starts: RegExp): string | null {
  const count = new Map<string, number>();
  for (const pkg of all) for (const text of licenseFiles(pkg)) if (starts.test(text)) count.set(text, (count.get(text) ?? 0) + 1);
  return [...count.entries()].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1))[0]?.[0] ?? null;
}

const APACHE = /^Apache License\s+Version 2\.0, January 2004/;
const MPL = /^Mozilla Public License,? [Vv]ersion 2\.0/;

function holders(pkg: Pkg) {
  const names = pkg.authors.map((a) => a.replace(/\s*<[^>]*>/g, "").trim()).filter(Boolean);
  return names.length ? names.join(", ") : `the ${pkg.name} authors`;
}

/** Pacote sem arquivo de licença: o texto padrão da licença dele (a primeira que dá para montar). */
function fallbackTexts(pkg: Pkg, apache: string | null, mpl: string | null): string[] {
  const lic = pkg.license;
  if (/\bMIT\b/.test(lic)) return [`MIT License\n\nCopyright (c) ${holders(pkg)}\n\n${MIT_BODY}`];
  if (/\bApache-2\.0\b/.test(lic) && apache) return [apache];
  if (/\bBSD-3-Clause\b/.test(lic)) return [`BSD 3-Clause License\n\nCopyright (c) ${holders(pkg)}\n\n${BSD3_BODY}`];
  if (/\bMPL-2\.0\b/.test(lic) && mpl) return [mpl];
  throw new Error(`${id(pkg)} (${lic}) has no license file and no standard text to fall back to: add one to scripts/notices.ts`);
}

// ── montagem ───────────────────────────────────────────────────────────────────

export interface Generated {
  markdown: string;
  inventory: Inventory;
  /** Só na árvore com a feature `pro`: o anexo da PRO e os crates que ele cobre. */
  pro: { markdown: string; included: string[] } | null;
}

export function generate(): Generated {
  const sets = editions().map((e) => {
    const pkgs = rustPackages(e.args);
    if (e.name !== "pro") return { ...e, pkgs };
    const compiled = compiledForWindows(e.args);
    return { ...e, pkgs: pkgs.filter((p) => compiled.has(id(p))) };
  });
  const full = sets.find((s) => s.name === "standard")!; // a edição única (3.3.0)
  const fullIds = new Set(full.pkgs.map(id));
  for (const s of sets) {
    if (s.name === "pro") continue; // o que só a PRO compila vai no arquivo dela (PRO_NOTICES_FILE)
    const extra = s.pkgs.map(id).filter((x) => !fullIds.has(x));
    if (extra.length) {
      throw new Error(`The ${s.name} edition compiles crates the full edition does not: ${extra.join(", ")}. Split the notices per edition.`);
    }
  }
  const proOnly = sets.find((s) => s.name === "pro")?.pkgs.filter((p) => !fullIds.has(id(p))) ?? [];
  const rust = full.pkgs;
  const npm = npmPackages();
  const everything = [...rust, ...npm];
  const apache = canonical(everything, APACHE);
  const mpl = canonical(everything, MPL);

  // Texto → quem usa. Ordem: a do primeiro pacote que usa (crates, depois npm, por nome). Textos que só diferem em
  // espaço e quebra de linha (as cópias da Apache-2.0 vêm com recuos diferentes) viram um só: fica a primeira cópia.
  const texts = new Map<string, string[]>();
  const canonicalOf = new Map<string, string>();
  const keyOf = (text: string) => text.replace(/\s+/g, " ");
  const textsOf = (pkg: Pkg) => {
    const own = licenseFiles(pkg);
    return (own.length ? own : fallbackTexts(pkg, apache, mpl)).map((t) => {
      const k = keyOf(t);
      if (!canonicalOf.has(k)) canonicalOf.set(k, t);
      return canonicalOf.get(k)!;
    });
  };
  for (const pkg of everything) {
    for (const text of new Set(textsOf(pkg))) {
      const users = texts.get(text) ?? [];
      users.push(id(pkg));
      texts.set(text, users);
    }
  }
  // Rust std e a WiX do Tauri citam MIT e Apache-2.0 "na seção de textos": garante que os dois estão lá.
  if (apache && !texts.has(canonicalOf.get(keyOf(apache)) ?? apache)) texts.set(apache, []);

  const textIndex = new Map<string, number>();
  [...texts.keys()].forEach((t, i) => textIndex.set(t, i + 1));
  const refsOf = (pkg: Pkg) => [...new Set(textsOf(pkg))].map((t) => `[${textIndex.get(t)}](#license-text-${textIndex.get(t)})`).join(", ");
  const line = (pkg: Pkg) => `- \`${pkg.name}\` ${pkg.version} — ${pkg.license}${pkg.repository ? ` — <${pkg.repository.replace(/^git\+/, "").replace(/\.git$/, "")}>` : ""} — text ${refsOf(pkg)}`;

  const mplPkgs = everything.filter((p) => /\bMPL-2\.0\b/.test(p.license));

  const out: string[] = [];
  out.push(normalize(readFileSync(MANUAL_FILE, "utf8")));
  out.push("## Mozilla Public License 2.0 components");
  out.push(
    "These components are covered by the Mozilla Public License 2.0 and are used without modification. " +
      "Their Source Code Form is available from the links below (crates.io keeps the exact published source of each version). " +
      "The MPL-2.0 text is in the license texts section.",
  );
  out.push(mplPkgs.map((p) => `- \`${p.name}\` ${p.version}: <https://crates.io/crates/${p.name}/${p.version}>${p.repository ? ` (repository: <${p.repository.replace(/\.git$/, "")}>)` : ""}`).join("\n"));
  out.push(`## Rust crates (${rust.length})`);
  out.push(
    "Compiled into the Windows app. " +
      "Where a crate offers a choice of licenses, MultiAlt uses it under any of them, and every license file the crate ships is reproduced below.",
  );
  out.push(rust.map(line).join("\n"));
  out.push(`## JavaScript packages (${npm.length})`);
  out.push("Bundled into the app's interface.");
  out.push(npm.map(line).join("\n"));
  out.push(`## License texts (${texts.size})`);
  for (const [text, users] of texts) {
    const n = textIndex.get(text)!;
    out.push(`<a id="license-text-${n}"></a>\n### License text ${n}\n\nUsed by: ${users.length ? users.map((u) => `\`${u}\``).join(", ") : "the Rust standard library and the Tauri installer template"}\n\n\`\`\`\`text\n${text}\n\`\`\`\``);
  }
  const markdown = out.join("\n\n") + "\n";

  const included = rust.map(id);
  const includedSet = new Set(included);
  const inventory: Inventory = {
    rust: { included, excluded: cargoLockPackages().filter((x) => !includedSet.has(x)) },
    npm: { included: npm.map(id) },
  };
  // A PRO: o arquivo público inteiro + os crates que só ela compila (src-tauri/notices/pro.md, privado), com os textos
  // das licenças deles. O exe PRO mostra os dois juntos (services.rs).
  let pro: Generated["pro"] = null;
  if (sets.some((s) => s.name === "pro")) {
    const proTexts = new Map<string, string[]>();
    for (const pkg of proOnly) {
      for (const text of new Set(textsOf(pkg))) {
        const users = proTexts.get(text) ?? [];
        users.push(id(pkg));
        proTexts.set(text, users);
      }
    }
    const proIndex = new Map<string, number>();
    [...proTexts.keys()].forEach((t, i) => proIndex.set(t, i + 1));
    const repo = (pkg: Pkg) => (pkg.repository ? ` — <${pkg.repository.replace(/^git\+/, "").replace(/\.git$/, "")}>` : "");
    const proRefs = (pkg: Pkg) => [...new Set(textsOf(pkg))].map((t) => `[P${proIndex.get(t)}](#pro-license-text-${proIndex.get(t)})`).join(", ");
    const proLine = (pkg: Pkg) => "- `" + pkg.name + "` " + pkg.version + " — " + pkg.license + repo(pkg) + " — text " + proRefs(pkg);
    const fence = "````";
    const p: string[] = [];
    p.push("# Third-party notices: MultiAlt PRO");
    p.push(`Crates compiled only into the PRO edition, on top of everything listed above (${proOnly.length}).`);
    p.push(proOnly.map(proLine).join("\n"));
    p.push(`## PRO license texts (${proTexts.size})`);
    for (const [text, users] of proTexts) {
      const n = proIndex.get(text)!;
      const who = users.map((u) => "`" + u + "`").join(", ");
      p.push(`<a id="pro-license-text-${n}"></a>\n### PRO license text ${n}\n\nUsed by: ${who}\n\n${fence}text\n${text}\n${fence}`);
    }
    pro = { markdown: "\n\n" + p.join("\n\n") + "\n", included: proOnly.map(id) };
  }
  return { markdown, inventory, pro };
}

export const inventoryJson = (inv: Inventory) => JSON.stringify(inv, null, 2) + "\n";

if (import.meta.main) {
  const check = process.argv.includes("--check");
  const { markdown, inventory, pro } = generate();
  const files: [string, string][] = [
    [NOTICES_FILE, markdown],
    [INVENTORY_FILE, inventoryJson(inventory)],
    ...(pro ? ([[PRO_NOTICES_FILE, pro.markdown]] as [string, string][]) : []),
  ];
  const stale = files.filter(([f, text]) => !existsSync(f) || readFileSync(f, "utf8").replace(/\r\n/g, "\n") !== text);
  if (check) {
    if (stale.length) {
      console.error(`Out of date: ${stale.map(([f]) => f).join(", ")}. Run: bun run notices`);
      process.exit(1);
    }
    console.log("notices: up to date");
  } else {
    for (const [f, text] of stale) {
      mkdirSync(dirname(f), { recursive: true });
      writeFileSync(f, text);
    }
    console.log(
      `notices: ${inventory.rust.included.length} crates, ${inventory.npm.included.length} npm packages, ` +
        `${(Buffer.byteLength(markdown) / 1024).toFixed(0)} KB${stale.length ? "" : " (unchanged)"}`,
    );
  }
}
