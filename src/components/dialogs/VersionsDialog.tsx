import { Download, FolderOpen, Package, Pencil, Star, Trash2 } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { shortHash } from "../settings/versions/versionsShared";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useConfirm } from "../../hooks/usePrompt";
import { useModalClose, type ModalCloseState } from "../../hooks/useModalClose";
import { useTr } from "../../i18n/text";
import { Button } from "../ui/Button";
import { useStore } from "../../store";
import { Dialog } from "../ui/Dialog";

/** Uma build do catálogo (`versions_list_installed`). */
interface InstalledVersion {
  channel: string;
  versionHash: string;
  binaryType: string;
  displayVersion: string | null;
  installPath: string;
  installSizeBytes: number;
  installedAt: string | null;
  lastLaunchedAt: string | null;
  userLabel: string | null;
  /** A pasta perdeu o `RobloxPlayerBeta.exe` (o backend confere a cada listagem). */
  filesMissing?: boolean;
}

/**
 * Uma build da lista do Roblox (`versions_list_remote`: clientsettings e DeployHistory). `versionHash` null = o Roblox
 * esconde o hash dela (desde 17/03/2026): a build aparece sem hash e sem instalar.
 */
export interface RemoteVersion {
  binaryType: string;
  versionHash: string | null;
  displayVersion: string | null;
  deployDate: string | null;
  channel: string;
}

interface RemoteCatalog {
  current: RemoteVersion[];
  past: RemoteVersion[];
  pastError?: string | null;
  /** O clientsettings não respondeu: a lista é só o DeployHistory (erro cru, só no `title`). */
  catalogWarning?: string | null;
}

/** Evento `version-install-progress`. */
interface InstallProgress {
  installId: string;
  channel: string;
  versionHash: string;
  stage: string;
  package: string | null;
  current: number;
  total: number;
  message: string | null;
}

type Tab = "installed" | "browse" | "manual";

const versionIdOf = (v: { channel: string; versionHash: string }) => `${v.channel}:${v.versionHash}`;

/** Tamanho em disco: MB sem casas até 1 GB, depois GB com duas. */
function formatSize(bytes: number): string {
  if (!bytes || bytes <= 0) return "—";
  const megabytes = bytes / (1024 * 1024);
  return megabytes < 1024 ? `${Math.round(megabytes)} MB` : `${(megabytes / 1024).toFixed(2)} GB`;
}

function newInstallId(): string {
  const suffix = Math.random().toString(36).slice(2, 8) || "0";
  return `install-${Date.now()}-${suffix}`;
}

/**
 * "Roblox Versions" (Settings › Versions › Manage): as builds instaladas pelo
 * app, a lista do Roblox (com o botão que preenche os hashes escondidos pela
 * lista de terceiros, só quando clicado) e a instalação manual por hash. O
 * download e as regras ficam no backend (`commands/versions.rs`); aqui só a tela.
 */
