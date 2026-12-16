/**
 * Cenários do harness de UI.
 *
 * Cada cenário monta um backend de mentira com dados realistas e, quando faz
 * sentido, **manda os eventos aos poucos** — é justamente o que só aparece com
 * a tela montada: lista que chega em páginas, progresso, estado final.
 *
 * Escolha pela URL: `http://localhost:1420/?scenario=servers-big-game&accounts=6`.
 * Cada agente abre a sua própria URL e olha um cenário diferente. `&lang=pt`
 * (ou `de`, `es`) sobe a tela naquele idioma, sem passar pelo seletor de Settings.
 *
 * Um cenário **nunca** inventa o comportamento que está sendo testado: ele
 * entrega os mesmos dados que a API do Roblox entregaria (inclusive na ordem
 * ruim), para a UI ter que se virar.
 */
import realPlacePages from "./fixtures/place-15101393044.json";
import { liveMeasureFake } from "./liveMeasureFake";
import { liveRecordingFake } from "./liveRecordingFake";
import afkKeyCases from "../../components/afk-mode/clicks/afkKeyCases.json";
import { checkAfkKey } from "../../components/afk-mode/clicks/afkKeyCapture";
import {
  harnessCalls,
  harnessEmit,
  getInvokeHandler,
  resetHarnessCalls,
  setInvokeHandler,
  type InvokeHandler,
} from "./bus";
import { GAME_FIXTURES, fixtureIcon, iconForGame } from "./games";
import { harnessGamePage } from "./gamePages";
import { harnessLogLine, seedTourStorage, tourHandler, tourLogLines } from "./tour";
import { HARNESS_RELEASES, kindBody } from "./releases";
import { clipReport } from "./clipReport";
import { reportProblemFixture } from "../../utils/reportProblem.fixture";
import { harnessGameShot } from "./gameShot";

const params = new URLSearchParams(window.location.search);
const scenarioName = params.get("scenario") || "default";
/** Os clientes que a página Live vê (dados, não comportamento). */
const harnessLive = {
  open: params.get("liveOpen") === "1",
  all: true,
  ids: [] as number[],
  accounts: [
    { userId: 101, label: "Farm_01", inGame: true },
    { userId: 102, label: "Farm_02", inGame: true },
    { userId: 103, label: "Trader_Main", inGame: false },
  ],
};
// Até 40: a tela de contas do redesign é vista com 28 (`accounts-showcase`).
// Tempos padrão do Auto Rejoin e o estado "parado" que a tela recebe sem sessão.
const BOTTING_TIMING = { intervalMinutes: 19, launchDelaySeconds: 20, playerGraceMinutes: 15 };
function idleBottingStatus() {
  return {
    ...BOTTING_TIMING,
    accounts: [] as unknown[], userIds: [] as number[], playerUserIds: [] as number[],
    launchData: "", jobId: "", placeId: 0,
    startedAtMs: null, active: false,
  };
}
// Canais que o atualizador falso anuncia nas respostas de "há versão nova".
const BETA_STANDARD = { releaseChannel: "beta", featureChannel: "standard" };

const accountCount = Math.max(1, Math.min(Number(params.get("accounts") ?? 6) || 6, 40));
const language = params.get("lang");
// `&names=demo`: nomes inventados com cara de conta de verdade, para gravar os
// vídeos de divulgação sem "TestAccount1" na tela. O padrão
// continua TestAccountN, que é o que os cenários e testes esperam.
const demoNames = params.get("names") === "demo";
// `&names=roblox`: nomes inventados no estilo dos que o Roblox sugere (palavras + números), para os prints do site
// e das redes (dono, 13/12/2026: "TestAccount" parece falso). Nenhum é pessoa, youtuber ou marca.
const robloxNames = params.get("names") === "roblox";
/**
 * Com `&names=roblox` (prints do site): o rosto padrão do Roblox ("bacon hair") em 7 variações de pele e camisa, como o
 * app mostra as contas novas. São headshots 150x150 de contas de teste do dono, salvos sem nome nem id (13/12/2026).
 */
const BACON_HEADSHOTS = [1, 2, 3, 4, 5, 6, 7].map((n) => new URL(`./fixtures/bacon-${n}.png`, import.meta.url).href);

const ROBLOX_STYLE_NAMES = [
  "PixelRaven482", "CozyMango_77", "StormyBisc0it", "LunarPickle903", "TurboWaffle_21", "MossyKnight58",
  "FrostyNoodle4410", "BlazeOtter_09", "QuietCactus317", "NeonSprout66", "VelvetComet_12", "RustyPenguin808",
  "SunnyGlitch2", "MintyFalcon_350", "HazelDrift74", "CobaltBean_19",
];
// `&groups=<n>`: espalha as contas por n grupos ("Group 01".."Group n"), para
// ver menus de grupo longos (relato da v3.1.0: "Move to a group" com muitos
// grupos). Só dados — quem tem que caber na janela é a UI.
const groupCount = Math.max(0, Math.min(Number(params.get("groups") ?? 0) || 0, 40));
const DEMO_NAMES = [
  "Nebula_Main", "NebulaTrades", "FruitFarm_01", "FruitFarm_02", "FruitFarm_03", "FruitFarm_04",
  "FruitFarm_05", "PetGrinder_A", "PetGrinder_B", "PetGrinder_C", "AfkBank_01", "AfkBank_02",
  "BuilderAlt", "EventAlt_01", "EventAlt_02", "SpareAlt",
];

function account(index: number) {
  return {
    UserID: 1000 + index,
    Username: robloxNames
      ? (ROBLOX_STYLE_NAMES[index - 1] ?? `QuietCactus${300 + index}`)
      : demoNames ? (DEMO_NAMES[index - 1] ?? `SpareAlt_${index}`) : `TestAccount${index}`,
    Alias: "",
    Description: "",
    Group: groupCount
      ? `Group ${String(((index - 1) % groupCount) + 1).padStart(2, "0")}`
      : demoNames ? (index <= 2 ? "Main" : "Squad alts") : "",
    // Como o backend: a tela nunca recebe cookie nem senha, só os indicadores.
    HasCookie: true,
    HasPassword: false,
    PasswordHistoryCount: 0,
    Fields: {},
    Valid: true,
    LastUse: new Date().toISOString(),
    DateAdded: new Date().toISOString(),
    Region: "",
    Order: index,
    Moderated: false,
    Banned: false,
  };
}

const accounts = Array.from({ length: accountCount }, (_, i) => account(i + 1));

/** A resposta chega depois de `ms`, como uma leitura de rede chegaria. */
function delayed<T>(value: T, ms: number): Promise<T> {
  return new Promise((resolve) => setTimeout(() => resolve(value), ms));
}

const settings: Record<string, Record<string, string>> = {
  General: {
    ...(language ? { Language: language } : {}),
    RestrictedBackgroundStyle: "waves",
    ServerPreference: "bestfit",
    ServerRegionFilter: "",
    ServerScanPages: "30",
    MaxRecentGames: "8",
    MaxRecentJobs: "12",
  },
};

/** PCs do Easy setup, como `get_pc_specs` devolve (commands/pc_specs.rs). */
const HARNESS_PCS = {
  mid: {
    cpuName: "Intel(R) Core(TM) i7-7700 CPU @ 3.60GHz",
    logicalThreads: 8,
    ramTotalMb: 16302,
    ramFreeMb: 8840,
    commitLimitMb: 18734,
    pageFileManaged: true,
    pageFileCurrentMb: 2432,
    pageFileMaxMb: 48906,
    gpuName: "NVIDIA GeForce GTX 1660 SUPER",
    vramMb: 6144,
  },
  low: {
    cpuName: "Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz",
    logicalThreads: 8,
    ramTotalMb: 8072,
    ramFreeMb: 2310,
    commitLimitMb: 9480,
    pageFileManaged: true,
    pageFileCurrentMb: 1408,
    pageFileMaxMb: 24216,
    gpuName: "Intel(R) UHD Graphics 620",
    vramMb: null,
  },
  big: {
    cpuName: "Intel(R) Core(TM) i7-14700K",
    logicalThreads: 28,
    ramTotalMb: 65220,
    ramFreeMb: 37135,
    commitLimitMb: 69316,
    // O PC do dono (14/11/2026): gerenciado pelo Windows, 4 GB agora, cresce
    // até um oitavo do disco de 1 TB.
    pageFileManaged: true,
    pageFileCurrentMb: 4096,
    pageFileMaxMb: 119106,
    gpuName: "NVIDIA GeForce RTX 4070 SUPER",
    vramMb: 12282,
  },
  // O mesmo PC com um arquivo de paginação de tamanho fixo (32 GB): é ele que
  // acaba primeiro, e a dica é deixar o Windows gerenciar.
  bigpf: {
    cpuName: "Intel(R) Core(TM) i7-14700K",
    logicalThreads: 28,
    ramTotalMb: 65220,
    ramFreeMb: 37135,
    commitLimitMb: 97988,
    pageFileManaged: false,
    pageFileCurrentMb: 32768,
    pageFileMaxMb: 32768,
    gpuName: "NVIDIA GeForce RTX 4070 SUPER",
    vramMb: 12282,
  },
  // 4 GB sem arquivo de paginação: nem uma conta cabe com folga.
  tiny: {
    cpuName: "Intel(R) Celeron(R) N4020 CPU @ 1.10GHz",
    logicalThreads: 2,
    ramTotalMb: 4005,
    ramFreeMb: 1210,
    commitLimitMb: 4005,
    pageFileManaged: false,
    pageFileCurrentMb: 0,
    pageFileMaxMb: 0,
    gpuName: "Intel(R) UHD Graphics 600",
    vramMb: null,
  },
};

/** Base comum: o app sobe destrancado, com contas e settings. */
/** O `RAMGameLists.json` do harness, em memória. */
let harnessGameLists: Record<string, unknown[]> | null = null;
let harnessCustomGradient: string | null = null;
let harnessBackgroundImage: { mime: string; data: string } | null = null;
const HARNESS_PNG_1X1 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAHnOcQAAAAABJRU5ErkJggg==";

/** Escolhas de uma vaga, como `get_recordings` devolve. */
type HarnessSlot = { defaultId: string | null; accounts: Record<string, string | null> };

/** O `RAMRecordings.json` do harness, em memória (começa vazio; o cenário `recordings` enche). */
type HarnessSlotName = "afterReconnect" | "afterLaunch" | "antiAfk";
const harnessRecordings: Record<string, unknown> & Record<HarnessSlotName, HarnessSlot> = {
  recordings: [],
  afterReconnect: { defaultId: null, accounts: {} },
  afterLaunch: { defaultId: null, accounts: {} },
  antiAfk: { defaultId: null, accounts: {} },
  keys: ["Space", "W", "A", "S", "D", "E", "F", "R", "Q", "1", "2", "3", "4", "5", "Shift", "Up", "Down", "Left", "Right"],
};

const baseHandler: InvokeHandler = (cmd, args) => {
  switch (cmd) {
    case "needs_password":
      return false;
    case "is_accounts_encrypted":
      return false;
    case "get_accounts":
      return accounts;
    // Conta principal (lote RAM+): o backend grava `MainAccount` em uma só.
    case "set_main_account": {
      const id = args?.userId == null ? null : Number(args.userId);
      if (id != null && !accounts.some((a) => a.UserID === id)) return false;
      for (const a of accounts) {
        const fields = { ...(a.Fields as Record<string, string>) };
        if (a.UserID === id) fields.MainAccount = "1";
        else delete fields.MainAccount;
        a.Fields = fields as typeof a.Fields;
      }
      return true;
    }
    case "get_all_settings":
      return settings;
    // Faixa de avisos: lista vazia; `?announcement=1` entrega um aviso (com link).
    case "get_key_notices":
      return [];
    case "get_announcements":
      return params.get("announcement")
        ? [
            {
              id: "ann_harness",
              text: { en: "Giveaway this weekend: join the Discord to enter.", pt: "Sorteio neste fim de semana: entre no Discord." },
              url: "https://discord.gg/NPvyWgKbfH",
              endsAt: null,
            },
          ]
        : [];
    case "open_announcement_link":
      return null;
    case "get_platform_capabilities":
      return {
        isWindows: true,
        isMacos: false,
        supportsIsolation: true,
        supportsMultiRoblox: true,
        // Como o binário real: `live-audio` só vem com a feature `pro` (a grátis não o tem).
        supportsLiveAudio: false,
        // E o teto de memória (feature `memory-trim`, nas duas edições).
        supportsMemoryTrim: true,
      };
    case "remembered_unlock_state":
      return { supported: true, active: false, defaultHours: 24 };
    case "get_launch_queue":
      return { entries: [], active: false, placeId: 0, jobId: "" };
    case "get_running_instances":
      return [];
    // Barra do topo (frente A, 06/12/2026): CPU/RAM do PC inteiro.
    case "get_system_usage":
      return { cpuPercent: 18.4, ramUsedMb: 9830, ramTotalMb: 16384 };
    // Preview da Sessão: sem janela de verdade, nada é desenhado; o cenário
    // `session-preview` responde com as contas abertas.
    case "session_preview_set":
      return { shown: 0, minimized: [] };
    case "session_preview_clear":
      return null;
    // O PC (Easy setup): um PC comum; o cenário `easy-setup` troca.
    case "get_pc_specs":
      return HARNESS_PCS.mid;
    // Último jogo de cada conta (histórico de sessões): vazio = Play abre a Choose Game.
    case "get_last_places":
      return [];
    // Perfil público da conta (Account Utilities), como `users/v1/users/{id}`
    // responde: chega um pouco depois do diálogo abrir, e a cada três contas
    // uma não tem "About" (o estado vazio também aparece).
    case "get_user_info": {
      const id = Number(args?.userId);
      const found = accounts.find((a) => a.UserID === id);
      if (!found) return Promise.reject("Failed to get user info (status 404)");
      const n = id - 1000;
      return delayed(
        {
          id,
          name: found.Username,
          displayName: n === 1 ? `${found.Username.replace(/[_\d]+$/, "")} ✦` : found.Username,
          description:
            n % 3 === 0
              ? ""
              : "Trading pets every day. Friend me if you want to farm together!\nNo scams, check my vouches.",
          created: new Date(Date.UTC(2016 + (n % 8), (n * 5) % 12, 2 + n)).toISOString(),
          isBanned: false,
          hasVerifiedBadge: n === 1,
        },
        250
      );
    }
    // Contagens públicas do perfil (`friends/v1/users/{id}/.../count`); os
    // amigos da aba Friends (9100+) têm o seu próprio no cenário `friends`.
    case "get_user_profile_card": {
      const id = Number(args?.userId);
      const n = id - 1000;
      return delayed(
        {
          userId: id,
          created: new Date(Date.UTC(2016 + (n % 8), (n * 5) % 12, 2 + n)).toISOString(),
          friends: 37 + n * 23,
          followers: n === 1 ? 18_420 : 4 + n * 9,
          // Uma contagem que a API não devolveu: a tela mostra "—".
          following: n === 2 ? null : 11 + n,
        },
        600
      );
    }
    // Idade, voz e idade verificada (Account Utilities › Profile): uma conta
    // em cada três não deixa ver a verificação (a linha diz por quê).
    case "get_account_age_voice": {
      const n = Number(args?.userId) - 1000;
      const ok = <T,>(value: T) => ({ value, error: null });
      return delayed(
        {
          ageGroup: ok(n % 2 === 0 ? "over21" : "from16To17"),
          voice: ok({ enabled: n % 2 === 0, banned: n === 3 }),
          ageVerified: n % 3 === 0 ? { value: null, error: "Roblox answered with status 403" } : ok(n === 1),
        },
        450
      );
    }
    // Importar senhas de CSV: a prévia como o backend devolve (sem senha) —
    // a primeira conta ganha senha, a segunda troca, uma linha sem conta.
    case "preview_password_import": {
      const [a, b] = accounts;
      return delayed(
        [
          ...(a ? [{ line: 2, username: a.Username, userId: a.UserID, status: "add" }] : []),
          ...(b ? [{ line: 3, username: b.Username, userId: b.UserID, status: "replace" }] : []),
          { line: 4, username: "someone_else", userId: null, status: "noMatch" },
          { line: 5, username: "", userId: null, status: "notRoblox" },
        ],
        300
      );
    }
    case "apply_password_import":
      return delayed({ saved: Array.isArray(args?.userIds) ? args.userIds.length : 0, skipped: 0 }, 300);
    // Sessões ativas (Account Utilities › Security): a do app, um celular e um
    // navegador sem lugar conhecido.
    case "get_account_sessions": {
      const now = Date.now();
      return delayed(
        [
          { kind: "Browser", agent: "Chrome", os: "Windows", city: "Recife", subdivision: "Pernambuco", country: "Brazil", lastUsedMs: now - 60_000, current: true },
          { kind: "App", agent: "Roblox", os: "Android", city: "São Paulo", subdivision: "São Paulo", country: "Brazil", lastUsedMs: now - 26 * 3_600_000, current: false },
          { kind: "Browser", agent: "Firefox", os: "", city: "", subdivision: "", country: "", lastUsedMs: null, current: false },
        ],
        700
      );
    }
    // "Re-check signed-out accounts": a conta de user id par voltou, a ímpar
    // continua sem sessão.
    case "recheck_account_session": {
      const userId = Number(args?.userId);
      return delayed(
        { userId, outcome: userId % 2 === 0 ? "valid" : "invalid", moderated: false, detail: null },
        500
      );
    }
    // O Roblox filtra o "About" e devolve o que gravou.
    case "set_profile_description":
      return delayed(String(args?.description ?? "").replace(/\bscams?\b/gi, "####"), 400);
    case "set_display_name":
      return delayed(null, 400);
    // O raiz do jogo do último place (Play da lista): no harness todo place é raiz.
    case "resolve_root_place":
      return Number(args?.placeId) > 0 ? Number(args?.placeId) : null;
    case "get_unidentified_clients":
      return [];
    // Gravações (`commands/recordings.rs`): a biblioteca em memória, sem
    // validação nenhuma — quem valida de verdade é o backend.
    case "get_recordings":
      return harnessRecordings;
    case "get_recording_playback":
      return { active: false };
    // Importar do TinyTask: a janela de referência (uma 1600x900 no monitor da
    // esquerda; a conta de user id par tem 4:3, para o aviso de formato) e uma
    // conversão pronta com a forma da do backend — a conversão de verdade é
    // testada no Rust (tinytask_import_tests), não aqui.
    case "recording_window_area": {
      const even = Number(args?.userId) % 2 === 0;
      return even ? { left: 0, top: 0, width: 800, height: 600 } : { left: -1700, top: 50, width: 1600, height: 900 };
    }
    case "import_tinytask_recording":
      return {
        steps: [
          { type: "click", xPct: 53.11, yPct: 17.65 },
          { type: "wait", ms: 141 },
          { type: "click", xPct: 52.01, yPct: 17.72 },
          { type: "wait", ms: 578 },
          { type: "key", key: "W", holdMs: 120 },
        ],
        summary: {
          events: 175,
          skippedKeys: [{ key: "Enter", count: 2 }],
          clicksOutside: 1,
          otherMouse: 0,
          cappedWaits: 0,
          drags: 4,
          truncated: false,
          stopKey: "F8",
        },
        sourceAspect: 1.7778,
      };
    case "play_recording_draft":
      return [{ userId: args?.userId, errorCode: null, error: null }];
    case "save_recording": {
      const rec = args?.recording as { id: string } & Record<string, unknown>;
      const saved = { ...rec, id: rec.id || `rec-${Date.now()}`, createdAt: Date.now(), updatedAt: Date.now() };
      const list = harnessRecordings.recordings as { id: string }[];
      const at = list.findIndex((r) => r.id === saved.id);
      harnessRecordings.recordings = at >= 0 ? list.map((r, i) => (i === at ? saved : r)) : [...list, saved];
      harnessEmit("recordings-changed", null);
      return saved;
    }
    case "delete_recording": {
      const list = harnessRecordings.recordings as { id: string }[];
      harnessRecordings.recordings = list.filter((r) => r.id !== args?.id);
      for (const slot of ["afterReconnect", "afterLaunch", "antiAfk"] as const) {
        const choices = harnessRecordings[slot];
        harnessRecordings[slot] = {
          defaultId: choices.defaultId === args?.id ? null : choices.defaultId,
          accounts: Object.fromEntries(Object.entries(choices.accounts).filter(([, id]) => id !== args?.id)),
        };
      }
      harnessEmit("recordings-changed", null);
      return true;
    }
    case "set_default_recording": {
      const slot = args?.slot as HarnessSlotName;
      harnessRecordings[slot] = { ...harnessRecordings[slot], defaultId: (args?.id as string | null) ?? null };
      harnessEmit("recordings-changed", null);
      return null;
    }
    case "set_account_recording": {
      // O mesmo contrato do backend: herdar tira a conta do mapa, "none" grava
      // `null`, a própria grava o id.
      const slot = args?.slot as HarnessSlotName;
      const choice = args?.choice as { kind: "inherit" | "none" | "recording"; id?: string };
      const accounts = { ...harnessRecordings[slot].accounts };
      const key = String(args?.userId);
      if (choice.kind === "inherit") delete accounts[key];
      else accounts[key] = choice.kind === "none" ? null : String(choice.id);
      harnessRecordings[slot] = { ...harnessRecordings[slot], accounts };
      harnessEmit("recordings-changed", null);
      return null;
    }
    // Modo AFK parado, como o backend responde sem sessão. O `[]` do fallback
    // derrubava a página Session (`afkStatus.accounts` não existe num array).
    case "get_afk_mode_status":
      return {
        active: false,
        startedAtMs: null,
        intervalSeconds: 0,
        key: "",
        mode: "key",
        clickX: 50,
        clickY: 50,
        accounts: [],
        waitingFullscreen: false,
      };
    // Auto Rejoin parado, idem (`bottingStatus.userIds`).
    case "get_botting_mode_status":
      return idleBottingStatus();
    case "batched_get_avatar_headshots": {
      // Com `&names=roblox` (prints do site), o rosto padrão do Roblox em vez da inicial.
      if (!robloxNames) return [];
      const ids = ((args?.userIds as number[]) ?? []).map(Number);
      return ids.map((id) => ({ targetId: id, state: "Completed", imageUrl: BACON_HEADSHOTS[(id * 3) % BACON_HEADSHOTS.length] }));
    }
    case "update_setting": {
      // Guarda de verdade (em memória): sem isso, qualquer tela que releia as
      // settings depois de gravar volta a ver o valor antigo e parece bug.
      const { section, key, value } = (args ?? {}) as {
        section?: string;
        key?: string;
        value?: string;
      };
      if (section && key) {
        settings[section] = { ...(settings[section] ?? {}), [key]: String(value ?? "") };
      }
      return null;
    }
    case "get_place_details": {
      const ids = ((args?.placeIds as number[] | undefined) ?? []).map(Number);
      return ids
        .filter((id) => GAME_FIXTURES[id])
        .map((id) => ({
          placeId: id,
          universeId: GAME_FIXTURES[id].universeId,
          name: GAME_FIXTURES[id].name,
          description: "Harness fixture.",
          sourceName: GAME_FIXTURES[id].name,
          sourceDescription: "",
          url: `https://www.roblox.com/games/${id}`,
        }));
    }
    case "batched_get_game_icon": {
      const id = Number(args?.placeId ?? 0);
      const game = GAME_FIXTURES[id];
      return game ? iconForGame(id, game.name) : null;
    }
    // Página do jogo (PRO): chega com a demora de várias consultas juntas.
    case "get_game_page": {
      const page = harnessGamePage(Number(args?.placeId ?? 0));
      return new Promise((resolve, reject) =>
        setTimeout(() => (page ? resolve(page) : reject("Failed to read the game of this place (status 404)")), 700)
      );
    }
    case "game_page_open_link":
      return null;
    // Aba Webview (PRO): no navegador não há janela nativa do site. O abrir
    // responde como o backend com o site ainda carregando (a aba mostra o
    // "Abrindo"); o resto não devolve nada. Nenhuma conta foi deixada online
    // pela aba (o aviso de conta online segue a presença do cenário).
    case "roblox_web_open":
      return { ready: false, address: "", times: null };
    case "roblox_web_site_presence":
      return [];
    case "roblox_web_preload":
    case "roblox_web_prewarm":
    case "roblox_web_cool":
    case "roblox_web_leave":
    case "roblox_web_close":
    case "roblox_web_set_bounds":
    case "roblox_web_nav":
      return null;
    case "roblox_web_set_zoom":
      return Number(args?.factor ?? 1);
    // Modo escuro do site: escolha local, o backend devolve o que ficou.
    case "roblox_web_set_theme":
      return args?.dark === true;
    case "batched_get_game_info": {
      const id = Number(args?.placeId ?? 0);
      const game = GAME_FIXTURES[id];
      return {
        placeId: id,
        universeId: game?.universeId ?? null,
        name: game?.name ?? null,
        iconUrl: game ? iconForGame(id, game.name) : null,
      };
    }
    // Cópia de credencial: o backend devolve quantas linhas copiou e em quanto
    // tempo apaga. O harness não toca na área de transferência de verdade.
    case "copy_account_secret": {
      const ids = ((args?.userIds as number[] | undefined) ?? []).map(Number);
      return { count: ids.length, clearsInSecs: 30 };
    }
    // Sem atualização: o diálogo de update não pode tapar a tela em teste.
    case "check_for_updates_with_channels":
      return null;
    // Sem aviso da chave do vault: o backend devolve `null` quando está tudo em
    // ordem. Cair no `[]` do fallback abaixo pintava a faixa vermelha de "faça
    // backup agora" em todo cenário, porque `[]` é truthy. Os cenários
    // `vault-key-warning-*` sobrescrevem isto quando querem a faixa.
    case "vault_key_warning":
      return null;
    case "get_theme":
      return null;
    case "license_status": {
      const endedDays = params.get("licenseEnded");
      const appUnlocked = params.get("gate") !== "locked";
      const freeMode = params.get("gate") === "free";
      if (endedDays !== null && Number.isFinite(Number(endedDays))) {
        const now = Math.floor(Date.now() / 1000);
        const endedAt = now - Math.round(Number(endedDays) * 86_400);
        return {
          proBuild: true,
          state: "expired",
          reason: null,
          plan: "month",
          licenseExpiresAt: endedAt,
          passExpiresAt: endedAt,
          checkedAt: endedAt - 3600,
          refreshDue: true,
          appUnlocked,
        };
      }
      const state = params.get("license") ?? (freeMode ? "refresh_needed" : "none");
      return {
        proBuild: true,
        freeMode,
        state,
        reason: null,
        plan: state === "none" || state === "blocked" ? null : "lifetime",
        licenseExpiresAt: null,
        passExpiresAt: null,
        checkedAt: state === "none" || state === "blocked" ? null : Math.floor(Date.now() / 1000),
        refreshDue: false,
        appUnlocked,
      };
    }
    // Dados das funções que vêm do servidor (padrões de FastFlags, Easy setup
    // "Find my maximum"): os mesmos do servidor, só com `?license=active`;
    // sem key, nada (a tela mostra o aviso).
    case "license_feature_data":
      return null;
    // O degradê de fundo PRO: o backend guarda o JSON como veio.
    case "get_custom_gradient":
      return harnessCustomGradient;
    case "set_custom_gradient":
      harnessCustomGradient = typeof args?.gradient === "string" ? args.gradient : harnessCustomGradient;
      return null;
    // A imagem de fundo PRO (onda 8 do lote RAM+): o "escolher" do harness devolve
    // um PNG de 1x1 em vez de abrir a caixa do Windows.
    case "get_background_image":
      return harnessBackgroundImage;
    case "pick_background_image":
      harnessBackgroundImage = { mime: "image/png", data: HARNESS_PNG_1X1 };
      return harnessBackgroundImage;
    case "clear_background_image":
      harnessBackgroundImage = null;
      return null;
    // Checagem "o launch não faz nada" (ideia 16): um aviso para a tela ter o
    // que mostrar; a ordem é a do backend.
    // Adicionar por Quick Login (ideia 12): o código fica esperando aprovação.
    case "add_by_quick_login_start":
      return { code: "HAR123", expiresAt: null };
    case "add_by_quick_login_poll":
      return { kind: "pending" };
    case "add_by_quick_login_cancel":
      return null;
    // Tela trancada por inatividade (ideia 27): qualquer senha não vazia.
    case "verify_app_password":
      if (!String(args?.password ?? "")) throw "Wrong password.";
      return null;
    // "Report a problem" (15/11/2026): sem quedas fora do cenário próprio
    // (`?scenario=report-problem`); gravar e abrir a pasta não fazem nada.
    case "get_problem_report":
      return { ...reportProblemFixture(Date.now(), true), drops: [], dropsTotal: 0 };
    case "save_problem_report":
      return "C:/Users/you/AppData/Local/Roblox Account Manager/logs/multialt-report-harness.txt";
    case "open_problem_report_folder":
      return null;
    case "export_roblox_logs":
      return {
        path: "C:/Users/you/AppData/Local/Roblox Account Manager/logs/multialt-roblox-logs-harness.zip",
        files: 3,
      };
    // O backend tira do resumo os cookies e senhas guardados, pelo valor exato.
    // Aqui não há credencial nenhuma: o texto volta como veio (o `[]` do
    // fallback faria a tela deixar as linhas do Console de fora).
    case "redact_saved_secrets":
      return String(args?.text ?? "");
    // Resumo do "Reportar problema" (ideia 28).
    case "get_report_environment":
      return { version: "0.0.0-harness", edition: "standard", os: "Windows 11 (harness)" };
    case "run_launch_diagnostics":
      return [
        { id: "robloxInstall", status: "ok", reason: "found" },
        { id: "dataFolder", status: "ok", reason: "writable" },
        { id: "versionsFolder", status: "ok", reason: "writable" },
        { id: "internet", status: "ok", reason: "reachable" },
        { id: "stuckProcesses", status: "warn", reason: "stuck", count: 1 },
        { id: "multiRoblox", status: "ok", reason: "held" },
      ];
    // Favoritos e recentes (`RAMGameLists.json`). Começa sem arquivo (`null`):
    // a UI migra o que o `localStorage` tem — inclusive o que `seedTourStorage`
    // semeou — e as gravações ficam em memória. Cair no `[]` do fallback seria
    // uma resposta que o backend nunca dá.
    // "Account status" do painel da conta, como o backend responde (só dados).
    // O `[]` do fallback entrava no mapa da situação e a linha da conta lia
    // `status` de um array: o painel abria e a janela caía na tela de erro.
    case "check_account_standing":
      return { status: "all_good", description: null };
    // Relatório "Check account" (as duas builds, `commands/account_report.rs`). Sem
    // relatório guardado o backend devolve `null`; o `[]` do fallback virava
    // um relatório sem campos e derrubava a janela ao abrir o painel.
    case "get_account_report":
      return null;
    case "check_account_report": {
      const ok = <T,>(value: T) => ({ value, error: null });
      return {
        userId: Number(args?.userId),
        checkedAt: new Date().toISOString(),
        session: ok("valid"),
        moderation: ok({ state: "clean", until: null, note: null, punishment: null }),
        standing: ok({ status: "all_good", description: null }),
        terms: ok({ pending: [] }),
        humanCheckAt: null,
        email: ok({ present: false, verified: false }),
        phone: { value: null, error: "Roblox answered with status 403" },
        twoStep: ok({ enabled: false, methods: [] }),
        premium: ok(false),
        created: ok(new Date(Date.now() - 49 * 86400000).toISOString()),
        friendRequests: ok(4),
        unreadMessages: { value: null, error: "Roblox answered with status 403" },
        robux: ok(1250),
        robuxChange: 50,
      };
    }
    // Tela de desinstalação (`?view=uninstall`, uninstall/app.rs). `&otherOpen=1`
    // simula outra cópia aberta; `&noInstall=1`, um exe que não é o instalado.
    case "uninstall_overview":
      return {
        language,
        dataDir: "C:\Users\you\AppData\Local\Roblox Account Manager",
        testMode: false,
        otherInstanceRunning: params.get("otherOpen") === "1",
        robloxRunning: true,
        canRemoveProgram: params.get("noInstall") !== "1",
        choices: [
          { choice: "keepData", bytes: 0, items: [] },
          {
            choice: "accounts",
            bytes: 3_400_000,
            items: [
              { item: "accountFile", path: "AccountData.json", bytes: 120_000 },
              { item: "accountBackups", path: "backups", bytes: 2_100_000 },
              { item: "browserProfiles", path: "chromium-profiles", bytes: 1_180_000 },
            ],
          },
          {
            choice: "everything",
            bytes: 612_000_000,
            items: [
              { item: "dataFolder", path: "Roblox Account Manager", bytes: 41_000_000 },
              { item: "appCache", path: "com.luanmacea.roblox-account-manager", bytes: 571_000_000 },
              { item: "windowState", path: ".window-state.json", bytes: 400 },
              { item: "autostart", path: "Run", bytes: 0 },
            ],
          },
        ],
      };
    case "uninstall_run":
      return {
        choice: args?.choice,
        targets: [],
        deleted: args?.choice === "keepData" ? 0 : 7,
        failed: 0,
        refused: 0,
        keptSettingsRestore: false,
        canRemoveProgram: params.get("noInstall") !== "1",
      };
    case "uninstall_remove_program":
    case "uninstall_close":
    case "start_uninstall":
      return params.get("noInstall") === "1" ? false : true;
    case "get_game_lists":
      return harnessGameLists;
    case "get_third_party_notices":
      return "# Third-party notices\n\n(harness) The real text is THIRD-PARTY-NOTICES.md, embedded in the exe.\n";
    case "save_game_lists":
      harnessGameLists = (args?.lists as typeof harnessGameLists) ?? harnessGameLists;
      return null;
    case "get_live_recording_status":
    case "test_live_recording_shortcut":
    case "arm_live_recording":
    case "cancel_live_recording":
    case "start_live_recording":
    case "stop_live_recording":
      return liveRecordingFake(cmd, args, harnessEmit)?.value ?? null;
    case "live_measure_status":
    case "live_measure_start":
    case "live_measure_cancel":
      return liveMeasureFake(cmd, harnessEmit)?.value ?? null;
    // Página Live: três clientes abertos e a janela fechada (`?liveOpen=1` abre).
    case "live_accounts":
      return harnessLive.accounts.map((a) => ({ ...a, selected: harnessLive.all || harnessLive.ids.includes(a.userId) }));
    case "live_window_open":
      return harnessLive.open;
    case "open_live_window":
    case "close_live_window":
      harnessLive.open = cmd === "open_live_window";
      return null;
    case "set_live_accounts":
      harnessLive.all = args?.all === true;
      harnessLive.ids = (args?.userIds as number[]) ?? [];
      return null;
    // Sem falha de gravação: sem isto o `[]` do default abria a faixa vermelha
    // "Your accounts were not saved" em toda tela do harness.
    case "account_save_failure":
      return null;
    // Leitura tolerante das FastFlags (`preview_fast_flags`): o default `[]` derrubava a tela
    // ("Cannot read properties of undefined"). Aqui só a forma, nada de regra.
    case "preview_fast_flags":
      return { accepted: [], dropped: [], duplicates: [], fatal: null };
    default:
      // Comando sem resposta no cenário: `[]` é o que a maioria das telas
      // espera, e o aviso no console diz ao agente o que ainda falta cobrir.
      console.warn("[harness] comando sem resposta:", cmd);
      return [];
  }
};

