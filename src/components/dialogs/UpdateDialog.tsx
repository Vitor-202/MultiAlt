import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { AlertCircle, CircleArrowUp, Download, Loader2, RefreshCw } from "lucide-react";
import { useStore } from "../../store";
import { useTr } from "../../i18n/text";
import { useModalClose } from "../../hooks/useModalClose";
import { PRO_COMPILED } from "../../upgrade/compiledEdition";
import { REPO_API_URL, REPO_URL } from "../../repo";
import { notesForUpdateDialog, releaseKindOf, type ReleaseKind } from "../../releaseNotes";
import { UPDATE_HANDOFF_KEY, writeUpdateHandoff } from "../../updateHandoff";
import { skipUpdateVersion } from "../../updateSkip";
import { updateTrack } from "../../updateTrack";
import { ReleaseKindBadge } from "../ReleaseKindBadge";
import { ReleaseNotesMarkdown } from "../ReleaseNotesMarkdown";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

// Os testes importam daqui; é o mesmo objeto de releaseNotes.ts.
export { notesForUpdateDialog };

/** O último quadro da versão antiga antes de o instalador fechar o app. */
export const INSTALL_HANDOFF_DELAY_MS = 1500;

/** available → downloading → ready → installing; `error` volta a oferecer o download. */
type Phase = "available" | "error" | "downloading" | "ready" | "installing";

interface Progress {
  downloaded: number;
  total: number | null;
  /** Bytes por segundo; 0 = sem medida ainda. */
  speed: number;
}

const NO_PROGRESS: Progress = { downloaded: 0, total: null, speed: 0 };

const GITHUB_HEADERS = { Accept: "application/vnd.github+json" };
const WHATS_CHANGED = /^## What's Changed/im;
const CONTRIBUTORS = /^## Contributors/im;
const COMMIT_LIST = /^## All Commit Messages/im;
const KIND_MARKER = "<!-- release-kind:";

const KIB = 1024;
const MIB = KIB * KIB;

function formatSize(bytes: number): string {
  if (bytes < KIB) return `${bytes} B`;
  if (bytes < MIB) return `${(bytes / KIB).toFixed(1)} KB`;
  return `${(bytes / MIB).toFixed(1)} MB`;
}

/** Abaixo de 1 KB/s, no máximo uma casa decimal (decisão do dono, D11). */
function formatSpeed(bytesPerSecond: number): string {
  if (bytesPerSecond < KIB) return `${Number(bytesPerSecond.toFixed(1))} B/s`;
  return `${formatSize(bytesPerSecond)}/s`;
}

/** Nome da tag no GitHub: `v` + versão, sem dobrar o `v`. */
const asTag = (version: string) => {
  const clean = version.trim();
  return /^v/.test(clean) ? clean : "v" + clean;
};

