import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Gamepad2, Loader2, MapPin, Play, RefreshCw, Search, Square } from "lucide-react";
import { tr, useTr } from "../../i18n/text";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { Button } from "../ui/Button";
import { ServerContextMenu } from "./ServerContextMenu";
import {
  looksLikeJoinLink,
  parsePlaceIdInput,
  type PlaceDetails,
  type ServerData,
  type ServerRegion,
  type ServersResponse,
} from "./types";
import type { ServerRegion as RegionLookup } from "../../types";

export interface ServersTabProps {
  /** The place being browsed (digits, or empty). The dialog owns it. */
  placeId: string;
  setPlaceId: (id: string) => void;
  /** Join a row or the typed target: a Job ID, `VIP:<code>` or a private-server link. */
  onJoinServer: (jobId: string) => void;
  addToast: (msg: string) => void;
  /** The account whose cookie reads the API (regions, place details); `null` = none. */
  userId: number | null;
  /** Each new value (> 0) loads the list once, when the place is valid. */
  refreshOnOpenSignal: number;
  /** Text put in the Job ID field whenever `prefillNonce` changes. */
  prefillJobId?: string;
  prefillNonce?: number;
  /** Display name of an account (masked when names are hidden). */
  accountName?: (userId: number) => string | null;
}

/**
 * "Find player" walks the public server pages looking for one face. A big
 * game has thousands of pages; the walk stops here (and has a Stop button).
 */
export const FIND_PLAYER_MAX_PAGES = 50;
const SKELETON_ROWS = 6;
const REGION_ERROR_CHARS = 60;

/**
 * A última lista lida de cada place, nesta sessão do app. Voltar para a aba
 * mostra isto e não lê de novo (21/12/2026: pedir o mínimo à Roblox); só o
 * Refresh lê. Só um place por vez: é o que a tela mostra.
 */
interface ServerListSnapshot {
  placeId: number;
  servers: ServerData[];
  name: string | null;
}
let lastSnapshot: ServerListSnapshot | null = null;

/** Para os testes: esquece a última lista. */
export function clearServerListSnapshots(): void {
  lastSnapshot = null;
}

/** How full a server is, for the meter colour. */
function fillLevel(playing: number, max: number): "open" | "busy" | "full" {
  const ratio = max > 0 ? playing / max : 0;
  if (ratio > 0.9) return "full";
  if (ratio > 0.7) return "busy";
  return "open";
}

/** What "join" sends for a row: a reserved server goes through its access code. */
function joinTargetOf(server: ServerData): string {
  return server.accessCode ? `VIP:${server.accessCode}` : server.id;
}

/**
 * The Servers tab of the Server List dialog: the public servers of one place,
 * page by page, with a region lookup per row, a manual Job ID join and a
 * "find a player by their avatar" search.
 */