/**
 * Jogo grande, servidores de 13 lugares: exatamente a forma que a API devolve
 * com `sortOrder=Desc` — páginas e páginas de servidores quase cheios antes de
 * aparecer qualquer um que caiba um lote grande.
 */
function bigGamePages(): { id: string; playing: number; maxPlayers: number; ping: number }[][] {
  const pages: { id: string; playing: number; maxPlayers: number; ping: number }[][] = [];
  let serial = 0;
  const make = (playing: number) => ({
    id: `job-${String(++serial).padStart(4, "0")}`,
    playing,
    maxPlayers: 13,
    ping: 20 + (serial % 180),
  });

  // 3 páginas só de servidores cheios demais para um lote de 6.
  for (let page = 0; page < 3; page++) {
    pages.push(Array.from({ length: 100 }, (_, i) => make(12 - (i % 3))));
  }
  // A página em que finalmente aparecem servidores utilizáveis, misturados.
  pages.push([
    ...Array.from({ length: 60 }, () => make(9)),
    make(5), // folga 8 — cabe, mas quase vazio
    make(6), // folga 7 — cabe com folga 1: o ideal
    make(7), // folga 6 — cabe exatamente, sem folga
    ...Array.from({ length: 37 }, () => make(10)),
  ]);
  return pages;
}

/**
 * Emite a varredura do place real página a página, como o backend faz.
 *
 * Fica separado porque dois cenários usam a mesma entrega: o que existe para
 * conferir a ordem da lista e o `tour`, que só precisa da aba cheia.
 */
function emitRealPlaceScan(
  pages: { id: string; playing: number; maxPlayers: number; ping: number | null }[][],
  placeId: number
): void {
  const all: (typeof pages)[number] = [];
  pages.forEach((page, index) => {
    setTimeout(() => {
      all.push(...page);
      harnessEmit("server-scan", {
        scanId: 1,
        placeId,
        servers: [
          ...all.filter((s) => s.playing + accountCount <= s.maxPlayers),
          ...all.filter((s) => s.playing + accountCount > s.maxPlayers),
        ].slice(0, 150),
        scanned: all.length,
        fitting: all.filter((s) => s.playing + accountCount <= s.maxPlayers).length,
        done: index === pages.length - 1,
        stoppedAtLimit: false,
        error: null,
      });
    }, 250 * (index + 1));
  });
}

// ─── AFK mode ────────────────────────────────────────────────────────────────

/** O vocabulário de `get_afk_keys` (`commands/afk.rs`), o mesmo que o Rust confere nos testes. */
const AFK_KEYS: readonly string[] = afkKeyCases.baseKeys;

/** `AfkSendError::message()`, por código. A tela escolhe a frase pelo código. */
const AFK_SEND_ERRORS = {
  noWindow: "No Roblox window for this account",
  focusDenied:
    "Windows did not bring this account's Roblox window to the front, so nothing was sent",
  keyRefused: "Windows refused the synthetic key",
  clickRefused: "Windows refused the synthetic click",
  pointCovered: "Another window covers the click point, so nothing was clicked",
} as const;

type AfkSendErrorCode = keyof typeof AFK_SEND_ERRORS;

/** Uma conta no modo, como o `AfkAccountRuntime` do backend. */
interface AfkRuntime {
  userId: number;
  /** Último envio — ou a entrada no modo, enquanto não houve envio. */
  lastSendAtMs: number;
  sends: number;
  lastErrorCode: AfkSendErrorCode | null;
}

interface AfkSessionFields {
  startedAtMs: number;
  /** Segundos entre dois envios da mesma conta (`clamp_afk_interval_seconds`). */
  intervalSeconds: number;
  key: string;
  /** `AfkMode::as_str()`. */
  mode: "key" | "click";
  /** Ponto padrão do modo clique, em %. */
  clickX: number;
  clickY: number;
  accounts: Map<number, AfkRuntime>;
}

/**
 * O que o Windows faria, fixo por cenário — é o dado que o cenário entrega, como
 * a lista de servidores é o dado dos cenários de Servers.
 */
interface AfkWorld {
  /** Contas com cliente aberto **por este app** (o tracker sabe o PID delas). */
  withClient: Set<number>;
  /**
   * Contas cuja janela o Windows mantém atrás no ciclo **automático**: é o caso
   * normal enquanto o gerenciador não é a janela em uso (docs/features/afk-mode.md,
   * "Consequência honesta"). No envio manual o usuário acabou de clicar no app, e
   * aí o Windows deixa a janela vir para frente.
   */
  focusDeniedWhenScheduled: Set<number>;
  /**
   * O que o Marcar (`afk_capture_point`) acha embaixo do clique: a janela de uma
   * conta e o ponto em %, ou o código do erro — fixo por cenário.
   */
  underMouse: { userId: number; xPct: number; yPct: number } | string;
  /** Contas com cliente aberto cuja janela está minimizada: a foto da pré-visualização falha. */
  minimized: Set<number>;
}

/** As quatro primeiras contas com cliente aberto; a janela da 2ª fica presa atrás. */
function afkWorld(): AfkWorld {
  return {
    withClient: new Set(accounts.slice(0, 4).map((a) => a.UserID)),
    focusDeniedWhenScheduled: new Set(accounts.slice(1, 2).map((a) => a.UserID)),
    underMouse: accounts[0]
      ? { userId: accounts[0].UserID, xPct: 37.5, yPct: 62.5 }
      : "notAnAccountWindow",
    // A 4ª conta com cliente está minimizada (estado da pré-visualização).
    minimized: new Set(accounts.slice(3, 4).map((a) => a.UserID)),
  };
}

function afkJoined(userId: number, atMs: number): AfkRuntime {
  return { userId, lastSendAtMs: atMs, sends: 0, lastErrorCode: null };
}

/**
 * Sessão que já estava rodando quando a tela carregou: o backend guarda a sessão
 * enquanto o app está aberto, e a tela a lê em `get_afk_mode_status`. É o estado
 * que o agendador deixa depois de `sinceMinutes` com intervalo de 10 min e a
 * tecla Space.
 *
 * No modo: as três primeiras contas com cliente e, quando existir, uma cujo
 * cliente fechou depois do primeiro ciclo (os seguintes a marcaram `noWindow`).
 * A janela da 2ª conta o Windows nunca deixou vir para frente: zero envios e
 * `focusDenied`.
 */
function afkRunningSession(world: AfkWorld, sinceMinutes: number): AfkSessionFields {
  const intervalSeconds = 600;
  const startedAtMs = Date.now() - sinceMinutes * 60_000;
  const cycles = Math.floor((sinceMinutes * 60) / intervalSeconds);
  // Todo ciclo remarca o relógio de quem ele visitou — com ou sem envio. (O fim
  // de cada ciclo empurra o seguinte uns segundos; aqui não faz diferença.)
  const lastVisitAtMs = startedAtMs + cycles * intervalSeconds * 1000;
  const inMode = [
    ...accounts.filter((a) => world.withClient.has(a.UserID)).slice(0, 3),
    ...accounts.filter((a) => !world.withClient.has(a.UserID)).slice(0, 1),
  ];
  const entries = inMode.map((a): AfkRuntime => {
    const userId = a.UserID;
    if (cycles === 0) return afkJoined(userId, startedAtMs);
    if (!world.withClient.has(userId)) {
      return {
        userId,
        lastSendAtMs: lastVisitAtMs,
        sends: 1,
        lastErrorCode: cycles > 1 ? "noWindow" : null,
      };
    }
    const denied = world.focusDeniedWhenScheduled.has(userId);
    return {
      userId,
      lastSendAtMs: lastVisitAtMs,
      sends: denied ? 0 : cycles,
      lastErrorCode: denied ? "focusDenied" : null,
    };
  });
  return {
    startedAtMs,
    intervalSeconds,
    key: "Space",
    mode: "key",
    clickX: 50,
    clickY: 50,
    accounts: new Map(entries.map((entry) => [entry.userId, entry])),
  };
}

/**
 * O AFK mode do backend (`src-tauri/src/commands/afk.rs`), em memória.
 *
 * Sem isto todo comando do AFK caía no `[]` do `baseHandler`: a lista de teclas
 * vinha vazia, o modo não ligava e nada da tela podia ser visto funcionando.
 *
 * Reproduz o **contrato**: as mesmas validações e mensagens de erro; o mesmo
 * status (`afk_status_from_parts`: contas em ordem de user id, `nextSendAtMs` =
 * último envio + intervalo); os mesmos eventos (`afk-status`, `afk-cycle
 * { sent }`, `afk-stopped`); o agendador de 1 s; um ciclo por vez; e a duração
 * de um ciclo (150 ms de folga + 40 ms de tecla + 250 ms por janela).
 *
 * O que ele não tem é Windows: quem decide se a janela vem para frente é o
 * `AfkWorld`. E não faz nada que é da tela — não conta o relógio, não formata
 * "rodando há", não escolhe frase: manda o código do erro, como o backend.
 */
function afkHandler(
  fallback: InvokeHandler,
  world: AfkWorld,
  initial: AfkSessionFields | null
): InvokeHandler {
  type Session = AfkSessionFields & { id: number; stopping: boolean };
  type Outcome = [number, AfkSendErrorCode | null][];

  let nextSessionId = 1;
  let session: Session | null = null;
  let loopTimer: number | undefined;
  let cycleQueue: Promise<unknown> = Promise.resolve();

  const dedupe = (raw: unknown): number[] => [
    ...new Set(((raw as unknown[] | undefined) ?? []).map(Number)),
  ];

  /** `clamp_afk_percent`. */
  const clampPercent = (raw: unknown): number => {
    const value = Number(raw);
    return Number.isFinite(value) ? Math.min(100, Math.max(0, value)) : 50;
  };

  /** `validate_afk_start`: o modo clique não usa tecla. */
  function startRefusal(mode: "key" | "click", key: string, userIds: number[]): string | null {
    if (
      mode === "key" &&
      !checkAfkKey(key, AFK_KEYS).ok
    ) {
      return "Choose one of the AFK mode keys before starting";
    }
    if (userIds.length === 0) return "Put at least one account in AFK mode before starting";
    return null;
  }

  /** `afk_status_from_parts`; sem sessão, o `AfkStatusPayload::default()`. */
  function status() {
    if (!session) {
      return {
        active: false,
        startedAtMs: null,
        intervalSeconds: 0,
        key: "",
        mode: "key",
        clickX: 50,
        clickY: 50,
        accounts: [],
      };
    }
    const intervalMs = session.intervalSeconds * 1000;
    return {
      active: true,
      startedAtMs: session.startedAtMs,
      intervalSeconds: session.intervalSeconds,
      key: session.key,
      mode: session.mode,
      clickX: session.clickX,
      clickY: session.clickY,
      waitingFullscreen: false,
      accounts: [...session.accounts.values()]
        .sort((a, b) => a.userId - b.userId)
        .map((entry) => ({
          userId: entry.userId,
          lastSendAtMs: entry.lastSendAtMs,
          nextSendAtMs: entry.lastSendAtMs + intervalMs,
          sends: entry.sends,
          lastError: entry.lastErrorCode ? AFK_SEND_ERRORS[entry.lastErrorCode] : null,
          lastErrorCode: entry.lastErrorCode,
        })),
    };
  }

  const publish = () => harnessEmit("afk-status", status());

  /**
   * `run_afk_cycle_blocking` sem Windows: o resultado de cada conta sai do
   * mundo e o tempo é o do ciclo de verdade. Um ciclo por vez, como o
   * `AFK_CYCLE_LOCK` faz com o agendador e o envio manual.
   */
  function runCycle(targets: number[], scheduled: boolean): Promise<Outcome> {
    const run = cycleQueue.then(() => {
      const outcome: Outcome = targets.map((userId): [number, AfkSendErrorCode | null] => [
        userId,
        !world.withClient.has(userId)
          ? "noWindow"
          : scheduled && world.focusDeniedWhenScheduled.has(userId)
            ? "focusDenied"
            : null,
      ]);
      // Conta sem janela é pulada na hora; foco negado não chega a teclar.
      const durationMs = outcome.reduce(
        (sum, [, error]) =>
          sum + (error === "noWindow" ? 0 : error === "focusDenied" ? 400 : 440),
        0
      );
      return new Promise<Outcome>((resolve) =>
        window.setTimeout(() => resolve(outcome), durationMs)
      );
    });
    cycleQueue = run.catch(() => undefined);
    return run;
  }

  /** Remarca o relógio de quem o ciclo visitou, com ou sem envio. */
  function apply(target: Session, outcome: Outcome, attemptedAtMs: number) {
    for (const [userId, error] of outcome) {
      const entry = target.accounts.get(userId);
      if (!entry) continue;
      entry.lastSendAtMs = attemptedAtMs;
      if (error === null) entry.sends += 1;
      entry.lastErrorCode = error;
    }
  }

  const sentIn = (outcome: Outcome) => outcome.filter(([, error]) => error === null).length;

  /** `run_afk_session`: acorda a cada segundo e visita quem venceu o intervalo. */
  function tick(current: Session) {
    loopTimer = window.setTimeout(async () => {
      if (session !== current || current.stopping) return;
      const intervalMs = current.intervalSeconds * 1000;
      const now = Date.now();
      const due = [...current.accounts.values()]
        .filter((entry) => now - entry.lastSendAtMs >= intervalMs)
        .map((entry) => entry.userId)
        .sort((a, b) => a - b);
      if (due.length > 0) {
        const outcome = await runCycle(due, true);
        if (session !== current || current.stopping) return;
        // Marcado com o fim do ciclo, como o `finished_at` do laço: a espera
        // conta de quando o ciclo acabou.
        apply(current, outcome, Date.now());
        publish();
        const sent = sentIn(outcome);
        if (sent > 0) harnessEmit("afk-cycle", { sent });
      }
      tick(current);
    }, 1_000);
  }

  function begin(fields: AfkSessionFields) {
    session = { ...fields, id: nextSessionId++, stopping: false };
    tick(session);
  }

  /**
   * `stop_afk_session`: o laço confere a parada a cada 250 ms e sai emitindo
   * `afk-stopped` e o status vazio. Ciclo que ainda estava em andamento é
   * abandonado.
   */
  function stopSession(): Promise<void> {
    const current = session;
    if (!current) return Promise.resolve();
    current.stopping = true;
    window.clearTimeout(loopTimer);
    return new Promise((resolve) => {
      window.setTimeout(() => {
        if (session === current) session = null;
        harnessEmit("afk-stopped", null);
        publish();
        resolve();
      }, 250);
    });
  }

  if (initial) begin(initial);

  return (cmd, args) => {
    switch (cmd) {
      case "get_afk_keys":
        return [...AFK_KEYS];
      case "get_afk_mode_status":
        return status();
      case "start_afk_mode": {
        const userIds = dedupe(args.userIds);
        const key = String(args.key ?? "");
        // `AfkMode::parse`: qualquer outra coisa é tecla.
        const mode = String(args.mode ?? "").trim().toLowerCase() === "click" ? "click" : "key";
        const refusal = startRefusal(mode, key, userIds);
        if (refusal) return Promise.reject(refusal);
        return stopSession().then(() => {
          const now = Date.now();
          begin({
            startedAtMs: now,
            // `clamp_afk_interval_seconds`
            intervalSeconds: Math.min(7_200, Math.max(5, Math.trunc(Number(args.intervalSeconds) || 0))),
            key,
            mode,
            clickX: clampPercent(args.clickX),
            clickY: clampPercent(args.clickY),
            // Cada conta entra com o relógio marcando agora: o prazo do primeiro
            // envio já vai no status do start.
            accounts: new Map(userIds.map((userId) => [userId, afkJoined(userId, now)])),
          });
          publish();
          return status();
        });
      }
      case "stop_afk_mode":
        return stopSession().then(() => {
          publish();
          return null;
        });
      case "set_afk_accounts": {
        const userIds = dedupe(args.userIds);
        const current = session;
        if (!current) return Promise.reject("AFK mode is not running");
        if (userIds.length === 0) {
          return stopSession().then(() => {
            publish();
            return status();
          });
        }
        const now = Date.now();
        for (const userId of [...current.accounts.keys()]) {
          if (!userIds.includes(userId)) current.accounts.delete(userId);
        }
        for (const userId of userIds) {
          if (!current.accounts.has(userId)) current.accounts.set(userId, afkJoined(userId, now));
        }
        publish();
        return status();
      }
      case "afk_trigger_now": {
        const current = session;
        if (!current) return Promise.reject("Start AFK mode before sending the key by hand");
        // `afk_manual_targets`: só quem está no modo, na ordem pedida.
        const targets = dedupe(args.userIds).filter((userId) => current.accounts.has(userId));
        if (targets.length === 0) return Promise.reject("None of those accounts is in AFK mode");
        // Tecla ou clique é o da sessão ligada.
        const refusal = startRefusal(current.mode, current.key, targets);
        if (refusal) return Promise.reject(refusal);
        return runCycle(targets, false).then((outcome) => {
          apply(current, outcome, Date.now());
          publish();
          const sent = sentIn(outcome);
          if (sent > 0) harnessEmit("afk-cycle", { sent });
          return sent;
        });
      }
      // `window_snapshot`: a foto da janela da pré-visualização (AFK clicks e
      // editor de gravações). Sem cliente: `noWindow`; minimizada: `minimized`.
      case "window_snapshot": {
        const userId = Number(args?.userId);
        if (!world.withClient.has(userId)) return Promise.reject("noWindow");
        if (world.minimized.has(userId)) {
          return new Promise((_, reject) => setTimeout(() => reject("minimized"), 250));
        }
        return delayed(harnessGameShot(userId, Number(args?.maxWidth) || 960), 350);
      }
      // `afk_capture_point`: o seletor de ponto espera o clique (aqui, um
      // instante) e devolve o que o mundo diz que está embaixo dele.
      case "afk_capture_point":
        return new Promise((resolve, reject) =>
          setTimeout(
            () =>
              typeof world.underMouse === "string" ? reject(world.underMouse) : resolve({ ...world.underMouse }),
            600
          )
        );
      // O ouvinte do `afk-cycle` relê `Afk.BeepOnCycle` na hora de bipar.
      case "get_setting": {
        const { section, key } = args as { section?: string; key?: string };
        return (section && key ? settings[section]?.[key] : undefined) ?? null;
      }
      // A forma do backend (`RunningInstance`, sem rename): snake_case.
      case "get_running_instances":
        return [...world.withClient].map((userId, index) => ({
          pid: 8120 + index * 4,
          user_id: userId,
          browser_tracker_id: `${userId}0001`,
        }));
      default:
        return fallback(cmd, args);
    }
  };
}

/** Place em que as contas com cliente aberto estão jogando (presença). */
const BOTTING_WORLD_PLACE = 606849621;
/** O outro jogo de `&games=mixed`. */
const BOTTING_OTHER_PLACE = 920587237;

/**
 * Auto Rejoin do lado do backend (`commands/botting.rs`), só o que a tela lê:
 * status, start (com `adoptRunning`), add, stop, mains e ações por conta. A
 * presença (`get_account_game_location`) diz que as contas com cliente aberto
 * estão no place {@link BOTTING_WORLD_PLACE}; as outras, fora de jogo.
 *
 * `active` liga uma sessão que já rodava quando a tela carregou, com as duas
 * primeiras contas com cliente.
 */
