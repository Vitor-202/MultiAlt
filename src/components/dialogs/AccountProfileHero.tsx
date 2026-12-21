import { useTr } from "../../i18n/text";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { useStore } from "../../store";
import { BadgeCheck, CalendarDays, Copy, Pencil } from "lucide-react";
import i18n from "../../i18n";
import type { Account } from "../../types";
import { accountLabel } from "../../utils/accountName";
import { compactNumber } from "../../utils/compactNumber";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { AccountAvatar } from "../accounts/AccountAvatar";
import { TONE_TEXT, lastSeenText, statusWord, useAccountStatus } from "../accounts/AccountStatusLine";
import { Button } from "../ui/Button";

/**
 * O cabeçalho do Account Utilities, no desenho da página de perfil do
 * roblox.com: foto, nome de exibição (editável ali mesmo), @username, o estado
 * de agora, as contagens públicas e a data de criação.
 *
 * Os dados públicos chegam de `get_user_info` e `get_user_profile_card` (sem
 * cookie); o Robux de `get_robux`. Cada um chega quando chega: até lá, o
 * lugar mostra o brilho de carregando, e o que falhou vira "—".
 *
 * Com "Names hidden" (modo streamer) nada que identifique a conta aparece:
 * nome mascarado, sem @username, sem ID e sem saldo.
 */

/** `get_user_info` (users/v1/users/{id}). */
export interface RobloxUserInfo {
  id: number;
  name: string;
  displayName: string;
  description: string;
  created: string;
  isBanned: boolean;
  hasVerifiedBadge: boolean;
}

/** `get_user_profile_card`. */
export interface ProfileCounts {
  userId: number;
  created: string | null;
  friends: number | null;
  followers: number | null;
  following: number | null;
}

/** `undefined` = ainda carregando; `null` = a leitura falhou. */
export type Loadable<T> = T | null | undefined;

type Translate = ReturnType<typeof useTr>;

export function formatJoinDate(iso: string | null | undefined): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  try {
    return date.toLocaleDateString(i18n.language || undefined, { year: "numeric", month: "short", day: "numeric" });
  } catch {
    return date.toLocaleDateString();
  }
}

/** Idade da conta: "7 years", "1 month", "12 days". */
export function accountAge(iso: string | null | undefined, t: Translate, now = Date.now()): string | null {
  if (!iso) return null;
  const created = new Date(iso).getTime();
  if (Number.isNaN(created) || created > now) return null;
  const days = Math.floor((now - created) / 86_400_000);
  const years = Math.floor(days / 365.25);
  if (years >= 1) return years === 1 ? t("1 year") : t("{{count}} years", { count: years });
  const months = Math.floor(days / 30.44);
  if (months >= 1) return months === 1 ? t("1 month") : t("{{count}} months", { count: months });
  if (days >= 1) return days === 1 ? t("1 day") : t("{{count}} days", { count: days });
  return t("Created today");
}

function Shimmer() {
  return <span className="au-shimmer gl-shimmer" aria-hidden="true" />;
}

