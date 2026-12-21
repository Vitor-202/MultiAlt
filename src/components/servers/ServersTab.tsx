import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { Check, Copy, Globe, Loader2, MapPin, Play, RefreshCw, Search, Server, Wifi, X } from "lucide-react";
import { Button } from "../ui/Button";
import { FloatingMenu, MenuButton } from "../menus/FloatingMenu";
import { MAX_SERVER_SCAN_PAGES, useStore } from "../../store";
import { accountLabel } from "../../utils/accountName";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { GameBadge } from "../ui/GameBadge";
import { useTr } from "../../i18n/text";
import { PrivateServersSection } from "./PrivateServersSection";
import { OccupancyBar } from "./ServerCard";
import type {
  AccountAccess,
  PrivateServer,
  ServerPreference,
  ServerRegion,
  ServerRegionProgress,
  ServerScanUpdate,
} from "../../types";
import { looksLikeJoinLink, parsePlaceIdInput } from "../server-list/types";
import { SessionCache } from "../../utils/sessionCache";

/**
 * Aba "Servers" da Choose Game.
 *
 * Mostra os servidores públicos do place e deixa o usuário **escolher em qual
 * entrar** — todas as contas selecionadas vão para o servidor clicado.
 *
 * Regras de produto que não podem se perder:
 *
 * - O launch passa SEMPRE por `launchAll` (`launch_multiple`), nunca por um
 *   laço de `launch_roblox`: o piso de espaçamento de 8 s entre contas é do
 *   backend.
 * - A **ordem é pedida à API**, não refeita aqui: a resposta traz no máximo 100
 *   servidores e um jogo grande tem milhares, então reordenar a página local
 *   mostraria "o mais cheio entre os mais vazios".
 * - A região **não** vem da lista de servidores (a API não devolve isso). Cada
 *   região custa um `join-game-instance`, então ela é resolvida sob demanda, em
 *   lotes pequenos, e nunca automaticamente ao abrir a aba.
 * - Servidor sem vaga para o lote inteiro aparece, mas não é clicável: mandar
 *   8 contas para um servidor com 2 vagas espalharia 6 delas.
 *
 * Desenho: a informação que decide a escolha é a **ocupação** — quantas vagas
 * sobram e se o lote cabe. Por isso cada linha é uma barra de ocupação com as
 * vagas do lote desenhadas nela, e não uma célula de texto "3/13".
 */

/** Quantos servidores têm a região (e a permissão) verificada por clique em "Check servers". */
const REGION_BATCH = 10;

/**
 * Quantas outras contas perguntam "posso entrar?" por clique (21/12/2026:
 * pedir o mínimo à Roblox; cada uma é um join com o cookie dela). As que
 * faltam ficam num botão explícito. O backend corta no mesmo número.
 */
export const ACCESS_BATCH = 5;

/** O resumo da varredura que a tela mostra acima da lista. */
interface ScanSummary {
  scanned: number;
  fitting: number;
  done: boolean;
  stoppedAtLimit: boolean;
}

/**
 * A última varredura **terminada** de cada combinação place + ordem + lote +
 * profundidade, com as regiões e o acesso já verificados.
 *
 * Sair da aba Servers desmontava tudo: a volta recomeçava com a lista vazia e
 * perdia as regiões, que custaram uma chamada de join cada. Agora a volta
 * mostra isto na hora e **não** varre de novo (21/12/2026: pedir o mínimo à
 * Roblox); o Refresh varre por trás (`loadServers({ background })`) e a lista
 * guardada fica até a nova terminar.
 * Varredura pela metade não entra: a tela mostraria "Still looking..." sem
 * ninguém procurando.
 */
interface ServersSnapshot {
  rows: ServerRow[];
  scan: ScanSummary;
  regions: Map<string, ServerRegion>;
  access: Map<number, AccountAccess>;
}

const serversCache = new SessionCache<ServersSnapshot>();

/** Tudo que muda o resultado da varredura — o filtro de região não, ele é local. */
export function serversCacheKey(
  placeId: number,
  preference: ServerPreference,
  accounts: number,
  pages: number
): string {
  return `${placeId}|${preference}|${Math.max(accounts, 1)}|${pages}`;
}

export type LaunchAllFn = (
  userIds: number[],
  placeId: number,
  jobId?: string,
  onStarted?: () => void,
  /**
   * Servidor privado: `joinVip` + o código (aqui, o `accessCode`). Servidor de
   * amigo na página do jogo: `followUserId` (entrar seguindo, ver
   * `JoinByFollowingToggle`).
   */
  extras?: { joinVip?: boolean; linkCode?: string; followUserId?: number }
) => Promise<{ ok: boolean; error?: string }>;

/** Um servidor como a API devolve (`games/v1/games/{place}/servers/Public`). */
export interface ServerRow {
  id: string;
  playing: number;
  maxPlayers: number;
  fps?: number;
  ping?: number | null;
  /**
   * Um token por jogador (a API não dá quem é). Os cards da página do jogo
   * trocam o token pelo rosto (`get_server_player_faces`), como o roblox.com.
   */
  playerTokens?: string[];
}

/** O servidor cabe o lote inteiro? É a mesma regra do backend. */
export function hasRoomFor(row: ServerRow, accounts: number): boolean {
  if (row.maxPlayers <= 0) return false;
  return row.playing + Math.max(accounts, 1) <= row.maxPlayers;
}