function bottingHandler(fallback: InvokeHandler, world: AfkWorld, active: boolean): InvokeHandler {
  type Row = {
    userId: number; isPlayer: boolean; disconnected: boolean;
    phase: string; retryCount: number;
    playerGraceUntilMs: number | null; nextRestartAtMs: number | null;
    lastError: null | string;
  };
  let session: (typeof BOTTING_TIMING & {
    startedAtMs: number; placeId: number; jobId: string; launchData: string;
    playerUserIds: number[]; userIds: number[];
  }) | null = null;

  const rowFor = (userId: number, index: number): Row => {
    const s = session!;
    const isPlayer = s.playerUserIds.includes(userId);
    return {
      userId,
      isPlayer,
      disconnected: false,
      phase: isPlayer ? "player" : "waiting-rejoin",
      retryCount: 0,
      nextRestartAtMs: isPlayer
        ? null
        : s.startedAtMs + s.intervalMinutes * 60_000 + index * s.launchDelaySeconds * 1000,
      playerGraceUntilMs: null,
      lastError: null,
    };
  };

  const status = () =>
    session
      ? { active: true, ...session, accounts: session.userIds.map(rowFor) }
      : idleBottingStatus();

  const publish = () => harnessEmit("botting-status", status());
  const ids = (raw: unknown): number[] => [...new Set(((raw as unknown[]) ?? []).map(Number))];

  if (active) {
    const running = [...world.withClient].slice(0, 2);
    if (running.length >= 2) {
      session = {
        startedAtMs: Date.now() - 7 * 60_000,
        placeId: BOTTING_WORLD_PLACE,
        jobId: "", launchData: "",
        ...BOTTING_TIMING,
        userIds: running, playerUserIds: [],
      };
    }
  }

  return (cmd, args) => {
    switch (cmd) {
      case "get_botting_mode_status":
        return status();
      case "get_account_game_location": {
        const userId = Number(args?.userId);
        const inGame = world.withClient.has(userId);
        // `&games=mixed`: a 2ª conta com cliente está em outro jogo (Adopt Me!).
        const elsewhere = params.get("games") === "mixed" && [...world.withClient][1] === userId;
        const placeId = inGame ? (elsewhere ? BOTTING_OTHER_PLACE : BOTTING_WORLD_PLACE) : null;
        return { userId, inGame, placeId, jobId: null };
      }
      case "start_botting_mode": {
        // `start_botting_mode`: Multi Roblox ligado e uma conta no mínimo.
        // O backend liga o Multi Roblox em vez de recusar.
        settings.General = { ...(settings.General ?? {}), EnableMultiRbx: "true" };
        const userIds = ids(args.userIds);
        if (userIds.length < 1) return Promise.reject("Select at least one account for Auto Rejoin");
        session = {
          startedAtMs: Date.now(),
          placeId: Number(args.placeId),
          jobId: String(args.jobId ?? ""),
          launchData: String(args.launchData ?? ""),
          intervalMinutes: Number(args.intervalMinutes) || 19,
          launchDelaySeconds: Number(args.launchDelaySeconds) || 20,
          playerGraceMinutes: Number(args.playerGraceMinutes) || 15,
          playerUserIds: ids(args.playerUserIds),
          userIds,
        };
        publish();
        return status();
      }
      case "add_botting_accounts": {
        if (!session) return Promise.reject("Auto Rejoin is off");
        session.userIds = [...new Set([...session.userIds, ...ids(args.userIds)])];
        publish();
        return status();
      }
      case "set_botting_player_accounts": {
        if (!session) return status();
        session.playerUserIds = ids(args.userIds);
        publish();
        return status();
      }
      case "botting_account_action":
        return status();
      case "stop_botting_mode":
        session = null;
        harnessEmit("botting-stopped", null);
        publish();
        return null;
      default:
        return fallback(cmd, args);
    }
  };
}

/** Item do catálogo grátis como o backend serializa (`FreeCatalogItem`). */
interface HarnessCatalogItem {
  id: number;
  kind: "Asset" | "Bundle";
  typeId: number;
  name: string;
  collectibleItemId: string;
}

function catalogItem(id: number, kind: "Asset" | "Bundle", typeId: number, name: string): HarnessCatalogItem {
  return { id, kind, typeId, name, collectibleItemId: `harness-${kind.toLowerCase()}-${id}` };
}

/**
 * Catálogo grátis oficial (`avatar_free_catalog`), com nomes do catálogo do
 * Roblox e todas as categorias: cabelo (41), chapéu (8), acessórios (42–47),
 * camisa (11), calça (12), camiseta (2), corpo (bundle 1) e cabeça (bundle 4).
 * Um asset e um bundle têm o mesmo número de propósito: a tela tem de separar
 * os dois.
 */
const FREE_CATALOG: HarnessCatalogItem[] = [
  catalogItem(62724852, "Asset", 41, "Chestnut Bun"),
  catalogItem(4819740796, "Asset", 41, "Robox"),
  catalogItem(6340213, "Asset", 41, "Brown Charmer Hair"),
  catalogItem(376524487, "Asset", 41, "Blonde Spiked Hair"),
  catalogItem(1374269, "Asset", 8, "Kitty Ears"),
  catalogItem(607702162, "Asset", 8, "Roblox Baseball Cap"),
  catalogItem(1031429, "Asset", 8, "Bucket Hat"),
  catalogItem(4819722776, "Asset", 42, "Black Aviators"),
  catalogItem(4819625858, "Asset", 43, "Gold Chain"),
  catalogItem(4819743519, "Asset", 44, "Shoulder Owl"),
  catalogItem(4819763009, "Asset", 46, "Bear Backpack"),
  catalogItem(4819753478, "Asset", 47, "Utility Belt"),
  catalogItem(144076358, "Asset", 11, "Blue and Black Motorcycle Shirt"),
  catalogItem(398633584, "Asset", 11, "Guitar Tee with Black Jacket"),
  catalogItem(382537569, "Asset", 11, "Pink Hoodie with Bear"),
  catalogItem(144076760, "Asset", 12, "Dark Green Jeans"),
  catalogItem(398633812, "Asset", 12, "Black Jeans with Sneakers"),
  catalogItem(382538503, "Asset", 12, "Jean Shorts with White Sneakers"),
  catalogItem(607785314, "Asset", 2, "ROBLOX Logo Tee"),
  catalogItem(239, "Bundle", 1, "Rthro Boy"),
  catalogItem(240, "Bundle", 1, "Rthro Girl"),
  catalogItem(109, "Bundle", 1, "Robloxian 2.0"),
  catalogItem(192, "Bundle", 1, "Woman"),
  catalogItem(6340213, "Bundle", 4, "Classic Male v2 Head"),
  catalogItem(4920, "Bundle", 4, "Classic Female v2 Head"),
];

/** Cor da miniatura por tipo, para a grade não virar um bloco de uma cor só. */
const THUMB_COLORS: Record<string, string> = {
  "Asset:41": "#92400e",
  "Asset:8": "#be123c",
  "Asset:11": "#1d4ed8",
  "Asset:12": "#334155",
  "Asset:2": "#0f766e",
  "Bundle:1": "#7c3aed",
  "Bundle:4": "#c2410c",
};

function catalogThumb(item: HarnessCatalogItem): string {
  const color = THUMB_COLORS[`${item.kind}:${item.typeId}`] ?? "#15803d";
  return fixtureIcon((item.name.trim()[0] || "?").toUpperCase(), color);
}

interface HarnessAvatarResult {
  userId: number;
  avatarId: string;
  status: "ok" | "skipped" | "failed";
  reason: string | null;
  claimed: number;
  missing: number;
}

interface HarnessAvatarBatch {
  running: boolean;
  total: number;
  done: number;
  currentUserId: number | null;
  accounts: HarnessAvatarResult[];
}

/**
 * Avatares grátis (`commands/avatars.rs`) em memória. Só entrega dados: o
 * montador, o sorteio e a validação são da tela. O lote espelha o backend —
 * uma conta por vez, o retrato inteiro em `avatar-batch-state` a cada passo, o
 * `avatar_apply_batch` só responde no fim, e o cancelamento vale da próxima
 * conta em diante. Resultado fixo: a 1ª conta resgata 3 peças, a 2ª esbarra
 * na verificação do Roblox (`challenge`), as demais vestem sem resgatar nada.
 */
function avatarsHandler(fallback: InvokeHandler): InvokeHandler {
  const byKey = new Map(FREE_CATALOG.map((item) => [`${item.kind}:${item.id}`, item]));
  const find = (kind: "Asset" | "Bundle", id: number) => byKey.get(`${kind}:${id}`)!;
  let saved = [
    {
      id: "av_harness_street",
      name: "Street",
      items: [
        find("Asset", 6340213),
        find("Asset", 607702162),
        find("Asset", 398633584),
        find("Asset", 398633812),
        find("Bundle", 239),
      ],
      skinColor: 18,
    },
    {
      id: "av_harness_classic",
      name: "Classic",
      items: [
        find("Asset", 62724852),
        find("Asset", 4819763009),
        find("Asset", 382537569),
        find("Asset", 382538503),
        find("Bundle", 240),
        find("Bundle", 4920),
      ],
      skinColor: 1030,
    },
  ];
  let batch: HarnessAvatarBatch = { running: false, total: 0, done: 0, currentUserId: null, accounts: [] };
  let cancel = false;
  const publish = (change: Partial<HarnessAvatarBatch>) => {
    batch = { ...batch, ...change };
    harnessEmit("avatar-batch-state", batch);
    return batch;
  };
  const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

  return (cmd, args) => {
    switch (cmd) {
      case "avatar_free_catalog":
        return wait(400).then(() => FREE_CATALOG);
      case "batch_thumbnails": {
        const requests = (args?.requests as { requestId: string; type: string; targetId: number }[]) ?? [];
        return wait(250).then(() =>
          requests.map((r) => {
            const item = byKey.get(`${r.type === "Asset" ? "Asset" : "Bundle"}:${r.targetId}`);
            return {
              targetId: r.targetId,
              requestId: r.requestId,
              state: "Completed",
              errorCode: 0,
              imageUrl: item ? catalogThumb(item) : null,
            };
          })
        );
      }
      case "avatar_list_saved":
        return saved;
      case "avatar_save": {
        const avatar = args.avatar as (typeof saved)[number];
        saved = saved.some((a) => a.id === avatar.id)
          ? saved.map((a) => (a.id === avatar.id ? avatar : a))
          : [...saved, avatar];
        return avatar;
      }
      case "avatar_delete": {
        const before = saved.length;
        saved = saved.filter((a) => a.id !== args.id);
        return saved.length !== before;
      }
      case "get_avatar_batch_state":
        return batch;
      case "avatar_cancel_batch":
        cancel = true;
        return null;
      case "invalidate_avatar_headshots":
        return null;
      case "avatar_apply_batch": {
        // Mesmas recusas que o backend devolve (em inglês: a tela passa pelo t()).
        if (batch.running) return Promise.reject("An avatar batch is already running");
        const userIds = (args.userIds as number[] | undefined) ?? [];
        const avatarIds = ((args.avatarIds as string[] | undefined) ?? []).filter((id) =>
          saved.some((a) => a.id === id)
        );
        if (userIds.length === 0) return Promise.reject("Pick an account first");
        if (avatarIds.length === 0) return Promise.reject("No saved avatar selected");
        cancel = false;
        publish({ running: true, total: userIds.length, done: 0, currentUserId: null, accounts: [] });
        return (async () => {
          for (const [index, userId] of userIds.entries()) {
            const avatarId = avatarIds[index % avatarIds.length];
            let result: HarnessAvatarResult;
            if (cancel) {
              result = { userId, avatarId, status: "skipped", reason: "cancelled", claimed: 0, missing: 0 };
            } else {
              publish({ currentUserId: userId });
              await wait(1400);
              result =
                index === 0
                  ? { userId, avatarId, status: "ok", reason: null, claimed: 3, missing: 0 }
                  : index === 1
                    ? { userId, avatarId, status: "skipped", reason: "challenge", claimed: 0, missing: 0 }
                    : { userId, avatarId, status: "ok", reason: null, claimed: 0, missing: 0 };
            }
            const accountsSoFar = [...batch.accounts, result];
            publish({ accounts: accountsSoFar, done: accountsSoFar.length, currentUserId: null });
          }
          return publish({ running: false, currentUserId: null });
        })();
      }
      default:
        return fallback(cmd, args);
    }
  };
}

interface HarnessGroup {
  id: number;
  name: string;
  description: string;
  memberCount: number;
  publicEntryAllowed: boolean;
  hasVerifiedBadge: boolean;
  isLocked: boolean;
}

const HARNESS_GROUPS: HarnessGroup[] = [
  ["Pet Simulator Fans", 1_284_311, true, true],
  ["Pet Traders United", 94_200, false, false],
  ["Pet Sim Speedrunners", 3_120, true, false],
  ["Pets & Plushies — Official Community With A Very Long Name That Should Truncate", 512_000, true, true],
  ["Pet Builders", 860, false, false],
  ["Pet Lovers BR", 41_000, true, false],
].map(([name, memberCount, publicEntryAllowed, hasVerifiedBadge], index) => ({
  id: 4_100_000 + index,
  name: name as string,
  description: "",
  memberCount: memberCount as number,
  publicEntryAllowed: publicEntryAllowed as boolean,
  hasVerifiedBadge: hasVerifiedBadge as boolean,
  isLocked: false,
}));

const HARNESS_GROUPS_PAGE_2: HarnessGroup[] = [
  { id: 4_100_100, name: "Pet Collectors Guild", description: "", memberCount: 12_000, publicEntryAllowed: true, hasVerifiedBadge: false, isLocked: false },
  { id: 4_100_101, name: "Retired Pet Club", description: "", memberCount: 77, publicEntryAllowed: true, hasVerifiedBadge: false, isLocked: true },
];

/**
 * "Grupos populares" (campo vazio): nomes inventados, membros na casa dos
 * milhões, fora de ordem de propósito — quem ordena é a tela.
 */
const HARNESS_POPULAR_GROUPS: HarnessGroup[] = [
  ["Obby Makers Guild", 18_621_888, true, true],
  ["Sky Tycoon Studio", 138_130_377, true, true],
  ["Pet Collectors HQ", 29_176_487, true, true],
  ["Racing Club Official", 8_642_738, true, true],
  ["Avatar Creators", 44_070_059, true, true],
  ["Tower Climbers", 15_448_056, false, true],
  ["Builders Legion", 10_092_230, true, true],
  ["Roleplay Town Community With A Very Long Name That Should Truncate", 12_487_223, true, false],
].map(([name, memberCount, publicEntryAllowed, hasVerifiedBadge], index) => ({
  id: 4_200_000 + index,
  name: name as string,
  description: "",
  memberCount: memberCount as number,
  publicEntryAllowed: publicEntryAllowed as boolean,
  hasVerifiedBadge: hasVerifiedBadge as boolean,
  isLocked: false,
}));

const GROUP_COLORS = ["#1d4ed8", "#be123c", "#0f766e", "#7c3aed", "#c2410c", "#15803d"];

interface HarnessGroupJoin {
  running: boolean;
  groupId: number | null;
  groupName: string;
  total: number;
  done: number;
  currentUserId: number | null;
  accounts: {
    userId: number;
    status: string;
    reason: string | null;
    challengeType?: string | null;
    detail?: string | null;
  }[];
}

/**
 * Página Groups (`commands/groups.rs`). Só entrega dados: a busca devolve uma
 * página com cursor e depois uma segunda; um número ou link devolve um grupo.
 * O lote espelha o backend — uma conta por vez, o retrato inteiro em
 * `groups-join-state` a cada passo, `groups_join_batch` só responde no fim — e
 * o resultado de cada conta é fixo pela posição: a 1ª entra, a 2ª passa uns
 * segundos em "Termine no navegador" (a janela pediu a pessoa) e entra, a 3ª já
 * é membro, a 4ª fica pendente, a 5ª falha (limite de grupos), a 6ª fica "Não
 * terminado" (ninguém terminou na janela), a 7ª esbarra no captcha da API (o
 * plano B, quando o navegador não abre), as demais entram. A conferência
 * devolve "notMember" na primeira vez e "joined" depois, como se a pessoa
 * tivesse entrado pelo navegador; o "Tentar de novo" devolve "joined". Com o
 * campo vazio, `groups_popular` entrega os populares em 700 ms
 * (`&popular=fail` = falha, e a tela volta para a dica).
 */
function groupsHandler(fallback: InvokeHandler): InvokeHandler {
  const all = [...HARNESS_GROUPS, ...HARNESS_GROUPS_PAGE_2, ...HARNESS_POPULAR_GROUPS];
  let batch: HarnessGroupJoin = {
    running: false,
    groupId: null,
    groupName: "",
    total: 0,
    done: 0,
    currentUserId: null,
    accounts: [],
  };
  let cancel = false;
  const checks = new Map<number, number>();
  const publish = (change: Partial<HarnessGroupJoin>) => {
    batch = { ...batch, ...change };
    harnessEmit("groups-join-state", batch);
    return batch;
  };
  const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
  const OUTCOMES: HarnessGroupJoin["accounts"][number][] = [
    { userId: 0, status: "joined", reason: null },
    { userId: 0, status: "joined", reason: null },
    { userId: 0, status: "alreadyMember", reason: null },
    { userId: 0, status: "pending", reason: null },
    {
      userId: 0,
      status: "failed",
      reason: "You are already in the maximum number of groups.",
      detail: "HTTP 403 · code 6",
    },
    {
      userId: 0,
      status: "challenge",
      reason: "Roblox asked for something in the browser and it wasn't finished",
      challengeType: "browser",
    },
    {
      userId: 0,
      status: "challenge",
      reason: "Could not open the browser: Could not start browser",
      challengeType: "captcha",
      detail: "HTTP 403 · challenge captcha · code 0",
    },
  ];

  return (cmd, args) => {
    switch (cmd) {
      case "groups_search": {
        const query = String(args.query ?? "").trim();
        const byId = /^\d+$/.test(query) ? Number(query) : Number(/(?:groups|communities)\/(\d+)/.exec(query)?.[1] ?? NaN);
        if (Number.isFinite(byId)) {
          const found = all.find((g) => g.id === byId);
          return wait(300).then(() =>
            found ? { groups: [found], nextCursor: null } : Promise.reject("Group is invalid or does not exist.")
          );
        }
        if (query.length < 2) return Promise.reject("Type at least 2 characters");
        if (args.cursor === "page-2") return wait(500).then(() => ({ groups: HARNESS_GROUPS_PAGE_2, nextCursor: null }));
        return wait(500).then(() => ({ groups: HARNESS_GROUPS, nextCursor: "page-2" }));
      }
      case "groups_icons": {
        const ids = (args.groupIds as number[] | undefined) ?? [];
        return wait(250).then(() =>
          ids.map((id, index) => {
            const group = all.find((g) => g.id === id);
            return {
              targetId: id,
              // A 3ª fica sem imagem: o cartão tem que mostrar o ícone padrão.
              imageUrl:
                group && index !== 2
                  ? fixtureIcon((group.name.trim()[0] || "?").toUpperCase(), GROUP_COLORS[id % GROUP_COLORS.length])
                  : null,
              thumbnailType: "GroupIcon",
            };
          })
        );
      }
      case "groups_popular":
        return wait(700).then(() =>
          params.get("popular") === "fail"
            ? Promise.reject("Could not load the popular groups")
            : HARNESS_POPULAR_GROUPS
        );
      case "get_groups_join_state":
        return batch;
      case "groups_join_retry": {
        if (batch.running) return Promise.reject("A group join is already running");
        const userId = Number(args.userId);
        const row = { userId, status: "joined", reason: null, challengeType: null, detail: null };
        const has = batch.accounts.some((r) => r.userId === userId);
        publish({
          accounts: has
            ? batch.accounts.map((r) => (r.userId === userId ? { ...r, status: "joining" } : r))
            : [...batch.accounts, { ...row, status: "joining" }],
        });
        return wait(900).then(() =>
          publish({ accounts: batch.accounts.map((r) => (r.userId === userId ? row : r)) })
        );
      }
      case "groups_cancel_join":
        cancel = true;
        return null;
      case "open_account_browser":
        return null;
      case "groups_check_membership": {
        const userId = Number(args.userId);
        const seen = (checks.get(userId) ?? 0) + 1;
        checks.set(userId, seen);
        const status = seen === 1 ? "notMember" : "joined";
        if (batch.groupId === args.groupId) {
          publish({
            accounts: batch.accounts.map((row) =>
              row.userId === userId ? { ...row, status, reason: null, challengeType: null, detail: null } : row
            ),
          });
        }
        return wait(600).then(() => status);
      }
      case "groups_join_batch": {
        if (batch.running) return Promise.reject("A group join is already running");
        const userIds = (args.userIds as number[] | undefined) ?? [];
        const group = all.find((g) => g.id === args.groupId);
        if (userIds.length === 0) return Promise.reject("Pick an account first");
        if (!group) return Promise.reject("Pick a group first");
        if (group.isLocked) return Promise.reject("This group is locked and does not accept new members");
        cancel = false;
        publish({
          running: true,
          groupId: group.id,
          groupName: group.name,
          total: userIds.length,
          done: 0,
          currentUserId: null,
          accounts: userIds.map((userId) => ({ userId, status: "waiting", reason: null })),
        });
        return (async () => {
          for (const [index, userId] of userIds.entries()) {
            if (cancel) {
              publish({
                accounts: batch.accounts.map((row) => (row.status === "waiting" ? { ...row, status: "cancelled" } : row)),
              });
              break;
            }
            publish({
              currentUserId: userId,
              accounts: batch.accounts.map((row) => (row.userId === userId ? { ...row, status: "joining" } : row)),
            });
            await wait(1200);
            if (index === 1) {
              publish({ accounts: batch.accounts.map((row) => (row.userId === userId ? { ...row, status: "browser" } : row)) });
              await wait(2500);
            }
            const outcome = OUTCOMES[index] ?? OUTCOMES[0];
            publish({
              done: index + 1,
              currentUserId: null,
              accounts: batch.accounts.map((row) => (row.userId === userId ? { ...row, ...outcome, userId } : row)),
            });
          }
          return publish({ running: false, currentUserId: null });
        })();
      }
      default:
        return fallback(cmd, args);
    }
  };
}

/**
 * Moderação como o backend devolve (`check_account_moderation`): o mesmo
 * resumo que `usermoderation/v1/not-approved` vira em `commands/moderation.rs`.
 * Conta 2 banida por 3 dias com nota, 3 advertida, 4 encerrada, 5 com o Roblox
 * limitando (429), o resto limpa.
 */
function harnessModeration(userId: number): { status?: Record<string, unknown>; error?: string } {
  const slot = userId - 1000;
  if (slot === 2) {
    return {
      status: {
        state: "banned",
        until: new Date(Date.now() + 3 * 86400000).toISOString(),
        note: "Exploiting",
        punishment: "Ban 3 Days",
      },
    };
  }
  if (slot === 3) {
    return { status: { state: "warned", until: null, note: "Be respectful in chat", punishment: "Warn" } };
  }
  if (slot === 4) {
    return { status: { state: "terminated", until: null, note: null, punishment: "Delete" } };
  }
  if (slot === 5) return { error: "Roblox is limiting requests right now. Try again in a minute." };
  return { status: { state: "clean", until: null, note: null, punishment: null } };
}

/** O texto que `auth.rs` devolve quando o Roblox pede verificação (ideia 10). */
const HARNESS_CHALLENGE_ERROR =
  "Roblox wants to verify this account (2-step verification). Open it in the browser (account panel › Tools › Browser), finish the check there, then try again.";