export function AccountProfileHero({
  account,
  profile,
  counts,
  robux,
  premium,
  savingName,
  onSaveDisplayName,
}: {
  account: Account;
  profile: Loadable<RobloxUserInfo>;
  counts: Loadable<ProfileCounts>;
  robux: Loadable<number>;
  /** Só com o relatório "Check account" já rodado (PRO); `null` = não se sabe. */
  premium: boolean | null;
  savingName: boolean;
  /** Grava o nome de exibição no Roblox; `true` quando gravou. */
  onSaveDisplayName: (name: string) => Promise<boolean>;
}) {
  const t = useTr();
  const store = useStore();
  const status = useAccountStatus(account);
  const identity = useGameIdentity(status.placeId, account.UserID);
  const hidden = store.hideUsernames;

  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  useEscapeStack(editing, () => setEditing(false));
  useEffect(() => {
    if (editing) inputRef.current?.select();
  }, [editing]);
  useEffect(() => setEditing(false), [account.UserID]);

  const robloxName = profile?.displayName || account.Username;
  const name = hidden ? accountLabel(account, store) : robloxName;
  const alias = !hidden && account.Alias && account.Alias !== robloxName && account.Alias !== account.Username ? account.Alias : null;

  // O estado de agora, nas mesmas palavras do card da conta.
  const game = status.placeId ? (identity?.name ?? t("Place {{placeId}}", { placeId: status.placeId })) : null;
  let presence: string;
  if (status.kind === "offline") {
    const seen = lastSeenText(account.LastUse, t);
    // Sem cliente aberto aqui não há informação do Roblox: nunca "Offline" (21/12/2026).
    presence = t("Last used {{time}}", { time: seen });
  } else {
    const word = statusWord(status.kind, account, t);
    presence = status.kind === "ingame" && game ? `${word} · ${game}` : word;
  }
  const presenceTone = status.kind === "offline" ? "text-[var(--ink-muted)]" : TONE_TEXT[status.tone];

  const created = profile?.created || counts?.created || null;
  const joined = formatJoinDate(created);
  const age = accountAge(created, t);
  const loadingCounts = counts === undefined;
  const count = (value: number | null | undefined) =>
    loadingCounts ? null : value == null ? "—" : compactNumber(value);
  const stats = [
    { key: "friends", label: t("Friends"), value: count(counts?.friends) },
    { key: "followers", label: t("Followers"), value: count(counts?.followers) },
    { key: "following", label: t("Following"), value: count(counts?.following) },
    {
      key: "robux",
      label: t("Robux"),
      value: robux === undefined ? null : robux === null ? "—" : hidden ? "****" : robux.toLocaleString("en-US"),
    },
  ];

  function startEdit() {
    setDraft(profile?.displayName || account.Username);
    setEditing(true);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    const next = draft.trim();
    if (!next || savingName) return;
    if (next === profile?.displayName) {
      setEditing(false);
      return;
    }
    if (await onSaveDisplayName(next)) setEditing(false);
  }

  async function copyId() {
    try {
      await navigator.clipboard.writeText(String(account.UserID));
      store.addToast(t("Copied {{label}}", { label: t("User ID") }));
    } catch {
      store.addToast(t("Copying failed"));
    }
  }

  return (
    <section className="au-hero" aria-label={t("Profile")}>
      <AccountAvatar account={account} size="hero" tone={status.tone} ring={status.kind === "ingame"} />

      <div className="au-hero-main">
        {editing ? (
          <form className="au-name-edit" onSubmit={submit}>
            <input
              ref={inputRef}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              maxLength={20}
              aria-label={t("Display name")}
              spellCheck={false}
              autoComplete="off"
              className={`ui-field au-name-field${hidden ? " masked-input" : ""}`}
            />
            <Button type="submit" size="sm" variant="secondary" disabled={savingName || !draft.trim()}>
              {savingName ? t("Saving...") : t("Save")}
            </Button>
            <Button type="button" size="sm" variant="ghost" onClick={() => setEditing(false)}>
              {t("Cancel")}
            </Button>
          </form>
        ) : (
          <div className="au-name-row">
            <h3 className="au-name" title={name}>
              {profile === undefined && !hidden ? <span className="au-name-pending">{name}</span> : name}
            </h3>
            {profile?.hasVerifiedBadge && (
              <BadgeCheck
                size={18}
                strokeWidth={2}
                className="au-verified"
                role="img"
                aria-label={t("Verified badge")}
              />
            )}
            <Button
              size="sm"
              variant="ghost"
              iconOnly
              onClick={startEdit}
              aria-label={t("Edit display name")}
              title={t("Edit display name")}
              className="au-name-pencil"
            >
              <Pencil size={14} strokeWidth={1.9} aria-hidden="true" />
            </Button>
          </div>
        )}

        {!hidden && (
          <div className="au-handle">
            <span className="min-w-0 truncate">@{profile?.name || account.Username}</span>
            {alias && (
              <>
                <span className="dlg-dot-sep" aria-hidden="true">
                  ·
                </span>
                <span className="min-w-0 truncate">{t("Saved as {{alias}}", { alias })}</span>
              </>
            )}
            <span className="dlg-dot-sep" aria-hidden="true">
              ·
            </span>
            <button type="button" className="au-id" onClick={copyId} title={t("Copy user ID")}>
              <span className="dlg-mono">{account.UserID}</span>
              <Copy size={12} strokeWidth={1.9} aria-hidden="true" />
            </button>
          </div>
        )}

        <div className={`au-presence ${presenceTone}`}>
          <span className="au-presence-text">{presence}</span>
          {premium && <span className="ui-chip ui-chip-accent">{t("Premium")}</span>}
          {profile?.isBanned && <span className="ui-chip acct-chip-bad">{t("Banned")}</span>}
        </div>

        <dl className="au-stats" aria-busy={loadingCounts || robux === undefined || undefined}>
          {stats.map((stat) => (
            <div key={stat.key} className="au-stat">
              <dt>{stat.label}</dt>
              <dd>{stat.value ?? <Shimmer />}</dd>
            </div>
          ))}
        </dl>

        {(joined || profile === undefined) && (
          <p className="au-joined">
            <CalendarDays size={13} strokeWidth={1.9} aria-hidden="true" />
            {joined ? (
              <span>
                {t("Joined {{date}}", { date: joined })}
                {age && <span className="text-[var(--ink-muted)]"> · {age}</span>}
              </span>
            ) : (
              <Shimmer />
            )}
          </p>
        )}
      </div>
    </section>
  );
}

