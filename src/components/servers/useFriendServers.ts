import { invoke } from "@tauri-apps/api/core";
import { useState, useRef, useMemo, useEffect, useCallback } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { friendAvatarCache, friendsCache, friendsRoundFresh, startOrJoinRun, type FriendsRun } from "../friends/friendsData";
import { upsertAccountFriends } from "../friends/FriendsTab";
import { groupFriendServers, type FriendServers, type GamePlaces } from "./friendServers";
import type { AccountFriends, FriendsOnlineProgress, ThumbnailData } from "../../types";

/**
 * Os amigos online das contas selecionadas, para os servidores dos amigos da
 * página do jogo (PRO).
 *
 * Só leitura e o mesmo caminho da aba Friends: `get_online_friends_for_accounts`
 * (uma chamada por conta, com a pausa do rate limit, cookie lido sem refresh
 * de sessão) e o mesmo cache e rodada (`friendsData.ts`) — abrir a página com
 * a aba Friends recém-vista mostra a lista na hora e não pergunta duas vezes
 * ao mesmo tempo. Os rostos são os do lote de headshots, só dos amigos que
 * estão neste jogo.
 *
 * O mesmo freio da aba Friends (3.3.1): com uma rodada desta seleção de menos de
 * 2 min (`friendsRoundFresh`), abrir a página mostra a última lista e não
 * pergunta de novo. O `reload` continua perguntando na hora.
 */
export interface FriendServersState {
  groups: FriendServers;
  /** Ainda perguntando (com a lista guardada na tela, se houver). */
  loading: boolean;
  progress: { done: number; total: number } | null;
  /** Contas cuja consulta falhou (as outras seguem valendo). */
  failed: number;
  error: string | null;
  reload: () => void;
  /** O rosto de um amigo: imagem, `null` sem imagem, `undefined` carregando. */
  face: (userId: number) => string | null | undefined;
}

/** Espera o place parar de mudar (digitando o Place ID) antes de perguntar. */
const PLACE_SETTLE_MS = 450;

export function useFriendServers(userIds: number[], game: GamePlaces): FriendServersState {
  const key = userIds.join(",");
  const idsRef = useRef(userIds);
  idsRef.current = userIds;
  const [rows, setRows] = useState<AccountFriends[] | null>(() => friendsCache.get(key) ?? null);
  // Sem place não há jogo para procurar amigos: não gasta a chamada por conta.
  const place = game.placeId > 0 ? game.placeId : 0;
  const [loading, setLoading] = useState(userIds.length > 0 && place > 0 && !friendsRoundFresh(key));
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [error, setError] = useState<null | string>(null);
  const [nonce, setNonce] = useState(0);
  const [, setFaceVersion] = useState(0);
  const runRef = useRef<FriendsRun | null>(null);
  const noFace = useRef(new Set<number>());
  /** O Reload força a pergunta, mesmo com a rodada recente. */
  const forceRef = useRef(false);

  useEffect(() => {
    const ids = idsRef.current;
    setRows(friendsCache.get(key) ?? null);
    setError(null);
    if (ids.length === 0 || place === 0) {
      runRef.current = null;
      if (ids.length === 0) setRows([]);
      setLoading(false);
      return;
    }
    // Rodada recente desta seleção: mostra a lista guardada e não pergunta (o Reload força).
    const cached = friendsCache.get(key);
    if (cached && !forceRef.current && friendsRoundFresh(key)) {
      runRef.current = null;
      setRows(cached);
      setLoading(false);
      setProgress(null);
      return;
    }
    forceRef.current = false;
    let alive = true;
    setLoading(true);
    setProgress({ done: 0, total: ids.length });
    // Espera o Place ID parar de mudar (cada tecla é um place) antes de perguntar.
    const timer = setTimeout(() => {
      const run = startOrJoinRun(key, ids);
      runRef.current = run;
      run.promise
        .then((list) => {
          if (alive) setRows(list);
        })
        .catch((e) => {
          if (alive) setError(String(e));
        })
        .finally(() => {
          if (!alive) return;
          setLoading(false);
          setProgress(null);
        });
    }, PLACE_SETTLE_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
    // Outro jogo aberto pergunta de novo (a lista guardada aparece enquanto isso).
  }, [key, nonce, place]);

  // Cada conta aparece quando a resposta dela chega, sem esperar o lote.
  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    void listen<FriendsOnlineProgress>("friends-online-progress", (event) => {
      const payload = event.payload;
      const run = runRef.current;
      if (!payload || !run || payload.requestId == null || payload.requestId !== run.requestId) return;
      setProgress({ done: payload.done, total: payload.total });
      const entry = payload.entry;
      if (!entry) return;
      setRows((prev) => upsertAccountFriends(prev ?? [], entry, idsRef.current));
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const groups = useMemo(
    () => groupFriendServers(rows ?? [], game, userIds),
    // `key` resume a seleção.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [rows, game.placeId, game.rootPlaceId, key]
  );

  // Rostos só de quem está neste jogo: poucos, e num pedido só.
  const wanted = useMemo(() => {
    const ids = new Set<number>();
    for (const server of groups.servers) for (const friend of server.friends) ids.add(friend.userId);
    for (const friend of groups.hidden) ids.add(friend.userId);
    return [...ids];
  }, [groups]);
  const wantedKey = wanted.join(",");
  useEffect(() => {
    const missing = wanted.filter((id) => !friendAvatarCache.has(String(id)) && !noFace.current.has(id));
    if (missing.length === 0) return;
    let alive = true;
    invoke<ThumbnailData[]>("batched_get_avatar_headshots", { userIds: missing, size: "150x150" })
      .then((results) => {
        for (const result of results || []) {
          if (result.imageUrl) friendAvatarCache.set(String(result.targetId), result.imageUrl);
        }
      })
      .catch(() => {})
      .finally(() => {
        for (const id of missing) if (!friendAvatarCache.has(String(id))) noFace.current.add(id);
        if (alive) setFaceVersion((v) => v + 1);
      });
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedKey]);

  const reload = useCallback(() => {
    forceRef.current = true;
    setNonce((n) => n + 1);
  }, []);
  const face = (userId: number) => {
    const hit = friendAvatarCache.get(String(userId));
    if (hit) return hit;
    return noFace.current.has(userId) ? null : undefined;
  };
  const failed = (rows ?? []).filter((row) => row.error).length;
  return { groups, loading, progress, failed, error, reload, face };
}