/**
 * Filtra por país. Servidor sem região resolvida **fica na lista** enquanto o
 * filtro está ligado, marcado como desconhecido — escondê-lo daria a impressão
 * falsa de que não existe servidor naquele país.
 */
export function matchesRegion(
  row: ServerRow,
  regions: Map<string, ServerRegion>,
  countryCode: string
): boolean {
  const wanted = countryCode.trim().toUpperCase();
  if (!wanted) return true;
  const resolved = regions.get(row.id);
  if (!resolved || !resolved.region) return true;
  return resolved.region.countryCode.toUpperCase() === wanted;
}

/** Vagas que sobram no servidor. */
function freeSeats(row: ServerRow): number {
  return Math.max(row.maxPlayers - row.playing, 0);
}

/** Folga ideal depois que o lote entra. Espelha `FREE_SEAT_BUFFER` no backend. */
const IDEAL_SPARE_SEATS = 1;

/**
 * Nota de encaixe de um servidor para um lote — **menor é melhor**.
 *
 * A folga ideal depois das contas entrarem é **uma vaga**: o lote joga com
 * gente, e ainda sobra lugar para quem cair e voltar. A nota piora conforme se
 * afasta disso para qualquer lado — encher o servidor é ruim, e um servidor
 * quase vazio também. Empate vai para o mais cheio.
 *
 * Quem não cabe vem depois de todo mundo que cabe, ordenado por **quantas
 * contas leva**.
 */
export function fitScore(row: ServerRow, accounts: number): [number, number, number] {
  if (row.maxPlayers <= 0) return [2, 0, 0];
  const slack = freeSeats(row) - Math.max(accounts, 1);
  if (slack >= 0) return [0, Math.abs(slack - IDEAL_SPARE_SEATS), slack];
  return [1, -freeSeats(row), -row.playing];
}

/**
 * Ordena a lista pelo encaixe com o lote **desta tela**.
 *
 * O backend já manda ordenado, mas quem sabe com certeza quantas contas estão
 * selecionadas agora é a UI — é ela que escreve os rótulos ("3 free · needs
 * 6"), e as duas coisas têm que concordar. Ordenar aqui também impede que uma
 * página da varredura chegando fora de ordem deixe servidores piores no topo.
 */
/**
 * Tira servidores repetidos, mantendo o primeiro.
 *
 * A lista do Roblox se mexe entre uma página e outra, então o mesmo Job ID
 * volta em páginas diferentes (em dados reais do jogo do relato: 50 repetidos
 * em 400). Cada repetido virava uma **chave de lista duplicada** no React, que
 * então parava de reordenar a tabela — a lista "tentava" subir os servidores
 * bons e travava no meio do caminho.
 */
export function dedupeRows(rows: ServerRow[]): ServerRow[] {
  const seen = new Set<string>();
  return rows.filter((row) => {
    if (!row.id || seen.has(row.id)) return false;
    seen.add(row.id);
    return true;
  });
}

export function rankRows(rows: ServerRow[], accounts: number): ServerRow[] {
  return dedupeRows(rows).sort((a, b) => {
    const scoreA = fitScore(a, accounts);
    const scoreB = fitScore(b, accounts);
    for (let i = 0; i < scoreA.length; i++) {
      if (scoreA[i] !== scoreB[i]) return scoreA[i] - scoreB[i];
    }
    return 0;
  });
}

const PREFERENCES: { id: ServerPreference; label: string }[] = [
  { id: "bestfit", label: "Best fit" },
  { id: "fullest", label: "Fullest" },
  { id: "emptiest", label: "Emptiest" },
  // Sem ping na resposta do Roblox, os dois viram Best fit (o backend decide).
  { id: "lowestping", label: "Lowest ping" },
  { id: "pingemptiest", label: "Best ping + emptiest" },
  { id: "random", label: "Random" },
  { id: "none", label: "Let Roblox choose" },
];

/** Menuzinho de contexto do Job ID — uma ação só: copiar. */
function JobIdContextMenu({
  x,
  y,
  onCopy,
  onClose,
}: {
  x: number;
  y: number;
  onCopy: () => void;
  onClose: () => void;
}) {
  const t = useTr();
  return (
    <FloatingMenu x={x} y={y} onClose={onClose}>
      <MenuButton
        icon={<Copy size={15} strokeWidth={1.8} />}
        label={t("Copy the Job ID")}
        onSelect={() => {
          onCopy();
          onClose();
        }}
      />
    </FloatingMenu>
  );
}

/**
 * Célula do Job ID: coluna fixa (não some no meio da região vazia que
 * sobrava com `flex-1`) e copiável — clique copia direto, botão direito abre
 * o menu com a mesma ação. Antes era um `<code>` sem `onClick`, `title` nem
 * menu de contexto: o único jeito de levar o Job ID para outro lugar era
 * selecionar o texto na mão.
 */
