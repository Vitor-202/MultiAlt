/**
 * Prévias da aba Follow: quem é o jogador e onde ele está, e no que um link
 * colado vai dar — antes de clicar. Só leitura, pelos comandos que já existem
 * (`lookup_user`, `get_presence`, `batched_get_avatar_headshots`,
 * `resolve_join_link`, `batched_get_game_info` via `loadGameIdentity`).
 *
 * Nenhuma prévia lança nada nem decide nada: o Follow e o Join continuam
 * fazendo a consulta deles na hora do clique (a presença pode ter mudado).
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Gamepad2, Link2, Loader2, Lock, RefreshCw, Server, Ticket, User } from "lucide-react";
import { useTr } from "../../i18n/text";
import { loadGameIdentity } from "../../hooks/useGameIdentity";
import { Button } from "../ui/Button";
import type { JoinTarget, JoinTargetKind } from "../../types";

/** Espera a digitação parar antes de perguntar ao Roblox. */
export const PREVIEW_DEBOUNCE_MS = 700;

// ── Jogador ──────────────────────────────────────────────────────────────────

export type PlayerPresenceKind = "inGame" | "hidden" | "online" | "studio" | "offline";

/** O pedaço da presença que a prévia lê (a forma de `api::roblox::UserPresence`). */
export interface PreviewPresence {
  userPresenceType?: number;
  lastLocation?: string | null;
  placeId?: number | null;
  rootPlaceId?: null | number;
  gameId?: string | null;
}

export interface PresenceSummary {
  kind: PlayerPresenceKind;
  placeId: number | null;
  /** Nome do jogo que a própria presença trouxe (`lastLocation`). */
  gameName: string | null;
  /** O Job ID veio: dá para pedir o servidor exato. */
  serverVisible: boolean;
}

/**
 * Presença → o que mostrar. Em jogo sem place é jogo escondido pela
 * privacidade do jogador (seguir ainda funciona; pedir o servidor, não).
 */
export function summarizePresence(p: PreviewPresence | null | undefined): PresenceSummary {
  const type = p?.userPresenceType ?? 0;
  if (type === 1) return { kind: "online", placeId: null, gameName: null, serverVisible: false };
  if (type === 3) return { kind: "studio", placeId: null, gameName: null, serverVisible: false };
  if (type !== 2) return { kind: "offline", placeId: null, gameName: null, serverVisible: false };
  const placeId = p?.rootPlaceId ?? p?.placeId ?? null;
  if (!placeId) return { kind: "hidden", placeId: null, gameName: null, serverVisible: false };
  const location = (p?.lastLocation ?? "").trim();
  return { kind: "inGame", placeId, gameName: location || null, serverVisible: !!p?.gameId };
}

export interface PlayerPreviewData {
  userId: number;
  username: string;
  displayName: string;
  avatarUrl: string | null;
  presence: PresenceSummary;
  gameIconUrl: string | null;
}

export type PlayerPreview =
  | { status: "idle" }
  | { status: "loading"; username: string }
  | { status: "notFound"; username: string }
  | { status: "error"; username: string; error: string }
  | { status: "ready"; username: string; data: PlayerPreviewData };

type LookedUpUser = { id: number; name?: string; displayName?: string };

/** O id não muda: a segunda consulta do mesmo nome não vai à rede. */
const userCache = new Map<string, LookedUpUser>();

export function clearFollowPreviewCache(): void {
  userCache.clear();
}

async function lookup(username: string): Promise<LookedUpUser> {
  const key = username.toLowerCase();
  const hit = userCache.get(key);
  if (hit) return hit;
  const user = await invoke<LookedUpUser>("lookup_user", { username });
  if (!user || !Number.isSafeInteger(user.id)) throw new Error(`User '${username}' not found`);
  userCache.set(key, user);
  return user;
}

async function headshot(userId: number): Promise<string | null> {
  try {
    const shots = await invoke<{ targetId: number; imageUrl?: string | null }[]>("batched_get_avatar_headshots", {
      userIds: [userId],
      size: "150x150",
    });
    return (Array.isArray(shots) ? shots.find((s) => s.targetId === userId)?.imageUrl : null) ?? null;
  } catch {
    return null;
  }
}

async function loadPlayerPreview(username: string, viewerUserId: number | null): Promise<PlayerPreviewData> {
  const user = await lookup(username);
  const [presenceList, avatarUrl] = await Promise.all([
    invoke<PreviewPresence[]>("get_presence", { userIds: [user.id], viewerUserId }),
    headshot(user.id),
  ]);
  const presence = summarizePresence(Array.isArray(presenceList) ? presenceList[0] : null);
  let gameIconUrl: string | null = null;
  if (presence.placeId) {
    const identity = await loadGameIdentity(presence.placeId, viewerUserId);
    gameIconUrl = identity.iconUrl;
    if (!presence.gameName && identity.name) presence.gameName = identity.name;
  }
  return {
    userId: user.id,
    username: user.name || username,
    displayName: user.displayName || user.name || username,
    avatarUrl,
    presence,
    gameIconUrl,
  };
}