async function githubJson(url: string, signal: AbortSignal): Promise<Record<string, unknown> | null> {
  try {
    const response = await fetch(url, { headers: GITHUB_HEADERS, signal });
    if (!response.ok) return null;
    const data: unknown = await response.json();
    return data && typeof data === "object" ? (data as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/** `- primeira linha ([sha7](link))` de cada commit que tem as duas coisas. */
function commitLines(data: Record<string, unknown> | null): string[] {
  const commits = data?.commits;
  if (!Array.isArray(commits)) return [];
  const lines: string[] = [];
  for (const entry of commits as Array<{ sha?: unknown; commit?: { message?: unknown } }>) {
    const sha = typeof entry?.sha === "string" ? entry.sha : "";
    const message = typeof entry?.commit?.message === "string" ? entry.commit.message : "";
    const title = message.split(/\r?\n/)[0].trim();
    if (sha && title) lines.push(`- ${title} ([${sha.slice(0, 7)}](${REPO_URL}/commit/${sha}))`);
  }
  return lines;
}

const sleep = (ms: number) => new Promise<void>((resolve) => window.setTimeout(resolve, ms));

/**
 * Recusas do backend ao instalar a build grátis por cima de uma PRO sem key
 * (`free_update_install_guard`, commands/license_expiry.rs). `license_active`
 * não é mensagem: a key voltou a valer e a janela checa de novo no canal PRO.
 */
function freeUpdateRefusal(code: string, t: (text: string) => string): string | null {
  if (code === "roblox_open") return t("Close Roblox to update. MultiAlt never closes it.");
  if (code === "settings_restore_failed") return t("Couldn't put your Roblox settings back. Close Roblox and try again.");
  return null;
}

/**
 * Janela de atualização: notas da versão nova, baixar (com a assinatura
 * conferida no backend) e instalar. Com `autoInstall` (troca de edição pedida
 * pela pessoa) baixa e instala sozinha. Regras em
 * docs/gpl-rewrite/specs/B12-updater.md, §7.
 */
export function UpdateDialog() {
  const { updateDialogOpen, updateInfo, setUpdateDialogOpen, checkForUpdates } = useStore();
  const t = useTr();

  const [phase, setPhase] = useState<Phase>("available");
  const [progress, setProgress] = useState<Progress>(NO_PROGRESS);
  const [failure, setFailure] = useState<string | null>(null);
  const [notes, setNotes] = useState("");
  const [kind, setKind] = useState<ReleaseKind | null>(null);

  const busy = phase === "downloading" || phase === "installing";
  const busyRef = useRef(busy);
  busyRef.current = busy;

  // Cada abertura é uma sessão: resultado atrasado de outra não vale.
  const session = useRef(0);
  const lastSample = useRef<{ at: number; bytes: number } | null>(null);
  const autoStarted = useRef(false);

  const close = () => setUpdateDialogOpen(false);
  // D1: o Escape segue o X — enquanto baixa ou instala, não fecha.
  const { visible, closing, handleClose } = useModalClose(updateDialogOpen, close, 100, () => {
    if (!busyRef.current) setUpdateDialogOpen(false);
  });

  const version = updateInfo?.version ?? "";
  const currentVersion = updateInfo?.currentVersion ?? "";
  const body = updateInfo?.body ?? "";
  // A atualização vem do servidor da PRO (o exe é PRO e não está instalando a
  // edição grátis por cima): o corpo do manifesto são as notas completas da
  // PRO (`publish:pro --notes`) e é o texto final. Nunca completar com a release
  // nem com os commits do repositório aberto: trocaria o texto da PRO pelo da
  // grátis. A build grátis nunca entra aqui (`PRO_COMPILED` é falso na
  // compilação e o ramo morre).
  const proManifestNotes = PRO_COMPILED && updateInfo?.toFreeEdition !== true;

  // Fechou: tudo volta ao começo.
  useEffect(() => {
    if (updateDialogOpen) return;
    session.current += 1;
    autoStarted.current = false;
    lastSample.current = null;
    setPhase("available");
    setProgress(NO_PROGRESS);
    setFailure(null);
    setNotes("");
    setKind(null);
  }, [updateDialogOpen]);

  // Notas: as do manifesto na hora; as do GitHub (e a lista de commits) quando chegarem.
  useEffect(() => {
    if (!updateDialogOpen || !updateInfo) return;
    const fromManifest = body.trim() ? notesForUpdateDialog(body) : "";
    const manifestKind = body.trim() ? releaseKindOf(body) : null;
    setNotes(fromManifest);
    setKind(manifestKind);
    if (proManifestNotes || !version || !currentVersion) return;

    const controller = new AbortController();
    let current = true;
    const releaseTag = asTag(version);
    const currentTag = asTag(currentVersion);

    void (async () => {
      let text = fromManifest;
      let finalKind = manifestKind;

      if (!(WHATS_CHANGED.test(fromManifest) && CONTRIBUTORS.test(fromManifest))) {
        const release = await githubJson(`${REPO_API_URL}/releases/tags/${releaseTag}`, controller.signal);
        const releaseBody = typeof release?.body === "string" ? release.body : "";
        if (releaseBody.trim()) {
          text = releaseBody;
          finalKind =
            manifestKind && !releaseBody.includes(KIND_MARKER)
              ? manifestKind
              : (releaseKindOf(releaseBody) ?? manifestKind);
        }
      }

      if (!COMMIT_LIST.test(fromManifest) && currentTag !== releaseTag) {
        const range = `${encodeURIComponent(currentTag)}...${encodeURIComponent(releaseTag)}`;
        const items = commitLines(await githubJson(`${REPO_API_URL}/compare/${range}`, controller.signal));
        if (items.length) {
          const section = ["## All Commit Messages", `Range: ${currentTag}...${releaseTag}`, "", ...items].join("\n");
          text = text.trim() ? `${text}\n\n${section}` : section;
        }
      }

      if (!current) return;
      const shown = notesForUpdateDialog(text).trim();
      if (shown) setNotes(shown);
      setKind(finalKind);
    })();

    return () => {
      current = false;
      controller.abort();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [updateDialogOpen, version, currentVersion, body, proManifestNotes]);

  // Progresso do download, só enquanto baixa.
  useEffect(() => {
    if (phase !== "downloading") return;
    let stop: UnlistenFn | null = null;
    let left = false;
    void listen<{ downloaded: number; total: number | null }>("update-download-progress", (event) => {
      const now = performance.now();
      const { downloaded, total } = event.payload;
      const previous = lastSample.current;
      lastSample.current = { at: now, bytes: downloaded };
      setProgress((old) => {
        let speed = old.speed;
        if (previous) {
          const seconds = (now - previous.at) / 1000;
          if (seconds > 0) speed = Math.max(0, (downloaded - previous.bytes) / seconds);
        }
        return { downloaded, total: total ?? null, speed };
      });
    }).then((unlisten) => {
      if (left) unlisten();
      else stop = unlisten;
    });
    return () => {
      left = true;
      stop?.();
    };
  }, [phase]);

  const startDownload = useCallback(async () => {
    const mine = session.current;
    lastSample.current = null;
    setFailure(null);
    setProgress(NO_PROGRESS);
    setPhase("downloading");
    try {
      await invoke("download_selected_update");
      if (session.current !== mine) return;
      setProgress((old) => {
        const size = old.total ?? old.downloaded;
        return { downloaded: size, total: size > 0 ? size : null, speed: 0 };
      });
      setPhase("ready");
    } catch (e) {
      if (session.current !== mine) return;
      setFailure(String(e));
      setPhase("error");
    }
  }, []);

  // O `install` não muda a cada render (o efeito do autoInstall o chama de
  // novo quando ele muda): o que ele usa de fora vem por aqui.
  const outside = useRef({ t, setUpdateDialogOpen, checkForUpdates });
  outside.current = { t, setUpdateDialogOpen, checkForUpdates };

  const install = useCallback(async () => {
    if (!updateInfo) return;
    const mine = session.current;
    setFailure(null);
    setPhase("installing");
    writeUpdateHandoff(localStorage, updateInfo.currentVersion, updateInfo.version, Date.now());
    await sleep(INSTALL_HANDOFF_DELAY_MS);
    try {
      await invoke("install_selected_update");
    } catch (e) {
      try {
        localStorage.removeItem(UPDATE_HANDOFF_KEY);
      } catch {
        // Sem armazenamento não há anotação para tirar.
      }
      if (session.current !== mine) return;
      const code = String(e);
      if (code === "license_active") {
        // A key voltou a valer entre a checagem e o clique: nada de grátis.
        outside.current.setUpdateDialogOpen(false);
        void outside.current.checkForUpdates(true);
        return;
      }
      setFailure(freeUpdateRefusal(code, outside.current.t) ?? code);
      setPhase("error");
    }
  }, [updateInfo]);

  // Troca de edição: baixa uma vez por abertura e instala quando pronto.
  // A build grátis por cima da PRO nunca se instala sem clique.
  const autoInstall = updateDialogOpen && updateInfo?.autoInstall === true && updateInfo.toFreeEdition !== true;
  useEffect(() => {
    if (!autoInstall || phase !== "available" || autoStarted.current) return;
    autoStarted.current = true;
    void startDownload();
  }, [autoInstall, phase, startDownload]);

  useEffect(() => {
    if (autoInstall && phase === "ready") void install();
  }, [autoInstall, phase, install]);

  if (!updateInfo || !visible) return null;

  const skip = () => {
    skipUpdateVersion(updateInfo);
    setUpdateDialogOpen(false);
  };

  // Versão de teste (beta tester) e a stable de uma versão de teste instalada
  // têm título e aviso próprios (docs/pro/beta-testers.md).
  const track = updateTrack(updateInfo.currentVersion, updateInfo.version);
  const trackNotice =
    track === "test"
      ? t("Test version {{version}} is available. It may have bugs. Update?", { version: updateInfo.version })
      : track === "stable-of-test"
        ? t("The stable version of your build ({{version}}) has arrived. Switch to it?", { version: updateInfo.version })
        : null;

  const title =
    phase === "installing"
      ? t("Updating MultiAlt")
      : updateInfo.autoInstall
        ? updateInfo.featureChannel === "nexus-ws"
          ? t("Getting the complete edition")
          : t("Switching to the standard edition")
        : track === "test"
          ? t("Test version available")
          : track === "stable-of-test"
            ? t("Stable version available")
            : t("Update Available");

  const subtitle =
    phase === "installing" ? undefined : (
      <span className="inline-flex items-center gap-2">
        <span className="font-semibold text-[var(--ink)]">v{updateInfo.version}</span>
        <ReleaseKindBadge kind={kind} />
      </span>
    );

  const footerStart =
    phase === "available" ? (
      <>
        <Button variant="ghost" size="sm" onClick={skip}>
          {t("Skip this version")}
        </Button>
        <Button variant="ghost" size="sm" onClick={handleClose}>
          {t("Ask me later")}
        </Button>
      </>
    ) : undefined;

  let footer: ReactNode = null;
  if (phase === "downloading") {
    footer = (
      <Button variant="tinted" disabled>
        <Loader2 size={14} className="animate-spin" aria-hidden="true" />
        {t("Downloading update...")}
      </Button>
    );
  } else if (phase === "ready") {
    footer = (
      <Button variant="success" onClick={() => void install()}>
        <RefreshCw size={14} aria-hidden="true" />
        {t("Install and reopen")}
      </Button>
    );
  } else if (phase === "available" || phase === "error") {
    footer = (
      <Button variant="tinted" onClick={() => void startDownload()}>
        <Download size={14} aria-hidden="true" />
        {t("Download Update")}
      </Button>
    );
  }

  const known = progress.total !== null && progress.total > 0 ? progress.total : null;
  const percent = known ? Math.round((progress.downloaded / known) * 100) : null;

  return (
    <Dialog
      title={title}
      icon={<CircleArrowUp size={18} />}
      subtitle={subtitle}
      size="lg"
      closing={closing}
      onClose={busy ? undefined : handleClose}
      footerStart={footerStart}
      footer={footer}
    >
      {phase === "installing" ? (
        <div role="status" className="upd-installing">
          <div className="upd-installing-icon" aria-hidden="true">
            <RefreshCw size={22} />
          </div>
          <div className="upd-installing-title">{t("Installing v{{version}}", { version: updateInfo.version })}</div>
          <div className="upd-installing-text">{t("MultiAlt will close and open again by itself in a few seconds.")}</div>
          <div className="upd-installing-track" aria-hidden="true">
            <div className="upd-installing-fill animate-update-indeterminate" />
          </div>
          <div className="upd-installing-foot">{t("Your accounts and settings stay where they are.")}</div>
        </div>
      ) : (
        <>
          {trackNotice && !updateInfo.autoInstall ? (
            <p
              role="note"
              data-track={track}
              className={`mb-3 rounded-md border px-3 py-2 text-sm ${
                track === "test" ? "border-amber-400/30 bg-amber-500/10" : "border-sky-400/30 bg-sky-500/10"
              }`}
            >
              {trackNotice}
            </p>
          ) : null}
          <div className="upd-notes-label">{t("Release Notes")}</div>
          <div className="upd-notes">
            {notes ? <ReleaseNotesMarkdown source={notes} /> : <p>{t("Could not get the release notes")}</p>}
          </div>

          {(phase === "downloading" || phase === "ready") && (
            <div className="upd-progress">
              <div
                className="upd-track"
                role="progressbar"
                aria-label={t("Downloading update...")}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={percent ?? undefined}
              >
                <div className="upd-fill" style={{ width: `${percent ?? 0}%` }} />
              </div>
              <div className="upd-meta">
                <span>
                  {known
                    ? `${percent}% — ${formatSize(progress.downloaded)} / ${formatSize(known)}`
                    : formatSize(progress.downloaded)}
                </span>
                {phase === "downloading" && progress.speed > 0 && <span>{formatSpeed(progress.speed)}</span>}
              </div>
            </div>
          )}

          {phase === "error" && failure && (
            <div role="alert" className="vault-alert mt-3">
              <AlertCircle size={16} aria-hidden="true" />
              <span>{failure}</span>
            </div>
          )}
        </>
      )}
    </Dialog>
  );
}