function JobIdCell({ jobId, onCopy }: { jobId: string; onCopy: (jobId: string) => void }) {
  const t = useTr();
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

  return (
    <>
      <button
        type="button"
        onClick={() => onCopy(jobId)}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu({ x: e.clientX, y: e.clientY });
        }}
        title={t("{{jobId}} — click to copy", { jobId })}
        aria-label={t("Copy the Job ID")}
        // 264px é o Job ID inteiro medido na tela (259px na fonte mono de
        // 12px) com folga: a 250px de antes ele passou a ser cortado quando a
        // fonte do app subiu de 11 para 12, e um Job ID pela metade não serve
        // para nada. A barra de ocupação ao lado é flexível e cede o espaço.
        className="srv-jobid w-[264px] shrink-0 truncate"
      >
        {jobId}
      </button>
      {menu && (
        <JobIdContextMenu
          x={menu.x}
          y={menu.y}
          onCopy={() => onCopy(jobId)}
          onClose={() => setMenu(null)}
        />
      )}
    </>
  );
}

export interface ServersTabProps {
  /** Contas selecionadas — todas entram no servidor clicado. */
  userIds: number[];
  placeId: string;
  setPlaceId: (placeId: string) => void;
  launchAll: LaunchAllFn;
  onLaunchStarted?: () => void;
  /**
   * Outro arranjo das mesmas peças (a página do jogo da PRO, `GamePage.tsx`).
   * Sem ele, a aba de sempre. A lógica dos servidores fica toda aqui: quem
   * arranja só decide onde cada peça vai.
   */
  layout?: (parts: ServersTabParts) => ReactNode;
  /**
   * Quantos servidores aparecem antes do "Show more servers". Sem ele, todos
   * (a aba de sempre rola a lista por dentro). A página do jogo rola inteira:
   * sem teto, 400 servidores empurrariam o resto da página para longe.
   */
  pageSize?: number;
  /** Servidores privados em linhas (a aba de sempre) ou em cards (a página do jogo). */
  privateView?: "rows" | "cards";
}

/**
 * Os servidores públicos como dados, para quem os desenha de outro jeito (a
 * grade de cards da página do jogo). A ordem, o filtro e o corte do "Show
 * more" já vêm aplicados — quem desenha não refaz nada disso.
 */
export interface ServersTabCards {
  /** Os servidores à vista. */
  shown: ServerRow[];
  /** Tudo que a varredura trouxe (para achar o servidor de um amigo). */
  all: ServerRow[];
  /** Quantos ainda ficam atrás do "Show more servers". */
  remaining: number;
  showMore: () => void;
  /** Quantas contas entram (o lote). */
  batchSize: number;
  regions: Map<string, ServerRegion>;
  /** Job ID do servidor em que o lote está entrando, ou `null`. */
  joining: string | null;
  join: (row: ServerRow) => void;
  copyJobId: (jobId: string) => void;
  /** Nome da conta que respondeu pela região (o "No permission" é dela). */
  probeAccount: string | null;
  /** Erro, vazio e carregando — os mesmos da lista. */
  status: ReactNode;
}

/** As peças da aba, prontas, para um `layout` arranjar. */
export interface ServersTabParts {
  /** O campo "Place ID" (aceita colar o link do jogo). */
  placeField: ReactNode;
  /** Ordem, região e páginas a varrer. */
  filters: ReactNode;
  /** "Check servers", o "Updating..." e o Refresh. */
  actions: ReactNode;
  /** O resumo da varredura, ou `null` antes dela. */
  summary: ReactNode;
  /** Quem pode entrar neste place, ou `null`. */
  access: ReactNode;
  privateServers: ReactNode;
  /** A lista com os estados de vazio, carregando e erro. */
  list: ReactNode;
  /** A lista como dados (ver `ServersTabCards`). */
  cards: ServersTabCards;
  hasPlace: boolean;
}

