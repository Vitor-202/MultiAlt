import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useStore } from "../../store";
import { moderationBadge } from "../../utils/moderation";
import { TONE_STYLES } from "../../utils/toastTone";
import { useTr } from "../../i18n/text";
import { StatusBadge, STATUS_COLORS, type StatusKind } from "../accounts/StatusBadge";
import { Tooltip } from "../ui/Tooltip";

/** "m:ss" até `targetMs`, arredondando os segundos para cima; "-" sem alvo. */
function countdown(targetMs: number | null | undefined, now: number): string {
  if (targetMs === null || targetMs === undefined) return "-";
  const seconds = Math.max(0, Math.ceil((targetMs - now) / 1000));
  const minutes = Math.floor(seconds / 60);
  return `${minutes}:${String(seconds % 60).padStart(2, "0")}`;
}

/** Contador "<n> rótulo": o número num span próprio, o rótulo como texto. */
function Count({ value, label, dot }: { value: ReactNode; label: string; dot?: string }) {
  return (
    <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
      {dot ? <span aria-hidden="true" className="ui-dot" style={{ ["--dot" as string]: dot }} /> : null}
      <span className="statusbar-count tabular-nums">{value}</span> {label}
    </span>
  );
}

interface LegendEntry {
  kind: StatusKind;
  label: string;
  hint?: string;
  background?: string;
}

