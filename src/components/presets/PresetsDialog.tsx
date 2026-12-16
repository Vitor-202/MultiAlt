import { useState, useRef, useMemo, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { Play, Pencil, Plus, Clock, Trash2, AlertTriangle } from "lucide-react";
import { useStore } from "../../store";
import { useConfirm } from "../../hooks/usePrompt";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { useGameIdentity } from "../../hooks/useGameIdentity";
import { useModalClose, type ModalCloseState } from "../../hooks/useModalClose";
import { useTr } from "../../i18n/text";
import { accountLabel } from "../../utils/accountName";
import { ProBadge } from "../../upgrade/ProBadge";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { Dialog } from "../ui/Dialog";
import { GameBadge } from "../ui/GameBadge";
import { useListSelection } from "../../hooks/useListSelection";
import { applyToList } from "../../utils/listSelection";
import { loadFavorites, parsePlaceIdInput } from "../server-list/types";
import { collectGroupNames, groupLabel } from "../../types";
import type { LaunchPreset, LaunchPresetView } from "../../types";
import { EMPTY_SCHEDULE, favoriteTargets, formatNextRun, matchingTarget, newPresetDraft, presetAccountIds, presetFieldProblem, type PresetField } from "../../utils/presets";
import { Select } from "../ui/Select";
import { Toggle } from "../ui/Toggle";

const CUSTOM_TARGET = "custom";
/** O mesmo teto do backend (`MAX_PRESET_NAME_CHARS`). */
const MAX_NAME_CHARS = 60;
/** A partir de quantos caracteres o contador aparece. */
const NAME_COUNTER_FROM = MAX_NAME_CHARS - 10;

/** Nome curto do dia no idioma do app (0 = domingo, como o JS). */
function weekdayShort(jsDay: number, language: string): string {
  // 11/10/2026 é um domingo: soma o dia pedido.
  const date = new Date(2026, 9, 11 + jsDay);
  try {
    return new Intl.DateTimeFormat(language, { weekday: "short" }).format(date);
  } catch {
    return ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][jsDay];
  }
}

/**
 * Presets de launch (ideia 13): a lista, com Launch num clique, e o editor.
 * Abre pela Toolbar da lista de contas ("Presets") e pelo "Save as preset" da
 * Choose Game, que já chega com as contas escolhidas. Ver docs/features/presets.md.
 */
export function PresetsDialog() {
  const t = useTr();
  const store = useStore();
  const open = store.presetsDialog !== null;
  const { visible, closing, handleClose }: ModalCloseState = useModalClose(open, store.closePresetsDialog);
  const [editing, setEditing] = useState<LaunchPreset | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  // Cada abertura começa no que pediu quem abriu: lista, ou o editor com o
  // rascunho (Choose Game).
  useEffect(() => {
    if (open) setEditing(store.presetsDialog?.draft ?? null);
  }, [open, store.presetsDialog]);

  // O foco entra no diálogo ao abrir e ao trocar lista ↔ editor (o botão que
  // tinha o foco some). Se o editor já pôs o foco no Nome, fica lá.
  useEffect(() => {
    const dialog = dialogRef.current;
    if (visible && dialog && !dialog.contains(document.activeElement)) dialog.focus();
  }, [visible, editing]);

  if (!visible) return null;

  return (
    <Dialog
      title={editing ? (editing.id ? t("Edit preset") : t("New preset")) : t("Launch presets")}
      subtitle={t("Save which accounts go to which game, then launch them all with one click.")}
      size="xl"
      className="presets-dialog max-w-[600px]"
      maxHeight={640}
      closing={closing}
      onClose={handleClose}
      testId="presets-dialog"
      ariaLabel={t("Launch presets")}
      bodyClassName="!p-0 flex flex-col"
      trapFocus
    >
      <div ref={dialogRef} tabIndex={-1} className="flex flex-col flex-1 min-h-0 border-t theme-border outline-none">
        {editing ? (
          <PresetEditor key={editing.id || "new"} initial={editing} onDone={() => setEditing(null)} />
        ) : (
          <PresetList
            onEdit={(preset) => setEditing(preset)}
            onNew={() => setEditing(newPresetDraft([...store.selectedIds]))}
            onLaunched={handleClose}
          />
        )}
      </div>
    </Dialog>
  );
}