export function ServersTab({
  userIds,
  placeId,
  setPlaceId,
  launchAll,
  onLaunchStarted,
  layout,
  pageSize,
  privateView = "rows",
}: ServersTabProps) {
  const t = useTr();
  const store = useStore();

  const accountForApi = userIds[0] ?? null;
  /** Que jogo é o place digitado — um número de 10 dígitos não diz nada. */
  const game = useGameIdentity(placeId, accountForApi);
  const preference = store.serverPreference;
  const regionFilter = store.serverRegionFilter;
  const scanPages = store.serverScanPages;
  const placeIdRef = useRef(placeId);
  placeIdRef.current = placeId;

  // A aba nasce com a última varredura terminada desta combinação, se houver.
  const [mountCache] = useState(() =>
    serversCache.get(
      serversCacheKey(parseInt(placeId, 10) || 0, preference, userIds.length, scanPages)
    )
  );
  const [rows, setRows] = useState<ServerRow[] | null>(mountCache?.rows ?? null);
  const [loading, setLoading] = useState(false);
  const [scan, setScan] = useState<ScanSummary | null>(mountCache?.scan ?? null);
  const [error, setError] = useState<null | string>(null);
  const [regions, setRegions] = useState<Map<string, ServerRegion>>(
    () => new Map(mountCache?.regions ?? [])
  );
  /**
   * Quem pode entrar neste place, conta por conta. A verificação das regiões
   * responde pela primeira conta; as outras perguntam uma vez, num servidor do
   * place — a permissão (o erro 524) é do place, não do servidor.
   */
  const [access, setAccess] = useState<Map<number, AccountAccess>>(
    () => new Map(mountCache?.access ?? [])
  );
  const [regionBusy, setRegionBusy] = useState(false);
  const [regionProgress, setRegionProgress] = useState<ServerRegionProgress | null>(null);
  const [joining, setJoining] = useState<string | null>(null);
  /** Teto da lista na página do jogo (`pageSize`); volta ao começo a cada place. */
  const [shownLimit, setShownLimit] = useState<number | null>(pageSize ?? null);
  useEffect(() => {
    setShownLimit(pageSize ?? null);
  }, [placeId, pageSize]);
  /**
   * Varredura por trás de uma lista guardada: a lista da tela fica até a nova
   * **terminar**. Já nasce ligada quando há cache — o efeito de montagem
   * dispara a varredura logo em seguida.
   */
  const [refreshing, setRefreshing] = useState(false);
  const backgroundRef = useRef(false);
  /** A lista na tela veio da última varredura guardada (o Refresh a mantém). */
  const restoredRef = useRef(mountCache !== undefined);
  /** O servidor que respondeu pela primeira conta: onde as outras perguntam. */
  const accessProbeRef = useRef<{ place: number; jobId: string } | null>(null);
  const [accessBusy, setAccessBusy] = useState(false);
  /** De que combinação é a lista na tela — é sob esta chave que ela é guardada. */
  const [dataKey, setDataKey] = useState<string | null>(null);

  const scanIdRef = useRef<number | null>(null);

  useEffect(() => {
    let unlisten: UnlistenFn | undefined;
    let disposed = false;
    listen<ServerRegionProgress>("server-region-progress", (event) => {
      setRegionProgress(event.payload);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  /**
   * A varredura publica uma página por vez.
   *
   * O corte é pelo **maior** `scanId` já visto, e não pelo id que o
   * `start_server_scan` devolveu: duas varreduras seguidas resolvem o `invoke`
   * fora de ordem, e comparar com o id "atual" podia descartar justamente os
   * eventos da varredura nova, deixando na tela a primeira página da antiga.
   */
  useEffect(() => {
    let unlisten: UnlistenFn | undefined;
    let disposed = false;
    listen<ServerScanUpdate>("server-scan", (event) => {
      const update = event.payload;
      if (update.scanId < (scanIdRef.current ?? 0)) return;
      scanIdRef.current = update.scanId;
      if (backgroundRef.current) {
        // Varredura por trás da lista guardada: a parcial fica de fora, senão
        // a primeira página tomaria o lugar de uma varredura completa.
        if (!update.done && !update.error) return;
        backgroundRef.current = false;
        setRefreshing(false);
        if (update.error) {
          // Falhou: a lista anterior continua servindo, com o erro em cima.
          setError(update.error);
          setLoading(false);
          return;
        }
        // A região de um servidor não muda: quem continua na lista fica com a
        // dele (custou uma chamada de join). Quem saiu leva a sua junto.
        const stillListed = new Set((update.servers || []).map((server) => server.id));
        setRegions((prev) => {
          const next = new Map<string, ServerRegion>();
          for (const [jobId, entry] of prev) if (stillListed.has(jobId)) next.set(jobId, entry);
          return next;
        });
      }
      setRows(update.servers || []);
      setScan({
        scanned: update.scanned,
        fitting: update.fitting,
        done: update.done,
        stoppedAtLimit: update.stoppedAtLimit,
      });
      setError(update.error ?? null);
      if (update.done) setLoading(false);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
      void invoke("stop_server_scan").catch(() => {});
    };
  }, []);

  /**
   * Começa a varredura do place. A lista chega por evento, página a página, já
   * ordenada pelo backend — num jogo grande as primeiras páginas podem não ter
   * nenhum servidor que caiba o lote, e esperar o fim deixaria a tela vazia.
   */
  const loadServers = useCallback(async (options: { background?: boolean } = {}) => {
    const place = parseInt(placeIdRef.current, 10);
    if (!place || place <= 0) {
      setError(t("That Place ID is not valid"));
      return;
    }
    const background = options.background === true;
    restoredRef.current = false;
    setDataKey(serversCacheKey(place, preference, userIds.length, scanPages));
    setLoading(true);
    setError(null);
    backgroundRef.current = background;
    setRefreshing(background);
    if (!background) {
      setScan(null);
      setRows(null);
      // Os Job IDs mudam a cada varredura; regiões antigas não valem mais — e o
      // place pode ter mudado, então o acesso das contas também.
      setRegions(new Map());
      setAccess(new Map());
      accessProbeRef.current = null;
    }
    try {
      const started = await invoke<number>("start_server_scan", {
        placeId: place,
        userId: accountForApi,
        preference,
        accounts: Math.max(userIds.length, 1),
        maxPages: scanPages,
      });
      scanIdRef.current = Math.max(scanIdRef.current ?? 0, started);
    } catch (e) {
      setError(String(e));
      // Por trás de uma lista guardada, a lista fica; sem ela, a tela vazia
      // com o erro é o comportamento de sempre.
      if (!background) setRows([]);
      backgroundRef.current = false;
      setRefreshing(false);
      setLoading(false);
    }
  }, [accountForApi, preference, scanPages, t, userIds.length]);

  // Varre ao abrir com um place escolhido e sempre que a ordem, o lote ou a
  // profundidade da varredura mudam. Com uma varredura guardada daquela
  // combinação, ela aparece na hora e **não** varre de novo (21/12/2026:
  // pedir o mínimo à Roblox); só o Refresh varre.
  useEffect(() => {
    const place = parseInt(placeId, 10);
    if (!(place > 0)) return;
    const key = serversCacheKey(place, preference, userIds.length, scanPages);
    const cached = serversCache.get(key);
    if (cached) {
      setRows(cached.rows);
      setScan(cached.scan);
      setRegions(new Map(cached.regions));
      setAccess(new Map(cached.access));
      setDataKey(key);
      setError(null);
      restoredRef.current = true;
    } else {
      void loadServers();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [placeId, preference, userIds.length, scanPages]);

  // Guarda a lista da tela quando ela é uma varredura terminada (e de novo a
  // cada região/acesso verificado). `dataKey` é a combinação de onde a lista
  // veio — não a das props, que já pode ter mudado neste mesmo render.
  useEffect(() => {
    if (!dataKey || !rows || !scan?.done || refreshing || error) return;
    serversCache.set(dataKey, { rows, scan, regions, access });
  }, [dataKey, rows, scan, regions, access, refreshing, error]);

  const visible = useMemo(
    () =>
      rankRows(
        (rows || []).filter((row) => matchesRegion(row, regions, regionFilter)),
        Math.max(userIds.length, 1)
      ),
    [rows, regions, regionFilter, userIds.length]
  );

  /**
   * Resolve a região dos próximos servidores ainda sem região. Em lote pequeno
   * porque cada um custa uma chamada de join.
   */
  const loadRegions = useCallback(async () => {
    const place = parseInt(placeIdRef.current, 10);
    if (!place || !accountForApi) {
      store.addToast(t("Pick an account to see the regions"));
      return;
    }
    const pending = visible.filter((row) => !regions.has(row.id)).slice(0, REGION_BATCH);
    if (pending.length === 0) {
      store.addToast(t("All listed servers already have a region"));
      return;
    }

    setRegionBusy(true);
    setRegionProgress({ done: 0, total: pending.length });
    try {
      const resolved = await invoke<ServerRegion[]>("get_server_regions", {
        userId: accountForApi,
        placeId: place,
        jobIds: pending.map((row) => row.id),
      });
      setRegions((prev) => {
        const next = new Map(prev);
        for (const entry of resolved) next.set(entry.jobId, entry);
        return next;
      });
      await checkAccountsAccess(place, resolved);
    } catch (e) {
      store.addToast(t("Failed to load regions: {{error}}", { error: String(e) }));
    } finally {
      setRegionBusy(false);
      setRegionProgress(null);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accountForApi, access, regions, store, t, visible, userIds]);

  /**
   * Responde "sem permissão para quem?". O servidor que decidiu pela primeira
   * conta (entrou, ou recusou por permissão) é o que as outras consultam — uma
   * vez cada, e só as que ainda não têm resposta neste place.
   */
  async function checkAccountsAccess(place: number, resolved: ServerRegion[]) {
    if (!accountForApi) return;
    const probe = resolved.find((entry) => entry.denied || entry.label);
    if (!probe) return;
    const first: AccountAccess = {
      userId: accountForApi,
      denied: probe.denied === true,
      error: probe.denied ? probe.error : null,
    };
    accessProbeRef.current = { place, jobId: probe.jobId };
    setAccess((prev) => new Map(prev).set(first.userId, first));
    await checkMoreAccess(place, probe.jobId);
  }

  /**
   * Pergunta as próximas [`ACCESS_BATCH`] contas ainda sem resposta, no
   * servidor que respondeu pela primeira. O resto espera outro clique: nada
   * pergunta sozinho por todas as contas.
   */
  async function checkMoreAccess(place: number, jobId: string) {
    const pending = userIds.filter((id) => id !== accountForApi && !access.has(id)).slice(0, ACCESS_BATCH);
    if (pending.length === 0) return;
    setAccessBusy(true);
    let answers: AccountAccess[] = [];
    try {
      const result = await invoke<AccountAccess[] | null>("check_place_access", {
        userIds: pending,
        placeId: place,
        jobId,
      });
      answers = Array.isArray(result) ? result : [];
    } catch {
      // Sem resposta das outras: a da primeira conta continua valendo.
    } finally {
      setAccessBusy(false);
    }
    setAccess((prev) => {
      const next = new Map(prev);
      for (const answer of answers) next.set(answer.userId, answer);
      return next;
    });
  }

  /** Nome da conta como a tela mostra — com a máscara de "Nomes visíveis". */
  const accountName = (userId: number): string => {
    const account = store.accounts.find((a) => a.UserID === userId);
    return accountLabel(account, store, userId);
  };
  const accessAnswers = userIds
    .map((id) => access.get(id))
    .filter((entry): entry is AccountAccess => entry !== undefined);
  const noAccountCanJoin =
    accessAnswers.length === userIds.length && accessAnswers.every((entry) => entry.denied);
  /** Contas que ainda não perguntaram, para o botão "Check N more". */
  const accessUnchecked = accessAnswers.length > 0 ? userIds.filter((id) => !access.has(id)).length : 0;

  /**
   * O que entra no campo "Place ID".
   *
   * Digitar dígitos continua igual. Colar a URL do jogo preenche o place da
   * URL — antes o campo só apagava os não-dígitos e **juntava** o resto, então
   * `.../games/606849621/Jailbreak?privateServerLinkCode=98765` virava o place
   * inventado `60684962198765`. O que não tem place (link de convite,
   * `share?code=`) é recusado com o motivo, em vez de virar número.
   */
  function handlePlaceIdInput(raw: string) {
    const text = raw.trim();
    if (/^\d*$/.test(text)) {
      setPlaceId(text);
      setError(null);
      return;
    }
    const parsed = parsePlaceIdInput(text);
    if (parsed !== null) {
      setPlaceId(String(parsed));
      setError(null);
      return;
    }
    setError(
      looksLikeJoinLink(text)
        ? t("That link has no Place ID. Use the Follow tab to join invite and private server links.")
        : t("Could not find a Place ID in that text. Paste a game link or type the ID.")
    );
  }

  async function handleJoin(row: ServerRow) {
    const place = parseInt(placeIdRef.current, 10);
    if (!place) return;
    setJoining(row.id);
    try {
      await launchAll(userIds, place, row.id, onLaunchStarted);
    } finally {
      setJoining(null);
    }
  }

  /**
   * Servidor privado da seção de cima: entra pelo caminho VIP de sempre
   * (`joinVip` + `accessCode`, que vira `vip:<código>` no launch), com as
   * contas que veem aquele servidor.
   */
  async function handleJoinPrivate(server: PrivateServer, holders: number[]) {
    const place = parseInt(placeIdRef.current, 10);
    const code = (server.accessCode || "").trim();
    if (!place || !code || holders.length === 0) return;
    await launchAll(holders, place, "", onLaunchStarted, { joinVip: true, linkCode: code });
  }

  async function handleCopyJobId(jobId: string) {
    try {
      await navigator.clipboard.writeText(jobId);
      store.addToast(t("Job ID copied"));
    } catch {
      store.addToast(t("Copying failed"));
    }
  }

  /** Países já resolvidos, para o filtro oferecer só o que existe na lista. */
  const regionOptions = useMemo(() => {
    const codes = new Set<string>();
    for (const entry of regions.values()) {
      const code = entry.region?.countryCode;
      if (code) codes.add(code.toUpperCase());
    }
    if (regionFilter) codes.add(regionFilter);
    codes.add("BR");
    return [...codes].sort();
  }, [regions, regionFilter]);

  const batchSize = Math.max(userIds.length, 1);
  const hasPlace = parseInt(placeId, 10) > 0;
  const shownRows = shownLimit === null ? visible : visible.slice(0, shownLimit);
  const pendingRegions = visible.filter((row) => !regions.has(row.id)).length;
  /**
   * Quantos dos servidores **na tela** cabem o lote. Quando o backend diz que
   * existem mas nenhum deles chegou (lista cortada), a tela avisa em vez de
   * deixar o usuário achar que o topo serve.
   */
  const shownFitting = visible.filter((row) => hasRoomFor(row, batchSize)).length;

  const placeField = (
        <label className="srv-field">
          <span className="srv-label">{t("Place ID")}</span>
          <span className="srv-input-icon">
            <Search size={14} strokeWidth={1.8} aria-hidden="true" />
            <input
              value={placeId}
              onChange={(e) => handlePlaceIdInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void loadServers();
              }}
              placeholder={t("ID or game link")}
              aria-label={t("Place ID")}
              className="ui-field ui-field-sm gl-mono srv-place"
            />
          </span>
        </label>
  );

  const filters = (
    <>
        <label className="srv-field">
          <span className="srv-label">{t("Sort by")}</span>
          <select
            value={preference}
            onChange={(e) => store.setServerPreference(e.target.value as ServerPreference)}
            aria-label={t("Server preference")}
            className="ui-field ui-field-sm srv-select"
          >
            {PREFERENCES.map((option) => (
              <option key={option.id} value={option.id}>
                {t(option.label)}
              </option>
            ))}
          </select>
        </label>

        <label className="srv-field">
          <span className="srv-label">{t("Region")}</span>
          <select
            value={regionFilter}
            onChange={(e) => store.setServerRegionFilter(e.target.value)}
            aria-label={t("Region")}
            className="ui-field ui-field-sm srv-select"
          >
            <option value="">{t("Any region")}</option>
            {regionOptions.map((code) => (
              <option key={code} value={code}>
                {code}
              </option>
            ))}
          </select>
        </label>

        <label className="srv-field">
          <span className="srv-label">{t("Pages to scan")}</span>
          <input
            type="number"
            min={1}
            max={MAX_SERVER_SCAN_PAGES}
            value={scanPages}
            onChange={(e) => store.setServerScanPages(Number(e.target.value))}
            aria-label={t("Pages to scan")}
            title={t("Each page is 100 servers. Raise it to keep looking in a big game.")}
            className="ui-field ui-field-sm ui-field-number srv-pages"
          />
        </label>

    </>
  );

  const actions = (
    <>
        {/* A consulta da região é um pedido de join àquele servidor, e a
            resposta já diz se a conta pode entrar — por isso o botão verifica
            as duas coisas. */}
        <Button
          size="sm"
          variant="secondary"
          onClick={() => void loadRegions()}
          disabled={regionBusy || !rows?.length}
          title={t("Loads each server's region and which of your accounts can join this place — one check per server, plus one per account.")}
        >
          {regionBusy ? (
            <Loader2 size={13} className="animate-spin" aria-hidden="true" />
          ) : (
            <Globe size={13} strokeWidth={1.8} aria-hidden="true" />
          )}
          {regionBusy && regionProgress
            ? t("Checking servers ({{done}}/{{total}})", {
                done: regionProgress.done,
                total: regionProgress.total,
              })
            : t("Check servers")}
        </Button>

        <div className="srv-controls-end">
          {refreshing && (
            // A lista na tela é a última varredura guardada; a nova roda por
            // trás e a substitui quando terminar.
            <span data-testid="servers-updating" className="gl-updating">
              <Loader2 size={13} className="animate-spin" aria-hidden="true" />
              {t("Updating...")}
            </span>
          )}
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void loadServers({ background: restoredRef.current })}
            disabled={loading}
          >
            {loading ? (
              <Loader2 size={13} className="animate-spin" aria-hidden="true" />
            ) : (
              <RefreshCw size={13} strokeWidth={1.8} aria-hidden="true" />
            )}
            {t("Refresh")}
          </Button>
        </div>
    </>
  );

  const summary = scan ? (
        <p className="srv-summary">
          {!scan.done && <Loader2 size={13} className="animate-spin" aria-hidden="true" />}
          <span>
            {scan.fitting > 0
              ? t("{{fitting}} of {{scanned}} servers fit your {{accounts}} account(s).", {
                  fitting: scan.fitting,
                  scanned: scan.scanned,
                  accounts: batchSize,
                })
              : t("None of the {{scanned}} servers fit all {{accounts}} accounts — the best partial fits are on top.", {
                  scanned: scan.scanned,
                  accounts: batchSize,
                })}{" "}
            {!scan.done && t("Still looking...")}
            {scan.fitting > 0 && shownFitting === 0 && (
              <span className="srv-warn">
                {t("The ones that fit are not in this page yet — refresh to fetch them.")}{" "}
              </span>
            )}
            {scan.done && !scan.stoppedAtLimit && pendingRegions > 0 &&
              t("{{pending}} still without a region — loading it costs one join request each.", {
                pending: pendingRegions,
              })}
            {scan.done && scan.stoppedAtLimit && (
              <>
                {t("Stopped after {{pages}} pages — this game has more servers.", { pages: scanPages })}{" "}
                <button
                  type="button"
                  onClick={() => store.setServerScanPages(Math.min(scanPages * 2, MAX_SERVER_SCAN_PAGES))}
                  className="srv-link"
                >
                  {t("Scan {{pages}} pages", {
                    pages: Math.min(scanPages * 2, MAX_SERVER_SCAN_PAGES),
                  })}
                </button>
              </>
            )}
          </span>
        </p>
  ) : null;

  const accessRow = accessAnswers.length > 0 ? (
        <div className="srv-access">
          <span className="srv-access-label">{t("Access in this place:")}</span>
          {accessAnswers.map((entry) => {
            const name = accountName(entry.userId);
            const canJoin = !entry.denied && !entry.error;
            const label = canJoin
              ? t("{{name}}: can join", { name })
              : entry.denied
                ? t("{{name}}: no permission", { name })
                : t("{{name}}: could not check", { name });
            return (
              <span
                key={entry.userId}
                aria-label={label}
                title={entry.error ?? label}
                className="srv-chip"
                data-tone={canJoin ? "ok" : entry.denied ? "danger" : undefined}
              >
                {canJoin ? <Check size={12} strokeWidth={2.2} /> : <X size={12} strokeWidth={2.2} />}
                {name}
              </span>
            );
          })}
          {accessUnchecked > 0 && accessProbeRef.current && (
            <button
              type="button"
              className="srv-link"
              disabled={accessBusy}
              title={t("One join check per account, at most 5 per click.")}
              onClick={() => {
                const probe = accessProbeRef.current;
                if (probe) void checkMoreAccess(probe.place, probe.jobId);
              }}
            >
              {t("Check {{count}} more account(s)", { count: Math.min(accessUnchecked, ACCESS_BATCH) })}
            </button>
          )}
          {noAccountCanJoin && (
            <span className="srv-danger-text">
              {t("None of the selected accounts can join this place's servers directly.")}
            </span>
          )}
        </div>
  ) : null;

  const privateServers = (
      <PrivateServersSection
        userIds={userIds}
        placeId={parseInt(placeId, 10) || 0}
        onJoin={handleJoinPrivate}
        variant={privateView}
        accountName={(id) => (store.accounts.some((a) => a.UserID === id) ? accountName(id) : null)}
      />
  );

  const status = (
    <>
        {error && <p className="srv-error">{error}</p>}

        {/* Sem place, pede um. Com place e a lista ainda vazia, a varredura
            está começando: pedir um Place ID ali (o que a tela fazia até a
            primeira página chegar) mandava a pessoa digitar o que já digitou. */}
        {!error && rows === null && !hasPlace && (
          <div className="gl-empty gl-empty-fill">
            <Server size={26} strokeWidth={1.5} aria-hidden="true" />
            <p className="gl-empty-text">
              {t("Enter a Place ID to list its servers, or open a game from the Games tab.")}
            </p>
          </div>
        )}

        {!error && visible.length === 0 && hasPlace && (rows === null || loading) && (
          <div className="gl-empty gl-empty-fill">
            <Loader2 size={22} className="animate-spin" aria-hidden="true" />
            <p className="gl-empty-text">{t("Looking for servers...")}</p>
          </div>
        )}
        {!error && rows !== null && visible.length === 0 && !loading && (
          <div className="gl-empty gl-empty-fill">
            <Server size={26} strokeWidth={1.5} aria-hidden="true" />
            <p className="gl-empty-text">
              {regionFilter
                ? t("No server matched {{region}}. Load more regions or clear the filter.", {
                    region: regionFilter,
                  })
                : t("No public server was found for this place.")}
            </p>
          </div>
        )}

    </>
  );

  const list = (
      <div className="srv-list-wrap">
        {status}

        {visible.length > 0 && (
          <ul className="srv-list">
            {shownRows.map((row) => {
              const room = hasRoomFor(row, batchSize);
              const region = regions.get(row.id);
              const free = Math.max(row.maxPlayers - row.playing, 0);
              return (
                <li key={row.id} className="srv-row" data-fits={room}>
                  {/* Ocupação: o número que decide a escolha */}
                  <div className="srv-occ">
                    <div className="srv-occ-top">
                      <span className="srv-now">{row.playing}</span>
                      <span className="srv-max">/ {row.maxPlayers}</span>
                      <span className="srv-free" data-tight={!room || undefined}>
                        {room
                          ? t("{{free}} free", { free })
                          : t("{{free}} free · needs {{needed}}", { free, needed: batchSize })}
                      </span>
                    </div>
                    <OccupancyBar
                      playing={row.playing}
                      maxPlayers={row.maxPlayers}
                      incoming={batchSize}
                      fits={room}
                    />
                  </div>

                  {/* Região — flex-1: era a coluna de tamanho fixo (150px) que
                      truncava nomes de cidade enquanto o Job ID sobrava vazio
                      ao lado. Agora quem sobra é ela. */}
                  <div className="srv-region">
                    {region?.denied ? (
                      // Recusa do Roblox para a conta da consulta (erro 524): é
                      // o que o usuário só descobria tentando entrar.
                      <span
                        title={
                          accountForApi
                            ? `${accountName(accountForApi)}: ${region.error ?? ""}`
                            : region.error ?? undefined
                        }
                        className="srv-chip"
                        data-tone="danger"
                      >
                        {t("No permission")}
                      </span>
                    ) : region ? (
                      region.label ? (
                        <span className="srv-region-label">
                          <MapPin size={13} strokeWidth={1.8} aria-hidden="true" />
                          {region.label}
                        </span>
                      ) : (
                        <span className="srv-muted">{region.error}</span>
                      )
                    ) : (
                      <span className="srv-muted">—</span>
                    )}
                  </div>

                  {/* Job ID — coluna fixa e copiável (era `flex-1`, um
                      `<code>` sem onClick/title/menu, com ~290px de sobra
                      vazia num Job ID real de ~238px). */}
                  <JobIdCell jobId={row.id} onCopy={handleCopyJobId} />

                  {/* Ping */}
                  <div className="srv-ping">
                    <Wifi size={13} strokeWidth={1.8} aria-hidden="true" />
                    {row.ping ?? "—"}
                  </div>

                  <button
                    type="button"
                    onClick={() => void handleJoin(row)}
                    disabled={!room || joining !== null}
                    title={
                      room
                        ? undefined
                        : t("Not enough room for {{count}} accounts", { count: batchSize })
                    }
                    className="ui-btn ui-btn-sm gl-join srv-join"
                  >
                    {joining === row.id ? (
                      <Loader2 size={12} className="animate-spin" aria-hidden="true" />
                    ) : (
                      <Play size={11} fill="currentColor" strokeWidth={0} aria-hidden="true" />
                    )}
                    {joining === row.id ? t("Joining...") : t("Join")}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        {shownLimit !== null && visible.length > shownRows.length && (
          <button
            type="button"
            className="srv-more"
            onClick={() => setShownLimit((n) => (n ?? 0) + (pageSize ?? 0))}
          >
            {t("Show more servers ({{count}} left)", { count: visible.length - shownRows.length })}
          </button>
        )}
      </div>
  );

  if (layout) {
    const cards: ServersTabCards = {
      shown: shownRows,
      all: rows || [],
      remaining: shownLimit === null ? 0 : visible.length - shownRows.length,
      showMore: () => setShownLimit((n) => (n ?? 0) + (pageSize ?? 0)),
      batchSize,
      regions,
      joining,
      join: (row) => void handleJoin(row),
      copyJobId: (jobId) => void handleCopyJobId(jobId),
      probeAccount: accountForApi ? accountName(accountForApi) : null,
      status,
    };
    return (
      <>{layout({ placeField, filters, actions, summary, access: accessRow, privateServers, list, cards, hasPlace })}</>
    );
  }

  return (
    <div className="srv-tab">
      {/* ── Controles ── */}
      <div className="srv-controls">
        {placeField}
        {filters}
        {actions}
      </div>

      {/* ── Que jogo é este place, e o resumo do que está na tela ── */}
      {((game && (game.name || game.iconUrl)) || scan) && (
      <div className="srv-meta">
      {game && (game.name || game.iconUrl) && (
        <GameBadge name={game.name} iconUrl={game.iconUrl} placeId={game.placeId} iconSize={26} className="srv-game-badge" />
      )}
      {summary}
      </div>
      )}

      {/* ── Acesso de cada conta a este place ── */}
      {accessRow}

      {/* ── Servidores privados das contas, acima dos públicos ── */}
      {privateServers}

      {/* ── Lista ── */}
      {list}
    </div>
  );
}