export function StatusBar() {
  const store = useStore();
  const t = useTr();
  const {
    accounts,
    groups,
    searchQuery,
    selectedIds,
    settings,
    presenceByUserId,
    moderationByUserId,
    launchedByProgram,
    bottingStatus,
    actionStatus,
  } = store;

  const timersRunning = Boolean(bottingStatus?.active);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!timersRunning) return;
    setNow(Date.now());
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, [timersRunning]);

  const showPresence = settings?.General?.ShowPresence === "true";

  const presence = useMemo(() => {
    let online = 0;
    let inGame = 0;
    let studio = 0;
    for (const account of accounts) {
      const state = presenceByUserId.get(account.UserID) ?? 0;
      if (state === 3) studio += 1;
      else if (state >= 2) inGame += 1;
      else if (state === 1) online += 1;
    }
    return { online, inGame, studio };
  }, [accounts, presenceByUserId]);

  const shownCount = useMemo(() => groups.reduce((sum, group) => sum + group.accounts.length, 0), [groups]);

  const nextRestart = useMemo(() => {
    const times = (bottingStatus?.accounts ?? [])
      .map((entry) => entry.nextRestartAtMs)
      .filter((value): value is number => typeof value === "number");
    return times.length > 0 ? Math.min(...times) : null;
  }, [bottingStatus]);

  const legend = useMemo<LegendEntry[]>(() => {
    const entries: LegendEntry[] = [
      { kind: "invalid", label: t("invalid") },
      {
        kind: "aged",
        label: t("idle 20d+"),
        hint: t("No use recorded for 20 days or more — the dot deepens toward orange as it ages."),
        background: "var(--aged-ramp)",
      },
      { kind: "launched", label: t("launched") },
      { kind: "online", label: t("online") },
      { kind: "ingame", label: t("in game") },
      { kind: "studio", label: t("studio") },
    ];
    if (accounts.some((account) => Boolean(account.HumanCheckAt))) {
      entries.push({ kind: "humancheck", label: t("human check") });
    }
    const flags = new Set<string>();
    for (const status of moderationByUserId.values()) {
      const badge = moderationBadge(status);
      if (badge) flags.add(badge);
    }
    for (const kind of ["banned", "locked", "warned"] as const) {
      if (flags.has(kind)) entries.push({ kind, label: t(kind) });
    }
    return entries;
  }, [accounts, moderationByUserId, t]);

  const total = accounts.length;
  const noun = total === 1 ? t("account") : t("accounts");
  const selected = selectedIds.size;

  const legendItems = (
    <>
      <span className="sr-only">{t("Legend:")}</span>
      {legend.map((entry) => {
        const item = (
          <span key={entry.kind} className="inline-flex items-center gap-1.5 whitespace-nowrap">
            <StatusBadge
              kind={entry.kind}
              label={entry.label}
              color={STATUS_COLORS[entry.kind]}
              background={entry.background}
              size={12}
              decorative
            />
            <span className="statusbar-legend-label">{entry.label}</span>
          </span>
        );
        return entry.hint ? (
          <Tooltip key={entry.kind} content={entry.hint} side="top">
            {item}
          </Tooltip>
        ) : (
          item
        );
      })}
    </>
  );

  return (
    <footer
      data-tour="status-bar"
      className="@container theme-statusbar flex h-7 shrink-0 items-center gap-3 border-t px-3.5 text-[12px] select-none"
    >
      <div className="flex min-w-0 items-center">
        {/* Fora do `gap`: escondido, não deixa um vão antes do total. */}
        <span
          aria-hidden={selected === 0 || undefined}
          className={`transition-[opacity,max-width,margin] duration-200 overflow-hidden ${
            selected > 0 ? "me-4 max-w-[160px] opacity-100" : "me-0 max-w-0 opacity-0"
          }`}
        >
          {selected > 0 ? <Count value={selected} label={t("selected")} /> : null}
        </span>
        <div className="flex min-w-0 items-center gap-4">

        {searchQuery ? (
          <span className="inline-flex items-center gap-1 whitespace-nowrap">
            <span className="tabular-nums text-[color:var(--panel-fg)]">{shownCount}</span> /{" "}
            <span className="tabular-nums">{total}</span> {noun}
          </span>
        ) : (
          <Count value={total} label={noun} />
        )}

        {showPresence ? (
          <>
            <Count value={presence.online} label={t("online")} dot={STATUS_COLORS.online} />
            <Count value={presence.inGame} label={t("in game")} dot={STATUS_COLORS.ingame} />
            <Count value={presence.studio} label={t("studio")} dot={STATUS_COLORS.studio} />
          </>
        ) : null}

        {launchedByProgram.size > 0 ? (
          <Count value={launchedByProgram.size} label={t("launched")} dot={STATUS_COLORS.launched} />
        ) : null}

        {bottingStatus?.active ? (
          <span className="inline-flex items-center gap-1.5 whitespace-nowrap text-[color:var(--panel-fg)]">
            <span aria-hidden="true" className="ui-dot animate-pulse" style={{ ["--dot" as string]: "var(--status-ingame)" }} />
            <span>{t("auto rejoin")}</span>
            <span className="tabular-nums theme-muted">{`${t("next")} ${countdown(nextRestart, now)}`}</span>
          </span>
        ) : null}


        </div>
      </div>

      <div className="flex min-w-0 flex-1 justify-center">
        {actionStatus ? (
          <span
            data-testid="action-status"
            title={actionStatus.message}
            className={`inline-flex min-w-0 items-center gap-1.5 ${TONE_STYLES[actionStatus.tone].text}`}
          >
            <span aria-hidden="true" className={`h-1.5 w-1.5 shrink-0 rounded-full ${TONE_STYLES[actionStatus.tone].dot}`} />
            <span className="truncate">{actionStatus.message}</span>
          </span>
        ) : null}
      </div>

      <div className="group relative flex shrink-0 items-center">
        {/* Com pouco espaço a lista sai da vista (continua para leitor de tela) e
            o botão "Legend" a mostra num balão ao passar o mouse ou focar. */}
        <div
          data-testid="status-legend"
          className={[
            "flex items-center gap-3.5",
            "@max-4xl:sr-only @max-4xl:group-hover:not-sr-only @max-4xl:group-focus-within:not-sr-only",
            "@max-4xl:absolute @max-4xl:bottom-full @max-4xl:end-0 @max-4xl:z-30 @max-4xl:mb-1.5",
            "@max-4xl:flex-col @max-4xl:items-start @max-4xl:gap-1 @max-4xl:rounded-lg @max-4xl:border @max-4xl:theme-border",
            "@max-4xl:bg-[var(--surface-popover)] @max-4xl:p-2 @max-4xl:shadow-lg",
          ].join(" ")}
        >
          {legendItems}
        </div>
        <button type="button" className="hidden rounded px-1.5 hover:bg-white/5 @max-4xl:inline-flex">
          {t("Legend")}
        </button>
      </div>
    </footer>
  );
}