export function ServersTab({
  placeId,
  setPlaceId,
  onJoinServer,
  addToast,
  userId,
  refreshOnOpenSignal,
  prefillJobId,
  prefillNonce,
}: ServersTabProps) {
  const t = useTr();
  const identity = useGameIdentity(placeId, userId);
  const [servers, setServers] = useState<ServerData[]>([]);
  const [loading, setLoading] = useState(false);
  // The name from `get_place_details` belongs to one place: another place hides it.
  const [details, setDetails] = useState<{ placeId: number; name: string } | null>(null);
  const [regions, setRegions] = useState<Map<string, ServerRegion>>(new Map());
  const [jobText, setJobText] = useState(prefillJobId ?? "");
  const [teleport, setTeleport] = useState("");
  const [findText, setFindText] = useState("");
  const [findPage, setFindPage] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; server: ServerData } | null>(null);

  const stopLoad = useRef(false);
  const stopFind = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      stopLoad.current = true;
      stopFind.current = true;
    };
  }, []);

  useEffect(() => {
    if (prefillNonce === undefined) return;
    setJobText(prefillJobId || "");
    // Only a new nonce refills the field; the text alone is not a signal.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [prefillNonce]);

  const placeNumber = Number(placeId);
  const validPlace = Number.isSafeInteger(placeNumber) && placeNumber > 0 ? placeNumber : null;
  useEffect(() => {
    setDetails((current) => (current && current.placeId === validPlace ? current : null));
  }, [validPlace]);

  /** Shared rule of the Place ID and Teleport fields. Returns the accepted value or `null`. */
  function acceptPlaceText(text: string): string | null {
    if (/^\d*$/.test(text)) return text;
    const parsed = parsePlaceIdInput(text);
    if (parsed !== null) return String(parsed);
    addToast(
      looksLikeJoinLink(text)
        ? t("That link has no Place ID. Use the Follow tab to join invite and private server links.")
        : t("Could not find a Place ID in that text. Paste a game link or type the ID.")
    );
    return null;
  }

  async function fetchPage(pid: number, cursor: string | null): Promise<ServersResponse> {
    return invoke<ServersResponse>("get_servers", { placeId: pid, serverType: "Public", cursor, userId });
  }

  async function load() {
    if (loading) {
      stopLoad.current = true;
      return;
    }
    const pid = validPlace;
    if (pid === null) {
      addToast(t("That Place ID is not valid"));
      return;
    }
    stopLoad.current = false;
    setLoading(true);
    setServers([]);
    setRegions(new Map());
    let placeName: string | null = null;
    try {
      const found = await invoke<PlaceDetails[]>("get_place_details", { placeIds: [pid], userId });
      const name = Array.isArray(found) ? found[0]?.name : undefined;
      if (name) placeName = name;
      if (alive.current && name) setDetails({ placeId: pid, name });
    } catch {
      // The name is optional; the list still loads.
    }
    try {
      let cursor: string | null = null;
      const read: ServerData[] = [];
      do {
        const page: ServersResponse = await fetchPage(pid, cursor);
        if (!alive.current) return;
        const rows = Array.isArray(page?.data) ? page.data : [];
        read.push(...rows);
        setServers((prev) => [...prev, ...rows]);
        cursor = page?.nextPageCursor ?? null;
      } while (cursor && !stopLoad.current);
      lastSnapshot = { placeId: pid, servers: read, name: placeName };
    } catch (e) {
      if (alive.current) addToast(tr("Loading the servers failed: {{error}}", { error: String(e) }));
    } finally {
      if (alive.current) setLoading(false);
    }
  }

  // The dialog bumps the signal when it opens (and the tab remounts on every
  // switch). With a list already read for this place, it comes back as it was
  // and nothing is read again (21/12/2026: ask Roblox as little as possible);
  // only Refresh reads. The first visit of a place reads once.
  const loadedSignal = useRef(0);
  useEffect(() => {
    if (refreshOnOpenSignal <= 0 || refreshOnOpenSignal === loadedSignal.current) return;
    if (validPlace === null) return;
    loadedSignal.current = refreshOnOpenSignal;
    const snapshot = lastSnapshot;
    if (snapshot && snapshot.placeId === validPlace) {
      setServers(snapshot.servers);
      if (snapshot.name) setDetails({ placeId: validPlace, name: snapshot.name });
      return;
    }
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refreshOnOpenSignal, validPlace]);

  async function loadRegion(server: ServerData) {
    if (userId === null || validPlace === null) {
      addToast(t("Pick an account to see the regions"));
      return;
    }
    const teleportNumber = Number(teleport);
    const lookupPlace = Number.isSafeInteger(teleportNumber) && teleportNumber > 0 ? teleportNumber : validPlace;
    setRegions((prev) => new Map(prev).set(server.id, { region: t("Loading..."), loading: true }));
    let text: string;
    try {
      const result = await invoke<RegionLookup[]>("get_server_regions", {
        userId,
        placeId: lookupPlace,
        jobIds: [server.id],
      });
      const hit = (result ?? []).find((r) => r.jobId === server.id) ?? (result ?? [])[0];
      text = hit?.label || hit?.error || t("Unknown");
    } catch (e) {
      text = String(e).slice(0, REGION_ERROR_CHARS);
    }
    if (alive.current) setRegions((prev) => new Map(prev).set(server.id, { region: text, loading: false }));
  }

  async function copyJobId(server: ServerData) {
    try {
      await navigator.clipboard.writeText(server.id);
      addToast(t("Job ID copied"));
    } catch {
      addToast(t("Copying failed"));
    }
  }

  async function findPlayer() {
    const username = findText.trim();
    if (!username || findPage !== null) return;
    const pid = validPlace;
    if (pid === null) {
      addToast(t("Type a Place ID first"));
      return;
    }
    stopFind.current = false;
    setFindPage(1);
    try {
      const user = await invoke<{ id: number; name: string }>("lookup_user", { username });
      const shots = await invoke<{ target_id: number; image_url: string | null }[]>("get_avatar_headshots", {
        userIds: [user.id],
        size: "48x48",
      });
      const face = shots?.[0]?.image_url;
      if (!face) {
        addToast(t("Could not load this player's avatar"));
        return;
      }
      let cursor: string | null = null;
      let page = 0;
      do {
        if (stopFind.current || !alive.current) return;
        page += 1;
        setFindPage(page);
        const result: ServersResponse = await fetchPage(pid, cursor);
        for (const server of result?.data ?? []) {
          if (stopFind.current || !alive.current) return;
          if (!server.playerTokens?.length) continue;
          const requests = server.playerTokens.map((token, i) => ({
            requestId: `${i}:undefined:AvatarHeadShot:48x48:png:regular`,
            type: "AvatarHeadShot",
            targetId: 0,
            token,
            size: "48x48",
            format: "png",
          }));
          let thumbs: { target_id: number; image_url: string | null }[] = [];
          try {
            thumbs = await invoke<{ target_id: number; image_url: string | null }[]>("batch_thumbnails", { requests });
          } catch {
            continue;
          }
          if ((thumbs ?? []).some((thumb) => thumb.image_url === face)) {
            setServers([server]);
            addToast(tr("{{name}} is in this server!", { name: user.name }));
            return;
          }
        }
        cursor = result?.nextPageCursor ?? null;
      } while (cursor && page < FIND_PLAYER_MAX_PAGES);
      if (cursor) {
        addToast(
          tr("{{name}} was not found in the first {{pages}} pages of servers", {
            name: user.name,
            pages: FIND_PLAYER_MAX_PAGES,
          })
        );
      } else {
        addToast(tr("{{name}} is not in any server", { name: user.name }));
      }
    } catch (e) {
      addToast(tr("Looking for the player failed: {{error}}", { error: String(e) }));
    } finally {
      if (alive.current) setFindPage(null);
    }
  }

  const finding = findPage !== null;
  const shownName = (details && details.placeId === validPlace ? details.name : null) ?? identity?.name ?? null;
  const players = servers.reduce((sum, s) => sum + (s.playing || 0), 0);

  function onEnter(action: () => void) {
    return (e: KeyboardEvent<HTMLInputElement>) => {
      if (e.key === "Enter") {
        e.preventDefault();
        action();
      }
    };
  }

  return (
    <div className="sl-servers">
      {(shownName || identity?.iconUrl) && (
        <div className="sl-game">
          <span className="sl-game-art">
            {identity?.iconUrl ? (
              <img src={identity.iconUrl} alt="" />
            ) : (
              <Gamepad2 size={20} strokeWidth={1.6} aria-hidden="true" />
            )}
          </span>
          <span className="min-w-0">
            <span className="sl-game-name block">{shownName}</span>
            <span className="sl-game-meta block">
              {t("Place ID")} {placeId}
            </span>
          </span>
        </div>
      )}

      <div className="sl-controls">
        <label className="sl-field">
          <span className="sl-label">{t("Place ID")}</span>
          <input
            type="text"
            value={placeId}
            placeholder={t("Type the Place ID")}
            onChange={(e) => {
              const accepted = acceptPlaceText(e.target.value);
              if (accepted !== null) setPlaceId(accepted);
            }}
            onKeyDown={onEnter(() => void load())}
            className="ui-field sl-input-place"
            spellCheck={false}
          />
        </label>
        <Button
          variant={loading ? "danger" : "secondary"}
          size="sm"
          disabled={finding}
          onClick={() => void load()}
        >
          {loading ? <Square size={13} aria-hidden="true" /> : <RefreshCw size={13} aria-hidden="true" />}
          {loading ? t("Stop") : t("Refresh")}
        </Button>
        <span className="sl-controls-sep" aria-hidden="true" />
        <label className="sl-field sl-field-grow">
          <span className="sl-label">{t("Job ID")}</span>
          <input
            type="text"
            value={jobText}
            placeholder={t("Job ID or private server link (optional)")}
            onChange={(e) => setJobText(e.target.value)}
            onKeyDown={onEnter(() => onJoinServer(jobText.trim()))}
            className="ui-field"
            spellCheck={false}
          />
        </label>
        <Button variant="brand" size="sm" onClick={() => onJoinServer(jobText.trim())}>
          <Play size={12} fill="currentColor" strokeWidth={0} aria-hidden="true" />
          {t("Join")}
        </Button>
      </div>

      <div className="sl-table-wrap">
        <table className="sl-table">
          <thead>
            <tr>
              <th scope="col">{t("Players")}</th>
              <th scope="col" className="sl-num">
                {t("Ping")}
              </th>
              <th scope="col" className="sl-num">
                {t("FPS")}
              </th>
              <th scope="col">{t("Region")}</th>
              <th scope="col" className="sl-col-join">
                <span className="sr-only">{t("Join")}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {servers.length === 0 && !loading && (
              <tr>
                <td colSpan={5} className="sl-empty-cell">
                  <p className="sl-loading">{t("Type a Place ID, then press Refresh")}</p>
                </td>
              </tr>
            )}
            {servers.length === 0 &&
              loading &&
              Array.from({ length: SKELETON_ROWS }, (_, i) => (
                <tr key={`skeleton-${i}`} aria-hidden="true">
                  <td colSpan={5}>
                    <span className="gl-shimmer block h-4 w-full rounded" />
                  </td>
                </tr>
              ))}
            {servers.map((server) => {
              const region = regions.get(server.id);
              const max = server.maxPlayers || 0;
              const width = max > 0 ? Math.min(100, Math.round((server.playing / max) * 100)) : 0;
              return (
                <tr
                  key={server.id}
                  className="sl-row"
                  onDoubleClick={() => onJoinServer(joinTargetOf(server))}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setMenu({ x: e.clientX, y: e.clientY, server });
                  }}
                >
                  <td>
                    <span className="sl-players" data-fill={fillLevel(server.playing, max)}>
                      <span className="sl-players-count">
                        <span className="sl-players-now">{server.playing}</span>
                        <span className="sl-players-max">/{max}</span>
                      </span>
                      <span className="sl-meter" aria-hidden="true">
                        <span className="sl-meter-fill" style={{ width: `${width}%` }} />
                      </span>
                    </span>
                  </td>
                  <td className="sl-num">{server.ping != null ? `${server.ping}ms` : "—"}</td>
                  <td className="sl-num">{server.fps > 0 ? Math.round(server.fps) : "—"}</td>
                  <td className="sl-region">
                    {region ? (
                      <span className={region.loading ? "animate-pulse" : undefined}>{region.region}</span>
                    ) : (
                      <button
                        type="button"
                        className="sl-region-load ui-btn ui-btn-ghost ui-btn-sm ui-btn-icon"
                        aria-label={t("Load Region")}
                        title={t("Load Region")}
                        onClick={() => void loadRegion(server)}
                      >
                        <MapPin size={13} strokeWidth={1.8} aria-hidden="true" />
                      </button>
                    )}
                  </td>
                  <td className="sl-col-join">
                    <Button variant="secondary" size="sm" onClick={() => onJoinServer(joinTargetOf(server))}>
                      {t("Join")}
                    </Button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {loading && servers.length > 0 && (
          <div className="sl-loading" role="status">
            <Loader2 size={13} className="animate-spin" aria-hidden="true" />
            {t("Looking for servers... {{count}} so far", { count: servers.length })}
          </div>
        )}
      </div>

      <div className="sl-tools">
        <label className="sl-field">
          <span className="sl-label">{t("Teleport")}</span>
          <input
            type="text"
            value={teleport}
            placeholder={t("Place ID to teleport to")}
            onChange={(e) => {
              const accepted = acceptPlaceText(e.target.value);
              if (accepted !== null) setTeleport(accepted);
            }}
            className="ui-field sl-input-place"
            spellCheck={false}
          />
        </label>
        <div className="sl-find">
          <input
            type="text"
            value={findText}
            placeholder={t("Find player...")}
            aria-label={t("Find player...")}
            onChange={(e) => setFindText(e.target.value)}
            onKeyDown={onEnter(() => {
              if (!finding) void findPlayer();
            })}
            className="ui-field"
            spellCheck={false}
          />
          <Button variant="secondary" size="sm" disabled={finding || loading} onClick={() => void findPlayer()}>
            {finding ? <Loader2 size={13} className="animate-spin" aria-hidden="true" /> : <Search size={13} aria-hidden="true" />}
            {finding ? t("Page {{page}}", { page: findPage }) : t("Find")}
          </Button>
          {finding && (
            <Button variant="danger" size="sm" onClick={() => (stopFind.current = true)}>
              <Square size={13} aria-hidden="true" />
              {t("Stop")}
            </Button>
          )}
        </div>
        <span className="sl-summary">
          <span>
            {servers.length === 1
              ? t("{{count}} server", { count: 1 })
              : t("{{count}} servers", { count: servers.length })}
          </span>
          {servers.length > 0 && <span>{` · ${players.toLocaleString()} ${t("players")}`}</span>}
        </span>
      </div>

      {menu && (
        <ServerContextMenu
          x={menu.x}
          y={menu.y}
          server={menu.server}
          onClose={() => setMenu(null)}
          onJoin={() => onJoinServer(joinTargetOf(menu.server))}
          onCopyJobId={() => void copyJobId(menu.server)}
          onLoadRegion={() => void loadRegion(menu.server)}
        />
      )}
    </div>
  );
}