/**
 * A prévia do jogador do campo. Pergunta quando a digitação para
 * (`PREVIEW_DEBOUNCE_MS`) ou na hora com `check` (saída do campo, recente
 * clicado). Resposta atrasada de um nome antigo é descartada.
 */
export function usePlayerPreview(username: string, viewerUserId: number | null) {
  const [preview, setPreview] = useState<PlayerPreview>({ status: "idle" });
  const request = useRef(0);
  const shown = useRef("");

  const run = useCallback(
    (name: string) => {
      const value = name.trim();
      const id = ++request.current;
      shown.current = value;
      if (!value) {
        setPreview({ status: "idle" });
        return;
      }
      setPreview({ status: "loading", username: value });
      loadPlayerPreview(value, viewerUserId)
        .then((data) => {
          if (id === request.current) setPreview({ status: "ready", username: value, data });
        })
        .catch((e: unknown) => {
          if (id !== request.current) return;
          const error = e instanceof Error ? e.message : String(e);
          setPreview(/not found/i.test(error) ? { status: "notFound", username: value } : { status: "error", username: value, error });
        });
    },
    [viewerUserId]
  );

  useEffect(() => {
    const value = username.trim();
    if (value === shown.current) return;
    // O nome mudou: a prévia antiga não vale mais para o que está no campo.
    request.current++;
    shown.current = "";
    setPreview({ status: "idle" });
    if (!value) return;
    const timer = setTimeout(() => run(value), PREVIEW_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [username, run]);

  /** Pergunta já, se o nome ainda não foi consultado (ou `force` para refazer). */
  const check = useCallback(
    (name: string, force = false) => {
      if (!force && name.trim() === shown.current) return;
      run(name);
    },
    [run]
  );

  return { preview, check };
}

function statusLine(t: ReturnType<typeof useTr>, presence: PresenceSummary): string {
  switch (presence.kind) {
    case "inGame":
      return presence.gameName ? t("In game: {{game}}", { game: presence.gameName }) : t("In a game");
    case "hidden":
      return t("Their game is hidden");
    case "online":
      return t("Online");
    case "studio":
      return t("In Roblox Studio");
    default:
      return t("Offline");
  }
}

/** O que a pessoa precisa saber antes do Follow — só quando não vai direto. */
function followHint(t: ReturnType<typeof useTr>, presence: PresenceSummary, joinByFollowing: boolean): string | null {
  if (presence.kind === "offline" || presence.kind === "online" || presence.kind === "studio") {
    return t("Not in a game right now. Follow will offer to wait for them.");
  }
  if (joinByFollowing) return null;
  if (presence.kind === "hidden") return t("With “Join through the player's profile” off, their server must also be visible.");
  if (!presence.serverVisible) return t("Their server is hidden: you'll be asked before joining a public server of that game.");
  return null;
}

export function PlayerPreviewCard({
  preview,
  joinByFollowing,
  onRefresh,
}: {
  preview: PlayerPreview;
  joinByFollowing: boolean;
  onRefresh: () => void;
}) {
  const t = useTr();
  if (preview.status === "idle") return null;

  if (preview.status === "loading") {
    return (
      <div className="fw-preview" data-testid="follow-player-preview" aria-busy="true">
        <span className="fw-preview-avatar" aria-hidden="true">
          <Loader2 size={16} className="animate-spin" />
        </span>
        <span className="fw-preview-meta">{t("Looking up {{name}}...", { name: preview.username })}</span>
      </div>
    );
  }

  if (preview.status === "notFound" || preview.status === "error") {
    return (
      <div className="cg-note" data-tone={preview.status === "notFound" ? "warn" : "danger"} data-testid="follow-player-preview">
        <User size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
        <span className="cg-note-body break-words">
          {preview.status === "notFound"
            ? t("No Roblox player is called “{{name}}”. Check the spelling.", { name: preview.username })
            : t("Could not check this player: {{error}}", { error: preview.error })}
        </span>
      </div>
    );
  }

  const { data } = preview;
  const hint = followHint(t, data.presence, joinByFollowing);
  return (
    <div className="fw-preview" data-testid="follow-player-preview" data-presence={data.presence.kind}>
      <span className="fw-preview-avatar">
        {data.avatarUrl ? <img src={data.avatarUrl} alt="" /> : <User size={18} strokeWidth={1.8} aria-hidden="true" />}
        <span className="fw-preview-dot" data-presence={data.presence.kind} aria-hidden="true" />
      </span>
      <div className="fw-preview-body">
        <div className="fw-preview-name">
          <span className="truncate">{data.displayName}</span>
          <span className="fw-preview-handle truncate">@{data.username}</span>
        </div>
        <div className="fw-preview-status" data-presence={data.presence.kind}>
          {data.gameIconUrl && data.presence.kind === "inGame" && (
            <img src={data.gameIconUrl} alt="" className="fw-preview-gameicon" />
          )}
          <span className="truncate">{statusLine(t, data.presence)}</span>
        </div>
        {hint && <div className="fw-preview-hint">{hint}</div>}
      </div>
      <Button variant="ghost" size="sm" onClick={onRefresh} aria-label={t("Check again")} title={t("Check again")} className="fw-preview-refresh">
        <RefreshCw size={14} strokeWidth={1.8} aria-hidden="true" />
      </Button>
    </div>
  );
}

// ── Link ─────────────────────────────────────────────────────────────────────

export type LinkPreview =
  | { status: "idle" }
  | { status: "loading"; link: string }
  | { status: "invalid"; link: string; error: string }
  | { status: "ready"; link: string; target: JoinTarget; gameName: string | null; iconUrl: string | null };

/**
 * A prévia do link do campo: o mesmo `resolve_join_link` do Join (que só lê:
 * link comum é lido sem rede, e o de compartilhamento é resolvido com o cookie
 * sem renovar sessão), mais nome e ícone do jogo.
 */
export function useLinkPreview(link: string, viewerUserId: number | null) {
  const [preview, setPreview] = useState<LinkPreview>({ status: "idle" });
  const request = useRef(0);
  const shown = useRef("");
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const stopTimer = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
  };

  const run = useCallback(
    (raw: string) => {
      stopTimer();
      const value = raw.trim();
      const id = ++request.current;
      shown.current = value;
      if (!value || viewerUserId === null) {
        setPreview({ status: "idle" });
        return;
      }
      setPreview({ status: "loading", link: value });
      invoke<JoinTarget>("resolve_join_link", { userId: viewerUserId, link: value })
        .then(async (target) => {
          if (id !== request.current) return;
          if (!target || !Number.isSafeInteger(target.placeId) || target.placeId <= 0) {
            setPreview({ status: "invalid", link: value, error: "" });
            return;
          }
          const identity = await loadGameIdentity(target.placeId, viewerUserId);
          if (id !== request.current) return;
          setPreview({ status: "ready", link: value, target, gameName: identity.name, iconUrl: identity.iconUrl });
        })
        .catch((e: unknown) => {
          if (id !== request.current) return;
          setPreview({ status: "invalid", link: value, error: e instanceof Error ? e.message : String(e) });
        });
    },
    [viewerUserId]
  );

  useEffect(() => {
    const value = link.trim();
    if (value === shown.current) return;
    request.current++;
    shown.current = "";
    setPreview({ status: "idle" });
    stopTimer();
    if (!value) return;
    timer.current = setTimeout(() => run(value), PREVIEW_DEBOUNCE_MS);
    return stopTimer;
  }, [link, run]);

  /** Colou ou escolheu um recente: pergunta já, sem esperar a digitação parar. */
  const check = useCallback((raw: string) => run(raw), [run]);

  /** O Join vai resolver por conta própria: a prévia pendente não vale a ida. */
  const cancel = useCallback(() => {
    stopTimer();
    request.current++;
  }, []);

  return { preview, check, cancel };
}

export function useLinkKindLabel() {
  const t = useTr();
  return (kind: JoinTargetKind): string =>
    kind === "invite"
      ? t("Experience invite")
      : kind === "private"
        ? t("VIP / private server")
        : kind === "job"
          ? t("Specific server")
          : t("Game")
}

const KIND_ICON: Record<JoinTargetKind, typeof Link2> = {
  invite: Ticket,
  private: Lock,
  job: Server,
  place: Gamepad2,
};

export function LinkPreviewCard({ preview }: { preview: LinkPreview }) {
  const t = useTr();
  const kindLabel = useLinkKindLabel();
  if (preview.status === "idle") return null;

  if (preview.status === "loading") {
    return (
      <div className="fw-preview" data-testid="follow-link-preview" aria-busy="true">
        <span className="fw-preview-art" aria-hidden="true">
          <Loader2 size={16} className="animate-spin" />
        </span>
        <span className="fw-preview-meta">{t("Checking the link...")}</span>
      </div>
    );
  }

  if (preview.status === "invalid") {
    return (
      <div className="cg-note" data-tone="danger" data-testid="follow-link-preview">
        <Link2 size={15} strokeWidth={1.8} aria-hidden="true" className="cg-note-icon" />
        <span className="cg-note-body break-words">
          {t("This link can't be joined.")}
          {preview.error && <span className="cg-note-sub block">{preview.error}</span>}
        </span>
      </div>
    );
  }

  const { target } = preview;
  const KindIcon = KIND_ICON[target.kind] ?? Link2;
  return (
    <div className="fw-preview" data-testid="follow-link-preview" data-kind={target.kind}>
      <span className="fw-preview-art">
        {preview.iconUrl ? <img src={preview.iconUrl} alt="" /> : <Gamepad2 size={18} strokeWidth={1.8} aria-hidden="true" />}
      </span>
      <div className="fw-preview-body">
        <div className="fw-preview-name">
          <span className="truncate">{preview.gameName ?? t("Place {{placeId}}", { placeId: String(target.placeId) })}</span>
        </div>
        <div className="fw-preview-tags">
          <span className="ui-chip fw-kind" data-kind={target.kind}>
            <KindIcon size={12} strokeWidth={2} aria-hidden="true" />
            {kindLabel(target.kind)}
          </span>
          {target.note && <span className="ui-chip ui-chip-warn">{t("Invite expired: public servers")}</span>}
        </div>
      </div>
    </div>
  );
}