const SCENARIOS: Record<string, () => void> = {
  default() {
    setInvokeHandler(baseHandler);
  },

  "easy-setup"() {
    const which = params.get("pc") ?? "mid";
    const running = params.get("running") === "1";
    const memory = [1180, 960, 1040];
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_pc_specs":
          if (which === "fail") return delayed(null, 500).then(() => Promise.reject("Could not read this PC"));
          return delayed(HARNESS_PCS[which as keyof typeof HARNESS_PCS] ?? HARNESS_PCS.mid, 500);
        case "get_running_instances":
          if (!running) return [];
          return accounts.slice(0, 3).map((account, index) => ({
            pid: 7000 + index,
            user_id: account.UserID,
            browser_tracker_id: `${account.UserID}0001`,
            adopted: false,
            memory: { memoryMb: memory[index], limitMb: null, over: false, trimmedAtMs: null },
          }));
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Preview da Sessão (docs/features/session-preview.md): `accounts` contas
   * em jogo (padrão 4), a 2ª minimizada. Troque o modo da Sessão para
   * Detalhada/Compacta: cada célula recebe a foto de `window_snapshot` (a
   * minimizada, a foto e a etiqueta "Minimized"). O que a tela pediu ao DWM
   * fica em `__harness.calls()` (`session_preview_set`, com as células em
   * pixels físicos). `&minimized=0` = nenhuma minimizada. Só dados.
   */
  "session-preview"() {
    const started = Date.now();
    const open = accounts.slice(0, Math.max(1, Number(params.get("accounts")) || 4));
    const minimizedId = params.get("minimized") === "0" ? null : (open[1]?.UserID ?? null);
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_running_instances":
          return open.map((account, index) => ({
            pid: 7300 + index,
            user_id: account.UserID,
            browser_tracker_id: `${account.UserID}0001`,
            adopted: false,
            usage: {
              cpuPercent: [9.5, 0.3, 14.2, 4.8][index % 4],
              ramMb: [1240, 880, 1610, 1020][index % 4],
              uptimeSecs: Math.floor((Date.now() - started) / 1000) + 600 * (index + 1),
            },
          }));
        case "session_preview_set": {
          const cells = (Array.isArray(args?.cells) ? args.cells : []) as { userId: number }[];
          const minimized = cells.map((c) => c.userId).filter((id) => id === minimizedId);
          return { shown: cells.length - minimized.length, minimized };
        }
        case "window_snapshot": {
          const userId = Number(args?.userId);
          if (!open.some((a) => a.UserID === userId)) return Promise.reject("noWindow");
          return delayed(harnessGameShot(userId, Number(args?.maxWidth) || 480), 300);
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Lote RAM+, onda 1 (docs/features/ui-layout.md): três contas em jogo com o
   * uso de cada cliente vindo no polling de `get_running_instances` (a 1ª
   * leitura de CPU é `null`, como no backend), a conta 1 marcada como
   * principal. Ligue CPU/Memory/Open for no menu Columns; a coroa, o fixar,
   * o trancar grupo e o modo streamer se usam na tela. Só dados.
   */
  "ram-plus"() {
    const started = Date.now();
    let polls = 0;
    const first = accounts[0];
    if (first) first.Fields = { ...(first.Fields as Record<string, string>), MainAccount: "1" } as typeof first.Fields;
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_running_instances": {
          polls += 1;
          return accounts.slice(0, 3).map((account, index) => ({
            pid: 7100 + index,
            user_id: account.UserID,
            browser_tracker_id: `${account.UserID}0001`,
            adopted: false,
            usage: {
              cpuPercent: polls > 1 ? [12.5, 3.1, 0.4][index] : null,
              ramMb: [1187, 942, 2010][index],
              uptimeSecs: Math.floor((Date.now() - started) / 1000) + [3900, 610, 45][index],
            },
          }));
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Relatório de uso da barra do topo (06/12/2026): seis contas em jogo e o
   * PC variando a cada leitura (`get_system_usage`, como o backend: um objeto
   * novo por vez), para ver o gráfico encher. Passe o mouse no resumo da faixa
   * e espere ~1 min. Só dados: o painel desenha sozinho.
   */
  "titlebar-usage"() {
    const started = Date.now();
    let reads = 0;
    let polls = 0;
    const wave = (n: number, period: number) => Math.sin((n / period) * Math.PI * 2);
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_system_usage": {
          reads += 1;
          return {
            cpuPercent: Math.round((38 + 14 * wave(reads, 17) + 6 * wave(reads, 5)) * 10) / 10,
            ramUsedMb: Math.round(10900 + 700 * wave(reads, 23)),
            ramTotalMb: 16384,
          };
        }
        case "get_running_instances": {
          polls += 1;
          return accounts.slice(0, 6).map((account, index) => ({
            pid: 7200 + index,
            user_id: account.UserID,
            browser_tracker_id: `${account.UserID}0001`,
            adopted: false,
            usage: {
              cpuPercent:
                polls > 1
                  ? Math.max(0.1, Math.round(([9.4, 6.1, 4.8, 3.2, 1.7, 0.6][index] + wave(polls + index, 9)) * 10) / 10)
                  : null,
              ramMb: [1420, 1187, 1310, 942, 880, 2010][index] + Math.round(40 * wave(polls + index, 13)),
              uptimeSecs: Math.floor((Date.now() - started) / 1000) + 600 * (index + 1),
            },
          }));
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Easy setup › Usage report (docs/features/usage-report.md): ~3 dias de
   * medições falsas no PC do exemplo do Discord — 60 FPS e depois 20 FPS (o
   * antes × depois), 20 FPS com teto de memória e 40 min de outro jogo. Abra a
   * Easy setup e a aba "Usage report": na grátis (`bun run dev:ui`) ela fica
   * travada dizendo quantas horas já há; na PRO (`bun run dev:ui:pro`) mostra
   * o relatório, e o "Analyze" planeja com as medianas. `&empty=1` = nada
   * gravado; `&off=1` = a gravação desligada. Só dados: as contas são da tela.
   */
  "usage-report"() {
    const off = params.get("off") === "1";
    settings.General = { ...(settings.General ?? {}), RecordUsage: off ? "false" : "true" };
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_pc_specs":
          return delayed(HARNESS_PCS.mid, 300);
        case "get_usage_summary":
          return delayed(
            // Na grátis o resumo de exemplo não existe (módulo PRO): vazio.
            ({ enabled: !off, samples: 0, windowHours: 0, hours: 0, configs: 0, games: 0, firstAt: null, lastAt: null }),
            200
          );
        case "get_usage_data":
          return Promise.reject("PRO_REQUIRED:usage_report");
        case "clear_usage_data":
          return null;
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Página Window management (docs/features/window-management.md): dois
   * monitores — o principal (o "1" do Windows) à direita, 2560x1440 a 100%; o
   * da esquerda 1920x1080 a 125% — e quatro janelas do Roblox, duas uma em
   * cima da outra, uma num monitor que não está marcado e uma maximizada. A
   * grade marcada é só o monitor da direita (`GridMonitors=2`). Os dados vêm
   * prontos, como o backend (`window_checkup.rs`) os mandaria; nada aqui faz a
   * conta da grade nem decide os achados. Abra pela barra lateral.
   */
  windows() {
    settings.General.GridMonitors = "2";
    // Desfazer arrumação: só depois de um Arrange in grid.
    let undoReady = false;
    const monitors = [
      { index: 1, display: 2, primary: false, bounds: { x: -1920, y: 360, w: 1920, h: 1080 }, work: { x: -1920, y: 360, w: 1920, h: 1032 }, scalePercent: 125 },
      { index: 2, display: 1, primary: true, bounds: { x: 0, y: 0, w: 2560, h: 1440 }, work: { x: 0, y: 0, w: 2560, h: 1392 }, scalePercent: 100 },
    ];
    // As seis células de 816x638 do monitor da direita, como `plan_grid` daria.
    const slots = [0, 1, 2, 3, 4, 5].map((i) => ({
      monitor: 2,
      rect: { x: 34 + (i % 3) * 836, y: 38 + Math.floor(i / 3) * 658, w: 816, h: 638 },
    }));
    const plan = (count: number) => ({
      monitors: [2],
      count,
      cell: { w: 816, h: 638 },
      source: "openWindows",
      slots,
      shrunk: false,
      grownToMinimum: false,
      fits: count <= slots.length,
    });
    const windows = [
      { number: 1, rect: { x: 120, y: 90, w: 816, h: 638 }, state: "normal", ownSize: false, openedByApp: true, monitor: 2, label: accounts[0]?.Username ?? null },
      { number: 2, rect: { x: 400, y: 260, w: 816, h: 638 }, state: "normal", ownSize: false, openedByApp: true, monitor: 2, label: accounts[1]?.Username ?? null },
      { number: 3, rect: { x: -1800, y: 420, w: 816, h: 638 }, state: "normal", ownSize: false, openedByApp: true, monitor: 1, label: accounts[2]?.Username ?? null },
      { number: 4, rect: { x: -8, y: -8, w: 2576, h: 1408 }, state: "maximized", ownSize: false, openedByApp: false, monitor: 2, label: "Roblox" },
    ];
    const findings = [
      { code: "overlap", severity: "problem", windows: [1, 2], monitors: [], count: 1, size: null, fixes: [{ kind: "arrangeNow" }] },
      { code: "scale_mismatch", severity: "warning", windows: [], monitors: [1, 2], count: 2, size: null, fixes: [{ kind: "selectMonitors", monitors: [2] }] },
      { code: "on_unselected_monitor", severity: "warning", windows: [3], monitors: [2], count: 1, size: null, fixes: [{ kind: "selectMonitors", monitors: [1, 2] }, { kind: "arrangeNow" }] },
      { code: "maximized", severity: "warning", windows: [4], monitors: [], count: 1, size: null, fixes: [{ kind: "arrangeNow" }] },
      { code: "grid_too_small", severity: "info", windows: [], monitors: [], count: 0, size: null, fixes: [{ kind: "enableBestSize" }] },
    ];
    const report = [
      "**MultiAlt window checkup**",
      "App 0.0.0-harness (PRO build) · Windows 11 Home (24H2, build 26200)",
      "",
      "**Monitors** (2)",
      "- M2: 1920x1080 at -1920,360 · work 1920x1032 · scale 125% · grid no",
      "- M1 (main): 2560x1440 at 0,0 · work 2560x1392 · scale 100% · grid yes",
    ].join(String.fromCharCode(10));
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "list_display_monitors":
          return monitors.map((m) => ({ index: m.index, display: m.display, x: m.work.x, y: m.work.y, width: m.work.w, height: m.work.h, primary: m.primary }));
        case "plan_window_grid":
          return delayed({ monitors, plan: plan(Number(args?.windows ?? 4)), openWindows: 4 }, 150);
        case "run_window_checkup":
          return delayed({ app: {}, monitors, windows, settings: {}, plan: plan(4), findings, report }, 700);
        case "arrange_windows_grid":
          undoReady = true;
          return delayed({ arranged: 4, total: 4 }, 300);
        // Barra de ferramentas (lote RAM+, onda 2): respostas prontas.
        case "window_arrange_undo_available":
          return undoReady;
        case "undo_window_arrange":
          undoReady = false;
          return delayed({ restored: 3, skipped: 1 }, 200);
        case "bring_all_windows_to_front":
          return delayed({ raised: 4, restored: 1 }, 150);
        case "minimize_all_except":
          return delayed({ minimized: 4, kept: 0 }, 150);
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Histórico de sessões (ideia 6): a conta 1 tem duas semanas de sessões em
   * três jogos — em jogo agora, quedas com motivo, teleporte, saída, o app
   * fechado no meio e um aviso de moderação; a conta 2 não tem nada. Abra o
   * painel da conta (selecione TestAccount1). O backend mandaria a lista já
   * montada, da mais nova para a mais velha: é o que vai aqui.
   */
  history() {
    const now = Date.now();
    const min = 60_000;
    const day = 86_400_000;
    const s = (
      startAgo: number,
      minutes: number | null,
      placeId: number | null,
      end: string,
      extra: Record<string, unknown> = {}
    ) => ({
      startedAt: now - startAgo,
      endedAt: minutes === null ? null : now - startAgo + minutes * min,
      placeId,
      jobId: placeId ? `job-${Math.round(startAgo / min)}` : null,
      end,
      dropKind: null,
      reason: null,
      code: null,
      message: null,
      ...extra,
    });
    const first = [
      s(25 * min, null, 6516141723, "ongoing"),
      s(95 * min, 62, 6516141723, "dropped", { dropKind: "disconnected", reason: "connectionLost", code: 277 }),
      s(3 * 60 * min, 40, 606849621, "teleported"),
      s(day + 2 * 60 * min, 120, 606849621, "dropped", { dropKind: "kicked", code: 267, message: "You were AFK for too long" }),
      s(day + 5 * 60 * min, 0, null, "moderated"),
      s(2 * day, 180, 15101393044, "left"),
      s(3 * day, 95, 6516141723, "appClosed"),
      s(5 * day, 30, 6516141723, "dropped", { dropKind: "serverShutdown", code: 274 }),
      s(9 * day, 240, 606849621, "closed"),
      s(20 * day, 300, 15101393044, "left"),
    ];
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_session_history") return Number(args?.userId) === accounts[0].UserID ? first : [];
      if (cmd === "save_history_export") return "C:/Users/you/AppData/Local/Roblox Account Manager/exports/history.csv";
      return baseHandler(cmd, args);
    });
  },

  /**
   * Histórico de sessões de jogo da página Session (14/11/2026): uma sessão em
   * jogo agora (3 contas, 2 ainda jogando), uma de ontem com 5 contas, quedas,
   * voltas, região e kick, e outras mais velhas. Vem como o backend manda
   * (`build_game_sessions`, da mais nova para a mais velha); o X, o "Undo" e o
   * "Clear all" mexem nesta lista em memória como o arquivo mexeria.
   * `&free=1`: a resposta da grátis (só a última, em resumo). Página Session.
   */
  "game-sessions"() {
    const now = Date.now();
    const min = 60_000;
    const day = 86_400_000;
    const free = params.get("free") === "1";
    const ids = accounts.map((a) => a.UserID);
    const acct = (
      i: number,
      joinedAgo: number,
      minutes: number | null,
      end: string,
      extra: Record<string, unknown> = {}
    ) => ({
      userId: ids[i % ids.length],
      joinedAt: now - joinedAgo,
      leftAt: minutes === null ? null : now - joinedAgo + minutes * min,
      playMs: (minutes ?? Math.round(joinedAgo / min)) * min,
      drops: 0,
      rejoins: 0,
      teleports: 0,
      servers: [`9f3c2a1b-${i}e4d-4c1a-9b2f-${String(joinedAgo).slice(0, 6)}`],
      region: null as string | null,
      end,
      dropKind: null,
      reason: null,
      code: null,
      message: null,
      ...extra,
    });
    const session = (
      id: string,
      placeId: number | null,
      startAgo: number,
      minutes: number | null,
      end: string,
      list: ReturnType<typeof acct>[]
    ) => ({
      id,
      placeId,
      startedAt: now - startAgo,
      endedAt: minutes === null ? null : now - startAgo + minutes * min,
      ongoing: minutes === null,
      accountCount: list.length,
      durationMs: (minutes ?? Math.round(startAgo / min)) * min,
      playMs: list.reduce((sum, a) => sum + a.playMs, 0),
      playingAccounts: list.filter((a) => a.end === "ongoing").length,
      drops: list.reduce((sum, a) => sum + a.drops, 0),
      rejoins: list.reduce((sum, a) => sum + a.rejoins, 0),
      end,
      accounts: list,
    });
    let sessions = [
      session("6516141723-a", 6516141723, 47 * min, null, "ongoing", [
        acct(0, 47 * min, null, "ongoing", { region: "Miami, US" }),
        acct(1, 46 * min, null, "ongoing", { region: "Miami, US", drops: 1, rejoins: 1 }),
        acct(2, 45 * min, 20, "left"),
      ]),
      session("606849621-b", 606849621, day + 3 * 60 * min, 194, "dropped", [
        acct(0, day + 3 * 60 * min, 190, "left", { region: "Frankfurt, DE", teleports: 1 }),
        acct(1, day + 3 * 60 * min - min, 188, "closed", { region: "Frankfurt, DE" }),
        acct(2, day + 3 * 60 * min - 2 * min, 120, "dropped", {
          drops: 3,
          rejoins: 2,
          dropKind: "disconnected",
          reason: "connectionLost",
          code: 277,
        }),
        acct(3, day + 2 * 60 * min, 74, "dropped", {
          drops: 1,
          dropKind: "kicked",
          code: 267,
          message: "You were kicked for being AFK too long",
        }),
        acct(4, day + 3 * 60 * min - 3 * min, 191, "appClosed"),
      ]),
      session("15101393044-c", 15101393044, 2 * day, 182, "left", [acct(0, 2 * day, 182, "left")]),
      session("6516141723-d", 6516141723, 3 * day, 95, "appClosed", [
        acct(0, 3 * day, 95, "appClosed"),
        acct(1, 3 * day, 95, "appClosed"),
      ]),
      session("606849621-e", 606849621, 9 * day, 240, "closed", [acct(0, 9 * day, 240, "closed")]),
      session("0-f", null, 20 * day, 12, "unknown", [acct(2, 20 * day, 12, "unknown")]),
    ];
    let lastDeleted: { batchId: number; session: (typeof sessions)[number] } | null = null;
    let nextBatch = 1;
    const changed = () => harnessEmit("session-history-changed", { userIds: [] });
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_game_sessions": {
          const list = free
            ? sessions.slice(0, 1).map((s) => ({
                ...s,
                accounts: [],
                playMs: 0,
                playingAccounts: 0,
                drops: 0,
                rejoins: 0,
                end: s.ongoing ? "ongoing" : "unknown",
              }))
            : sessions;
          return delayed({ sessions: list, total: sessions.length, full: !free, asOf: Date.now() }, 300);
        }
        case "delete_game_session": {
          const target = sessions.find((s) => s.id === args?.id && !s.ongoing);
          if (!target) return null;
          sessions = sessions.filter((s) => s !== target);
          lastDeleted = { batchId: nextBatch++, session: target };
          changed();
          return lastDeleted.batchId;
        }
        case "undo_delete_game_session": {
          if (!lastDeleted || lastDeleted.batchId !== args?.batchId) return false;
          sessions = [...sessions, lastDeleted.session].sort((a, b) => b.startedAt - a.startedAt);
          lastDeleted = null;
          changed();
          return true;
        }
        case "clear_session_history": {
          const before = sessions.length;
          sessions = sessions.filter((s) => s.ongoing);
          lastDeleted = null;
          changed();
          return before - sessions.length;
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * "Report a problem" (15/11/2026): três quedas como `get_problem_report`
   * devolve — um 256 que reconectou, um 273 que parou de propósito (a mesma
   * conta aberta em outro aparelho) e um 277 com a reconexão desligada (na
   * grátis, `&free=1`: "não tentou, é PRO"). Clique em "Report a problem" na
   * página Session: o diálogo mostra a prévia do arquivo único (resumo em
   * cima, completo embaixo) e manda enviá-lo no Discord. `&saveFail=1`: gravar
   * falha e aparece o plano B (copiar o texto).
   */
  "report-problem"() {
    const free = params.get("free") === "1" || true;
    const saveFail = params.get("saveFail") === "1";
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_problem_report") return delayed(reportProblemFixture(Date.now(), free), 400);
      if (cmd === "save_problem_report" && saveFail) return Promise.reject("Could not save the report: Access is denied. (os error 5)");
      return baseHandler(cmd, args);
    });
  },

  /**
   * "Por que as contas caíram?" (Session › Drop report, 14/11/2026): uma
   * semana de quedas realistas — a internet caindo para todas as contas juntas
   * (3 vezes), quedas soltas de rede (277, 279 e o 256 "unknown error"), um
   * kick de AFK, a mesma conta aberta no celular (273), servidor fechando
   * (288), clientes quebrando com pouca memória e um 282. Vem como o backend
   * manda (`drop_report`): ranking, pontos e, na PRO, o diagnóstico.
   * `&free=1`: a resposta da grátis/sem licença (o relatório é PRO desde
   * 14/11/2026: o comando recusa com `PRO_REQUIRED:drop_report`). `&empty=1`: sem
   * quedas. Página Session › Drop report.
   */
  drops() {
    const now = Date.now();
    const min = 60_000;
    const hour = 60 * min;
    const day = 24 * hour;
    const free = params.get("free") === "1";
    const empty = params.get("empty") === "1";
    const ids = accounts.map((a) => a.UserID);
    const uid = (i: number) => ids[i % ids.length];
    type Drop = { at: number; userId: number; category: string; code: number | null; placeId: number; message?: string };
    const drops: Drop[] = [];
    const add = (agoMs: number, i: number, category: string, code: number | null, placeId = 6516141723, message?: string) =>
      drops.push({ at: now - agoMs, userId: uid(i), category, code, placeId, message });
    if (!empty) {
      // A internet caiu: todas as contas no mesmo minuto, três vezes.
      for (const ago of [6 * day + 3 * hour, 3 * day + 20 * hour, 9 * hour]) {
        ids.forEach((_, i) => add(ago - i * 9_000, i, "network", 277));
      }
      add(5 * day, 1, "network", 279);
      add(2 * day + 4 * hour, 2, "network", 256, 6516141723, "Lost connection due to an unknown error");
      add(26 * hour, 0, "kicked", 267, 606849621, "You were kicked for being AFK too long");
      add(4 * day, 3, "elsewhere", 273, 6516141723, "Same account launched to experience from different device.");
      add(30 * hour, 3, "elsewhere", 273);
      add(2 * day, 1, "serverShutdown", 288, 606849621);
      add(5 * day + 2 * hour, 2, "client", null);
      add(day + 7 * hour, 2, "client", null);
      add(3 * hour, 2, "client", null);
      add(40 * min, 0, "blocked", 282, 6516141723, "Disconnected from the experience. Please reconnect.");
    }
    const uncertain = new Set([256, 282]);
    setInvokeHandler((cmd, args) => {
      if (cmd !== "get_drop_report") return baseHandler(cmd, args);
      if (free) return Promise.reject("PRO_REQUIRED:drop_report");
      const periodDays = [1, 7, 30].includes(Number(args?.periodDays)) ? Number(args?.periodDays) : 7;
      const since = now - periodDays * day;
      const inPeriod = drops.filter((d) => d.at >= since).sort((a, b) => a.at - b.at);
      const together = (d: Drop) => inPeriod.some((o) => o.userId !== d.userId && Math.abs(o.at - d.at) <= min);
      const count = <K,>(list: K[]) => {
        const m = new Map<K, number>();
        for (const k of list) m.set(k, (m.get(k) ?? 0) + 1);
        return [...m.entries()].sort((a, b) => b[1] - a[1]);
      };
      const categories = count(inPeriod.map((d) => d.category)).map(([category, n]) => {
        const mine = inPeriod.filter((d) => d.category === category);
        return {
          category,
          count: n,
          together: mine.filter(together).length,
          codes: count(mine.map((d) => d.code)).map(([code, c]) => ({
            code,
            count: c,
            uncertain: code !== null && uncertain.has(code),
          })),
          accounts: count(mine.map((d) => d.userId)).slice(0, 3).map(([id, c]) => ({ id, count: c })),
          games: count(mine.map((d) => d.placeId)).slice(0, 3).map(([id, c]) => ({ id, count: c })),
          message: mine.find((d) => d.message)?.message ?? null,
        };
      });
      const points = inPeriod.map((d) => ({ at: d.at, userId: d.userId, category: d.category, together: together(d) }));
      let moments = 0;
      let momentDrops = 0;
      for (let i = 0; i < inPeriod.length; ) {
        let j = i + 1;
        while (j < inPeriod.length && inPeriod[j].at - inPeriod[j - 1].at <= min) j++;
        if (new Set(inPeriod.slice(i, j).map((d) => d.userId)).size >= 2) {
          moments++;
          momentDrops += j - i;
        }
        i = j;
      }
      const network = inPeriod.filter((d) => d.category === "network");
      const diagnosis =
        inPeriod.length < 5
          ? { enoughData: false, minDrops: 5, findings: [] }
          : {
              enoughData: true,
              minDrops: 5,
              findings: [
                ...(moments >= 2
                  ? [
                      {
                        kind: "connectionTogether",
                        confidence: "high",
                        count: momentDrops,
                        of: network.length,
                        userId: null,
                        placeId: null,
                        value: moments,
                        fixes: ["reconnect"],
                      },
                    ]
                  : []),
                {
                  kind: "lowMemory",
                  confidence: "medium",
                  count: 3,
                  of: 5,
                  userId: null,
                  placeId: null,
                  value: 640,
                  fixes: ["memoryLimit", "easySetup"],
                },
              ],
            };
      return delayed(
        {
          periodDays,
          since,
          asOf: now,
          total: inPeriod.length,
          accountsDropped: new Set(inPeriod.map((d) => d.userId)).size,
          accountsPlayed: ids.length,
          playMs: periodDays * ids.length * 5 * hour,
          togetherMoments: moments,
          togetherDrops: momentDrops,
          recovered: Math.max(0, inPeriod.length - 3),
          notRecovered: inPeriod.length > 0 ? 1 : 0,
          lowMemoryDrops: inPeriod.filter((d) => d.category === "client").length,
          categories,
          points,
          // "Each drop": os fatos de cada queda. Os clientes que quebraram
          // trazem a autópsia (caixa de erro, última linha do log, dump).
          recent: inPeriod
            .slice()
            .reverse()
            .slice(0, 50)
            .map((d, i) => {
              const crashed = d.category === "client";
              return {
                at: d.at,
                userId: d.userId,
                placeId: d.placeId,
                region: "Miami, US",
                category: d.category,
                uncertain: d.code !== null && uncertain.has(d.code),
                code: d.code,
                message: d.message ?? null,
                detected: crashed ? (i % 2 === 0 ? "errorDialog" : "processEnded") : "log",
                inGameMs: (i + 1) * 47 * min,
                othersNearby: together(d) ? ids.length - 1 : 0,
                concurrent: ids.length,
                freeMemoryMb: crashed ? 640 : 5_200,
                totalMemoryMb: 16_384,
                lowMemory: crashed,
                dialogTitle: crashed && i % 2 === 0 ? "Roblox" : null,
                dialogText: crashed && i % 2 === 0 ? "An unexpected error occurred and Roblox needs to quit. We're sorry!" : null,
                lastLogError: crashed ? "Failed to allocate texture memory: out of memory" : null,
                ranMs: crashed ? (i + 2) * 53 * min : null,
                crashDump: crashed ? i % 2 === 0 : null,
                afterRejoin: false,
                recovery: i % 3 === 0 ? "reconnected" : null,
              };
            }),
          diagnosis: free ? null : diagnosis,
          diagnosisLocked: free,
        },
        350
      );
    });
  },

  /**
   * Abas History e Drop report da página Session (14/11/2026): 30 dias de
   * histórico como o backend devolve — a internet caindo para várias contas no
   * mesmo minuto, kicks de inatividade (278), clientes quebrando (alguns com
   * pouca memória, com a caixa de erro e a última linha do log), kicks do
   * jogo, servidores reiniciando, a mesma conta aberta noutro lugar e um 282;
   * cada queda com o que veio depois (reconectou, voltou sozinha, desistiu).
   * Sessões de jogo dos mesmos dias. "Clear history" zera tudo menos a sessão
   * em jogo. `&free=1`: a resposta da grátis. `&empty=1`: nada gravado ainda.
   * Abra a página Session e as abas History / Drop report.
   */
  "session-report"() {
    const now = Date.now();
    const min = 60_000;
    const hour = 60 * min;
    const day = 24 * hour;
    const free = params.get("free") === "1";
    const empty = params.get("empty") === "1";
    const ids = accounts.map((a) => a.UserID);
    const uid = (i: number) => ids[i % ids.length];
    // Sorteio com semente: a mesma tela a cada recarga.
    let seed = 20261114;
    const rand = () => {
      seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
      return seed / 2_147_483_648;
    };
    const pick = <T,>(list: readonly T[]) => list[Math.floor(rand() * list.length)];
    const GAMES = [6516141723, 606849621, 15101393044] as const;

    type Drop = {
      at: number;
      userId: number;
      placeId: number;
      category: string;
      code: number | null;
      message: string | null;
      detected: string;
      inGameMs: number;
      freeMemoryMb: number;
      lowMemory: boolean;
      dialogTitle: string | null;
      dialogText: string | null;
      lastLogError: string | null;
      ranMs: number | null;
      crashDump: boolean | null;
      recovery: string | null;
    };
    let drops: Drop[] = [];
    const add = (agoMs: number, i: number, category: string, code: number | null, extra: Partial<Drop> = {}) =>
      drops.push({
        at: now - agoMs,
        userId: uid(i),
        placeId: GAMES[i % 2],
        category,
        code,
        message: null,
        detected: "log",
        inGameMs: Math.round((40 + rand() * 260) * min),
        freeMemoryMb: Math.round(3_800 + rand() * 4_000),
        lowMemory: false,
        dialogTitle: null,
        dialogText: null,
        lastLogError: null,
        ranMs: null,
        crashDump: null,
        recovery: pick(["reconnected", "reconnected", "backByItself", null] as const),
        ...extra,
      });

    if (!empty) {
      // A internet caiu: várias contas no mesmo minuto.
      const bursts = [3 * hour, 2 * day + 5 * hour, 6 * day + 21 * hour, 11 * day + 2 * hour, 17 * day + 14 * hour, 26 * day + 9 * hour];
      bursts.forEach((ago, b) => {
        const size = Math.min(ids.length, 3 + (b % 3));
        for (let i = 0; i < size; i++) add(ago - i * 11_000, i + b, "network", pick([277, 277, 279] as const));
      });
      // O servidor reiniciou: todas as contas daquele jogo juntas.
      for (const ago of [4 * day + 7 * hour, 19 * day + 3 * hour]) {
        for (let i = 0; i < Math.min(3, ids.length); i++) add(ago - i * 6_000, i, "serverShutdown", 288, { recovery: "rejoined" });
      }
      // Kicks de inatividade, um de cada vez.
      for (let k = 0; k < 12; k++) {
        add(40 * min + k * 2.3 * day + rand() * 6 * hour, k + 1, "idle", 278, {
          message: "You were disconnected for being idle 20 minutes",
          recovery: pick(["reconnected", "reconnected", "gaveUp"] as const),
        });
      }
      // Clientes que quebraram (metade com pouca memória).
      for (let k = 0; k < 8; k++) {
        const low = k % 2 === 0;
        const dialog = k % 3 === 0;
        add(9 * hour + k * 3.4 * day, k + 2, "client", null, {
          detected: dialog ? "crashDialog" : "processEnded",
          freeMemoryMb: low ? Math.round(420 + rand() * 400) : Math.round(4_000 + rand() * 3_000),
          lowMemory: low,
          dialogTitle: dialog ? "Roblox Crash" : null,
          dialogText: dialog ? "An unexpected error occurred and Roblox needs to quit. We're sorry!" : null,
          lastLogError: low ? "Failed to allocate texture memory: out of memory" : "Rendering device lost",
          ranMs: Math.round((60 + rand() * 300) * min),
          crashDump: dialog,
          recovery: pick(["reconnected", "gaveUp", null] as const),
        });
      }
      add(26 * hour, 0, "kicked", 267, { message: "You were kicked from this experience: AFK too long", placeId: GAMES[2] });
      add(8 * day, 2, "kicked", 267, { message: "Server is full, try again later", placeId: GAMES[2] });
      add(4 * day + 2 * hour, 3, "elsewhere", 273, {
        message: "Same account launched to experience from different device.",
        recovery: "stopped",
      });
      add(22 * day, 1, "blocked", 282, { recovery: "gaveUp" });
    }
    drops = drops.filter((d) => d.at > now - 30 * day).sort((a, b) => a.at - b.at);

    // Sessões de jogo dos mesmos dias: uma ou duas idas por dia, todas as contas.
    type Session = { id: string; placeId: number; startedAt: number; endedAt: number | null; ongoing: boolean };
    let sessions: Session[] = [];
    if (!empty) {
      sessions.push({ id: `${GAMES[0]}-live`, placeId: GAMES[0], startedAt: now - 5 * hour, endedAt: null, ongoing: true });
      for (let d = 0; d < 30; d++) {
        const start = now - (d + 1) * day + 10 * hour;
        sessions.push({ id: `${GAMES[d % 3]}-${d}a`, placeId: GAMES[d % 3], startedAt: start, endedAt: start + (3 + (d % 4)) * hour, ongoing: false });
        if (d % 2 === 0) {
          const late = start + 9 * hour;
          sessions.push({ id: `${GAMES[(d + 1) % 3]}-${d}b`, placeId: GAMES[(d + 1) % 3], startedAt: late, endedAt: late + 2 * hour, ongoing: false });
        }
      }
    }
    const playIn = (since: number) =>
      sessions.reduce((sum, s) => {
        const from = Math.max(s.startedAt, since);
        const to = s.endedAt ?? now;
        return sum + Math.max(0, to - from) * ids.length;
      }, 0);

    const sessionsPage = () => {
      const list = [...sessions].sort((a, b) => b.startedAt - a.startedAt);
      const rows = list.map((s) => {
        const mine = drops.filter((d) => d.at >= s.startedAt && d.at <= (s.endedAt ?? now));
        return {
          id: s.id,
          placeId: s.placeId,
          startedAt: s.startedAt,
          endedAt: s.endedAt,
          ongoing: s.ongoing,
          accountCount: ids.length,
          durationMs: (s.endedAt ?? now) - s.startedAt,
          playMs: ((s.endedAt ?? now) - s.startedAt) * ids.length,
          playingAccounts: s.ongoing ? ids.length : 0,
          drops: mine.length,
          rejoins: mine.filter((d) => d.recovery !== null).length,
          end: s.ongoing ? "ongoing" : mine.length > 0 ? "dropped" : "left",
          accounts: ids.map((userId, i) => ({
            userId,
            joinedAt: s.startedAt + i * 9_000,
            leftAt: s.ongoing ? null : s.endedAt,
            playMs: (s.endedAt ?? now) - s.startedAt,
            drops: mine.filter((d) => d.userId === userId).length,
            rejoins: mine.filter((d) => d.userId === userId && d.recovery !== null).length,
            teleports: 0,
            servers: [`9f3c2a1b-${i}e4d-4c1a-9b2f-${String(s.startedAt).slice(-6)}`],
            region: "Miami, US",
            end: s.ongoing ? "ongoing" : "left",
            dropKind: null,
            reason: null,
            code: null,
            message: null,
          })),
        };
      });
      const shown = free
        ? rows.slice(0, 1).map((r) => ({ ...r, accounts: [], playMs: 0, playingAccounts: 0, drops: 0, rejoins: 0, end: r.ongoing ? "ongoing" : "unknown" }))
        : rows;
      return { sessions: shown, total: rows.length, full: !free, asOf: Date.now() };
    };

    const report = (periodDays: number) => {
      const since = now - periodDays * day;
      const inPeriod = drops.filter((d) => d.at >= since);
      const near = (d: Drop) => inPeriod.filter((o) => o.userId !== d.userId && Math.abs(o.at - d.at) <= min).length;
      const count = <K,>(list: K[]) => {
        const m = new Map<K, number>();
        for (const k of list) m.set(k, (m.get(k) ?? 0) + 1);
        return [...m.entries()].sort((a, b) => b[1] - a[1]);
      };
      const uncertain = new Set([256, 282]);
      const categories = count(inPeriod.map((d) => d.category)).map(([category, n]) => {
        const mine = inPeriod.filter((d) => d.category === category);
        return {
          category,
          count: n,
          together: mine.filter((d) => near(d) > 0).length,
          codes: count(mine.map((d) => d.code)).map(([code, c]) => ({ code, count: c, uncertain: code !== null && uncertain.has(code) })),
          accounts: count(mine.map((d) => d.userId)).slice(0, 3).map(([id, c]) => ({ id, count: c })),
          games: count(mine.map((d) => d.placeId)).slice(0, 3).map(([id, c]) => ({ id, count: c })),
          message: mine.find((d) => d.message)?.message ?? null,
        };
      });
      let moments = 0;
      let momentDrops = 0;
      for (let i = 0; i < inPeriod.length; ) {
        let j = i + 1;
        while (j < inPeriod.length && inPeriod[j].at - inPeriod[j - 1].at <= min) j++;
        if (new Set(inPeriod.slice(i, j).map((d) => d.userId)).size >= 2) {
          moments++;
          momentDrops += j - i;
        }
        i = j;
      }
      const lowMemory = inPeriod.filter((d) => d.lowMemory);
      const network = inPeriod.filter((d) => d.category === "network");
      const findings = [
        ...(moments >= 2
          ? [{ kind: "connectionTogether", confidence: "high", count: momentDrops, of: network.length, userId: null, placeId: null, value: moments, fixes: ["reconnect"] }]
          : []),
        ...(lowMemory.length >= 2
          ? [{ kind: "lowMemory", confidence: "medium", count: lowMemory.length, of: inPeriod.filter((d) => d.category === "client").length, userId: null, placeId: null, value: 640, fixes: ["memoryLimit", "easySetup"] }]
          : []),
      ];
      const played = playIn(since);
      return {
        periodDays,
        since,
        asOf: now,
        total: inPeriod.length,
        accountsDropped: new Set(inPeriod.map((d) => d.userId)).size,
        accountsPlayed: played > 0 ? ids.length : 0,
        playMs: played,
        togetherMoments: moments,
        togetherDrops: momentDrops,
        recovered: inPeriod.filter((d) => ["reconnected", "backByItself", "rejoined"].includes(d.recovery ?? "")).length,
        notRecovered: inPeriod.filter((d) => ["gaveUp", "stopped"].includes(d.recovery ?? "")).length,
        lowMemoryDrops: lowMemory.length,
        categories,
        points: inPeriod.map((d) => ({ at: d.at, userId: d.userId, category: d.category, together: near(d) > 0 })),
        recent: inPeriod
          .slice()
          .reverse()
          .slice(0, 50)
          .map((d) => ({
            at: d.at,
            userId: d.userId,
            placeId: d.placeId,
            region: "Miami, US",
            category: d.category,
            uncertain: d.code !== null && uncertain.has(d.code),
            code: d.code,
            message: d.message,
            detected: d.detected,
            inGameMs: d.inGameMs,
            othersNearby: near(d),
            concurrent: ids.length,
            freeMemoryMb: d.freeMemoryMb,
            totalMemoryMb: 16_384,
            lowMemory: d.lowMemory,
            dialogTitle: d.dialogTitle,
            dialogText: d.dialogText,
            lastLogError: d.lastLogError,
            ranMs: d.ranMs,
            crashDump: d.crashDump,
            afterRejoin: false,
            recovery: d.recovery,
          })),
        diagnosis: free ? null : inPeriod.length < 5 ? { enoughData: false, minDrops: 5, findings: [] } : { enoughData: true, minDrops: 5, findings },
        diagnosisLocked: free,
      };
    };

    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_game_sessions":
          return delayed(sessionsPage(), 250);
        case "get_drop_report": {
          // O relatório é PRO (`drop_report`): sem licença o backend recusa.
          if (free) return Promise.reject("PRO_REQUIRED:drop_report");
          const periodDays = [1, 7, 30].includes(Number(args?.periodDays)) ? Number(args?.periodDays) : 7;
          return delayed(report(periodDays), 300);
        }
        case "clear_session_history": {
          const before = drops.length + sessions.length;
          drops = [];
          sessions = sessions.filter((s) => s.ongoing).map((s) => ({ ...s }));
          harnessEmit("session-history-changed", { userIds: ids });
          return before - sessions.length;
        }
        case "delete_game_session": {
          const target = sessions.find((s) => s.id === args?.id && !s.ongoing);
          if (!target) return null;
          sessions = sessions.filter((s) => s !== target);
          harnessEmit("session-history-changed", { userIds: [] });
          return 1;
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Presets de launch (ideia 13): três presets como o backend devolve — um com
   * horário de abrir e fechar e dois clientes ainda abertos, um com VIP dos
   * favoritos e um com uma conta que saiu do app. Salvar e apagar ficam em
   * memória, como o arquivo `RAMLaunchPresets.json` ficaria. Abra pela Toolbar
   * (Presets) ou pela Choose Game (Save as preset).
   */
  presets() {
    const hour = 3_600_000;
    let presets: Record<string, unknown>[] = [
      {
        id: "preset-1",
        name: "Morning farm",
        userIds: accounts.slice(0, 4).map((a) => a.UserID),
        placeId: 6516141723,
        jobId: "",
        gameName: "Blox Fruits",
        vipName: null,
        arrangeGrid: true,
        schedule: { openEnabled: true, openAt: "08:00", days: [0, 1, 2, 3, 4], closeEnabled: true, closeAt: "18:00" },
        nextOpenAt: Date.now() + 14 * hour,
        nextCloseAt: Date.now() + 4 * hour,
        openClients: 2,
        openUserIds: accounts.slice(0, 2).map((a) => a.UserID),
      },
      {
        id: "preset-2",
        name: "Squad VIP",
        userIds: accounts.slice(0, 2).map((a) => a.UserID),
        placeId: 606849621,
        jobId: "vip:ABC123",
        gameName: "Jailbreak",
        vipName: "Squad",
        arrangeGrid: false,
        schedule: null,
        nextOpenAt: null,
        nextCloseAt: null,
        openClients: 0,
      },
      {
        id: "preset-3",
        name: "Old alts",
        userIds: [accounts[accounts.length - 1].UserID, 999_999],
        placeId: 15101393044,
        jobId: "",
        gameName: "Steal a Brainrot",
        vipName: null,
        arrangeGrid: false,
        schedule: null,
        nextOpenAt: null,
        nextCloseAt: null,
        openClients: 0,
      },
    ];
    let serial = 10;
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_launch_presets") return presets;
      if (cmd === "save_launch_preset") {
        const preset = { ...(args?.preset as Record<string, unknown>) };
        if (!preset.id) preset.id = `preset-${++serial}`;
        const view = { nextOpenAt: null, nextCloseAt: null, openClients: 0, openUserIds: [], ...preset };
        presets = presets.some((p) => p.id === preset.id)
          ? presets.map((p) => (p.id === preset.id ? { ...p, ...view } : p))
          : [...presets, view];
        return preset;
      }
      if (cmd === "delete_launch_preset") {
        presets = presets.filter((p) => p.id !== args?.id);
        return true;
      }
      if (cmd === "launch_preset") return 2;
      if (cmd === "close_preset_clients") {
        presets = presets.map((p) => (p.id === args?.id ? { ...p, openClients: 0, openUserIds: [] } : p));
        return 2;
      }
      return baseHandler(cmd, args);
    });
    // Favoritos com um VIP, para o editor oferecer "Jogo — VIP: Squad".
    harnessGameLists = {
      favorites: [
        {
          placeId: 606849621,
          name: "Jailbreak",
          iconUrl: null,
          addedAt: 1,
          vipServers: [{ id: "v1", name: "Squad", link: "vip:ABC123" }],
        },
        { placeId: 6516141723, name: "Blox Fruits", iconUrl: null, addedAt: 2, vipServers: [] },
      ],
      recentGames: [],
      recentJobs: [],
    };
  },

  /**
   * Contas banidas/advertidas/encerradas (ideia 8) e uma que pede verificação
   * ao abrir (ideia 10, conta 6). Ver `harnessModeration`.
   */
  moderation() {
    const deadAfterCheck = new Set<number>();
    setInvokeHandler((cmd, args) => {
      if (cmd === "check_account_standing") {
        // Uma conta boa, uma crítica e uma com nome de situação que o app não conhece.
        const statuses = ["all_good", "critical", "at_risk"];
        const status = statuses[Number(args?.userId) % statuses.length];
        return { status, description: status === "critical" ? "You are close to a permanent ban. Make sure you are following the rules." : null };
      }
      if (cmd === "check_account_moderation") {
        const userId = Number(args?.userId);
        const result = harnessModeration(userId);
        if (result.error) throw result.error;
        harnessEmit("account-moderation", { userId, status: result.status });
        return result.status;
      }
      if (cmd === "check_accounts") {
        // O que o backend devolveria (`commands/account_check.rs`), aos poucos:
        // progresso a cada conta, moderação de quem respondeu e o resumo. A
        // conta 6 tem o cookie morto (401), a 5 pegou o limite do Roblox.
        const ids = ((args?.userIds as number[] | undefined) ?? []).map(Number);
        return new Promise((resolve) => {
          const summary = { total: 0, ok: 0, warned: 0, invalid: 0, banned: 0, unknown: 0, results: [] as unknown[] };
          harnessEmit("account-check-progress", { done: 0, total: ids.length });
          ids.forEach((userId, index) => {
            setTimeout(() => {
              const result = harnessModeration(userId);
              let outcome: "ok" | "warned" | "invalid" | "banned" | "unknown";
              if (userId === 1006) {
                outcome = "invalid";
                deadAfterCheck.add(userId);
              }
              else if (result.error) outcome = "unknown";
              else {
                harnessEmit("account-moderation", { userId, status: result.status });
                const state = result.status?.state;
                outcome = state === "banned" || state === "terminated" ? "banned" : state === "warned" ? "warned" : "ok";
              }
              summary.total += 1;
              summary[outcome] += 1;
              summary.results.push({ userId, outcome });
              harnessEmit("account-check-progress", { done: summary.total, total: ids.length });
              if (summary.total === ids.length) resolve(summary);
            }, 500 * (index + 1));
          });
          if (ids.length === 0) resolve(summary);
        });
      }
      if (cmd === "get_accounts") {
        // O backend grava `Valid = false` em quem respondeu 401 no check.
        return accounts.map((a) => (deadAfterCheck.has(a.UserID) ? { ...a, Valid: false } : a));
      }
      if (cmd === "launch_roblox") {
        const userId = Number(args?.userId);
        if (userId === 1006) throw HARNESS_CHALLENGE_ERROR;
        const result = harnessModeration(userId);
        const state = result.status?.state;
        if (state === "banned" || state === "terminated") {
          harnessEmit("account-moderation", { userId, status: result.status });
          throw state === "terminated"
            ? "Skipped: Roblox terminated this account."
            : "Skipped: this account is banned until " +
                new Date(String(result.status?.until)).toLocaleString() +
                '. Moderator note: "Exploiting"';
        }
        return null;
      }
      return baseHandler(cmd, args);
    });
  },

  /**
   * Acordos atualizados (Termos / Privacidade): contas 1001-1003 com acordo
   * pendente (a 1003 sem id, só o navegador resolve), 1004 limitada pelo Roblox
   * (429), as outras sem pendência. O aceite responde 200 e zera a conta, como
   * o Roblox responderia quando dá certo; a 1002 recusa com 403.
   */
  terms() {
    const accepted = new Set<number>();
    const stateOf = (userId: number) => {
      if (accepted.has(userId)) return { pending: [] };
      if (userId === 1001) return { pending: [{ id: "agr-terms", title: "Terms of Use" }, { id: "agr-privacy", title: "Privacy Policy" }] };
      if (userId === 1002) return { pending: [{ id: "agr-terms", title: "Terms of Use" }] };
      if (userId === 1003) return { pending: [{ id: "", title: "Agreement" }] };
      return { pending: [] };
    };
    setInvokeHandler((cmd, args) => {
      const userId = Number(args?.userId);
      if (cmd === "check_account_terms") {
        if (userId === 1004) throw "Roblox is limiting requests right now. Try again in a minute.";
        return stateOf(userId);
      }
      if (cmd === "check_accounts_terms") {
        const ids = ((args?.userIds as number[] | undefined) ?? []).map(Number);
        return new Promise((resolve) => {
          const entries: unknown[] = [];
          ids.forEach((id, index) => {
            setTimeout(() => {
              const entry =
                id === 1004
                  ? { userId: id, status: null, error: "Roblox is limiting requests right now. Try again in a minute." }
                  : { userId: id, status: stateOf(id), error: null };
              entries.push(entry);
              harnessEmit("account-terms", entry);
              if (entries.length === ids.length) resolve(entries);
            }, 400 * (index + 1));
          });
          if (ids.length === 0) resolve(entries);
        });
      }
      if (cmd === "accept_account_terms") {
        if (userId === 1002) {
          return {
            accepted: false,
            remaining: stateOf(userId).pending,
            attempts: [{ shape: "objects", status: 403, body: '{"message":"Forbidden"}' }],
          };
        }
        accepted.add(userId);
        return { accepted: true, remaining: [], attempts: [{ shape: "objects", status: 200, body: "{}" }] };
      }
      return baseHandler(cmd, args);
    });
  },

  /**
   * O app inteiro com conteúdo: favoritos, recentes, busca de jogos, scripts,
   * versões, backups, contas em jogo. É o cenário da revisão de usabilidade —
   * tela vazia esconde onde o botão está e se o rótulo explica o que ele faz.
   */
  tour() {
    seedTourStorage();
    // A página Console também não pode estar vazia: algumas linhas do que o
    // app fez, chegando como o evento `launch-log` chegaria.
    tourLogLines(accounts.map((a) => a.UserID)).forEach((line, index) => {
      setTimeout(() => harnessEmit("launch-log", line), 300 * (index + 1));
    });
    const pages = realPlacePages as { id: string; playing: number; maxPlayers: number; ping: number | null }[][];
    const withTour = tourHandler(groupsHandler(baseHandler), accounts.map((a) => a.UserID));
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        emitRealPlaceScan(pages, Number(args.placeId) || 0);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      return withTour(cmd, args);
    });
  },

  /**
   * A Choose Game inteira com conteúdo, para o redesign das abas (13/11/2026):
   * o `tour` (vitrine com fileiras, favoritos, recentes, servidores) mais
   * amigos online com jogo, servidor escondido e site, e o cartão de perfil de
   * cada amigo (`get_user_profile_card`) chegando com a demora de uma consulta.
   * Só dados: quem decide quando abrir o cartão e o que mostrar é a UI.
   */
  "choose-game"() {
    seedTourStorage();
    const pages = realPlacePages as { id: string; playing: number; maxPlayers: number; ping: number | null }[][];
    const withTour = tourHandler(groupsHandler(baseHandler), accounts.map((a) => a.UserID));
    const FRIEND_GAMES = [
      { name: "Blox Fruits", placeId: 6516141723 },
      { name: "Steal a Brainrot", placeId: 15101393044 },
      { name: "Jailbreak", placeId: 606849621 },
      { name: "Adopt Me!", placeId: 920587237 },
    ];
    const FRIEND_NAMES = ["Yuhboy222", "PotatoPc", "whylagspikes", "NebulaQueen", "brick_by_brick", "LunaRBX", "Kaizen_07", "frostbyte"];
    const friendsOf = (accountIndex: number) =>
      accountIndex > 0
        ? []
        : FRIEND_NAMES.map((name, i) => {
            const game = FRIEND_GAMES[i % FRIEND_GAMES.length];
            // Um com o servidor escondido (sem Job ID), um no site, um no Studio.
            const presenceType = i === 5 ? 1 : i === 7 ? 3 : 2;
            const hidden = i === 3;
            return {
              userId: 9100 + i,
              name: name.toLowerCase(),
              displayName: name,
              presenceType,
              lastLocation: presenceType === 2 ? game.name : presenceType === 1 ? "Website" : "Studio",
              placeId: presenceType === 2 ? game.placeId : null,
              rootPlaceId: presenceType === 2 ? game.placeId : null,
              gameId: presenceType === 2 && !hidden ? `job-friend-${i}` : null,
            };
          });
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        emitRealPlaceScan(pages, Number(args.placeId) || 0);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      if (cmd === "get_online_friends_for_accounts") {
        const ids = [...new Set(((args.userIds as number[]) || []).filter((id) => id > 0))];
        const requestId = (args.requestId as number | undefined) ?? null;
        const rows = ids.map((userId, index) => ({ userId, error: null, friends: friendsOf(index) }));
        harnessEmit("friends-online-progress", { done: 0, total: rows.length, requestId, entry: null });
        return new Promise((resolve) => {
          rows.forEach((entry, index) => {
            setTimeout(() => {
              harnessEmit("friends-online-progress", { done: index + 1, total: rows.length, requestId, entry });
              if (index === rows.length - 1) resolve(rows);
            }, (index + 1) * 250);
          });
          if (rows.length === 0) resolve([]);
        });
      }
      if (cmd === "batched_get_avatar_headshots") {
        // Só os amigos têm foto de mentira; as contas seguem o `tour`.
        const ids = ((args.userIds as number[]) || []).map(Number).filter((id) => id >= 9100 && id < 9200);
        if (ids.length === 0) return withTour(cmd, args);
        return ids.map((id) => ({
          targetId: id,
          state: "Completed",
          imageUrl: fixtureIcon((FRIEND_NAMES[id - 9100] ?? "?")[0], ["#3b5bdb", "#0b7285", "#a61e4d", "#5f3dc4", "#2b8a3e", "#e67700"][id % 6]),
        }));
      }
      if (cmd === "get_user_profile_card") {
        const id = Number(args.userId);
        const n = id - 9100;
        return new Promise((resolve) =>
          setTimeout(
            () =>
              resolve({
                userId: id,
                created: new Date(Date.UTC(2017 + (n % 7), (n * 5) % 12, 3 + n)).toISOString(),
                friends: 54 + n * 37,
                followers: n === 1 ? 12_400 : 3 + n * 11,
                // Um dos números falhou na API: a tela mostra "—".
                following: n === 2 ? null : 7 + n,
              }),
            350
          )
        );
      }
      // Aba Follow: as prévias do jogador e do link, com a demora da rede.
      const friends = friendsOf(0);
      const later = <T,>(value: () => T, ms: number) =>
        new Promise<T>((resolve, reject) =>
          setTimeout(() => {
            try {
              resolve(value());
            } catch (e) {
              reject(e);
            }
          }, ms)
        );
      if (cmd === "lookup_user") {
        const name = String(args.username ?? "").trim();
        return later(() => {
          const friend = friends.find((f) => f.name === name.toLowerCase());
          if (!friend) throw `User '${name}' not found`;
          return { id: friend.userId, name: friend.name, displayName: friend.displayName };
        }, 250);
      }
      if (cmd === "get_presence") {
        const ids = ((args.userIds as number[]) || []).map(Number);
        if (!ids.some((id) => id >= 9100 && id < 9200)) return withTour(cmd, args);
        return later(
          () =>
            ids.map((id) => {
              const f = friends.find((x) => x.userId === id);
              // O último amigo está offline (o "Wait until they're in a game").
              if (!f || id === 9106) return { userId: id, userPresenceType: 0, lastLocation: "", placeId: null, rootPlaceId: null, gameId: null };
              return { userPresenceType: f.presenceType, ...f };
            }),
          300
        );
      }
      if (cmd === "resolve_join_link") {
        const link = String(args.link ?? "").trim();
        return later(() => {
          const vip = link.match(/games\/(\d+).*privateServerLinkCode=([^&]+)/i);
          if (vip) return { kind: "private", placeId: Number(vip[1]), jobId: "", accessCode: "", linkCode: vip[2], launchData: "", inviterId: null, note: null };
          // Link de compartilhamento de servidor privado (`type=Server`): o
          // backend troca o código do share pelo do servidor e acha o place.
          const shareServer = link.match(/share\?code=([^&]+)&type=Server/i);
          if (shareServer) {
            return { kind: "private", placeId: 15101393044, jobId: "", accessCode: "", linkCode: `ps-${shareServer[1]}`, launchData: "", inviterId: null, note: null };
          }
          if (/share\?code=/i.test(link)) {
            return { kind: "invite", placeId: 6516141723, jobId: "job-invite-1", accessCode: "", linkCode: "", launchData: "", inviterId: 9100, note: /old/i.test(link) ? "Expired" : null };
          }
          const game = link.match(/games\/(\d+)/i) ?? link.match(/placeId=(\d+)/i);
          if (game) {
            const job = link.match(/gameInstanceId=([^&]+)/i)?.[1] ?? "";
            return { kind: job ? "job" : "place", placeId: Number(game[1]), jobId: job, accessCode: "", linkCode: "", launchData: "", inviterId: null, note: null };
          }
          throw "Link not recognized. Paste a Roblox game, invite or private server link.";
        }, 450);
      }
      return withTour(cmd, args);
    });
    // Recentes da aba Follow (um link privado da primeira conta).
    if (!localStorage.getItem("ram_follow_recents")) {
      const now = Date.now();
      localStorage.setItem(
        "ram_follow_recents",
        JSON.stringify({
          links: [
            { raw: "https://www.roblox.com/share?code=abc123&type=ExperienceInvite", kind: "invite", placeId: 6516141723, userIds: [], lastUsed: now - 60_000 },
            { raw: "https://www.roblox.com/games/606849621/Jailbreak?privateServerLinkCode=98765", kind: "private", placeId: 606849621, userIds: [accounts[0]?.UserID ?? 0], lastUsed: now - 3_600_000 },
            { raw: "https://www.roblox.com/games/920587237/Adopt-Me", kind: "place", placeId: 920587237, userIds: [], lastUsed: now - 86_400_000 },
          ],
          players: FRIEND_NAMES.slice(0, 4).map((name, i) => ({ userId: 9100 + i, username: name.toLowerCase(), displayName: name, lastUsed: now - i * 600_000 })),
        })
      );
    }
  },

  /**
   * Aba Servers de um jogo grande. Valida a pergunta que sempre volta: o topo
   * da lista é mesmo o melhor encaixe para o lote?
   */
  "servers-big-game"() {
    const pages = bigGamePages();
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        const scanId = 1;
        const all: ReturnType<typeof bigGamePages>[number] = [];
        pages.forEach((page, index) => {
          setTimeout(() => {
            all.push(...page);
            const fitting = all.filter(
              (s) => s.playing + accountCount <= s.maxPlayers
            ).length;
            harnessEmit("server-scan", {
              scanId,
              placeId: Number(args.placeId) || 0,
              // Como o backend faz: quem cabe o lote vai na frente **antes**
              // do corte dos 150, senão o recorte esconde justamente os bons.
              servers: [
                ...all.filter((s) => s.playing + accountCount <= s.maxPlayers),
                ...all.filter((s) => s.playing + accountCount > s.maxPlayers),
              ].slice(0, 150),
              scanned: all.length,
              fitting,
              done: index === pages.length - 1,
              stoppedAtLimit: false,
              error: null,
            });
          }, 250 * (index + 1));
        });
        return scanId;
      }
      if (cmd === "stop_server_scan") return null;
      if (cmd === "get_server_regions") {
        const jobIds = (args.jobIds as string[]) || [];
        return jobIds.map((jobId, i) => ({
          jobId,
          region: {
            ip: `1.2.3.${i}`,
            city: i % 2 === 0 ? "São Paulo" : "Ashburn",
            region: "",
            country: i % 2 === 0 ? "Brazil" : "United States",
            countryCode: i % 2 === 0 ? "BR" : "US",
          },
          label: i % 2 === 0 ? "São Paulo, BR" : "Ashburn, US",
          error: null,
        }));
      }
      return baseHandler(cmd, args);
    });
  },

  /**
   * Réplica com **dados reais** do place 15101393044 (o do relato): 4 páginas
   * capturadas da API do Roblox, entregues página a página como a varredura
   * faz. É o cenário para conferir a ordem da lista contra o mundo real.
   */
  "servers-real-place"() {
    const pages = realPlacePages as { id: string; playing: number; maxPlayers: number; ping: number | null }[][];
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        emitRealPlaceScan(pages, Number(args.placeId) || 0);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      return baseHandler(cmd, args);
    });
  },

  /**
   * Escolher jogo e Server List com tudo cheio: vitrine da aba Games, favoritos
   * (um com VIPs) e recentes semeados, a varredura real na aba Servers da
   * Choose Game e a lista paginada do Server List (`get_servers`, página a
   * página, com ping e FPS como a API manda), a região sob demanda e dois
   * servidores privados. Abra o Server List pelo painel da conta (Tools).
   */
  "games-and-servers"() {
    seedTourStorage();
    // Servidores recentes (a coluna da aba Recent do Server List): um Job ID
    // público e um VIP da conta 1.
    try {
      const now = Date.now();
      localStorage.setItem(
        "ram_recent_jobs",
        JSON.stringify([
          { kind: "job", raw: "e5405182-9ea1-4b11-a550-569a381add27", placeId: 606849621, lastUsed: now - 600_000, userIds: [accounts[0]?.UserID ?? 1] },
          { kind: "vip", raw: "vip:9f2c41d7aa03", placeId: 15101393044, lastUsed: now - 7_200_000, userIds: [accounts[0]?.UserID ?? 1] },
        ])
      );
    } catch {
      // Navegador sem storage: o resto do cenário continua valendo.
    }
    const pages = realPlacePages as { id: string; playing: number; maxPlayers: number; ping: number | null }[][];
    const withTour = tourHandler(baseHandler, accounts.map((a) => a.UserID));
    const listPage = (cursor: string | null) => {
      const page = Number(cursor ?? 0);
      const data = Array.from({ length: 18 }, (_, i) => {
        const n = page * 18 + i;
        const maxPlayers = n % 5 === 0 ? 12 : 20;
        return {
          id: `5c9d${String(n).padStart(4, "0")}-41a2-4f0e-9b1d-7a3e2c8f${String(1000 + n).slice(-4)}`,
          maxPlayers,
          playing: Math.max(1, maxPlayers - ((n * 7) % (maxPlayers + 1))),
          playerTokens: [],
          fps: 52 + ((n * 3) % 9),
          ping: 38 + ((n * 37) % 160),
          name: null,
          vipServerId: null,
          accessCode: null,
        };
      });
      return { data, nextPageCursor: page < 2 ? String(page + 1) : null };
    };
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        emitRealPlaceScan(pages, Number(args.placeId) || 0);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      if (cmd === "get_servers") {
        const cursor = (args.cursor as string | null) ?? null;
        return new Promise((resolve) => setTimeout(() => resolve(listPage(cursor)), 350));
      }
      if (cmd === "get_server_regions") {
        const jobIds = (args.jobIds as string[]) || [];
        return jobIds.map((jobId, i) => ({
          jobId,
          region: null,
          label: i % 2 === 0 ? "São Paulo, BR" : "Ashburn, US",
          error: null,
        }));
      }
      // O painel da conta (de onde o Server List abre) pergunta a situação dela.
      if (cmd === "check_account_standing") return { status: "all_good", description: null };
      if (cmd === "get_private_servers") {
        return {
          data: [
            { id: "a1b2c3d4-0001", vipServerId: 91, accessCode: "harness-code-1", name: "Squad farm", playing: 3, maxPlayers: 12, owner: { id: accounts[0]?.UserID ?? 1, name: accounts[0]?.Username ?? "", displayName: "" } },
            { id: null, vipServerId: 92, accessCode: "harness-code-2", name: "Trading hub", playing: 9, maxPlayers: 20, owner: { id: 777, name: "friend_owner", displayName: "Friend" } },
          ],
          nextPageCursor: null,
        };
      }
      return withTour(cmd, args);
    });
  },

  /**
   * A página do jogo (PRO) com os servidores em cards (13/11/2026): Jailbreak
   * com servidores públicos que trazem `playerTokens` (os rostos chegam pelo
   * `get_server_player_faces` com a demora de uma consulta, um token sem
   * imagem), amigos das contas no jogo — dois no mesmo servidor (que também
   * está na lista pública), um num servidor fora da lista, um com o servidor
   * escondido, um amigo das duas primeiras contas e um em outro jogo — e dois
   * servidores privados. Só dados: agrupar, ordenar e desenhar é da UI.
   */
  "game-page-servers"() {
    seedTourStorage();
    const withTour = tourHandler(baseHandler, accounts.map((a) => a.UserID));
    const JAILBREAK = 606849621;
    const COLORS = ["#3b5bdb", "#0b7285", "#a61e4d", "#5f3dc4", "#2b8a3e", "#e67700", "#c2255c", "#1864ab"];
    const jobId = (n: number) =>
      `${(0xb0a84f25 + n * 7919).toString(16).padStart(8, "0").slice(-8)}-1c2d-4e5f-9a8b-${String(100000000000 + n).slice(-12)}`;
    const servers = Array.from({ length: 48 }, (_, n) => {
      const maxPlayers = n % 6 === 0 ? 12 : 30;
      const playing = Math.max(1, maxPlayers - ((n * 7) % (maxPlayers + 1)));
      // Os primeiros trazem token por jogador; alguns no fim vêm sem (a tela usa o ícone neutro).
      const playerTokens = n > 40 ? [] : Array.from({ length: playing }, (_, i) => `TOKEN-${n}-${i}`);
      return { id: jobId(n), playing, maxPlayers, ping: 30 + ((n * 37) % 170), fps: 59, playerTokens };
    });
    const friendServer = servers[3].id;
    const friend = (userId: number, name: string, gameId: string | null, placeId = JAILBREAK) => ({
      userId,
      name: name.toLowerCase(),
      displayName: name,
      presenceType: 2,
      lastLocation: placeId === JAILBREAK ? "Jailbreak" : "Adopt Me!",
      placeId,
      rootPlaceId: placeId,
      gameId,
    });
    const friendsOf = (index: number) =>
      index === 0
        ? [
            friend(9301, "NebulaQueen", friendServer),
            friend(9302, "brick_by_brick", friendServer),
            friend(9303, "Kaizen_07", "e7f1c2d3-0000-4abc-9def-000000000777"),
            friend(9304, "LunaRBX", null),
            friend(9305, "PotatoPc", "job-adopt-1", 920587237),
          ]
        : index === 1
          ? [friend(9301, "NebulaQueen", friendServer), friend(9306, "frostbyte", "e7f1c2d3-0000-4abc-9def-000000000777")]
          : [];
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        const placeId = Number(args.placeId) || 0;
        [16, 32, 48].forEach((upTo, index, all) => {
          setTimeout(() => {
            const seen = servers.slice(0, upTo);
            harnessEmit("server-scan", {
              scanId: 1,
              placeId,
              servers: [
                ...seen.filter((s) => s.playing + accountCount <= s.maxPlayers),
                ...seen.filter((s) => s.playing + accountCount > s.maxPlayers),
              ],
              scanned: seen.length,
              fitting: seen.filter((s) => s.playing + accountCount <= s.maxPlayers).length,
              done: index === all.length - 1,
              stoppedAtLimit: false,
              error: null,
            });
          }, 300 * (index + 1));
        });
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      if (cmd === "get_server_player_faces") {
        const tokens = (args.tokens as string[]) || [];
        return new Promise((resolve) =>
          setTimeout(
            () =>
              resolve(
                tokens
                  // Um em cada nove volta sem imagem (o card desenha a silhueta).
                  .filter((_, i) => i % 9 !== 8)
                  .map((token, i) => ({
                    token,
                    imageUrl: fixtureIcon(String.fromCharCode(65 + (i % 26)), COLORS[i % COLORS.length]),
                  }))
              ),
            600
          )
        );
      }
      if (cmd === "get_online_friends_for_accounts") {
        const ids = [...new Set(((args.userIds as number[]) || []).filter((id) => id > 0))];
        const requestId = (args.requestId as number | undefined) ?? null;
        const rows = ids.map((userId, index) => ({ userId, error: null, friends: friendsOf(index) }));
        harnessEmit("friends-online-progress", { done: 0, total: rows.length, requestId, entry: null });
        return new Promise((resolve) => {
          rows.forEach((entry, index) => {
            setTimeout(() => {
              harnessEmit("friends-online-progress", { done: index + 1, total: rows.length, requestId, entry });
              if (index === rows.length - 1) resolve(rows);
            }, (index + 1) * 350);
          });
          if (rows.length === 0) resolve([]);
        });
      }
      if (cmd === "batched_get_avatar_headshots") {
        const ids = ((args.userIds as number[]) || []).map(Number).filter((id) => id >= 9300 && id < 9400);
        if (ids.length === 0) return withTour(cmd, args);
        return ids.map((id) => ({
          targetId: id,
          state: "Completed",
          imageUrl: fixtureIcon(String.fromCharCode(65 + (id % 26)), COLORS[id % COLORS.length]),
        }));
      }
      if (cmd === "get_server_regions") {
        const jobIds = (args.jobIds as string[]) || [];
        return jobIds.map((id, i) => ({
          jobId: id,
          region: null,
          label: i % 2 === 0 ? "São Paulo, BR" : "Ashburn, US",
          error: null,
        }));
      }
      if (cmd === "get_private_servers") {
        // Como no relato do dono (14/11/2026): todas as contas veem o mesmo VIP,
        // menos a última, que não tem nenhum; o segundo só a primeira vê.
        const index = accounts.findIndex((a) => a.UserID === (args.userId as number));
        if (accounts.length > 1 && index === accounts.length - 1) return { data: [], nextPageCursor: null };
        return {
          data: [
            { id: "a1b2c3d4-0001", vipServerId: 91, accessCode: "harness-code-1", name: "Squad farm", playing: 3, maxPlayers: 12, owner: { id: accounts[0]?.UserID ?? 1, name: accounts[0]?.Username ?? "", displayName: "" } },
            ...(index === 0 ? [{ id: null, vipServerId: 92, accessCode: "harness-code-2", name: "Trading hub with a very long server name", playing: 9, maxPlayers: 20, owner: { id: 777, name: "friend_owner", displayName: "Friend" } }] : []),
          ],
          nextPageCursor: null,
        };
      }
      return withTour(cmd, args);
    });
  },

  /**
   * O caso ruim: o backend diz que existem servidores que cabem, mas a lista
   * enviada foi cortada antes deles. A tela não pode fingir que os primeiros
   * servem — tem que dizer que os bons ainda não chegaram.
   */
  /**
   * Conferir os links VIP dos favoritos (PRO, `bun run dev:ui:pro`): Jailbreak
   * com um VIP que vale, um cujo link foi trocado e um link antigo
   * (`privateServerLinkCode`) que não dá para conferir; Blox Fruits com um VIP
   * cujo dono parou de pagar e um que o Roblox não respondeu (429). Respostas
   * com a demora de uma conferência de verdade, uma por link. Só dados: o que
   * mostrar é da tela.
   */
  "vip-links"() {
    seedTourStorage();
    const withTour = tourHandler(baseHandler, accounts.map((a) => a.UserID));
    const answers: Record<string, Record<string, unknown>> = {
      "https://www.roblox.com/share?code=squadcode&type=Server": { status: "valid", placeId: 606849621, robloxStatus: "Valid" },
      "https://www.roblox.com/share?code=oldcode&type=Server": { status: "broken", reason: "expired", robloxStatus: "Expired" },
      "https://www.roblox.com/games/606849621/Jailbreak?privateServerLinkCode=556677": { status: "unsupported", reason: "link_code" },
      "https://www.roblox.com/share?code=unpaid&type=Server": { status: "inactive", reason: "subscription_expired", placeId: 6516141723 },
      "https://www.roblox.com/share?code=slowdown&type=Server": { status: "unknown", reason: "rate_limited" },
    };
    setInvokeHandler((cmd, args) => {
      if (cmd === "check_vip_links") {
        const links = ((args?.links as string[]) ?? []).map(String);
        const answer = links.map((link) => {
          const base = { link, status: "unknown", reason: "roblox_error", robloxStatus: null, placeId: null, privateServerId: null, checkedAt: Date.now() };
          const known = answers[link];
          // Sem conta, só o que não precisa de rede tem resposta (como o backend).
          if (args?.userId == null && known?.status !== "unsupported") return { ...base, reason: "no_account" };
          return { ...base, ...known };
        });
        return new Promise((resolve) => setTimeout(() => resolve(answer), 400 * Math.max(1, links.length)));
      }
      return withTour(cmd, args);
    });
    harnessGameLists = {
      favorites: [
        {
          placeId: 606849621,
          name: "Jailbreak",
          iconUrl: null,
          addedAt: 1,
          vipServers: [
            { id: "vl1", name: "Squad", link: "https://www.roblox.com/share?code=squadcode&type=Server" },
            { id: "vl2", name: "Old crew", link: "https://www.roblox.com/share?code=oldcode&type=Server" },
            { id: "vl3", name: "Classic", link: "https://www.roblox.com/games/606849621/Jailbreak?privateServerLinkCode=556677" },
          ],
        },
        {
          placeId: 6516141723,
          name: "Blox Fruits",
          iconUrl: null,
          addedAt: 2,
          vipServers: [
            { id: "vl4", name: "Grind", link: "https://www.roblox.com/share?code=unpaid&type=Server" },
            { id: "vl5", name: "Busy", link: "https://www.roblox.com/share?code=slowdown&type=Server" },
          ],
        },
      ],
      recentGames: [],
      recentJobs: [],
    };
  },

  "servers-truncated"() {
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        setTimeout(() => {
          harnessEmit("server-scan", {
            scanId: 1,
            placeId: Number(args.placeId) || 0,
            servers: Array.from({ length: 20 }, (_, i) => ({
              id: `job-cheio-${i}`,
              playing: 10,
              maxPlayers: 13,
              ping: 40,
            })),
            scanned: 1700,
            fitting: 68,
            done: true,
            stoppedAtLimit: false,
            error: null,
          });
        }, 200);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      return baseHandler(cmd, args);
    });
  },

  /** Nenhum servidor cabe o lote: a lista tem que abrir pelos que levam mais contas. */
  "servers-no-fit"() {
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        setTimeout(() => {
          harnessEmit("server-scan", {
            scanId: 1,
            placeId: Number(args.placeId) || 0,
            servers: [
              { id: "uma-vaga", playing: 12, maxPlayers: 13, ping: 40 },
              { id: "tres-vagas", playing: 10, maxPlayers: 13, ping: 40 },
              { id: "duas-vagas", playing: 11, maxPlayers: 13, ping: 40 },
              { id: "quatro-vagas", playing: 9, maxPlayers: 13, ping: 40 },
            ],
            scanned: 4,
            fitting: 0,
            done: true,
            stoppedAtLimit: false,
            error: null,
          });
        }, 200);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      return baseHandler(cmd, args);
    });
  },

  /** Varredura interrompida pelo limite de páginas. */
  "servers-page-limit"() {
    setInvokeHandler((cmd, args) => {
      if (cmd === "start_server_scan") {
        setTimeout(() => {
          harnessEmit("server-scan", {
            scanId: 1,
            placeId: Number(args.placeId) || 0,
            servers: [{ id: "job-1", playing: 11, maxPlayers: 13, ping: 30 }],
            scanned: 3000,
            fitting: 0,
            done: true,
            stoppedAtLimit: true,
            error: null,
          });
        }, 200);
        return 1;
      }
      if (cmd === "stop_server_scan") return null;
      return baseHandler(cmd, args);
    });
  },

  /**
   * Amigos online de cada conta, com uma conta falhando.
   *
   * Entregue como o backend entrega: uma conta por vez, com a pausa do rate
   * limit (`delayMs`) entre elas, um `friends-online-progress` com a entrada de
   * cada conta e o lote inteiro só no fim. Quem tem que mostrar cada conta
   * assim que ela chega é a UI.
   */
  "friends-online"() {
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_online_friends_for_accounts") {
        const ids = [...new Set(((args.userIds as number[]) || []).filter((id) => id > 0))];
        const requestId = (args.requestId as number | undefined) ?? null;
        const pause = Number(args.delayMs ?? 0) || 0;
        const rows = friendsFor(ids);
        const total = rows.length;
        harnessEmit("friends-online-progress", { done: 0, total, requestId, entry: null });
        return new Promise((resolve) => {
          rows.forEach((entry, index) => {
            // ~400 ms da consulta de cada conta + a pausa entre elas.
            setTimeout(() => {
              harnessEmit("friends-online-progress", { done: index + 1, total, requestId, entry });
              if (index === total - 1) resolve(rows);
            }, (index + 1) * 400 + index * pause);
          });
          if (total === 0) resolve([]);
        });
      }
      return baseHandler(cmd, args);
    });

    function friendsFor(ids: number[]) {
      return ids.map((userId, index) => ({
        userId,
        error: index === 1 ? "Failed to get online friends (status 429)" : null,
        friends:
          index === 1
            ? []
            : [
                ...Array.from({ length: index === 0 ? 9 : 0 }, (_, i) => ({
                  userId: 9000 + i,
                  name: `buddy${i}`,
                  displayName: `Buddy ${i}`,
                  presenceType: 2,
                  lastLocation: ["Jailbreak", "Blox Fruits", "Pet Simulator 99! [BLOOD MOON]", "Conquer The World WW2"][i % 4],
                  placeId: 606849621,
                  rootPlaceId: 606849621,
                  gameId: `job-buddy-${i}`,
                })),
                {
                  userId: 7000 + index,
                  name: `friend${index}`,
                  displayName: `Friend ${index}`,
                  presenceType: 2,
                  lastLocation: "Some Game",
                  placeId: 606849621,
                  rootPlaceId: 606849621,
                  gameId: `job-friend-${index}`,
                },
                {
                  userId: 8000 + index,
                  name: `website${index}`,
                  displayName: `On Site ${index}`,
                  presenceType: 1,
                  lastLocation: "Website",
                  placeId: null,
                  rootPlaceId: null,
                  gameId: null,
                },
              ],
      }));
    }
  },

  /**
   * Contas espalhadas em grupos nomeados, para ver a lista com cabeçalhos e
   * arrastar a ordem. Os nomes são escolhidos de propósito: um com prefixo
   * numérico (ordena e some do rótulo), um com vírgula (o motivo de a ordem ser
   * guardada em JSON) e um sem nada.
   */
  /**
   * Faixa de aviso do `AccountData.key` **na tela de senha**.
   *
   * A faixa é a única rede contra o lockout de quem não tem senha, e ela passou a
   * ser desenhada nestas telas de `return` antecipado — que têm altura de viewport
   * inteiro, num `body` com `overflow: hidden`. jsdom prova que o texto existe;
   * só o navegador mostra se o rodapé continua na janela e se a pílula de
   * minimizar/fechar está por cima do texto. O cenário só entrega os dados que o
   * backend entregaria.
   */
  /**
   * Aba Recentes da Escolher jogo com os jogos de cada conta. Cada leitura de
   * conta demora um tempo diferente (a 2ª é a mais lenta e a 3ª falha), como
   * na rede: quem tem que mostrar cada conta assim que ela volta, na ordem da
   * seleção, é a UI. Selecione 3+ contas, abra Escolher jogo > Recentes.
   */
  "recent-games-accounts"() {
    const NAMES = [
      "Tower Incremental", "Racket Rivals", "Turbo Soccer", "PORTALS", "ROB IT", "Total Conquest",
      "Sniper Arena", "RIVALS", "Scam Together", "Saber Arena", "LONGSHOT", "Huss Valley",
    ];
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_recent_games_for_accounts") {
        const ids = ((args.userIds as number[]) || []).filter((id) => id > 0);
        const userId = ids[0] ?? 0;
        const delay = userId % 3 === 2 ? 2600 : 500 + (userId % 4) * 300;
        return new Promise((resolve) =>
          setTimeout(
            () =>
              resolve(
                ids.map((id) =>
                  id % 3 === 0
                    ? { userId: id, games: [], error: "Failed to read recent games (status 401)" }
                    : {
                        userId: id,
                        error: null,
                        games: NAMES.slice(0, 6 + (id % 5)).map((name, i) => {
                          const placeId = 100_000 + id * 100 + i;
                          return { placeId, universeId: placeId, name, iconUrl: iconForGame(placeId, name) };
                        }),
                      }
                )
              ),
            delay
          )
        );
      }
      return baseHandler(cmd, args);
    });
  },

  "vault-key-warning-locked"() {
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "needs_password":
          return true;
        case "try_remembered_unlock":
          return false;
        case "vault_key_warning":
          return {
            code: "writeFailed",
            path: String.raw`C:\Users\luanm\AppData\Local\Roblox Account Manager\AccountData.key`,
            detail: "O processo nao pode acessar o arquivo porque ele esta sendo usado por outro processo. (os error 32)",
          };
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * A mesma faixa na **tela de criptografia** (primeira execução): é para ela que
   * o backend manda o usuário olhar quando a chave não pôde ser criada, e o rodapé
   * dela são os botões Continue/Cancel — justamente o que sai da janela se a
   * geometria estiver errada.
   */
  "vault-key-warning-setup"() {
    accounts.length = 0;
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_accounts":
          return [];
        case "get_all_settings":
          return { ...settings, General: { ...settings.General, EncryptionOnboardingState: "pending" } };
        case "vault_key_warning":
          return {
            code: "migrationFailed",
            path: String.raw`C:\Users\luanm\AppData\Local\Roblox Account Manager\AccountData.json`,
            detail: "Acesso negado. (os error 5)",
          };
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * A tela de senha do boot: o vault cifrado e nenhum lembrete que destranque.
   * `&style=warp|warpLegacy|waves|bubbles` é o `General.RestrictedBackgroundStyle`
   * gravado (o fundo da tela). Só dados — a tela decide o que desenhar.
   */
  locked() {
    const style = params.get("style");
    const general = style ? { ...settings.General, RestrictedBackgroundStyle: style } : settings.General;
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "needs_password":
          return true;
        case "try_remembered_unlock":
          return false;
        case "get_all_settings":
          return { ...settings, General: general };
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * A primeira execução numa instalação nova: zero contas e o onboarding de
   * criptografia pendente — o app abre a tela de escolha do método.
   */
  "encryption-setup"() {
    accounts.length = 0;
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_accounts":
          return [];
        case "get_all_settings":
          return { ...settings, General: { ...settings.General, EncryptionOnboardingState: "pending" } };
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * O tour de boas-vindas pendente (criptografia já escolhida): o app o abre
   * sozinho por cima da lista de contas, no passo do idioma.
   */
  "first-run"() {
    setInvokeHandler((cmd, args) =>
      cmd === "get_all_settings"
        ? {
            ...settings,
            General: { ...settings.General, FirstRunWalkthroughState: "pending", EncryptionOnboardingState: "completed" },
          }
        : baseHandler(cmd, args)
    );
  },

  /** Zero contas e a criptografia já escolhida: a lista vazia, com o Add do meio. */
  empty() {
    accounts.length = 0;
    setInvokeHandler((cmd, args) => (cmd === "get_accounts" ? [] : baseHandler(cmd, args)));
  },

  /**
   * Os diálogos de uma conta (Utilities, Fields, Missing Assets): modo
   * desenvolvedor ligado (o menu da conta mostra "View/Edit Fields"), a conta
   * com Robux e e-mail verificado, e vestir um avatar devolve dois itens que a
   * conta não tem — um à venda, outro não —, como o Roblox devolveria.
   */
  "account-dialogs"() {
    const catalog: Record<number, { Name: string; IsForSale: boolean; PriceInRobux: number | null; ProductId: number | null }> = {
      607702162: { Name: "Roblox Baseball Cap", IsForSale: true, PriceInRobux: 100, ProductId: 31_200_412 },
      1374269: { Name: "Kitty Ears", IsForSale: false, PriceInRobux: null, ProductId: null },
    };
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_all_settings":
          return { ...settings, Developer: { DevMode: "true" } };
        case "get_robux":
          return 1240;
        case "validate_cookie":
          return { user_id: accounts[0]?.UserID ?? 1, name: accounts[0]?.Username ?? "", is_email_verified: true };
        // Estado do e-mail no Account Utilities: o backend lê com a sessão guardada.
        case "get_account_email_verified":
          return true;
        case "get_private_server_invite_privacy":
          return "Friends";
        case "check_account_standing":
          return { status: "all_good", description: null };
        case "set_avatar":
          return Object.keys(catalog).map(Number);
        case "get_asset_thumbnails":
          return ((args.assetIds as number[]) ?? []).map((id) => ({ targetId: id, imageUrl: null }));
        case "get_asset_details": {
          const id = Number(args.assetId);
          const item = catalog[id];
          if (!item) return Promise.reject("Asset not found");
          return { Id: id, ...item, Creator: { Id: 1 } };
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * O aviso nascendo **com a tela aberta**, sem ninguém clicar em nada: é o
   * ciclo do Auto Rejoin da madrugada gravando num `.key` que ficou ruim. Depois
   * de 3 s o backend publica `vault-key-warning-changed` e a leitura
   * (`vault_key_warning`) passa a devolver o mesmo aviso — a faixa tem que
   * aparecer sozinha. `&clearAfter=<s>` publica a resolução (`null`) depois.
   */
  "vault-key-warning-background"() {
    let current: unknown = null;
    setInvokeHandler((cmd, args) =>
      cmd === "vault_key_warning" ? current : baseHandler(cmd, args)
    );
    window.setTimeout(() => {
      current = {
        code: "writeFailed",
        path: String.raw`C:\Users\luanm\AppData\Local\Roblox Account Manager\AccountData.key`,
        detail: "Acesso negado. (os error 5)",
      };
      harnessEmit("vault-key-warning-changed", current);
    }, 3000);
    const clearAfter = Number(params.get("clearAfter") ?? 0);
    if (Number.isFinite(clearAfter) && clearAfter > 0) {
      window.setTimeout(() => {
        current = null;
        harnessEmit("vault-key-warning-changed", null);
      }, 3000 + clearAfter * 1000);
    }
  },

  groups() {
    const nomes = ["5 Mains", "20 Bots", "Alts, velhas", "Zeta"];
    accounts.forEach((account, index) => {
      account.Group = nomes[index % nomes.length];
    });
    setInvokeHandler(baseHandler);
  },

  /**
   * Console como histórico geral: linhas de launch, de Auto Rejoin e do Watcher
   * chegando aos poucos, como o backend manda. Serve para ver se dá para
   * distinguir a origem de cada linha e se o log ainda é legível cheio.
   */
  "console-history"() {
    setInvokeHandler(baseHandler);
    const linhas = [
      harnessLogLine(null, "info", "rejoin", "Auto Rejoin started — {{accounts}} account(s), place {{placeId}}, {{minutes}} min cycle, {{seconds}}s between launches", { accounts: 4, placeId: 606849621, minutes: 19, seconds: 20 }),
      harnessLogLine(accounts[0].UserID, "info", "start", "Starting launch — place {{placeId}} ({{target}})", { placeId: 606849621, target: { key: "public server", params: {} } }),
      harnessLogLine(accounts[0].UserID, "success", "pid", "Client started (PID {{pid}})", { pid: 8124 }),
      harnessLogLine(accounts[1].UserID, "success", "rejoin", "Joined the game through the Auto Rejoin cycle"),
      harnessLogLine(accounts[2].UserID, "warn", "rejoin-retry", "Roblox rate limit (attempt {{attempt}}) — trying again in {{seconds}}s: {{reason}}", { attempt: 2, seconds: 45, reason: "429 Too Many Requests" }),
      harnessLogLine(accounts[1].UserID, "warn", "watcher", "Client closed by the Watcher: no connection for {{seconds}}s", { seconds: 30 }),
      harnessLogLine(accounts[1].UserID, "info", "rejoin", "Restarting the account (restart #{{number}} this session)", { number: 1 }),
      harnessLogLine(accounts[3 % accountCount].UserID, "error", "rejoin-retry", "Cycle failed (attempt {{attempt}}) — trying again in {{seconds}}s: {{reason}}", { attempt: 1, seconds: 8, reason: "empty auth ticket" }),
      harnessLogLine(accounts[0].UserID, "warn", "watcher", "The Roblox client closed (the process died)"),
      harnessLogLine(null, "info", "rejoin", "Auto Rejoin is now off"),
    ];
    linhas.forEach((linha, index) => {
      setTimeout(() => harnessEmit("launch-log", linha), 400 * (index + 1));
    });
  },

  /**
   * Make Friends em andamento: o backend manda o retrato completo a cada
   * mudança, incluindo uma conta que falha. Serve para ver se dá para
   * acompanhar conta por conta e se o erro aparece onde deveria.
   */
  "friend-link"() {
    const ids = accounts.map((a) => a.UserID);
    let estado = {
      active: false,
      phase: "idle",
      processed: 0,
      total: 0,
      accounts: [] as { userId: number; state: string; error: string | null }[],
      mode: "mesh",
      mainUserId: null as number | null,
    };

    function publica(mudanca: Partial<typeof estado>) {
      estado = { ...estado, ...mudanca };
      estado.processed = estado.accounts.filter(
        (a) => a.state === "done" || a.state === "failed"
      ).length;
      harnessEmit("friend-link-state", estado);
    }

    setInvokeHandler((cmd, args) => {
      if (cmd === "get_friend_link_state") return estado;
      if (cmd === "make_selected_friends") {
        publica({
          active: true,
          phase: "checking",
          total: ids.length,
          accounts: ids.map((userId) => ({ userId, state: "pending", error: null })),
        });
        ids.forEach((userId, index) => {
          setTimeout(() => {
            publica({
              phase: index === 0 ? "checking" : "linking",
              accounts: estado.accounts.map((a) =>
                a.userId === userId
                  ? {
                      ...a,
                      state: index === ids.length - 1 ? "failed" : "done",
                      error: index === ids.length - 1 ? "429 Too Many Requests" : null,
                    }
                  : a.userId === ids[index + 1]
                    ? { ...a, state: "processing" }
                    : a
              ),
            });
          }, 700 * (index + 1));
        });
        setTimeout(
          () => publica({ active: false, phase: "done" }),
          700 * (ids.length + 1)
        );
        return {
          pairsTotal: ids.length,
          alreadyFriends: 0,
          attempted: ids.length,
          verifiedOk: ids.length - 1,
          failed: 1,
          requestsSent: ids.length * 2,
          errors: [],
        };
      }
      return baseHandler(cmd, args);
    });
  },

  /**
   * "Follow a user": o alvo digitado é procurado, as contas seguem uma a uma
   * e o backend publica o retrato completo — uma já seguia, a última falha.
   * O nome "ghost" não existe, para ver a mensagem de usuário não encontrado.
   */
  "follow-user"() {
    let estado = {
      active: false,
      processed: 0,
      total: 0,
      accounts: [] as { userId: number; state: string; error: string | null }[],
      targetUserId: null as number | null,
      targetName: null as string | null,
    };

    function publica(mudanca: Partial<typeof estado>) {
      estado = { ...estado, ...mudanca };
      estado.processed = estado.accounts.filter((a) =>
        ["followed", "already", "failed"].includes(a.state)
      ).length;
      harnessEmit("follow-user-state", estado);
    }

    setInvokeHandler((cmd, args) => {
      if (cmd === "get_follow_user_state") return estado;
      if (cmd === "resolve_follow_target") {
        const query = String(args.query ?? "").trim().replace(/^@/, "");
        if (query.toLowerCase() === "ghost") throw "User 'ghost' not found";
        const id = /^\d+$/.test(query) ? Number(query) : 424242;
        return { id, name: /^\d+$/.test(query) ? "numbered_user" : query, displayName: "Target Person" };
      }
      if (cmd === "follow_user_with_accounts") {
        const target = Number(args.targetUserId);
        const ids = (args.userIds as number[]).filter((id) => id !== target);
        publica({
          active: true,
          total: ids.length,
          targetUserId: target,
          targetName: String(args.targetName ?? ""),
          accounts: ids.map((userId) => ({ userId, state: "pending", error: null })),
        });
        return new Promise((resolve) => {
          ids.forEach((userId, index) => {
            setTimeout(() => {
              const last = index === ids.length - 1 && ids.length > 1;
              const state = last ? "failed" : index === 1 ? "already" : "followed";
              publica({
                accounts: estado.accounts.map((a) =>
                  a.userId === userId
                    ? { ...a, state, error: last ? "Failed to follow (status 429): Too many requests" : null }
                    : a.userId === ids[index + 1]
                      ? { ...a, state: "processing" }
                      : a
                ),
              });
            }, 600 * (index + 1));
          });
          setTimeout(() => {
            publica({ active: false });
            const count = (s: string) => estado.accounts.filter((a) => a.state === s).length;
            resolve({
              total: ids.length,
              followed: count("followed"),
              alreadyFollowing: count("already"),
              failed: count("failed"),
              skippedTarget: ids.length !== (args.userIds as number[]).length,
            });
          }, 600 * (ids.length + 1));
        });
      }
      return baseHandler(cmd, args);
    });
  },

  /** Fila de launch e contas em jogo (Painel de Sessão). */
  "launch-queue"() {
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_launch_queue") {
        return {
          entries: accounts.map((a, i) => ({
            userId: a.UserID,
            state: i === 0 ? "done" : i === 1 ? "launching" : "queued",
            error: null,
            updatedAtMs: Date.now(),
          })),
          active: true,
          placeId: 606849621,
          jobId: "",
        };
      }
      if (cmd === "get_running_instances") {
        return [{ userId: accounts[0].UserID, pid: 4242, placeId: 606849621, jobId: "job-1" }];
      }
      return baseHandler(cmd, args);
    });
  },

  /**
   * Clientes abertos pelo site (Painel de Sessão → Em jogo). A 1ª conta foi
   * lançada pelo app; a 2ª foi aberta pelo site e reconhecida pelo log do
   * Roblox (`adopted`). O PID 9100 ainda não entrou num jogo, então o backend
   * não sabe de quem é: ele aparece como "não identificado", com Mostrar
   * janela e Identificar. Identificar move o PID para a conta escolhida, como o
   * `identify_external_client` faz (se a conta já tinha cliente, o antigo vira
   * não identificado).
   */
  "external-clients"() {
    const running = new Map<number, { pid: number; adopted: boolean }>([
      [accounts[0].UserID, { pid: 8120, adopted: false }],
    ]);
    if (accounts[1]) running.set(accounts[1].UserID, { pid: 8124, adopted: true });
    let unidentified: { pid: number; reason: string; userId: number | null }[] = [
      { pid: 9100, reason: "waitingForGame", userId: null },
    ];
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_running_instances":
          return [...running].map(([userId, row]) => ({
            pid: row.pid,
            user_id: userId,
            browser_tracker_id: `${userId}0001`,
            adopted: row.adopted,
          }));
        case "get_unidentified_clients":
          return unidentified.map((c) => ({
            ...c,
            placeId: null,
            jobId: null,
            startedAtMs: Date.now() - 120_000,
          }));
        case "focus_client_window":
          return unidentified.some((c) => c.pid === Number(args?.pid));
        case "identify_external_client": {
          const pid = Number(args?.pid);
          const userId = Number(args?.userId);
          if (!unidentified.some((c) => c.pid === pid)) {
            return Promise.reject("That Roblox client is no longer running.");
          }
          if (!accounts.some((a) => a.UserID === userId)) {
            return Promise.reject("That account is not in your account list.");
          }
          unidentified = unidentified.filter((c) => c.pid !== pid);
          const previous = running.get(userId);
          if (previous) unidentified.push({ pid: previous.pid, reason: "accountBusy", userId });
          running.set(userId, { pid, adopted: true });
          return true;
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Quedas lidas do log do Roblox (Painel de Sessão → Em jogo, e o painel da
   * conta). Todas as contas começam em jogo; as quedas chegam aos poucos, como
   * o monitor do backend (`commands/client_health.rs`) as manda: o evento
   * `roblox-client-health` e o mesmo dado no polling de `get_running_instances`.
   * A 4ª conta foi aberta pelo site (adotada); a 5ª fica "Não respondendo".
   * Depois de um tempo a 1ª volta a um jogo e o aviso some. O cenário só
   * entrega dados.
   *
   * Reconexão automática (`commands/reconnect.rs`, evento `auto-reconnect`),
   * na ordem em que o backend a mandaria: a 1ª espera 10 s, tenta, confere e
   * volta ao jogo; a 2ª está na 2ª tentativa (a 1ª não entrou no jogo); a 3ª
   * espera a internet voltar; a 6ª (fora do "Em jogo": o cliente fechou
   * sozinho) desistiu depois de 5 tentativas. A 4ª, do site, nunca reconecta.
   *
   * Chaves de reconexão do "Em jogo": o padrão (`General.AutoReconnect`) está
   * ligado, a 2ª conta desligou a sua (campo `AutoReconnect`), e a 3ª tem o
   * AutoRelaunch do Nexus (`get_nexus_accounts`). `update_account` guarda em
   * memória o que a chave e o lote gravam.
   *
   * Sessão de agora de cada linha do "Em jogo" (`get_current_sessions`): jogo,
   * servidor público/privado (a 4ª, do site, sem tipo) e tempo em jogo. Cada
   * servidor traz a região e há quanto tempo está no ar (`health.server`). Quem
   * cai perde a sessão, e a 1ª ganha uma nova ao voltar (com
   * `session-history-changed`, como o backend). Com `&accounts=9`, três contas
   * a mais jogam sem cair — uma num jogo de nome comprido, outra num place sem
   * nome conhecido.
   *
   * Clientes que fecharam no meio do jogo (`commands/closed_clients.rs`,
   * `get_closed_clients` e evento `closed-clients`): a 6ª já chega fechada
   * (servidor privado — o "Entrar novamente" leva o código); aos 9 s a 8ª
   * (com `&accounts=8` ou mais) some do tracker e chega como fechada, expulsa.
   * O "×" e o "Entrar novamente" só chegam ao backend: quem tira o aviso é ele
   * (ou o cliente novo da conta), e aqui não há backend.
   */
  "client-drops"() {
    // Reconexão: padrão ligado; a 2ª conta desligou a sua (escolha própria).
    settings.General = { ...settings.General, AutoReconnect: "true" };
    if (accounts[1]) accounts[1].Fields = { ...accounts[1].Fields, AutoReconnect: "false" };
    type Drop = {
      kind: string;
      reason: string | null;
      code: number | null;
      message: string | null;
      sinceMs: number;
    };
    const rows = accounts.slice(0, Math.min(accountCount, 5)).map((a, i) => ({
      userId: a.UserID,
      pid: 8200 + i,
      adopted: i === 3,
      drop: null as Drop | null,
      wrongAccountUserId: null as number | null,
    }));
    // Com `&accounts=9` (ou mais), da 7ª à 9ª conta jogam sem cair: é onde se
    // vê a sessão de agora inteira (jogo, servidor, tempo em jogo). A 6ª fica
    // de fora (o cliente fechou e a reconexão desistiu, abaixo).
    accounts.slice(6, 9).forEach((a, i) => {
      rows.push({ userId: a.UserID, pid: 8300 + i, adopted: false, drop: null, wrongAccountUserId: null });
    });
    // Sessão de agora (`get_current_sessions`): onde e desde quando, como o
    // observador do histórico guarda. Nome comprido para ver o corte; um place
    // sem nome conhecido para ver o Place ID no lugar.
    const LONG_NAME_PLACE = 4924922222;
    const LONG_NAME = "[UPDATE 12] Brookhaven Super Mega Tycoon Simulator: Build Your Empire Edition";
    const started = Date.now();
    const sessionOf = new Map<number, { placeId: number; jobId: string; sinceMs: number; privateServer: boolean | null }>();
    // Contas no mesmo servidor dividem o Job ID (a lista "Em jogo" agrupa por
    // jogo e servidor); as outras têm o seu.
    const SHARED_JAILBREAK_JOB = "8e2f6a10-4c1b-4d0e-9a7b-3c5d2e1f0a9b";
    const playing = (
      index: number,
      placeId: number,
      minutesAgo: number,
      privateServer: boolean | null,
      jobId?: string
    ) => {
      const row = rows[index];
      if (row) {
        sessionOf.set(row.userId, {
          placeId,
          jobId: jobId ?? `job-${row.userId}`,
          sinceMs: started - minutesAgo * 60_000,
          privateServer,
        });
      }
    };
    playing(0, 606849621, 47, false, SHARED_JAILBREAK_JOB);
    playing(1, 6516141723, 130, true);
    playing(2, 606849621, 8, false, SHARED_JAILBREAK_JOB);
    playing(3, 15101393044, 20, null);
    playing(4, 6516141723, 3, false);
    playing(5, LONG_NAME_PLACE, 65, true);
    playing(6, 606849621, 12, false, SHARED_JAILBREAK_JOB);
    playing(7, 1234567890, 0.5, false);
    const drops: [number, Omit<Drop, "sinceMs">][] = [
      [0, { kind: "disconnected", reason: "connectionLost", code: 277, message: null }],
      [1, { kind: "kicked", reason: null, code: 267, message: "You have been kicked for being AFK too long" }],
      [2, { kind: "serverShutdown", reason: null, code: 274, message: null }],
      [3, { kind: "disconnected", reason: "joinedElsewhere", code: 273, message: null }],
    ];
    drops.forEach(([index, drop], order) => {
      const row = rows[index];
      if (!row) return;
      setTimeout(() => {
        row.drop = { ...drop, sinceMs: Date.now() };
        harnessEmit("roblox-client-health", { userId: row.userId, drop: row.drop, adopted: row.adopted });
        // A queda fecha a sessão no histórico (evento `dropped`).
        sessionOf.delete(row.userId);
        harnessEmit("session-history-changed", { userIds: [row.userId] });
      }, 1200 * (order + 1));
    });
    setTimeout(() => {
      if (!rows[0]) return;
      rows[0].drop = null;
      harnessEmit("roblox-client-health", { userId: rows[0].userId, drop: null });
      // Voltou: sessão nova, contando de agora.
      sessionOf.set(rows[0].userId, {
        placeId: 606849621,
        // A reconexão volta ao mesmo servidor (dividido com outra conta).
        jobId: SHARED_JAILBREAK_JOB,
        sinceMs: Date.now(),
        privateServer: false,
      });
      harnessEmit("session-history-changed", { userIds: [rows[0].userId] });
    }, 15_000);
    // A 7ª (com `&accounts=7` ou mais) entrou como outra conta do Roblox: o
    // log mostrou outro `userid` (commands/client_health.rs). O backend manda
    // o evento uma vez — com a fila parada, se havia uma — e o dado segue no
    // polling; o cliente continua aberto.
    setTimeout(() => {
      const row = rows[5];
      if (!row) return;
      row.wrongAccountUserId = 98765432;
      harnessEmit("roblox-client-wrong-account", {
        userId: row.userId,
        loggedUserId: row.wrongAccountUserId,
        queueStopped: false,
      });
    }, 5_000);
    // A 5ª trava: a janela fica "Não respondendo" (o backend só avisa depois
    // de 30 s; aqui chega em 6 s para não esperar).
    let hungUserId: number | null = null;
    setTimeout(() => {
      if (!rows[4]) return;
      hungUserId = rows[4].userId;
      harnessEmit("roblox-client-health", { userId: hungUserId, notResponding: true });
    }, 6_000);
    type Reconnect = {
      userId: number;
      phase: string;
      attempt: number;
      nextAttemptAtMs: number | null;
      reason: string | null;
      error: string | null;
      drop: Drop;
    };
    let reconnect: Reconnect[] = [];
    const sendReconnect = (reconnected: number[] = []) =>
      harnessEmit("auto-reconnect", { entries: reconnect, reconnected });
    const setReconnect = (userId: number, patch: Partial<Reconnect> | null, reconnected: number[] = []) => {
      const others = reconnect.filter((r) => r.userId !== userId);
      const current = reconnect.find((r) => r.userId === userId);
      reconnect =
        patch === null
          ? others
          : [
              ...others,
              {
                userId,
                phase: "waiting",
                attempt: 1,
                nextAttemptAtMs: null,
                reason: null,
                error: null,
                drop: { ...drops[0][1], sinceMs: Date.now() },
                ...current,
                ...patch,
              },
            ].sort((a, b) => a.userId - b.userId);
      sendReconnect(reconnected);
    };
    const first = rows[0];
    if (first) {
      setTimeout(() => setReconnect(first.userId, { nextAttemptAtMs: Date.now() + 10_000 }), 1_400);
      setTimeout(() => setReconnect(first.userId, { phase: "launching", nextAttemptAtMs: null }), 11_400);
      setTimeout(() => setReconnect(first.userId, { phase: "checking" }), 13_000);
      setTimeout(() => setReconnect(first.userId, null, [first.userId]), 17_000);
    }
    const second = rows[1];
    if (second) {
      setTimeout(
        () =>
          setReconnect(second.userId, {
            attempt: 2,
            nextAttemptAtMs: Date.now() + 30_000,
            error: "It did not get into the game in 2 minutes",
            drop: { ...drops[1][1], sinceMs: Date.now() },
          }),
        2_600
      );
    }
    const third = rows[2];
    if (third) {
      setTimeout(
        () =>
          setReconnect(third.userId, {
            phase: "waitingForInternet",
            drop: { ...drops[2][1], sinceMs: Date.now() },
          }),
        3_800
      );
    }
    const sixth = accounts[5];
    if (sixth) {
      setTimeout(
        () =>
          setReconnect(sixth.UserID, {
            phase: "gaveUp",
            attempt: 5,
            error: "The Roblox client did not start",
            drop: { kind: "crashed", reason: null, code: null, message: null, sinceMs: Date.now() },
          }),
        500
      );
    }
    // Clientes que fecharam (closed_clients.rs), na forma do backend.
    let closedList: unknown[] = [];
    if (sixth) {
      closedList = [
        {
          userId: sixth.UserID,
          closedAtMs: started - 4 * 60_000,
          drop: { kind: "crashed", reason: null, code: null, message: null, sinceMs: started - 4 * 60_000 },
          placeId: LONG_NAME_PLACE,
          rejoin: { placeId: LONG_NAME_PLACE, jobId: "", launchData: "", joinVip: true, linkCode: "harness-private-code" },
        },
      ];
    }
    const eighth = accounts[7];
    if (eighth) {
      setTimeout(() => {
        const index = rows.findIndex((row) => row.userId === eighth.UserID);
        if (index >= 0) rows.splice(index, 1);
        sessionOf.delete(eighth.UserID);
        harnessEmit("session-history-changed", { userIds: [eighth.UserID] });
        const now = Date.now();
        closedList = [
          ...closedList,
          {
            userId: eighth.UserID,
            closedAtMs: now,
            drop: { kind: "kicked", reason: null, code: 267, message: "Too many players were AFK", sinceMs: now },
            placeId: 1234567890,
            rejoin: { placeId: 1234567890, jobId: `job-${eighth.UserID}`, launchData: "", joinVip: false, linkCode: "" },
          },
        ];
        harnessEmit("closed-clients", { entries: closedList });
      }, 9_000);
    }
    // Teto de memória (memory_ceiling.rs): padrão de 2 GB; a 3ª conta tem o
    // seu. O retrato é o que o backend mandaria — a 2ª está acima e já foi
    // liberada uma vez; a 6ª foi liberada e ficou abaixo (memória baixa até o
    // jogo precisar). Cliente do site (adotado) não tem memória no retrato.
    // A memória é a privada (a do Gerenciador de Tarefas) e mexe a cada
    // leitura, como num cliente de verdade — a tela tem que acompanhar.
    settings.Optimization = { ...settings.Optimization, MemoryLimit: "2048" };
    if (accounts[2]) accounts[2].Fields = { ...accounts[2].Fields, MemoryLimit: "1536" };
    const memoryOf = (index: number) => {
      const row = rows[index];
      if (!row || row.adopted) return null;
      const base = [1250, 2500, 880, 0, 1730, 380, 1410, 2010, 990][index] ?? 1100;
      const memoryMb = base > 0 ? base + Math.round(Math.sin(Date.now() / 4000 + index) * 35) : base;
      const limitMb = index === 2 ? 1536 : 2048;
      const trimmed = base > limitMb || index === 5;
      return { memoryMb, limitMb, over: memoryMb > limitMb, trimmedAtMs: trimmed ? started : null };
    };
    // Servidor de cada cliente, como o monitor tira do log (`UDMUX Address` →
    // região pela geolocalização com cache; `Server Prefix` → quando subiu).
    // O servidor dividido do Jailbreak está em Miami há 3 h; o privado da 2ª
    // ainda não tem região (consulta em andamento), só o tempo no ar; o resto
    // é de São Paulo. Quem caiu não tem sessão, então o grupo não aparece.
    const serverOf = (userId: number) => {
      const session = sessionOf.get(userId);
      if (!session) return null;
      if (session.jobId === SHARED_JAILBREAK_JOB) return { region: "Miami, US", startedAtMs: started - 3 * 3_600_000 };
      if (session.privateServer) return { region: null, startedAtMs: started - 25 * 60_000 };
      return { region: "São Paulo, BR", startedAtMs: started - 52 * 3_600_000 };
    };
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_running_instances") {
        return rows.map((row, index) => ({
          pid: row.pid,
          user_id: row.userId,
          browser_tracker_id: `${row.userId}0001`,
          adopted: row.adopted,
          memory: memoryOf(index),
          health: {
            pid: row.pid,
            logFound: true,
            drop: row.drop,
            windowTitle: `${row.userId} — Roblox`,
            notResponding: row.userId === hungUserId,
            inGame: !row.drop,
            wrongAccountUserId: row.wrongAccountUserId,
            server: serverOf(row.userId),
          },
        }));
      }
      if (cmd === "get_auto_reconnect_status") return { entries: reconnect };
      if (cmd === "get_closed_clients") return { entries: closedList };
      if (cmd === "dismiss_closed_client") return true;
      if (cmd === "get_current_sessions") {
        return [...sessionOf.entries()]
          .map(([userId, s]) => ({ userId, ...s }))
          .sort((a, b) => a.userId - b.userId);
      }
      if (cmd === "batched_get_game_info" && Number(args?.placeId) === LONG_NAME_PLACE) {
        return { placeId: LONG_NAME_PLACE, universeId: 1, name: LONG_NAME, iconUrl: null };
      }
      // A chave de reconexão por conta (Sessão → Em jogo) grava a conta inteira.
      if (cmd === "update_account") {
        const next = args?.account as (typeof accounts)[number] | undefined;
        const index = next ? accounts.findIndex((a) => a.UserID === next.UserID) : -1;
        if (next && index >= 0) accounts[index] = next;
        return null;
      }
      // A 3ª conta tem o AutoRelaunch do Nexus ligado: a chave dela fica travada.
      if (cmd === "get_nexus_accounts") {
        return rows[2] ? [{ username: accounts[2].Username, auto_relaunch: true }] : [];
      }
      // Os botões só chegam ao backend: quem muda o estado é ele, e aqui não há backend.
      if (cmd === "stop_auto_reconnect" || cmd === "retry_auto_reconnect") return true;
      return baseHandler(cmd, args);
    });
  },

  /**
   * Session › Simplificada (06/12/2026): o cenário `client-drops` (quedas,
   * "Needs attention", jogos e servidores, teto de memória) com o que faltava
   * para a faixa e as linhas — o uso de cada cliente no polling de
   * `get_running_instances` (a 1ª leitura de CPU é `null`, como no backend) e
   * o PC variando a cada `get_system_usage` (um objeto novo por leitura). Use
   * `&accounts=9`. Só dados: a tela desenha sozinha.
   */
  "session-dashboard"() {
    SCENARIOS["client-drops"]();
    const inner = getInvokeHandler();
    let reads = 0;
    let polls = 0;
    const wave = (n: number, period: number) => Math.sin((n / period) * Math.PI * 2);
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_system_usage") {
        reads += 1;
        return {
          cpuPercent: Math.round((41 + 12 * wave(reads, 17) + 5 * wave(reads, 5)) * 10) / 10,
          ramUsedMb: Math.round(22400 + 900 * wave(reads, 23)),
          ramTotalMb: 65536,
        };
      }
      if (cmd === "get_running_instances") {
        polls += 1;
        const list = inner(cmd, args) as { user_id: number }[];
        return list.map((row, index) => ({
          ...row,
          usage: {
            cpuPercent:
              polls > 1
                ? Math.max(0.1, Math.round(([2.0, 2.2, 4.1, 6.3, 1.4, 0.8, 3.7, 5.1, 2.6][index % 9] + wave(polls + index, 9)) * 10) / 10)
                : null,
            ramMb: [1250, 2500, 880, 1100, 1730, 380, 1410, 2010, 990][index % 9] + Math.round(30 * wave(polls + index, 13)),
            uptimeSecs: 600 * (index + 1) + polls * 3,
          },
        }));
      }
      // Anti-AFK ligado cobrindo só a 1ª conta em jogo (`&afk=0` desliga).
      if (cmd === "get_afk_mode_status" && params.get("afk") !== "0") {
        const first = accounts[0];
        return {
          active: true,
          startedAtMs: Date.now() - 20 * 60_000,
          intervalSeconds: 600,
          key: "Space",
          mode: "key",
          clickX: 50,
          clickY: 50,
          waitingFullscreen: false,
          accounts: first
            ? [{ userId: first.UserID, lastSendAtMs: Date.now() - 60_000, nextSendAtMs: Date.now() + 540_000, sends: 3, lastError: null, lastErrorCode: null }]
            : [],
        };
      }
      return inner(cmd, args);
    });
  },

  /**
   * Tela de contas do redesign (12/11/2026), com `&accounts=28`: os estados
   * que a grade e a lista desenham, na forma que o backend manda. Só dados —
   * o que cada card diz e o que o Play faz é da UI.
   *
   * Nomes inventados e rostos desenhados aqui (sem rede). Grupos "Main" (5),
   * Default e "Moderated" (os 2 últimos). Na "Main": a 1ª e a 2ª em Blox
   * Fruits (a 2ª aberta pelo site), a 3ª online pela presença, a 4ª
   * reconectando (2/5, próxima tentativa em ~20 s) e a 5ª parada há 11 dias. No
   * Default: a 6ª em Pet Simulator 99, a 10ª parou na verificação humana, a
   * 11ª teve o cliente fechado (crash, com destino para voltar), algumas
   * paradas há mais de 20 dias e duas sem foto (inicial). "Moderated": a 1ª
   * banida (evento `account-moderation`), a 2ª com a sessão morta. Último jogo
   * de quase todas vem do `get_last_places`; Robux de `get_robux`.
   */
  "accounts-showcase"() {
    const NAMES = [
      "NebulaMain", "NebulaTrades", "FruitFarm_01", "FruitFarm_02", "AfkBank_01",
      "PetGrinder_A", "PetGrinder_B", "PetGrinder_C", "EventAlt_01", "EventAlt_02",
      "BuilderAlt", "SpareAlt", "GardenBot_1", "GardenBot_2", "GardenBot_3",
      "TradeHub_7", "BlockyBoi_22", "NoobSlayer_x", "CozyCat_99", "PixelPanda_4",
      "TurboTaco_12", "MoonWalker_3", "LavaLlama_8", "FrostByte_5", "QuietQuokka",
      "RocketRaccoon", "OldAlt_2019", "BannedBeta_3",
    ];
    const HOUR = 3_600_000;
    const DAY = 24 * HOUR;
    // Último uso de cada conta, em horas atrás (0 = agora).
    const LAST_USE_H = [0, 0, 3, 0.2, 264, 0, 168, 168, 264, 2, 576, 48, 720, 264, 120, 120, 72, 72, 72, 264, 504, 9, 120, 48, 96, 30, 960, 400];
    const started = Date.now();
    accounts.forEach((a, i) => {
      const name = NAMES[i] ?? `Alt_${i + 1}`;
      a.Username = name;
      a.Alias = i === 0 ? "Nebula" : i === 1 ? "Trades" : "";
      a.Group = i < 5 ? "Main" : i >= accounts.length - 2 ? "Moderated" : "";
      a.LastUse = new Date(started - (LAST_USE_H[i] ?? 48) * HOUR).toISOString();
    });
    const id = (index: number) => accounts[index]?.UserID ?? -1;
    if (accounts[9]) (accounts[9] as Record<string, unknown>).HumanCheckAt = new Date(started - 2 * HOUR).toISOString();
    if (accounts.length >= 28) accounts[27].Valid = false;
    settings.General = {
      ...settings.General,
      ShowPresence: "true",
      GroupOrder: JSON.stringify(["Main", "Default", "Moderated"]),
    };

    const BLOX = 6516141723;
    const PETS = 8737899170;
    const ADOPT = 920587237;
    const GARDEN = 126884695634066;
    const EXTRA_GAMES: Record<number, string> = { [PETS]: "Pet Simulator 99", [ADOPT]: "Adopt Me!", [GARDEN]: "Grow a Garden" };
    const LAST_GAME = [BLOX, BLOX, BLOX, BLOX, ADOPT, PETS, PETS, PETS, PETS, GARDEN, BLOX, ADOPT, GARDEN, GARDEN, PETS];

    // Rosto desenhado (sem rede): cabeça de bloco com cabelo e camisa.
    const BGS = ["#2b3350", "#263a45", "#3a2f45", "#403331", "#33363f", "#3d3524", "#24393a", "#3b2b3a"];
    const SKINS = ["#f5cd30", "#e8b48f", "#8d5a3b", "#f2c8a0", "#f5cd30", "#c68642"];
    const SHIRTS = ["#2f6fd6", "#e2513b", "#7a5cf0", "#3a7d44", "#f0b232", "#3b82c4", "#d94f8a"];
    const HAIRS = ["#2b1d14", "#f3d27a", "#16110e", "#5b606b", "#a0522d", ""];
    const face = (n: number) => {
      const pick = <T,>(list: T[], salt: number) => list[(n * 7 + salt * 13) % list.length];
      const skin = pick(SKINS, 1);
      const hair = pick(HAIRS, 2);
      const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="150" height="150">` +
        `<rect width="64" height="64" fill="${pick(BGS, 0)}"/>` +
        `<path d="M7 68c1-12 10-18.5 25-18.5S56 56 57 68z" fill="${pick(SHIRTS, 3)}"/>` +
        `<rect x="27" y="42" width="10" height="9" fill="${skin}"/>` +
        `<rect x="17" y="15" width="30" height="31" rx="11" fill="${skin}"/>` +
        (hair ? `<path d="M15.5 27c-1-10 6-15.5 16.5-15.5S49.5 17 48.5 27c-2.5-5-8-7.5-16.5-7.5S18 22 15.5 27z" fill="${hair}"/>` : "") +
        `<ellipse cx="26.5" cy="30.5" rx="2.1" ry="2.9" fill="#1d1b22"/><ellipse cx="37.5" cy="30.5" rx="2.1" ry="2.9" fill="#1d1b22"/>` +
        `<path d="M27 37q5 4.2 10 0" fill="none" stroke="#1d1b22" stroke-width="1.8" stroke-linecap="round"/>` +
        `</svg>`;
      return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
    };
    const NO_PHOTO = new Set([id(13), id(19)]);

    const sessions = [
      { userId: id(0), placeId: BLOX, jobId: "job-a", sinceMs: started - 134 * 60_000, privateServer: false },
      { userId: id(1), placeId: BLOX, jobId: "job-a", sinceMs: started - 133 * 60_000, privateServer: false },
      { userId: id(5), placeId: PETS, jobId: "job-b", sinceMs: started - 47 * 60_000, privateServer: null },
    ].filter((s) => s.userId > 0);
    const running = sessions.map((s, i) => ({
      pid: 9100 + i,
      user_id: s.userId,
      browser_tracker_id: `${s.userId}0001`,
      adopted: s.userId === id(1),
      memory: null,
      health: { pid: 9100 + i, logFound: true, drop: null, windowTitle: "Roblox", notResponding: false, inGame: true, wrongAccountUserId: null, server: null },
    }));
    const presence: Record<number, number> = { [id(0)]: 2, [id(1)]: 2, [id(5)]: 2, [id(2)]: 1 };
    const reconnect = id(3) > 0
      ? [{
          userId: id(3),
          phase: "waiting",
          attempt: 2,
          nextAttemptAtMs: started + 20_000,
          reason: null,
          error: null,
          drop: { kind: "disconnected", reason: "connectionLost", code: 277, message: null, sinceMs: started - 60_000 },
        }]
      : [];
    const closed = id(10) > 0
      ? [{
          userId: id(10),
          closedAtMs: started - 6 * 60_000,
          drop: { kind: "crashed", reason: null, code: null, message: null, sinceMs: started - 6 * 60_000 },
          placeId: BLOX,
          rejoin: { placeId: BLOX, jobId: "job-c", launchData: "", joinVip: false, linkCode: "" },
        }]
      : [];
    // A banida: o mesmo evento que o "Check accounts" manda.
    if (accounts.length >= 28) {
      setTimeout(() => {
        harnessEmit("account-moderation", {
          userId: id(26),
          status: { state: "banned", until: new Date(started + 6 * DAY).toISOString(), note: "Exploiting", punishment: "Ban 7 Days" },
        });
      }, 900);
    }

    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "batched_get_avatar_headshots": {
          const ids = ((args?.userIds as number[] | undefined) ?? []).map(Number);
          return ids
            .filter((userId) => !NO_PHOTO.has(userId))
            .map((userId) => ({ targetId: userId, imageUrl: face(userId - 1000), state: "Completed" }));
        }
        case "get_presence": {
          const ids = ((args?.userIds as number[] | undefined) ?? []).map(Number);
          return ids.map((userId) => ({ userId, userPresenceType: presence[userId] ?? 0 }));
        }
        case "get_running_instances":
          return running;
        case "get_current_sessions":
          return sessions;
        case "get_auto_reconnect_status":
          return { entries: reconnect };
        case "get_closed_clients":
          return { entries: closed };
        case "dismiss_closed_client":
          return true;
        case "get_last_places":
          return accounts
            .map((a, i) => ({ userId: a.UserID, placeId: LAST_GAME[i % LAST_GAME.length], at: started - (LAST_USE_H[i] ?? 48) * HOUR }))
            .filter((_, i) => i !== 11 && i !== 24);
        case "get_robux": {
          const userId = Number(args?.userId);
          return [1240, 320, 85, 15, 0, 0, 12, 0, 0, 450][userId - 1001] ?? (userId % 7 === 0 ? 25 : 0);
        }
        case "batched_get_game_info": {
          const placeId = Number(args?.placeId);
          const name = EXTRA_GAMES[placeId];
          if (name) return { placeId, universeId: placeId % 100000, name, iconUrl: iconForGame(placeId, name) };
          return baseHandler(cmd, args);
        }
        case "focus_roblox_window":
        case "retry_auto_reconnect":
          return true;
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * AFK mode desligado, como num INI novo: sem tecla escolhida (`Afk.Key` nasce
   * vazia e nem chega ao INI), intervalo 10, bipe desligado. As quatro primeiras
   * contas têm cliente aberto por este app. No ciclo automático o Windows mantém
   * a janela da 2ª atrás e ela volta com `focusDenied`; o "Enviar a tecla agora",
   * que vem de um clique no app, passa para todas. Para ver um ciclo automático
   * sem esperar 10 min, ligue com 1 min. O Marcar do modo clique acha a janela
   * da 1ª conta, no ponto 37,5% × 62,5%. Multi Roblox ligado: o Auto Rejoin do
   * Modo AFK liga, e a presença diz que as contas com cliente estão no place
   * 606849621 (é o que o "Em jogo" → Modo AFK detecta; com `&games=mixed`, a 2ª conta com cliente está em outro
   * jogo). Os favoritos são os do tour, um deles com servidor VIP salvo.
   */
  "afk-mode"() {
    settings.Afk = {
      IntervalMinutes: "10",
      IntervalSeconds: "0",
      BeepOnCycle: "false",
      Mode: "key",
      ClickX: "50",
      ClickY: "50",
    };
    settings.General = { ...settings.General, EnableMultiRbx: "true", BottingEnabled: "true" };
    // Favoritos (um com servidor VIP salvo) para o "um jogo que eu escolher".
    seedTourStorage();
    const world = afkWorld();
    // Pré-visualização do clique: `&clients=0` sobe sem cliente aberto pelo
    // app; `&ownPoint=1` dá à 1ª conta um ponto próprio (72% × 35%).
    if (params.get("clients") === "0") world.withClient.clear();
    if (params.get("ownPoint") === "1" && accounts[0]) {
      accounts[0].Fields = { ...(accounts[0].Fields ?? {}), AfkClickX: "72", AfkClickY: "35" };
    }
    setInvokeHandler(afkHandler(bottingHandler(baseHandler, world, false), world, null));
  },

  /**
   * O mesmo mundo com uma sessão que já estava rodando quando a tela carregou:
   * há 65 min (ou `&afkSince=<min>`), tecla Space, intervalo 10. A 2ª conta com
   * `focusDenied` e zero envios; uma conta cujo cliente fechou, com `noWindow`.
   */
  "afk-mode-running"() {
    settings.Afk = {
      IntervalMinutes: "10",
      IntervalSeconds: "0",
      Key: "Space",
      BeepOnCycle: "false",
      Mode: "key",
      ClickX: "50",
      ClickY: "50",
    };
    const since = Number(params.get("afkSince") ?? 65);
    const world = afkWorld();
    settings.General = { ...settings.General, EnableMultiRbx: "true", BottingEnabled: "true" };
    // `&rejoin=1`: o Auto Rejoin também já rodava (duas contas com cliente).
    const rejoinRunning = params.get("rejoin") === "1";
    setInvokeHandler(
      afkHandler(
        bottingHandler(baseHandler, world, rejoinRunning),
        world,
        afkRunningSession(world, Number.isFinite(since) ? Math.max(0, Math.min(since, 24 * 60)) : 65)
      )
    );
  },

  /**
   * Gravações em duas vagas (After auto-reconnect / On anti-AFK), no mundo do
   * `afk-mode` (as quatro primeiras contas com cliente aberto pelo app). Três
   * gravações; a global da reconexão é "Walk to the spot" e a do anti-AFK é
   * "Jump loop". Escolhas por conta: a 2ª toca "Farm loop" no anti-AFK, a 3ª
   * não toca nada depois da reconexão ("None"), e a 6ª — sem cliente aberto —
   * tem "Farm loop" no anti-AFK (aparece na lista por isso). Modo AFK no modo
   * gravação a cada 2 min 30 s; reconexão ligada, 45 s. `&recs=0` sobe com a
   * biblioteca vazia; `&overrides=0`, sem escolha por conta.
   */
  /**
   * Criador de contas que terminou sem ver o cookie (`?scenario=signup-possible`):
   * o aviso de "conta possível" chega ~1 s depois da abertura, como o evento
   * `account-not-saved` do backend, e o status do cadastro mostra a página do
   * Roblox que não abriu (`&state=blocked`: limite de rede; `&state=blank`:
   * página em branco). `&nofile=1` = o arquivo de resgate não pôde ser gravado.
   */
  "signup-possible"() {
    const state = params.get("state") ?? "blank";
    const lastError =
      state === "blocked"
        ? "Roblox is limiting new sign-ups from this network. Wait a few minutes and try again."
        : "Roblox did not answer and the sign-up page stayed blank. Check the internet, a VPN or proxy, and try again in a few minutes.";
    setInvokeHandler((cmd, args) => {
      if (cmd === "get_signup_status") {
        return {
          active: false,
          current: 1,
          total: 3,
          created: 0,
          phase: "error",
          identity: null,
          lastError,
          lastErrorKey: lastError,
          lastErrorParams: null,
          createdUsernames: [],
        };
      }
      return baseHandler(cmd, args);
    });
    setTimeout(() => {
      harnessEmit("account-not-saved", {
        username: "Gerado_k3p9z",
        password: "Gerada!123",
        userId: null,
        reason: "the sign-up was stopped before the app saw the account",
        rescueFile: params.get("nofile") === "1" ? null : "C:\\Users\\demo\\AppData\\Roaming\\MultiAlt\\UnsavedAccounts.txt",
        rescueError: params.get("nofile") === "1" ? "access denied" : null,
        possible: true,
      });
    }, 1000);
  },

  recordings() {
    settings.Afk = {
      IntervalMinutes: "2",
      IntervalSeconds: "30",
      BeepOnCycle: "false",
      Mode: "recording",
      ClickX: "50",
      ClickY: "50",
    };
    settings.Recordings = {
      AfterReconnect: "true",
      AfterReconnectDelaySeconds: "45",
      AfterLaunch: "true",
      AfterLaunchDelaySeconds: "20",
    };
    settings.General = { ...settings.General, EnableMultiRbx: "true", BottingEnabled: "true" };
    if (params.get("recs") !== "0") {
      const now = Date.now();
      harnessRecordings.recordings = [
        {
          id: "rec-walk",
          name: "Walk to the spot",
          steps: [
            { type: "keyDown", key: "W" },
            { type: "wait", ms: 1800 },
            { type: "keyUp", key: "W" },
            { type: "click", xPct: 52.5, yPct: 61.25 },
          ],
          createdAt: now,
          updatedAt: now,
          sourceAspect: 1.7778,
        },
        {
          id: "rec-jump",
          name: "Jump loop",
          steps: [
            { type: "key", key: "Space", holdMs: 40 },
            { type: "wait", ms: 600 },
            { type: "key", key: "Space", holdMs: 40 },
          ],
          createdAt: now,
          updatedAt: now,
        },
        {
          id: "rec-farm",
          name: "Farm loop",
          steps: [
            { type: "click", xPct: 37.5, yPct: 62.5 },
            { type: "wait", ms: 1200 },
            { type: "key", key: "E", holdMs: 120 },
          ],
          createdAt: now,
          updatedAt: now,
        },        // Vários cliques com esperas no meio: o editor desenha o caminho.
        {
          id: "rec-collect",
          name: "Collect and shop",
          steps: [
            { type: "keyDown", key: "Shift" },
            { type: "key", key: "W", holdMs: 800 },
            { type: "keyUp", key: "Shift" },
            { type: "click", xPct: 48.5, yPct: 74 },
            { type: "wait", ms: 500 },
            { type: "click", xPct: 70, yPct: 40 },
            { type: "wait", ms: 300 },
            { type: "click", xPct: 91.5, yPct: 34.5 },
            { type: "key", key: "E", holdMs: 120 },
          ],
          createdAt: now,
          updatedAt: now,
        },
      ];
      const id = (n: number) => String(accounts[n - 1]?.UserID ?? 1000 + n);
      const overrides = params.get("overrides") !== "0";
      harnessRecordings.afterReconnect = {
        defaultId: "rec-walk",
        accounts: overrides ? { [id(3)]: null } : {},
      };
      // Depois do launch: a mesma "Walk to the spot" só para a 4ª conta.
      harnessRecordings.afterLaunch = {
        defaultId: null,
        accounts: overrides ? { [id(4)]: "rec-walk" } : {},
      };
      harnessRecordings.antiAfk = {
        defaultId: "rec-jump",
        accounts: overrides ? { [id(2)]: "rec-farm", [id(6)]: "rec-farm" } : {},
      };
    }
    const world = afkWorld();
    setInvokeHandler(afkHandler(bottingHandler(baseHandler, world, false), world, null));
  },

  /**
   * Avatares grátis: catálogo que chega em 400 ms, miniaturas embutidas, dois
   * avatares já salvos e um lote em que a 2ª conta esbarra na verificação do
   * Roblox. Selecione contas na lista principal antes de abrir Distribuir.
   */
  avatars() {
    setInvokeHandler(avatarsHandler(baseHandler));
  },

  /**
   * Página Groups: grupos populares com o campo vazio, busca "pet" (duas
   * páginas, uma com um grupo trancado), link/id colado, e um lote em que a 2ª
   * conta passa por "Termine no navegador" e entra, a 3ª já é membro, a 4ª fica
   * pendente, a 5ª falha, a 6ª fica "Não terminado" e a 7ª esbarra no captcha
   * da API (plano B). Use `&accounts=7`. (O
   * cenário `groups` é outro: os grupos da lista de contas.)
   */
  "roblox-groups"() {
    setInvokeHandler(groupsHandler(baseHandler));
  },

  /**
   * Página "What's new": as releases chegam pelo mesmo `fetch` em
   * `api.github.com` que o app usa — aqui respondido por um dublê, sem rede —,
   * depois de 900 ms (`&delay=<ms>`), com os corpos no formato real: as duas
   * mais novas com a marca do tipo (0.2.1 correção, 0.2.0 geral), a 0.1.10
   * sem marca (lista simples, detalhes técnicos recolhidos — o tipo sai da
   * lista: novidades), as antigas com a lista de títulos de PR e
   * `[skip release]` (sem selo), uma sem "What's Changed" e um rascunho. O app
   * diz que é a 0.1.9 (`&current=<versão>`).
   *
   * - `&update=1`: o updater acha a mais nova, 0.2.1 (a janela abre na
   *   partida; feche e use o "Atualização disponível" da página).
   * - `&fail=offline` ou `&fail=rate`: o primeiro pedido falha (sem internet ou
   *   limite do GitHub); o "Tentar de novo" recebe a lista.
   */
  changelog() {
    const delay = Math.max(0, Number(params.get("delay") ?? 900) || 0);
    const current = params.get("current") || "0.1.9";
    let failuresLeft = params.get("fail") ? 1 : 0;
    const failKind = params.get("fail");
    const realFetch = window.fetch.bind(window);
    window.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      if (!url.startsWith("https://api.github.com/")) return realFetch(input, init);
      await new Promise((resolve) => setTimeout(resolve, delay));
      const isList = /\/releases\?/.test(url);
      if (isList && failuresLeft > 0) {
        failuresLeft -= 1;
        if (failKind === "rate") {
          return new Response(JSON.stringify({ message: "API rate limit exceeded" }), {
            status: 403,
            headers: { "content-type": "application/json", "x-ratelimit-remaining": "0" },
          });
        }
        throw new TypeError("Failed to fetch");
      }
      if (!isList) return new Response(JSON.stringify({ message: "Not Found" }), { status: 404 });
      return new Response(JSON.stringify(HARNESS_RELEASES), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    };
    setInvokeHandler((cmd, args) => {
      if (cmd === "plugin:app|version") return current;
      if (cmd === "check_for_updates_with_channels" && params.get("update") === "1") {
        return {
          version: HARNESS_RELEASES[0].tag_name.replace(/^v|-beta$/g, ""),
          currentVersion: current,
          date: "",
          body: HARNESS_RELEASES[0].body,
          ...BETA_STANDARD,
        };
      }
      return baseHandler(cmd, args);
    });
  },

  /**
   * Atualização disponível: o download chega em pedaços (~3 s, 18 MB) pelo
   * `update-download-progress`, como o backend manda. A instalação nunca
   * responde — no app de verdade ele fecha nessa hora —, então a tela
   * "Instalando" fica à vista para inspeção.
   *
   * `&kind=fix|feature|mixed` (padrão `mixed`): o tipo da release, com a marca
   * e o selo na primeira linha do texto, como o workflow escreve; `&kind=none`
   * é uma release antiga, sem tipo nem selo.
   */
  update() {
    const total = 18 * 1024 * 1024;
    const kind = params.get("kind") || "mixed";
    const items =
      kind === "fix"
        ? ["Fixed: the account list no longer jumps when a game opens", "Fixed: VIP servers stay saved after a restore"]
        : kind === "feature"
          ? ["Free avatars for your alts", "Desktop shortcut stays in place on updates"]
          : ["Free avatars for your alts", "Fixed: VIP servers stay saved after a restore"];
    const body =
      kind === "fix" || kind === "feature" || kind === "mixed"
        ? kindBody("0.1.7", kind, items)
        : "## What's new\n- Free avatars for your alts\n- Desktop shortcut stays in place on updates";
    setInvokeHandler((cmd, args) => {
      if (cmd === "check_for_updates_with_channels") {
        return {
          version: "0.1.7",
          currentVersion: "0.1.6",
          date: "",
          body,
          ...BETA_STANDARD,
        };
      }
      if (cmd === "plugin:app|version") return "0.1.6";
      if (cmd === "download_selected_update") {
        return new Promise<void>((resolve) => {
          let downloaded = 0;
          const timer = setInterval(() => {
            downloaded = Math.min(total, downloaded + total / 30);
            harnessEmit("update-download-progress", { downloaded: Math.round(downloaded), total });
            if (downloaded >= total) {
              clearInterval(timer);
              resolve();
            }
          }, 100);
        });
      }
      if (cmd === "install_selected_update") return new Promise<void>(() => {});
      return baseHandler(cmd, args);
    });
  },

  /**
   * Página Nexus com o servidor no ar: contas online e offline (umas marcadas),
   * a saída com linhas, e os controles que um Nexus.lua cria. Só dados: marcar
   * uma conta grava o `is_checked` como o backend gravaria.
   */
  nexus() {
    const nexusAccounts = accounts.slice(0, 5).map((account, index) => ({
      username: account.Username,
      auto_execute: index === 0 ? 'print("hello from auto execute")' : "",
      place_id: index < 3 ? 2753915549 : 0,
      job_id: "",
      relaunch_delay: 30,
      auto_relaunch: index === 0,
      is_checked: index < 2,
      status: index < 3 ? "Online" : "",
      in_game_job_id: index < 3 ? `8e2f6a10-4c1b-4d2e-9a7f-00000000000${index}` : "",
    }));
    const nexusLog = [
      "[Nexus] Server started on port 5242",
      `[Nexus] ${nexusAccounts[0]?.username} connected`,
      `[Nexus] ${nexusAccounts[1]?.username} connected`,
      `[Nexus] ${nexusAccounts[2]?.username} connected`,
      `[${nexusAccounts[0]?.username}] Auto execute finished`,
      `[${nexusAccounts[1]?.username}] teleport 2753915549`,
    ];
    const nexusElements = [
      { name: "farm", element_type: "Button", content: "Start farm", size: null, margin: null, decimal_places: null, increment: null, value: "", is_newline: false },
      { name: "stop", element_type: "Button", content: "Stop farm", size: null, margin: null, decimal_places: null, increment: null, value: "", is_newline: false },
      { name: "delayLabel", element_type: "Label", content: "Delay", size: null, margin: null, decimal_places: null, increment: null, value: "", is_newline: false },
      { name: "delay", element_type: "Numeric", content: "", size: [80, 24], margin: null, decimal_places: 0, increment: "1", value: "5", is_newline: false },
      { name: "target", element_type: "TextBox", content: "", size: [140, 24], margin: null, decimal_places: null, increment: null, value: "Bank", is_newline: false },
    ];
    let nexusScripts = [
      { id: "s1", name: "Auto farm", content: 'local player = game.Players.LocalPlayer\n-- farm the nearest node\nwhile task.wait(1) do\n  print("farming", player.Name)\nend' },
      { id: "s2", name: "Anti AFK", content: "game:GetService(\"Players\").LocalPlayer.Idled:Connect(function() end)" },
    ];
    (nexusAccounts[0] as Record<string, unknown>).auto_scripts = ["s2"];
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_nexus_scripts":
          return nexusScripts;
        case "save_nexus_script": {
          const id = (args?.id as string | null) ?? `s${Date.now()}`;
          const script = { id, name: String(args?.name ?? ""), content: String(args?.content ?? "") };
          nexusScripts = nexusScripts.some((x) => x.id === id) ? nexusScripts.map((x) => (x.id === id ? script : x)) : [...nexusScripts, script];
          return script;
        }
        case "delete_nexus_script":
          nexusScripts = nexusScripts.filter((x) => x.id !== args?.id);
          return null;
        case "set_nexus_script_accounts": {
          const wanted = new Set((args?.usernames as string[] | undefined) ?? []);
          for (const account of nexusAccounts as Array<Record<string, unknown>>) {
            const has = ((account.auto_scripts as string[] | undefined) ?? []).filter((x) => x !== args?.id);
            account.auto_scripts = wanted.has(String(account.username)) ? [...has, String(args?.id)] : has;
          }
          return null;
        }
        case "get_nexus_status":
          return { running: true, port: 5242, connected_count: 3 };
        case "get_nexus_accounts":
          // Cópias, como a IPC de verdade (JSON): devolver o próprio array, mexido no lugar, escondia mudanças da tela.
          return nexusAccounts.map((account) => ({ ...account }));
        case "get_nexus_elements":
          return nexusElements;
        case "get_nexus_log":
          return nexusLog;
        case "set_nexus_ticked": {
          const ticked = new Set((args?.usernames as string[] | undefined) ?? []);
          for (const account of nexusAccounts) account.is_checked = ticked.has(account.username);
          return null;
        }
        case "update_nexus_account": {
          const next = args.account as (typeof nexusAccounts)[number];
          const index = nexusAccounts.findIndex((a) => a.username === next.username);
          if (index >= 0) nexusAccounts[index] = next;
          return null;
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },
  /**
   * Nexus do zero (o setup guiado, 01/12/2026): servidor desligado e lista vazia. Ligar, adicionar contas (uma,
   * coladas ou todas) e salvar o Nexus.lua funcionam como no backend; uma conta "conecta" 4 s depois de o
   * servidor ligar com alguém na lista, para o último passo se marcar sozinho. Limpa as marcas do setup guardadas
   * no navegador, senão a página abre no Control.
   */
  "nexus-setup"() {
    for (const key of ["multialt.nexus.scriptSaved", "multialt.nexus.connectedOnce"]) localStorage.removeItem(key);
    let running = false;
    let connectAt = 0;
    const nexusAccounts: Array<{
      username: string;
      auto_execute: string;
      place_id: number;
      job_id: string;
      relaunch_delay: number;
      auto_relaunch: boolean;
      is_checked: boolean;
      status: string;
      in_game_job_id: string;
    }> = [];
    const log: string[] = [];
    setInvokeHandler((cmd, args) => {
      if (running && nexusAccounts.length > 0 && connectAt === 0) connectAt = Date.now() + 4000;
      if (connectAt && Date.now() >= connectAt && nexusAccounts[0] && nexusAccounts[0].status !== "Online") {
        nexusAccounts[0].status = "Online";
        log.push(`[Nexus] ${nexusAccounts[0].username} connected`);
      }
      const online = nexusAccounts.filter((a) => a.status === "Online").length;
      switch (cmd) {
        case "get_nexus_status":
          return { running, port: running ? 5242 : null, connected_count: running ? online : 0 };
        case "start_nexus_server":
          running = true;
          log.push("[Nexus] Server started on port 5242");
          return 5242;
        case "stop_nexus_server":
          running = false;
          connectAt = 0;
          for (const account of nexusAccounts) account.status = "";
          return null;
        case "get_nexus_accounts":
          // Cópias, como a IPC de verdade (JSON): devolver o próprio array, mexido no lugar, escondia mudanças da tela.
          return nexusAccounts.map((account) => ({ ...account }));
        case "get_nexus_elements":
          return [];
        case "get_nexus_log":
          return log;
        case "add_nexus_account": {
          const username = String(args?.username ?? "");
          if (nexusAccounts.some((a) => a.username === username)) throw new Error(`${username} is already in the control list`);
          nexusAccounts.push({
            username,
            auto_execute: "",
            place_id: 0,
            job_id: "",
            relaunch_delay: 30,
            auto_relaunch: false,
            is_checked: true,
            status: "",
            in_game_job_id: "",
          });
          return null;
        }
        case "remove_nexus_accounts": {
          const names = new Set((args?.usernames as string[] | undefined) ?? []);
          for (let i = nexusAccounts.length - 1; i >= 0; i--) if (names.has(nexusAccounts[i]!.username)) nexusAccounts.splice(i, 1);
          return null;
        }
        case "set_nexus_ticked": {
          const ticked = new Set((args?.usernames as string[] | undefined) ?? []);
          for (const account of nexusAccounts) account.is_checked = ticked.has(account.username);
          return null;
        }
        case "update_nexus_account": {
          const next = args.account as (typeof nexusAccounts)[number];
          const index = nexusAccounts.findIndex((a) => a.username === next.username);
          if (index >= 0) nexusAccounts[index] = next;
          return null;
        }
        case "export_nexus_lua":
          return String.raw`C:\Users\Player\AppData\Local\MultiAlt\Nexus.lua`;
        default:
          return baseHandler(cmd, args);
      }
    });
  },

  /**
   * Página Web Server do zero: desligado, sem senha e sem permissão. Ligar e desligar respondem como o backend;
   * `?wsfail=1` faz o Start falhar como na edição padrão (sem a feature), para ver o erro no primeiro passo.
   */
  webserver() {
    localStorage.removeItem("multialt.webserver.addressCopied");
    let running = false;
    setInvokeHandler((cmd, args) => {
      switch (cmd) {
        case "get_web_server_status":
          return { running, port: running ? Number(settings.WebServer?.WebServerPort ?? 7963) : 0 };
        case "start_web_server":
          if (params.get("wsfail")) throw new Error("Web server is disabled in this build");
          running = true;
          return Number(settings.WebServer?.WebServerPort ?? 7963);
        case "stop_web_server":
          running = false;
          return null;
        default:
          return baseHandler(cmd, args);
      }
    });
  },
  /**
   * Settings › Versions com uma versão mantida de propósito (executor) e outra comum; o atalho "My executor needs a
   * specific version" instala em 1,5 s e grava o padrão e o "manter" como o backend (01/12/2026).
   */
  "versions-executor"() {
    const root = "C:/Users/Player/AppData/Local/MultiAlt/Versions/LIVE";
    const versions: Array<Record<string, unknown>> = [
      { channel: "LIVE", versionHash: "version-2c6fd5e09aaf4cfa", installPath: `${root}/version-2c6fd5e09aaf4cfa`, displayVersion: "0.701.0.7010714", userLabel: "Volt", keepOutdated: true },
      { channel: "LIVE", versionHash: "version-0123456789abcdef", installPath: `${root}/version-0123456789abcdef`, displayVersion: "0.702.0.7020510", userLabel: null },
    ];
    setInvokeHandler(async (cmd, args) => {
      switch (cmd) {
        case "versions_list_installed":
          return versions;
        case "versions_set_keep_outdated": {
          const found = versions.find((v) => `${v.channel}:${v.versionHash}` === args?.versionId);
          if (found) found.keepOutdated = Boolean(args?.keep);
          return null;
        }
        case "versions_set_default":
          settings.Versions = { ...(settings.Versions ?? {}), DefaultVersion: String(args?.versionId ?? "") };
          return null;
        case "versions_install": {
          await new Promise((resolve) => setTimeout(resolve, 1500));
          const entry = {
            channel: String(args?.channel),
            versionHash: String(args?.versionHash),
            installPath: `${root}/${String(args?.versionHash)}`,
            displayVersion: null,
            userLabel: String(args?.label ?? ""),
          };
          versions.push(entry);
          return entry;
        }
        default:
          return baseHandler(cmd, args);
      }
    });
  },
  // Cenários de telas PRO: os módulos deles não vão para a árvore grátis.
  ...(({})),
  ...(({})),
  ...(({})),
};

(SCENARIOS[scenarioName] ?? SCENARIOS.default)();

/** Deixa o agente inspecionar o cenário pelo console do navegador. */
(window as unknown as Record<string, unknown>).__harness = {
  scenario: scenarioName,
  accounts: accountCount,
  emit: harnessEmit,
  calls: harnessCalls,
  resetCalls: resetHarnessCalls,
  scenarios: Object.keys(SCENARIOS),
  clipReport,
};