export function VersionsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const store = useStore();
  const channelListId = useId();
  const modal: ModalCloseState = useModalClose(open, onClose);
  const askFirst = useConfirm();
  const t = useTr();

  const [tab, setTab] = useState<Tab>("installed");
  const [installed, setInstalled] = useState<InstalledVersion[]>([]);
  const [defaultId, setDefaultId] = useState("");
  const [remote, setRemote] = useState<RemoteCatalog | null>(null);
  const [remoteLoading, setRemoteLoading] = useState(false);
  /** A última busca do catálogo falhou (texto cru do backend, só no `title`). */
  const [remoteError, setRemoteError] = useState<string | null>(null);
  const remoteRequested = useRef(false);
  const [running, setRunning] = useState<Record<string, InstallProgress>>({});
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const [manualChannel, setManualChannel] = useState("LIVE");
  const [manualHash, setManualHash] = useState("");
  const [manualLabel, setManualLabel] = useState("");

  const toast = store.addToast;

  const reloadInstalled = useCallback(async () => {
    try {
      setInstalled(await invoke<InstalledVersion[]>("versions_list_installed"));
    } catch {
      // A lista fica como estava.
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    setTab("installed");
    setRunning({});
    setEditing(null);
    remoteRequested.current = false;
    setRemoteError(null);
    void reloadInstalled();
    void (async () => {
      try {
        const all = await invoke<Record<string, Record<string, string>>>("get_all_settings");
        setDefaultId(all?.Versions?.DefaultVersion ?? "");
      } catch {
        setDefaultId("");
      }
    })();
  }, [open, reloadInstalled]);

  useEffect(() => {
    if (!open) return;
    let stop: (() => void) | null = null;
    let gone = false;
    void listen<InstallProgress>("version-install-progress", (event) => {
      const progress = event.payload;
      if (progress.stage === "ready") {
        setRunning((prev) => {
          const next = { ...prev };
          delete next[progress.installId];
          return next;
        });
        void reloadInstalled();
        return;
      }
      setRunning((prev) => (progress.installId in prev ? { ...prev, [progress.installId]: progress } : prev));
    }).then((unlisten) => {
      if (gone) unlisten();
      else stop = unlisten;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, [open, reloadInstalled]);

  const fetchRemote = useCallback(async () => {
    setRemoteLoading(true);
    try {
      setRemote(await invoke<RemoteCatalog>("versions_list_remote"));
      setRemoteError(null);
    } catch (error) {
      // Nem o clientsettings nem o DeployHistory responderam (D9): frase
      // amigável na aba, sem o texto cru do reqwest; a instalação manual continua.
      setRemoteError(String(error));
    } finally {
      setRemoteLoading(false);
    }
  }, []);

  const openTab = (next: Tab) => {
    setTab(next);
    if (next === "browse" && !remoteRequested.current) {
      remoteRequested.current = true;
      void fetchRemote();
    }
  };

  const knownChannels = useMemo(() => {
    const names = new Set(installed.map((v) => v.channel));
    for (const entry of [...(remote?.current ?? []), ...(remote?.past ?? [])]) names.add(entry.channel);
    return [...names].filter(Boolean).sort();
  }, [installed, remote]);

  /** O número que o Browse conhece para o hash (a lista já lida), ou null. */
  const knownDisplayVersion = (versionHash: string): string | null => {
    const entry = [...(remote?.current ?? []), ...(remote?.past ?? [])].find(
      (v) => v.binaryType.startsWith("Windows") && v.versionHash === versionHash && v.displayVersion
    );
    return entry?.displayVersion ?? null;
  };

  const startInstall = async (channel: string, rawHash: string, label?: string, displayVersion?: string | null) => {
    const versionHash = rawHash.trim();
    if (!versionHash.toLowerCase().startsWith("version-")) {
      toast(t("Version hash must look like version-<16 hex chars>"));
      return;
    }
    const installId = newInstallId();
    setRunning((prev) => ({
      ...prev,
      [installId]: { installId, channel, versionHash, stage: "queued", package: null, current: 0, total: 0, message: null },
    }));
    try {
      await invoke("versions_install", {
        installId,
        channel,
        versionHash,
        label: label ?? null,
        displayVersion: displayVersion ?? knownDisplayVersion(versionHash),
      });
    } catch (error) {
      toast(t("Install failed: {{error}}", { error: String(error) }));
      setRunning((prev) => {
        const next = { ...prev };
        delete next[installId];
        return next;
      });
    }
  };

  const installManual = () => {
    if (!manualHash.trim()) return;
    const channel = manualChannel.trim() || "LIVE";
    const label = manualLabel.trim() || undefined;
    void startInstall(channel, manualHash, label);
    setManualHash("");
    setManualLabel("");
  };

  const toggleDefault = async (version: InstalledVersion) => {
    const id = versionIdOf(version);
    const next = defaultId === id ? null : id;
    try {
      await invoke("versions_set_default", { versionId: next });
      setDefaultId(next ?? "");
    } catch (error) {
      toast(String(error));
    }
  };

  const saveLabel = async (version: InstalledVersion, text: string) => {
    try {
      await invoke("versions_set_label", {
        channel: version.channel,
        versionHash: version.versionHash,
        label: text.trim() || null,
      });
      await reloadInstalled();
    } catch (error) {
      toast(String(error));
    }
    setEditing(null);
  };

  const openFolder = async (version: InstalledVersion) => {
    try {
      await invoke("versions_open_folder", { channel: version.channel, versionHash: version.versionHash });
    } catch (error) {
      toast(String(error));
    }
  };

  // D6 da reescrita B04: a pergunta do próprio app, não a caixa do WebView.
  const uninstall = async (version: InstalledVersion) => {
    const name = version.userLabel ?? version.versionHash;
    const yes = await askFirst(t("Delete {{label}}?", { label: name }), true, { confirmLabel: t("Uninstall") });
    if (!yes) return;
    try {
      await invoke("versions_uninstall", { channel: version.channel, versionHash: version.versionHash });
      await reloadInstalled();
    } catch (error) {
      toast(String(error));
    }
  };

  if (!modal.visible) return null;

  const runningList = Object.values(running);
  const progressLines = runningList.length > 0 && (
    <div className="space-y-2">
      {runningList.map((progress) => (
        <InstallProgressLine key={progress.installId} progress={progress} />
      ))}
    </div>
  );

  const installedIds = new Set(installed.map(versionIdOf));

  const remoteRow = (entry: RemoteVersion) => {
    const hash = entry.versionHash;
    const already = hash !== null && installedIds.has(versionIdOf({ channel: entry.channel, versionHash: hash }));
    // Build escondida: sem hash, a chave é o número (todas teriam `LIVE:`).
    const key = `${entry.binaryType}:${entry.channel}:${hash ?? `hidden-${entry.displayVersion ?? ""}`}`;
    return (
      <li key={key} className="flex items-center gap-3 py-2">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="text-[13px] font-medium text-[var(--ink)]">{entry.displayVersion ?? "—"}</span>
            <span className="ui-chip">{entry.binaryType}</span>
          </div>
          <div className="truncate text-[11.5px] text-[var(--ink-muted)]">
            {hash ? <span className="font-mono">{hash}</span> : <span>{t("Hash hidden by Roblox")}</span>}
            {entry.deployDate ? ` · ${entry.deployDate}` : ""}
          </div>
        </div>
        <Button
          size="sm"
          variant={already || !hash ? "ghost" : "brand"}
          disabled={already || !hash}
          onClick={() => {
            if (hash) void startInstall(entry.channel, hash, undefined, entry.displayVersion);
          }}
        >
          {already ? t("Installed") : t("Install")}
        </Button>
      </li>
    );
  };

  const windowsOnly = (list: RemoteVersion[] | undefined) => (list ?? []).filter((v) => v.binaryType.startsWith("Windows"));

  let body;
  if (tab === "installed") {
    body = (
      <div className="space-y-3">
        {progressLines}
        {installed.length === 0 && runningList.length === 0 ? (
          <p className="py-6 text-center text-[13px] text-[var(--ink-muted)]">
            {t("No versions installed yet. Switch to Browse or Manual install to add one.")}
          </p>
        ) : (
          <ul className="divide-y divide-[var(--hairline)]">
            {installed.map((version) => {
              const id = versionIdOf(version);
              const isDefault = defaultId === id;
              const name = version.userLabel ?? version.displayVersion ?? shortHash(version.versionHash);
              const editingThis = editing?.id === id ? editing : null;
              const onEditKey = (event: KeyboardEvent<HTMLInputElement>) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  if (editingThis) void saveLabel(version, editingThis.text);
                } else if (event.key === "Escape") {
                  // Só cancela a edição: o diálogo continua aberto.
                  event.preventDefault();
                  event.stopPropagation();
                  setEditing(null);
                }
              };
              return (
                <li key={id} className="flex items-center gap-3 py-2">
                  <Package size={16} className="shrink-0 text-[var(--ink-muted)]" aria-hidden="true" />
                  <div className="min-w-0 flex-1">
                    {editingThis ? (
                      <div className="flex items-center gap-2">
                        <input
                          autoFocus
                          className="ui-field ui-field-sm min-w-0 flex-1"
                          placeholder={t("Nickname")}
                          value={editingThis.text}
                          onChange={(event) => setEditing({ id, text: event.target.value })}
                          onKeyDown={onEditKey}
                        />
                        <Button size="sm" variant="brand" onClick={() => void saveLabel(version, editingThis.text)}>
                          {t("Save")}
                        </Button>
                      </div>
                    ) : (
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[13px] font-medium text-[var(--ink)]">{name}</span>
                        {isDefault ? <span className="ui-chip">{t("Default")}</span> : null}
                      </div>
                    )}
                    <div className="flex flex-wrap gap-x-1.5 text-[11.5px] text-[var(--ink-muted)]">
                      <span>{version.channel}</span>
                      <span aria-hidden="true">·</span>
                      <span className="font-mono">{version.versionHash}</span>
                      <span aria-hidden="true">·</span>
                      {/* Pasta sem o exe: o tamanho gravado já não é verdade; nada é apagado sozinho. */}
                      {version.filesMissing ? (
                        <span className="font-medium text-[var(--status-invalid-ink)]" title={t("This version's folder is gone or incomplete. Accounts open the next available Roblox until you reinstall or uninstall it.")}>
                          {t("Files missing")}
                        </span>
                      ) : (
                        <span>{formatSize(version.installSizeBytes)}</span>
                      )}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <Button
                      size="sm"
                      variant="ghost"
                      iconOnly
                      title={isDefault ? t("Unset as default") : t("Set as default")}
                      aria-label={isDefault ? t("Unset as default") : t("Set as default")}
                      aria-pressed={isDefault}
                      onClick={() => void toggleDefault(version)}
                    >
                      <Star size={14} fill={isDefault ? "currentColor" : "none"} />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      iconOnly
                      title={t("Rename")}
                      aria-label={t("Rename")}
                      onClick={() => setEditing({ id, text: version.userLabel ?? "" })}
                    >
                      <Pencil size={14} />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      iconOnly
                      title={t("Open folder")}
                      aria-label={t("Open folder")}
                      onClick={() => void openFolder(version)}
                    >
                      <FolderOpen size={14} />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      iconOnly
                      title={t("Uninstall")}
                      aria-label={t("Uninstall")}
                      onClick={() => void uninstall(version)}
                    >
                      <Trash2 size={14} />
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    );
  } else if (tab === "browse") {
    const current = windowsOnly(remote?.current);
    const past = windowsOnly(remote?.past);
    const anyHidden = [...windowsOnly(remote?.current), ...windowsOnly(remote?.past)].some((v) => !v.versionHash);
    body = (
      <div className="space-y-3">
        <div className="flex items-center justify-between gap-3">
          <p className="text-[12.5px] text-[var(--ink-muted)]">{t("Version numbers and dates from Roblox.")}</p>
          <Button size="sm" disabled={remoteLoading} onClick={() => void fetchRemote()}>
            {remoteLoading ? t("Loading...") : t("Refresh")}
          </Button>
        </div>
        {remote === null && remoteLoading ? (
          <p className="py-6 text-center text-[13px] text-[var(--ink-muted)]">{t("Loading remote catalog...")}</p>
        ) : null}
        {remoteError && !remoteLoading ? (
          <p role="alert" title={remoteError} className="py-6 text-center text-[13px] text-[var(--status-launching-ink)]">
            {t("Couldn't reach Roblox's version list. Check your connection or try again later.")}
          </p>
        ) : null}
        {remote ? (
          <>
            <section>
              <h3 className="ui-label">{t("Current")}</h3>
              <ul className="divide-y divide-[var(--hairline)]">{current.map(remoteRow)}</ul>
            </section>
            <section>
              <h3 className="ui-label">{t("Previous")}</h3>
              {remote.catalogWarning ? (
                <p role="status" title={remote.catalogWarning} className="text-[12.5px] text-[var(--ink-muted)]">
                  {t("Couldn't get the current build from Roblox; the list below is Roblox's deploy history.")}
                </p>
              ) : null}
              {remote.pastError ? (
                <p role="status" className="text-[12.5px] text-[var(--status-launching-ink)]">
                  {t("Could not load previous versions: {{error}}", { error: remote.pastError })}
                </p>
              ) : null}
              <ul className="divide-y divide-[var(--hairline)]">{past.map(remoteRow)}</ul>
            </section>
            {anyHidden ? (
              <p className="text-[12.5px] text-[var(--ink-muted)]">
                {t("Roblox no longer publishes the hash of older builds, so they are listed without one. Manual install takes a hash you already have.")}
              </p>
            ) : null}
          </>
        ) : null}
        {progressLines}
      </div>
    );
  } else {
    body = (
      <div className="space-y-3">
        <p className="text-[12.5px] text-[var(--ink-muted)]">
          {t("Paste an arbitrary Roblox version hash to install older builds that don't appear in the catalog.")}
        </p>
        <label className="block space-y-1">
          <span className="ui-label">{t("Channel")}</span>
          <input
            className="ui-field ui-field-sm w-full"
            list={channelListId}
            placeholder="LIVE"
            value={manualChannel}
            onChange={(event) => setManualChannel(event.target.value)}
          />
          <datalist id={channelListId}>
            {knownChannels.map((channel) => (
              <option key={channel} value={channel} />
            ))}
          </datalist>
        </label>
        <label className="block space-y-1">
          <span className="ui-label">{t("Version hash")}</span>
          <input
            className="ui-field ui-field-sm w-full font-mono"
            placeholder="version-abcdef0123456789"
            value={manualHash}
            onChange={(event) => setManualHash(event.target.value)}
          />
        </label>
        <label className="block space-y-1">
          <span className="ui-label">{t("Nickname (optional)")}</span>
          <input
            className="ui-field ui-field-sm w-full"
            placeholder={t("Pre-Hyperion")}
            value={manualLabel}
            onChange={(event) => setManualLabel(event.target.value)}
          />
        </label>
        <div className="flex justify-end">
          <Button size="sm" variant="brand" onClick={installManual}>
            <Download size={14} aria-hidden="true" />
            {t("Install")}
          </Button>
        </div>
        {progressLines}
      </div>
    );
  }

  const tabs: [Tab, string][] = [
    ["installed", t("Installed")],
    ["browse", t("Browse")],
    ["manual", t("Manual install")],
  ];

  return (
    <Dialog
      title={t("Roblox Versions")}
      icon={<Package size={16} />}
      size="lg"
      maxHeight={640}
      onClose={modal.handleClose}
      closing={modal.closing}
      toolbar={
        <div className="ui-seg" role="group" aria-label={t("Roblox Versions")}>
          {tabs.map(([id, label]) => (
            <button
              key={id}
              type="button"
              className="ui-seg-item"
              aria-pressed={tab === id}
              onClick={() => openTab(id)}
            >
              {label}
            </button>
          ))}
        </div>
      }
    >
      {body}
    </Dialog>
  );
}

/** O nome da etapa que o backend mandou, traduzido (D2 da reescrita B04). */
function stageLabel(progress: InstallProgress, t: ReturnType<typeof useTr>): string {
  switch (progress.stage) {
    case "queued":
    case "resolving":
      return t("Preparing...");
    case "installing":
      return t("Installing {{current}}/{{total}}", { current: progress.current, total: progress.total });
    case "ready":
      return t("Ready");
    default:
      return progress.stage;
  }
}

function InstallProgressLine({ progress }: { progress: InstallProgress }) {
  const t = useTr();
  const percent = progress.total > 0 ? Math.min(100, Math.round((progress.current / progress.total) * 100)) : null;
  return (
    <div role="status" className="space-y-1 rounded-[var(--radius-md)] border border-[var(--hairline)] px-3 py-2">
      <div className="flex items-center justify-between gap-3 text-[12.5px]">
        <span className="font-medium text-[var(--ink)]">
          {t("Installing")} {shortHash(progress.versionHash)}
        </span>
        <span className="text-[var(--ink-muted)]">{stageLabel(progress, t)}</span>
      </div>
      {percent !== null ? (
        <div
          className="h-1.5 overflow-hidden rounded-full bg-[var(--panel-soft)]"
          role="progressbar"
          aria-label={t("Install progress")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={progress.stage === "installing" ? percent : undefined}
        >
          <div className="h-full bg-[var(--accent-color)]" style={{ width: `${percent}%` }} />
        </div>
      ) : null}
      {progress.package ? <div className="truncate text-[11.5px] text-[var(--ink-muted)]">{progress.package}</div> : null}
    </div>
  );
}