/** O bloco "About" do perfil: a descrição pública, editável ali mesmo. */
export function AboutSection({
  profile,
  hidden,
  saving,
  onSave,
}: {
  profile: Loadable<RobloxUserInfo>;
  hidden: boolean;
  saving: boolean;
  /** Grava no Roblox; `true` quando gravou. */
  onSave: (description: string) => Promise<boolean>;
}) {
  const t = useTr();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  useEscapeStack(editing, () => setEditing(false));
  const description = profile?.description ?? "";
  const max = 1000;

  async function save() {
    if (saving) return;
    if (draft === description) {
      setEditing(false);
      return;
    }
    if (await onSave(draft)) setEditing(false);
  }

  let body;
  if (editing) {
    body = (
      <div className="dlg-stack">
        <textarea
          value={draft}
          onChange={(e) => setDraft(e.target.value.slice(0, max))}
          aria-label={t("About")}
          placeholder={t("Tell people about this account")}
          className="ui-field au-about-field"
          // eslint-disable-next-line jsx-a11y/no-autofocus
          autoFocus
        />
        <div className="au-about-actions">
          <span className="au-counter tabular-nums">
            {draft.length}/{max}
          </span>
          <Button size="sm" variant="ghost" onClick={() => setEditing(false)}>
            {t("Cancel")}
          </Button>
          <Button size="sm" variant="secondary" onClick={save} disabled={saving}>
            {saving ? t("Saving...") : t("Save")}
          </Button>
        </div>
      </div>
    );
  } else if (hidden) {
    body = <p className="dlg-note">{t("Hidden while names are hidden.")}</p>;
  } else if (profile === undefined) {
    body = (
      <div className="au-about-loading" aria-hidden="true">
        <Shimmer />
        <Shimmer />
      </div>
    );
  } else if (profile === null) {
    body = <p className="dlg-note">{t("Could not load this profile from Roblox.")}</p>;
  } else if (description.trim()) {
    body = <p className="au-about-text">{description}</p>;
  } else {
    body = <p className="dlg-note">{t("No description yet.")}</p>;
  }

  return (
    <section className="dlg-section">
      <div className="au-section-head">
        <h3 className="dlg-section-title">{t("About")}</h3>
        {!editing && profile && !hidden && (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setDraft(description);
              setEditing(true);
            }}
            aria-label={t("Edit about")}
          >
            <Pencil size={13} strokeWidth={1.9} aria-hidden="true" />
            {t("Edit")}
          </Button>
        )}
      </div>
      {body}
    </section>
  );
}
