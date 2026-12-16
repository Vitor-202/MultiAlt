import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Check, Copy } from "lucide-react";
import { useTr } from "../../../i18n/text";
import { Button } from "../../ui/Button";
import { SettingRow } from "../settingsLayout";
import { shortHash, type VersionEntry } from "./versionsShared";

/** Exemplo de hash no campo (não é texto para traduzir). */
const EXAMPLE_HASH = "version-2c6fd5e09aaf4cfa";
/** Apelido que a versão instalada pelo atalho recebe no catálogo. */
const EXECUTOR_LABEL = "Executor";

/** O hash de build (`version-` e 16 caracteres hexa) de um texto: o hash colado ou um caminho de pasta que o tenha. */
export function executorVersionHash(text: string): string | null {
  const match = /version-[0-9a-f]{16}/i.exec(text);
  return match ? match[0].toLowerCase() : null;
}

export function versionIdOf(version: Pick<VersionEntry, "channel" | "versionHash">): string {
  return `${version.channel}:${version.versionHash}`;
}

/** O nome que a tela mostra para uma versão instalada. */
export function versionName(version: VersionEntry): string {
  return version.userLabel ?? `${version.channel} · ${version.displayVersion ?? shortHash(version.versionHash)}`;
}

/** A pasta da versão com um botão de copiar: é o que se cola no executor. */
export function VersionFolder({ path }: { path: string }) {
  const t = useTr();
  const [copied, setCopied] = useState(false);
  return (
    <div className="ver-folder">
      <code title={path}>{path}</code>
      <Button
        size="sm"
        variant="ghost"
        aria-label={t("Copy the folder")}
        onClick={() =>
          void navigator.clipboard
            ?.writeText(path)
            .then(() => setCopied(true))
            .catch(() => {})
        }
      >
        {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
        {copied ? t("Copied") : t("Copy")}
      </Button>
    </div>
  );
}

/**
 * "Meu executor precisa de uma versão específica" (cliente PRO com o Volt, 01/12/2026: o executor só roda numa versão
 * velha). A pessoa cola o hash ou uma pasta que o tenha; o app instala a versão pelo catálogo (se ainda não tiver), a
 * põe como padrão e a mantém de propósito: o launch e o Auto Rejoin abrem nela sem perguntar. A pasta aparece com um
 * botão de copiar, para colar no executor.
 */
export function ExecutorVersion({
  installed,
  onChanged,
}: {
  installed: VersionEntry[];
  onChanged: () => Promise<void> | void;
}) {
  const t = useTr();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [done, setDone] = useState<VersionEntry | null>(null);

  async function applyVersion() {
    const hash = executorVersionHash(text);
    if (!hash) {
      setProblem(t("Paste the version your tool needs (version- and 16 letters or numbers), or a folder path that has it."));
      return;
    }
    await applyHash(hash);
  }

  async function applyHash(hash: string) {
    setProblem(null);
    setDone(null);
    setBusy(true);
    try {
      const entry =
        installed.find((v) => v.versionHash.toLowerCase() === hash) ??
        (await invoke<VersionEntry>("versions_install", {
          installId: `executor-${Date.now()}`,
          channel: "LIVE",
          versionHash: hash,
          label: EXECUTOR_LABEL,
          displayVersion: null,
        }));
      const versionId = versionIdOf(entry);
      await invoke("versions_set_default", { versionId });
      await invoke("versions_set_keep_outdated", { versionId, keep: true });
      setDone(entry);
      setText("");
      await onChanged();
    } catch (error) {
      setProblem(t("Could not set up this version: {{error}}", { error: String(error) }));
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingRow
      label={t("My tool needs a specific version")}
      description={t(
        "Paste the version your tool asks for, or its folder. MultiAlt installs it, opens every account with it (Auto Rejoin too) and stops asking about it."
      )}
      control={null}
      below={
        <div className="ver-executor">
          <div className="ver-executor-row">
            <input
              type="text"
              value={text}
              aria-label={t("Version or folder")}
              placeholder={EXAMPLE_HASH}
              spellCheck={false}
              onChange={(event) => setText(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") void applyVersion();
              }}
              className="ui-field ui-field-sm min-w-0 flex-1 ver-mono"
            />
            <Button size="sm" variant="tinted" disabled={busy || !text.trim()} onClick={() => void applyVersion()}>
              {busy ? t("Installing…") : t("Use this version")}
            </Button>
          </div>
          {problem ? (
            <p role="alert" className="ver-problem">
              {problem}
            </p>
          ) : null}
          {done ? (
            <div role="status" className="ver-done">
              <p>
                {t("{{name}} is now the default and is kept on purpose. Folder for your tool:", {
                  name: versionName(done),
                })}
              </p>
              <VersionFolder path={done.installPath} />
            </div>
          ) : null}
        </div>
      }
    />
  );
}