// ── Lista ─────────────────────────────────────────────────────────────────────

function PresetList({
  onEdit,
  onNew,
  onLaunched,
}: {
  onEdit: (preset: LaunchPreset) => void;
  onNew: () => void;
  onLaunched: () => void;
}) {
  const t = useTr();
  const store = useStore();
  const [presets, setPresets] = useState<LaunchPresetView[] | null>(null);
  const [error, setError] = useState<null | string>(null);
  // Releitura local depois de uma ação na linha ("Close them"): não depende
  // do evento do backend chegar para a linha parar de mostrar o que já fechou.
  const [reload, setReload] = useState(0);

  useEffect(() => {
    let alive = true;
    invoke<LaunchPresetView[]>("get_launch_presets")
      .then((list) => {
        if (!alive) return;
        setPresets(Array.isArray(list) ? list : []);
        setError(null);
      })
      .catch((e) => alive && setError(String(e)));
    return () => {
      alive = false;
    };
  }, [store.presetsRevision, reload]);

  return (
    <>
      <div className="flex-1 min-h-0 overflow-y-auto px-5 py-3 space-y-2">
        {error && (
          <div className="flex items-start gap-2 text-[12px] text-red-400 bg-[var(--panel-soft)] border theme-border rounded-lg px-3 py-2">
            <AlertTriangle size={13} strokeWidth={1.5} className="shrink-0 mt-[2px]" />
            <span className="break-words">{error}</span>
          </div>
        )}
        {presets && presets.length === 0 && !error && (
          <div className="text-center py-8 px-4">
            <p className="text-[13px] text-[var(--panel-fg)]">{t("No presets yet")}</p>
            <p className="text-[12px] theme-muted mt-1">
              {t("Pick the accounts and the game once; next time it's one click.")}
            </p>
          </div>
        )}
        {presets?.map((preset) => (
          <PresetRow
            key={preset.id}
            preset={preset}
            onEdit={() => onEdit(preset)}
            onLaunched={onLaunched}
            onChanged={() => setReload((n) => n + 1)}
          />
        ))}
      </div>
      <div className="shrink-0 flex items-center justify-between gap-2 px-5 py-3 border-t theme-border">
        <p className="text-[11px] theme-muted min-w-0">
        </p>
        <button
          onClick={onNew}
          style={{ width: "auto" }}
          className="sidebar-btn theme-btn shrink-0 flex items-center gap-1.5 px-3"
        >
          <Plus size={13} strokeWidth={2} />
          {t("New preset")}
        </button>
      </div>
    </>
  );
}

