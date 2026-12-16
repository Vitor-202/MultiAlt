import { describe, expect, it } from "vitest";
import {
  assertIsolatedDataDir,
  assertMayOpenApp,
  assertNotGameMode,
  gameModeFlagPath,
  isProfileDataDir,
} from "./data-dir-guard.mjs";
import { bootEnv } from "./boot-check.mjs";

const env = { LOCALAPPDATA: String.raw`C:\Users\someone\AppData\Local` };
const PROFILE = String.raw`C:\Users\someone\AppData\Local\Roblox Account Manager`;

describe("data-dir-guard: a test never opens MultiAlt on the profile data folder", () => {
  it("requires a folder", () => {
    expect(() => assertIsolatedDataDir(undefined, env)).toThrow(/required/);
    expect(() => assertIsolatedDataDir("", env)).toThrow(/required/);
    expect(() => assertIsolatedDataDir("   ", env)).toThrow(/required/);
  });

  it("refuses the profile folder, any spelling, and anything inside it", () => {
    for (const dir of [
      PROFILE,
      "c:/users/someone/appdata/local/roblox account manager/",
      PROFILE + String.raw`\sub`,
    ]) {
      expect(isProfileDataDir(dir, env), dir).toBe(true);
      expect(() => assertIsolatedDataDir(dir, env), dir).toThrow(/profile data folder/);
    }
  });

  it("refuses the MSIX-virtualized copy of the profile folder", () => {
    const dir = String.raw`C:\Users\someone\AppData\Local\Packages\Claude_pzs8sxrjxfjjc\LocalCache\Local\Roblox Account Manager`;
    expect(() => assertIsolatedDataDir(dir, env)).toThrow(/profile data folder/);
  });

  it.skipIf(process.platform !== "win32")("refuses a junction that points at the profile folder", async () => {
    const fs = await import("node:fs");
    const os = await import("node:os");
    const path = await import("node:path");
    const base = fs.mkdtempSync(path.join(os.tmpdir(), "ddg-"));
    fs.mkdirSync(path.join(base, "Local", "Roblox Account Manager"), { recursive: true });
    // O caminho real (o runner do Windows devolve o temp em 8.3, RUNNER~1, e o real vem por extenso): a pasta do
    // perfil do `env` precisa estar escrita do mesmo jeito que o realpath devolve.
    const profileRoot = fs.realpathSync.native(path.join(base, "Local"));
    const profile = path.join(profileRoot, "Roblox Account Manager");
    const link = path.join(base, "looks-isolated");
    try {
      fs.symlinkSync(profile, link, "junction");
      expect(() => assertIsolatedDataDir(link, { LOCALAPPDATA: profileRoot })).toThrow(/profile data folder/);
    } finally {
      fs.rmSync(base, { recursive: true, force: true });
    }
  });

  it("accepts an isolated folder, including a sibling with a similar name", () => {
    expect(assertIsolatedDataDir("C:/Users/someone/mwt/lagrepro/data-test", env)).toBe(
      String.raw`C:\Users\someone\mwt\lagrepro\data-test`,
    );
    expect(isProfileDataDir(PROFILE + "-test", env)).toBe(false);
  });

  it("the release boot check goes through the guard", () => {
    expect(() => bootEnv({ ...env }, { dataDir: "", port: 9333 })).toThrow(/required/);
    expect(() => bootEnv({ ...env }, { dataDir: PROFILE, port: 9333 })).toThrow(/profile data folder/);
  });
});

describe("every repo launcher goes through the guard (audit of 04/12/2026)", async () => {
  const fs = await import("node:fs");
  const path = await import("node:path");
  const root = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1")), "../..");
  // A árvore exportada (repositório aberto) não tem os scripts de release privados: confere o que existe.
  const has = (name) => fs.existsSync(path.join(root, name));
  const files = ["scripts", ".github/scripts"].filter(has).flatMap((dir) =>
    fs
      .readdirSync(path.join(root, dir))
      .filter((f) => /\.(mjs|ts)$/.test(f) && !/\.test\.|data-dir-guard/.test(f))
      .map((f) => ({ name: `${dir}/${f}`, src: fs.readFileSync(path.join(root, dir, f), "utf8") })),
  );

  it("a script that hands RAM_DATA_DIR to an exe checks the folder and game mode first", () => {
    const opens = files.filter((f) => /RAM_DATA_DIR\s*[:=]\s*[^=]/.test(f.src) && !/delete env\.RAM_DATA_DIR/.test(f.src));
    expect(opens.map((f) => f.name)).toEqual(expect.arrayContaining([".github/scripts/boot-check.mjs", ...(has("scripts/release-walk.mjs") ? ["scripts/release-walk.mjs"] : [])]));
    for (const f of opens) {
      expect(/assertMayOpenApp\(|assertIsolatedDataDir\(/.test(f.src), `${f.name} opens an exe without the data-folder guard`).toBe(true);
      expect(/assertMayOpenApp\(|assertNotGameMode\(/.test(f.src), `${f.name} opens an exe without the game-mode guard`).toBe(true);
    }
  });

  it("a script that closes the installed MultiAlt checks game mode first", () => {
    const closers = files.filter((f) => /Get-Process roblox-account-manager[^"`]*Stop-Process/.test(f.src));
    for (const f of closers) expect(/assertNotGameMode\(/.test(f.src), `${f.name} closes MultiAlt without the game-mode guard`).toBe(true);
  });
});

describe("game mode: nothing opens MultiAlt or Roblox while the owner plays", () => {
  const FLAG = "C:/flags/GAME_MODE";
  const flagEnv = { ...env, MULTIALT_GAME_MODE_FLAG: FLAG };

  it("the flag lives in ~/mwt/GAME_MODE unless overridden", () => {
    expect(gameModeFlagPath({}, "C:/Users/someone")).toMatch(/[\\/]mwt[\\/]GAME_MODE$/);
    expect(gameModeFlagPath(flagEnv)).toBe(FLAG);
  });

  it("refuses while the flag exists (fail closed) and allows once it is gone", () => {
    expect(() => assertNotGameMode(flagEnv, (p) => p === FLAG)).toThrow(/game mode is on/);
    expect(() => assertNotGameMode(flagEnv, () => false)).not.toThrow();
  });

  it("assertMayOpenApp checks game mode before the data folder", () => {
    expect(() => assertMayOpenApp("C:/x/data-test", flagEnv, () => true)).toThrow(/game mode is on/);
    expect(assertMayOpenApp("C:/x/data-test", flagEnv, () => false)).toBe(String.raw`C:\x\data-test`);
    expect(() => assertMayOpenApp("", flagEnv, () => false)).toThrow(/required/);
  });

  it("the release boot check refuses to open the exe in game mode", async () => {
    const { spawnApp } = await import("./boot-check.mjs");
    const prev = process.env.MULTIALT_GAME_MODE_FLAG;
    process.env.MULTIALT_GAME_MODE_FLAG = new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");
    try {
      expect(() => spawnApp({ exe: "C:/nope/never-run.exe", port: 9333, dataDir: "C:/x/data-test" })).toThrow(
        /game mode is on/,
      );
    } finally {
      if (prev === undefined) delete process.env.MULTIALT_GAME_MODE_FLAG;
      else process.env.MULTIALT_GAME_MODE_FLAG = prev;
    }
  });
});
