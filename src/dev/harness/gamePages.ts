/**
 * A página do jogo (`get_game_page`, PRO) no harness: o que o backend
 * montaria a partir das APIs do Roblox para os jogos de `GAME_FIXTURES`, com
 * as imagens embutidas (sem rede). Um jogo tem tudo (links, muitos passes,
 * descrição longa); outro quase nada — é assim que a tela é vista nos dois
 * extremos. Place fora da lista responde erro, como um place que não existe.
 *
 * Só dados: arranjo, corte da descrição e ordem dos links são da UI.
 */
import { GAME_FIXTURES, fixtureIcon, iconForGame } from "./games";

/** Uma "captura" 16:9 embutida: céu, chão e um bloco, nas cores do jogo. */
function fixtureShot(seed: number, sky: string, ground: string, label: string): string {
  const x = 120 + ((seed * 97) % 420);
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="768" height="432">` +
    `<rect width="768" height="432" fill="${sky}"/>` +
    `<circle cx="${640 - (seed % 3) * 180}" cy="96" r="44" fill="#fff6d5" opacity="0.85"/>` +
    `<rect y="300" width="768" height="132" fill="${ground}"/>` +
    `<rect x="${x}" y="196" width="150" height="104" fill="#1d1e23" opacity="0.85"/>` +
    `<rect x="${x + 22}" y="222" width="34" height="30" fill="#f5bf4f"/>` +
    `<rect x="${x + 92}" y="222" width="34" height="30" fill="#f5bf4f"/>` +
    `<text x="28" y="400" font-family="sans-serif" font-size="30" font-weight="700" fill="white" opacity="0.9">${label}</text>` +
    `</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

const PASS_COLORS = ["#5865f2", "#23a55a", "#f0b232", "#eb459e", "#0e7490", "#b45309", "#7c3aed", "#be123c"];

interface FixturePage {
  description: string;
  creator: { id: number; name: string; kind: string; verified: boolean };
  playing: number;
  visits: number;
  favorites: number;
  maxPlayers: number;
  genre: string;
  created: string;
  updated: string;
  upVotes: number | null;
  downVotes: number | null;
  shots: [string, string][];
  links: { kind: string; title: string; url: string; iconUrl?: string | null }[];
  passes: { name: string; price: number | null }[];
}

const PAGES: Record<number, FixturePage> = {
  606849621: {
    description:
      "New this week: the fall update with new vehicles and faster heists.\n\n" +
      "Team up with friends or go solo. Pick a side: plan the robbery with the criminals, or keep the city safe with the police. " +
      "Unlock faster cars, better gear and new places to rob as you play.\n\n" +
      "Tips:\n- Join the group for a free bonus in the shop.\n- Servers fill up fast on weekends: pick one with room for your whole squad.\n- Report rule breakers with the in-game menu.\n\n" +
      "Thanks for playing and for all the feedback on the last update!",
    creator: { id: 4_400_001, name: "Badimo", kind: "Group", verified: true },
    playing: 5183,
    visits: 8_090_284_028,
    favorites: 18_696_007,
    maxPlayers: 30,
    genre: "Action",
    created: "2017-01-06T16:39:11.173Z",
    updated: "2026-11-05T17:24:50.635Z",
    upVotes: 5_811_127,
    downVotes: 812_395,
    shots: [
      ["#3b82c4", "#3f6212"],
      ["#1e3a5f", "#334155"],
      ["#f59e0b", "#7c2d12"],
      ["#0f766e", "#14532d"],
    ],
    links: [
      { kind: "Discord", title: "Official Discord", url: "https://discord.gg/harness" },
      { kind: "YouTube", title: "Trailers and updates", url: "https://www.youtube.com/@harness" },
      { kind: "Twitter", title: "News", url: "https://x.com/harness" },
    ],
    passes: [
      { name: "Crime Boss", price: 400 },
      { name: "VIP Trading", price: 350 },
      { name: "SWAT", price: 250 },
      { name: "Duffel Bag", price: 150 },
      { name: "Car Stereo", price: 75 },
      { name: "Premium Garage With A Very Long Name", price: 1200 },
      { name: "Pro Garage", price: 500 },
      { name: "Legacy Pass", price: null },
      { name: "Extra Storage", price: 99 },
      { name: "Night Vision", price: 120 },
    ],
  },
  6516141723: {
    description: "Sail, fight and find the fruits.",
    creator: { id: 4_400_002, name: "gamer robot inc", kind: "Group", verified: false },
    playing: 412_906,
    visits: 46_201_772_118,
    favorites: 7_340_221,
    maxPlayers: 12,
    genre: "Adventure",
    created: "2019-01-16T10:00:00.000Z",
    updated: "2026-11-12T09:00:00.000Z",
    upVotes: 9_100_000,
    downVotes: 1_250_000,
    shots: [["#0369a1", "#ca8a04"]],
    links: [],
    passes: [],
  },
};

/** A resposta de `get_game_page` para o place, ou `null` (o backend daria erro). */
/** Ícone de grupo do dublê: um quadrado colorido com a inicial (sem rede). */
function groupIconDataUri(name: string): string {
  const letter = (name.trim()[0] ?? "G").toUpperCase();
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="150" height="150"><rect width="150" height="150" fill="#3b6fd4"/><text x="75" y="100" font-size="80" text-anchor="middle" fill="#fff" font-family="sans-serif">${letter}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export function harnessGamePage(placeId: number): unknown | null {
  const game = GAME_FIXTURES[placeId];
  const fixture = PAGES[placeId];
  if (!game) return null;
  const page = fixture ?? {
    description: "",
    creator: { id: 4_400_003, name: "SomeStudio", kind: "User", verified: false },
    playing: 0,
    visits: 0,
    favorites: 0,
    maxPlayers: 0,
    genre: "",
    created: "",
    updated: "",
    upVotes: null,
    downVotes: null,
    shots: [],
    links: [],
    passes: [],
  };
  const creatorUrl =
    page.creator.kind === "Group"
      ? `https://www.roblox.com/communities/${page.creator.id}`
      : `https://www.roblox.com/users/${page.creator.id}/profile`;
  const groupLink = page.creator.kind === "Group" ? [{ kind: "Group", title: page.creator.name, url: creatorUrl, iconUrl: groupIconDataUri(page.creator.name) }] : [];
  return {
    placeId,
    universeId: game.universeId,
    rootPlaceId: placeId,
    name: game.name,
    description: page.description,
    creator: { ...page.creator, url: creatorUrl },
    playing: page.playing,
    visits: page.visits,
    favorites: page.favorites,
    maxPlayers: page.maxPlayers,
    genre: page.genre,
    created: page.created,
    updated: page.updated,
    upVotes: page.upVotes,
    downVotes: page.downVotes,
    iconUrl: iconForGame(placeId, game.name),
    media: page.shots.map(([sky, ground], i) => fixtureShot(placeId + i, sky, ground, `${game.name} ${i + 1}`)),
    links: [...groupLink, ...page.links],
    passes: page.passes.map((pass, i) => ({
      id: 7_000 + i,
      name: pass.name,
      price: pass.price,
      iconUrl: fixtureIcon((pass.name[0] || "?").toUpperCase(), PASS_COLORS[i % PASS_COLORS.length]),
      url: `https://www.roblox.com/game-pass/${7_000 + i}`,
    })),
    url: `https://www.roblox.com/games/${placeId}`,
    missing: fixture ? [] : ["votes", "media", "passes", "links"],
  };
}