function PresetRow({ preset, onEdit }: {
  preset: LaunchPresetView;
  onEdit: () => void;
  onLaunched: () => void;
  onChanged: () => void;
}) {
  const t = useTr();
  const store = useStore();
  const { i18n } = useTranslation();
  const identity = useGameIdentity(preset.placeId);

  // Preset de grupo: quem está no grupo agora; contas fixas: as que ainda existem.
  const present = presetAccountIds(preset, store.accounts);
  const groupName = preset.group ? groupLabel(preset.group, t) : null;
  const gameName = identity?.name ?? preset.gameName ?? t("Place {{placeId}}", { placeId: preset.placeId });
  const server = preset.vipName
    ? t("VIP: {{name}}", { name: preset.vipName })
    : preset.jobId
      ? preset.jobId.startsWith("vip:")
        ? t("VIP server")
        : t("Specific server")
      : null;

  const now = Date.now();
  const weekday = (jsDay: number) => weekdayShort(jsDay, i18n.language);
  const schedule: string[] = [];
  if (preset.nextOpenAt) schedule.push(t("Opens {{when}}", { when: formatNextRun(preset.nextOpenAt, now, t, weekday) }));
  if (preset.nextCloseAt) schedule.push(t("Closes {{when}}", { when: formatNextRun(preset.nextCloseAt, now, t, weekday) }));

  return (
    <div data-testid="preset-row" className="rounded-xl border theme-border bg-[var(--panel-soft)] px-3 py-2.5">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-medium text-[var(--panel-fg)] truncate">{preset.name}</div>
          <div className="text-[12px] theme-muted truncate">
            {[
              groupName ? t("Group {{name}}", { name: groupName }) : null,
              present.length === 1 ? t("1 account") : t("{{count}} accounts", { count: present.length }),
              gameName,
              server,
            ]
              .filter(Boolean)
              .join(" · ")}
          </div>
          {groupName && present.length === 0 && (
            <div className="text-[11px] text-amber-400 mt-0.5">
              {t("Group {{name}} has no accounts", { name: groupName })}
            </div>
          )}
          {!preset.group && present.length < preset.userIds.length && (
            <div className="text-[11px] text-amber-400 mt-0.5">
              {t("{{count}} account(s) of this preset are no longer in the app", {
                count: preset.userIds.length - present.length,
              })}
            </div>
          )}
          {schedule.length > 0 && (
            <div className="flex items-center gap-1 text-[11px] theme-muted mt-0.5">
              <Clock size={11} strokeWidth={1.75} className="shrink-0" />
              <span className="truncate">{schedule.join(" · ")}</span>
            </div>
          )}
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            onClick={onEdit}
            className="p-1.5 rounded-md theme-btn-ghost border theme-border theme-muted hover:text-[var(--panel-fg)]"
            aria-label={t("Edit {{name}}", { name: preset.name })}
            title={t("Edit")}
          >
            <Pencil size={13} strokeWidth={1.75} />
          </button>
          {/* Rodar o preset é PRO (`launch_presets`): na grátis o Launch fica
              com o selo e abre a página Plans. */}
          {(
            <button
              data-testid="preset-launch-locked"
              onClick={() => openUpgradeDialog("launch_presets")}
              style={{ width: "auto" }}
              className="sidebar-btn theme-btn flex items-center gap-1.5 px-3"
            >
              <Play size={12} strokeWidth={2} />
              {t("Launch")}
              <ProBadge feature="launch_presets" />
            </button>
          )}
        </div>
      </div>
      {/* Só a PRO tem execução, então só ela tem janela de preset aberta. */}
    </div>
  );
}

// ── Editor ────────────────────────────────────────────────────────────────────

function PresetEditor({ initial, onDone }: { initial: LaunchPreset; onDone: () => void }) {
  const t = useTr();
  const store = useStore();
  const confirm = useConfirm();
  const [draft, setDraft] = useState<LaunchPreset>(initial);
  const [placeText, setPlaceText] = useState(initial.placeId > 0 ? String(initial.placeId) : "");
  const [saving, setSaving] = useState(false);
  // Erro do backend (o resto aparece ao lado do campo, em `fieldError`).
  const [error, setError] = useState<null | string>(null);
  const [fieldError, setFieldError] = useState<{ field: PresetField; message: string } | null>(null);
  const [focusTick, setFocusTick] = useState(0);
  const nameRef = useRef<HTMLInputElement>(null);
  const accountsRef = useRef<HTMLDivElement>(null);
  const gameRef = useRef<HTMLDivElement>(null);
  const placeRef = useRef<HTMLInputElement>(null);
  const scheduleRef = useRef<HTMLDivElement>(null);
  const openTimeRef = useRef<HTMLInputElement>(null);
  const closeTimeRef = useRef<HTMLInputElement>(null);

  const targets = useMemo(() => favoriteTargets(loadFavorites()), []);
  const [targetKey, setTargetKey] = useState<string>(
    () => matchingTarget(targets, initial.placeId, initial.jobId)?.key ?? (targets.length > 0 && initial.placeId <= 0 ? targets[0].key : CUSTOM_TARGET)
  );
  // O que estava ao abrir: Esc/Cancel com algo diferente disso pergunta antes.
  const [initialSnapshot] = useState(() => JSON.stringify({ draft: initial, placeText, targetKey }));
  const dirty = JSON.stringify({ draft, placeText, targetKey }) !== initialSnapshot;

  const knownIds = useMemo(() => new Set(store.accounts.map((a) => a.UserID)), [store.accounts]);
  // Preset de grupo (ideia 42): `group` não nulo. As contas saem do grupo a
  // cada launch; a lista fixa fica no rascunho só para voltar a ela.
  const groupMode = draft.group != null;
  const groupNames = useMemo(() => collectGroupNames(store.accounts), [store.accounts]);
  const presentCount = presetAccountIds(draft, store.accounts).length;
  const missingCount = groupMode ? 0 : draft.userIds.length - draft.userIds.filter((id) => knownIds.has(id)).length;
  const groupOptions = useMemo(() => {
    const options = groupNames.map((g) => ({
      value: g,
      label: `${groupLabel(g, t)} (${store.accounts.filter((a) => (a.Group || "Default") === g).length})`,
    }));
    // Grupo do preset renomeado/esvaziado: continua na lista, marcado.
    if (draft.group && !groupNames.includes(draft.group)) {
      options.unshift({ value: draft.group, label: `${groupLabel(draft.group, t)} (0)` });
    }
    return options;
  }, [groupNames, store.accounts, draft.group]);

  // Preset novo: o primeiro campo a preencher é o Nome.
  useEffect(() => {
    if (!initial.id) nameRef.current?.focus();
    // Só ao montar.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Mexeu no formulário: o aviso do campo sai (volta no próximo Save, se for o caso).
  useEffect(() => {
    setFieldError(null);
  }, [draft, placeText, targetKey]);

  // Save recusado: leva a tela e o foco até o campo com problema. O aviso está
  // ao lado dele — no fim da área rolável ele ficava fora da tela.
  useEffect(() => {
    if (!fieldError) return;
    const s = draft.schedule ?? EMPTY_SCHEDULE;
    let target: HTMLElement | null = null;
    if (fieldError.field === "name") target = nameRef.current;
    else if (fieldError.field === "accounts")
      // Grupo: o seletor de grupo (os botões All/None somem nesse modo).
      target = accountsRef.current?.querySelector<HTMLElement>(groupMode ? "button" : "input, button") ?? null;
    else if (fieldError.field === "game")
      target = placeRef.current ?? gameRef.current?.querySelector<HTMLElement>("button") ?? null;
    else if (s.openEnabled && fieldError.message === "Pick a time to open.") target = openTimeRef.current;
    else if (s.closeEnabled && fieldError.message === "Pick a time to close.") target = closeTimeRef.current;
    else target = scheduleRef.current?.querySelector<HTMLElement>("button[aria-pressed], [role=switch]") ?? null;
    target?.scrollIntoView?.({ block: "center" });
    target?.focus();
    // Só quando um Save pede.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusTick]);
  const chosen = targets.find((o) => o.key === targetKey) ?? null;
  const identity = useGameIdentity(chosen ? null : placeText);

  // O destino que vai ser salvo: o do favorito escolhido, ou o digitado.
  const resolved: LaunchPreset = chosen
    ? { ...draft, placeId: chosen.placeId, jobId: chosen.jobId, gameName: chosen.gameName, vipName: chosen.vipName }
    : {
        ...draft,
        placeId: parsePlaceIdInput(placeText) ?? 0,
        gameName: identity?.name ?? null,
        vipName: null,
      };

  // Shift, Ctrl e arrastar por cima das contas, como na lista principal.
  const accountSelection = useListSelection<number>({
    order: store.accounts.map((a) => a.UserID),
    isSelected: (id) => draft.userIds.includes(id),
    apply: (ids, on) => setDraft((d) => ({ ...d, userIds: applyToList(d.userIds, ids, on) })),
  });

  async function save() {
    if (saving) return;
    const toSave: LaunchPreset = {
      ...resolved,
      // Preset de grupo não guarda lista fixa (o backend também a descarta).
      userIds: groupMode ? [] : resolved.userIds,
      group: groupMode ? draft.group : null,
      // Agendar é PRO: a grátis devolve o horário que já estava salvo, sem
      // mexer (o backend da grátis também regrava o do arquivo).
      schedule: (initial.schedule ?? null),
    };
    const problem = presetFieldProblem(toSave, {
      placeText: chosen ? undefined : placeText,
      knownUserIds: knownIds,
      accounts: store.accounts,
    });
    if (problem) {
      setError(null);
      setFieldError(problem);
      setFocusTick((n) => n + 1);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await invoke<LaunchPreset>("save_launch_preset", { preset: toSave });
      store.addToast(t("Preset saved"), "success");
      onDone();
    } catch (e) {
      setError(t(String(e)));
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    if (!(await confirm(t("Delete the preset {{name}}?", { name: draft.name })))) return;
    try {
      await invoke("delete_launch_preset", { id: draft.id });
      store.addToast(t("Preset deleted"));
      onDone();
    } catch (e) {
      setError(String(e));
    }
  }

  // Esc faz o mesmo que Cancel: volta para a lista (antes fechava o diálogo
  // todo e jogava a edição fora sem perguntar). Fica no topo da pilha do Esc,
  // acima do diálogo, enquanto o editor está montado.
  async function cancel() {
    if (dirty && !(await confirm(t("Discard the changes to this preset?"), true))) return;
    onDone();
  }
  useEscapeStack(true, () => void cancel());

  function errorFor(field: PresetField) {
    if (fieldError?.field !== field) return null;
    return (
      <p
        id={`preset-error-${field}`}
        role="alert"
        className="flex items-start gap-1.5 text-[11px] text-red-400 mt-1"
      >
        <AlertTriangle size={12} strokeWidth={1.75} className="shrink-0 mt-[1px]" aria-hidden="true" />
        <span className="break-words">{t(fieldError.message)}</span>
      </p>
    );
  }
  const invalidProps = (field: PresetField) =>
    fieldError?.field === field
      ? { "aria-invalid": true as const, "aria-describedby": `preset-error-${field}` }
      : {};

  const targetOptions = [
    ...targets.map((o) => ({
      value: o.key,
      label: o.vipName ? `${o.gameName} — ${t("VIP: {{name}}", { name: o.vipName })}` : `${o.gameName} — ${t("public server")}`,
    })),
    { value: CUSTOM_TARGET, label: t("Other game (type a Place ID)") },
  ];

  const labelClass = "text-[12px] theme-label font-medium block mb-1.5";

  return (
    <>
      <div className="flex-1 min-h-0 overflow-y-auto px-5 py-3 space-y-4">
        <div>
          <div className="flex items-baseline justify-between gap-2">
            <label className={labelClass} htmlFor="preset-name">{t("Name")}</label>
            {/* O limite cortava calado: perto dele, o contador aparece. */}
            {draft.name.length >= NAME_COUNTER_FROM && (
              <span className="text-[11px] theme-muted tabular-nums" aria-live="polite">
                {`${draft.name.length}/${MAX_NAME_CHARS}`}
              </span>
            )}
          </div>
          <input
            id="preset-name"
            ref={nameRef}
            value={draft.name}
            maxLength={MAX_NAME_CHARS}
            onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
            placeholder={t("e.g. Morning routine")}
            className="sidebar-input w-full"
            autoComplete="off"
            {...invalidProps("name")}
          />
          {errorFor("name")}
        </div>

        <div ref={accountsRef}>
          <div className="flex items-center justify-between mb-1.5">
            <span className="text-[12px] theme-label font-medium">
              {t("Accounts ({{count}})", { count: presentCount })}
            </span>
            {!groupMode && (
              <div className="flex gap-2 text-[11px]">
                <button
                  className="theme-muted hover:text-[var(--panel-fg)]"
                  onClick={() => setDraft((d) => ({ ...d, userIds: store.accounts.map((a) => a.UserID) }))}
                >
                  {t("preset-accounts-all")}
                </button>
                <button className="theme-muted hover:text-[var(--panel-fg)]" onClick={() => setDraft((d) => ({ ...d, userIds: [] }))}>
                  {t("preset-accounts-none")}
                </button>
              </div>
            )}
          </div>
          <div role="radiogroup" aria-label={t("Which accounts")} className="flex flex-wrap gap-x-4 gap-y-1 mb-1.5 text-[12px]">
            <label className="flex items-center gap-1.5 cursor-pointer text-[var(--panel-fg)]">
              <input
                type="radio"
                name="preset-account-mode"
                checked={!groupMode}
                onChange={() => setDraft((d) => ({ ...d, group: null }))}
              />
              {t("These accounts")}
            </label>
            <label className="flex items-center gap-1.5 cursor-pointer text-[var(--panel-fg)]">
              <input
                type="radio"
                name="preset-account-mode"
                checked={groupMode}
                disabled={groupOptions.length === 0}
                onChange={() => setDraft((d) => ({ ...d, group: d.group ?? groupOptions[0]?.value ?? "" }))}
              />
              {t("Every account in a group")}
            </label>
          </div>
          {groupMode && (
            <div>
              <Select
                value={draft.group ?? ""}
                options={groupOptions}
                onChange={(g) => setDraft((d) => ({ ...d, group: g }))}
                className="w-full"
                ariaLabel="Group"
              />
              {errorFor("accounts")}
              <p className="text-[11px] theme-muted mt-1">
                {t("Whoever is in the group at launch time goes, in the account list's order. Accounts that join or leave later are picked up next time.")}
              </p>
            </div>
          )}
          {!groupMode && missingCount > 0 && (
            <div className="flex items-center justify-between gap-2 mb-1.5 text-[11px]">
              <span className="text-amber-400">
                {t("{{count}} account(s) of this preset are no longer in the app", { count: missingCount })}
              </span>
              <button
                className="theme-muted hover:text-[var(--panel-fg)] shrink-0 underline"
                onClick={() => setDraft((d) => ({ ...d, userIds: d.userIds.filter((id) => knownIds.has(id)) }))}
              >
                {t("Remove them")}
              </button>
            </div>
          )}
          {!groupMode && (
            <>
              <div className="max-h-[150px] overflow-y-auto rounded-lg border theme-border divide-y divide-[var(--border-color)]">
                {store.accounts.map((a) => (
                  <label
                    key={a.UserID}
                    {...accountSelection.rowProps(a.UserID)}
                    className="flex items-center gap-2 px-2.5 py-1.5 text-[12px] cursor-pointer hover:bg-[var(--panel-soft)]"
                  >
                    <input
                      type="checkbox"
                      checked={draft.userIds.includes(a.UserID)}
                      onChange={(e) => accountSelection.toggle(a.UserID, e.nativeEvent)}
                    />
                    <span className="truncate text-[var(--panel-fg)]">{accountLabel(a, store)}</span>
                  </label>
                ))}
              </div>
              {errorFor("accounts")}
              <p className="text-[11px] theme-muted mt-1">{t("They open one at a time, in this list's order.")}</p>
            </>
          )}
        </div>

        <div ref={gameRef}>
          <span className={labelClass}>{t("Game")}</span>
          <Select value={targetKey} options={targetOptions} onChange={setTargetKey} className="w-full" ariaLabel="Game" />
          {chosen && errorFor("game")}
          {!chosen && (
            <div className="mt-2 grid grid-cols-2 gap-2">
              <div>
                <label className={labelClass} htmlFor="preset-place">{t("Place ID")}</label>
                <input
                  id="preset-place"
                  ref={placeRef}
                  value={placeText}
                  onChange={(e) => setPlaceText(e.target.value)}
                  placeholder={t("Place ID or game link")}
                  className="sidebar-input w-full"
                  spellCheck={false}
                  autoComplete="off"
                  {...invalidProps("game")}
                />
                {errorFor("game")}
                {identity && <GameBadge name={identity.name} iconUrl={identity.iconUrl} placeId={identity.placeId} className="mt-1" />}
              </div>
              <div>
                <label className={labelClass} htmlFor="preset-job">{t("Server (optional)")}</label>
                <input
                  id="preset-job"
                  value={draft.jobId}
                  onChange={(e) => setDraft((d) => ({ ...d, jobId: e.target.value }))}
                  placeholder={t("Job ID — empty = any public server")}
                  className="sidebar-input w-full"
                  spellCheck={false}
                  autoComplete="off"
                />
              </div>
            </div>
          )}
          {targets.length === 0 && (
            <p className="text-[11px] theme-muted mt-1">
              {t("Tip: games saved in Favorites (with their VIP servers) show up in this list.")}
            </p>
          )}
        </div>

        <Toggle
          checked={draft.arrangeGrid}
          onChange={(v) => setDraft((d) => ({ ...d, arrangeGrid: v }))}
          label="Arrange the windows in a grid when done"
          description="Same as the Arrange in grid button on the Windows page."
        />

        {/* Horário de abrir/fechar: PRO (`launch_presets`). Na grátis a seção
            aparece travada; o horário já salvo continua no arquivo. */}
        {(
          <div data-testid="preset-schedule-locked" className="rounded-xl border theme-border p-3">
            <div className="flex items-center gap-2 text-[12px] font-medium text-[var(--panel-fg)]">
              <Clock size={13} strokeWidth={1.75} aria-hidden="true" />
              {t("Open and close at a set time")}
              <ProBadge />
            </div>
            <p className="text-[11px] theme-muted mt-1">
              {t("Opening and closing presets is a PRO feature. A schedule that's already saved stays saved.")}
            </p>
            <p className="text-[11px] theme-muted mt-1">{t("Opening a preset when Windows starts is PRO too.")}</p>
            <button
              type="button"
              onClick={() => openUpgradeDialog("launch_presets")}
              className="sidebar-btn-sm mt-2"
            >
              {t("Unlock with PRO")}
            </button>
          </div>
        )}
      </div>

      {/* Erro do backend: fora da área rolável, sempre à vista junto do Save. */}
      {error && (
        <div
          role="alert"
          className="shrink-0 mx-5 mt-2 flex items-start gap-2 text-[12px] text-red-400 bg-[var(--panel-soft)] border theme-border rounded-lg px-3 py-2"
        >
          <AlertTriangle size={13} strokeWidth={1.5} className="shrink-0 mt-[2px]" />
          <span className="break-words">{error}</span>
        </div>
      )}

      <div className="shrink-0 flex items-center gap-2 px-5 py-3 border-t theme-border">
        {draft.id && (
          <button onClick={remove} className="flex items-center gap-1.5 text-[12px] text-red-400 hover:text-red-300 px-2 py-1">
            <Trash2 size={12} strokeWidth={1.75} />
            {t("Delete")}
          </button>
        )}
        <div className="ms-auto flex gap-2">
          <button onClick={() => void cancel()} className="sidebar-btn-sm">
            {t("Cancel")}
          </button>
          <button
            onClick={save}
            disabled={saving}
            style={{ width: "auto" }}
            className="sidebar-btn theme-btn px-4 disabled:opacity-50"
          >
            {saving ? t("Saving...") : t("Save")}
          </button>
        </div>
      </div>
    </>
  );
}
